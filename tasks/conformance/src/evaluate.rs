//! Evaluates extracted conformance groups against `oxstyle` and records
//! structured case outcomes.
//!
//! Panics are caught per group or per case so one crash cannot abort the run;
//! they are reported through [`FailureKind::Panic`].

use std::any::Any;
use std::panic::{self, AssertUnwindSafe};
use std::path::Path;

use oxstyle::{
    LintPatch, LintSettings, LoadedConfig, Syntax,
    file_kind::FileKind,
    lint_source,
    runner::{FixMode, edit_infos},
};
use regex::Regex;
use serde_json::Value;

use crate::corpus::workspace_root;
use crate::model::{
    AcceptCase, FailureKind, JS_FN_MARKER, RejectCase, RuleReport, SyntaxSlot, TestGroup,
    sanitize_code_preview,
};

/// Result of running one accept or reject case.
enum CaseOutcome {
    /// Passed with no parse error.
    StrictPass,
    /// Passed in lenient mode: a reject case produced a parse error and no
    /// unexpected warnings.
    PassWithParseError,
    /// Failed with a category and human-readable detail.
    Failed(FailureKind, String),
}

// Map Stylelint's `customSyntax` package names to oxstyle's built-in syntaxes;
// unknown syntaxes share the `other` bucket.
fn resolve_syntax(custom_syntax: Option<&str>) -> SyntaxSlot {
    match custom_syntax {
        None => SyntaxSlot::Supported(Syntax::Css),
        Some("postcss-scss") => SyntaxSlot::Supported(Syntax::Scss),
        Some("postcss-sass" | "sugarss") => SyntaxSlot::Supported(Syntax::Sass),
        Some("postcss-less") => SyntaxSlot::Supported(Syntax::Less),
        Some("postcss-html") => SyntaxSlot::Html,
        Some(_) => SyntaxSlot::Unsupported,
    }
}

/// Returns true when a config value contains the extracted JS-function marker.
fn contains_js_function(val: &Value) -> bool {
    match val {
        Value::String(s) => s == JS_FN_MARKER,
        Value::Array(arr) => arr.iter().any(contains_js_function),
        Value::Object(map) => map.values().any(contains_js_function),
        _ => false,
    }
}

// Flatten panic payloads into the same single-line preview used for failure
// records, so a panic cannot break snapshot formatting.
fn panic_payload_message(payload: &(dyn Any + Send)) -> String {
    let raw = if let Some(&s) = payload.downcast_ref::<&'static str>() {
        s
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.as_str()
    } else {
        "unknown panic payload"
    };
    sanitize_code_preview(raw)
}

/// Compares an actual warning message with a fixture expectation.
///
/// Expected messages may be literal text (with or without Stylelint's
/// ` (rule-name)` suffix) or a regex string emitted by the extractor.
fn message_matches(actual: &str, expected: &str, rule_name: &str) -> bool {
    if actual == expected {
        return true;
    }
    if let Some(rest) = actual.strip_prefix(expected)
        && let Some(rest) = rest.strip_prefix(" (")
        && let Some(rest) = rest.strip_suffix(')')
        && rest == rule_name
    {
        return true;
    }
    // Regex expectations arrive as `/pattern/flags` strings; honor the `i` flag.
    if expected.starts_with('/')
        && let Some(last_slash) = expected.rfind('/')
        && last_slash > 0
    {
        let pattern = &expected[1..last_slash];
        let flags = &expected[last_slash + 1..];
        let full_pattern;
        let regex_pattern = if flags.contains('i') {
            full_pattern = format!("(?i){pattern}");
            full_pattern.as_str()
        } else {
            pattern
        };
        if let Ok(re) = Regex::new(regex_pattern) {
            return re.is_match(actual);
        }
    }
    false
}

/// Lints one fixture with the group's syntax and settings.
fn lint_with(
    code: &str,
    slot: SyntaxSlot,
    config: &LoadedConfig,
    fix: bool,
    compute_edit_info: bool,
    path: Option<&Path>,
) -> oxstyle::Linted {
    let (custom_syntax, path) = match slot {
        SyntaxSlot::Supported(syntax) => (Some(syntax), path),
        SyntaxSlot::Html => {
            // Embedded markup is selected by file kind, not a CSS syntax.
            let html_path = Path::new("__conformance__.html");
            let path = path
                .filter(|candidate| matches!(FileKind::from_path(candidate), Some(FileKind::Html)))
                .unwrap_or(html_path);
            (None, Some(path))
        }
        SyntaxSlot::Unsupported => unreachable!("unsupported syntax is skipped before linting"),
    };
    lint_source(
        code,
        path,
        config,
        LintSettings {
            custom_syntax,
            fix: fix.then_some(FixMode::Lax),
            compute_edit_info,
            ..LintSettings::default()
        },
    )
}

// Stylelint reports syntax errors as synthetic `CssSyntaxError` warnings.
fn parse_error_warning(
    warnings: &[oxstyle::diagnostic::StylelintWarning],
) -> Option<&oxstyle::diagnostic::StylelintWarning> {
    warnings
        .iter()
        .find(|warning| warning.rule == "CssSyntaxError")
}

// Remove every synthetic parse error from a reject case and return the first.
fn take_parse_error(
    warnings: &mut Vec<oxstyle::diagnostic::StylelintWarning>,
) -> Option<oxstyle::diagnostic::StylelintWarning> {
    let index = warnings
        .iter()
        .position(|warning| warning.rule == "CssSyntaxError")?;
    let parse_error = warnings.remove(index);
    warnings.retain(|warning| warning.rule != "CssSyntaxError");
    Some(parse_error)
}

/// An accept case must lint with zero warnings and, when the group enables
/// fixes, remain unchanged and parseable after fixing.
fn evaluate_accept_case(
    tc: &AcceptCase,
    group: &TestGroup,
    slot: SyntaxSlot,
    config: &LoadedConfig,
) -> CaseOutcome {
    let path = tc.code_filename.as_deref().map(Path::new);
    let linted = lint_with(&tc.code, slot, config, false, group.compute_edit_info, path);
    if let Some(parse_err) = parse_error_warning(&linted.warnings) {
        return CaseOutcome::Failed(
            FailureKind::ParseErrorOnAccept,
            format!("parse error: {}", parse_err.text),
        );
    }
    if let Some(first_warning) = linted.warnings.first() {
        return CaseOutcome::Failed(
            FailureKind::UnexpectedWarning,
            format!(
                "config={} -> unexpected {:?}",
                group.config, first_warning.text
            ),
        );
    }
    if group.fix {
        let fixed_linted = lint_with(&tc.code, slot, config, true, false, path);
        if let Some(fixed) = &fixed_linted.fixed
            && fixed != &tc.code
        {
            return CaseOutcome::Failed(
                FailureKind::Fix,
                format!("accept code mutated to {:?}", sanitize_code_preview(fixed)),
            );
        }
        if let Some(err) = parse_error_warning(&fixed_linted.warnings) {
            return CaseOutcome::Failed(
                FailureKind::Fix,
                format!("parse error after fix: {}", err.text),
            );
        }
    }
    CaseOutcome::StrictPass
}

/// Checks warning count, rule, message, span and edit info in order, then
/// verifies autofix output when the group enables fixes.
///
/// A reject case may carry only a parse error; that counts as a lenient pass
/// (`PassWithParseError`) rather than a strict pass.
fn evaluate_reject_case(
    tc: &RejectCase,
    group: &TestGroup,
    slot: SyntaxSlot,
    config: &LoadedConfig,
) -> CaseOutcome {
    let path = tc.code_filename.as_deref().map(Path::new);
    let linted = lint_with(&tc.code, slot, config, false, group.compute_edit_info, path);
    let mut warnings = linted.warnings;
    let parse_error = take_parse_error(&mut warnings);
    // A reject case with only a parse error is allowed; if it produced other
    // warnings, the parse error is ignored for the warning comparison below.
    if warnings.is_empty()
        && let Some(parse_err) = &parse_error
    {
        return CaseOutcome::Failed(
            FailureKind::ParseErrorOnReject,
            format!("parse error: {}", parse_err.text),
        );
    }
    if warnings.len() != tc.warnings.len() {
        return CaseOutcome::Failed(
            FailureKind::WarningCount,
            format!(
                "config={}: expected {} warning(s), got {}",
                group.config,
                tc.warnings.len(),
                warnings.len()
            ),
        );
    }
    let needs_edit_infos =
        group.compute_edit_info && tc.warnings.iter().any(|expected| expected.has_fix);
    let edit_infos = if needs_edit_infos {
        edit_infos(&tc.code, &warnings)
    } else {
        Vec::new()
    };
    for (w_idx, (actual, expected)) in warnings.iter().zip(&tc.warnings).enumerate() {
        let expected_rule = expected.rule.as_deref();
        // A fixture without an explicit rule expects either the group's rule or
        // one listed in `extraRules`.
        let is_extra_rule = group
            .extra_rules
            .as_ref()
            .and_then(Value::as_object)
            .is_some_and(|rules| rules.contains_key(actual.rule));
        let rule_matches = match expected_rule {
            Some(expected_rule) => actual.rule == expected_rule,
            None => actual.rule == group.rule_name || is_extra_rule,
        };
        if !rule_matches {
            let expected = expected_rule.unwrap_or(&group.rule_name);
            return CaseOutcome::Failed(
                FailureKind::Rule,
                format!("expected rule {expected:?}, got {:?}", actual.rule),
            );
        }
        if let Some(exp_msg) = &expected.message {
            if exp_msg == JS_FN_MARKER {
                return CaseOutcome::Failed(
                    FailureKind::UnsupportedJsConfig,
                    "expected message is a JS function".to_string(),
                );
            }
            if !message_matches(&actual.text, exp_msg, &group.rule_name) {
                return CaseOutcome::Failed(
                    FailureKind::Message,
                    format!("expected {:?}, got {:?}", exp_msg, actual.text),
                );
            }
        }
        // Unspecified span fields are wildcards; specified fields must match exactly.
        let line_ok = expected.line.is_none_or(|l| actual.line == l);
        let col_ok = expected.column.is_none_or(|c| actual.column == c);
        let end_line_ok = expected.end_line.is_none_or(|el| actual.end_line == el);
        let end_col_ok = expected.end_column.is_none_or(|ec| actual.end_column == ec);
        if !(line_ok && col_ok && end_line_ok && end_col_ok) {
            return CaseOutcome::Failed(
                FailureKind::Span,
                format!(
                    "expected ({:?}:{:?}-{:?}:{:?}), got ({}:{}-{}:{})",
                    expected.line,
                    expected.column,
                    expected.end_line,
                    expected.end_column,
                    actual.line,
                    actual.column,
                    actual.end_line,
                    actual.end_column
                ),
            );
        }
        // Edit info is only meaningful when the fixture declares `fix`.
        if group.compute_edit_info && expected.has_fix {
            let actual_edit = edit_infos
                .get(w_idx)
                .and_then(|edit| edit.as_ref())
                .map(|edit| (edit.range[0], edit.range[1], edit.text.as_str()));
            let expected_edit = expected
                .edit_info
                .as_ref()
                .map(|ei| (ei.range[0], ei.range[1], ei.text.as_str()));
            if actual_edit != expected_edit {
                return CaseOutcome::Failed(
                    FailureKind::EditInfo,
                    format!(
                        "warning #{w_idx} EditInfo mismatch: expected {expected_edit:?}, got {actual_edit:?}"
                    ),
                );
            }
        }
    }

    if group.fix {
        let fixed_linted = lint_with(&tc.code, slot, config, true, false, path);
        // Missing `fixed` means "no code change expected"; `unfixable` forbids
        // any mutation at all.
        if tc.unfixable {
            if let Some(fixed) = &fixed_linted.fixed
                && fixed != &tc.code
            {
                return CaseOutcome::Failed(
                    FailureKind::Fix,
                    format!(
                        "unfixable case mutated to {:?}",
                        sanitize_code_preview(fixed)
                    ),
                );
            }
        } else if let Some(expected_fixed) = &tc.fixed {
            let fixed = fixed_linted.fixed.as_deref().unwrap_or(tc.code.as_str());
            if fixed != expected_fixed {
                return CaseOutcome::Failed(
                    FailureKind::Fix,
                    format!(
                        "expected fixed={:?}, got {:?}",
                        sanitize_code_preview(expected_fixed),
                        sanitize_code_preview(fixed)
                    ),
                );
            }
            // Parse errors from malformed fixtures are tracked separately; do
            // not fail them again if the fixed code still has a parse error.
            if parse_error.is_none() {
                let after = lint_with(fixed, slot, config, false, false, path);
                if let Some(err) = parse_error_warning(&after.warnings) {
                    return CaseOutcome::Failed(
                        FailureKind::Fix,
                        format!("autofix produced unparsable code ({})", err.text),
                    );
                }
            }
        }
    }

    if parse_error.is_some() {
        CaseOutcome::PassWithParseError
    } else {
        CaseOutcome::StrictPass
    }
}

/// Records a failure that applies to the whole group against every non-skipped
/// case; skipped cases only increment the skip counter.
fn record_group_level_failure(
    group: &TestGroup,
    group_idx: usize,
    slot: SyntaxSlot,
    kind: FailureKind,
    reason: &str,
    report: &mut RuleReport,
) {
    for (case_idx, tc) in group.accept.iter().enumerate() {
        if tc.skip {
            report.record_skip_flag(slot);
        } else {
            let coord = format!("{}[g{group_idx}.accept#{case_idx}]", group.rule_name);
            report.record_failure(slot, kind, coord, &tc.code, reason.to_string());
        }
    }
    for (case_idx, tc) in group.reject.iter().enumerate() {
        if tc.skip {
            report.record_skip_flag(slot);
        } else {
            let coord = format!("{}[g{group_idx}.reject#{case_idx}]", group.rule_name);
            report.record_failure(slot, kind, coord, &tc.code, reason.to_string());
        }
    }
}

/// Evaluates one extracted test group: resolves its syntax, builds and checks
/// its config, then runs accept and reject cases with per-case panic isolation.
pub(crate) fn run_group(group: &TestGroup, group_idx: usize, report: &mut RuleReport) {
    let group_cases = group.accept.len() + group.reject.len();
    let slot = resolve_syntax(group.custom_syntax.as_deref());

    // Count extracted cases before syntax filtering so accounting includes
    // every skipped case.
    report.tally.extracted += group_cases;
    report.by_syntax.slot_mut(slot).extracted += group_cases;

    if slot == SyntaxSlot::Unsupported {
        for tc in &group.accept {
            if tc.skip {
                report.record_skip_flag(slot);
            } else {
                report.record_skip_syntax(slot);
            }
        }
        for tc in &group.reject {
            if tc.skip {
                report.record_skip_flag(slot);
            } else {
                report.record_skip_syntax(slot);
            }
        }
        return;
    }

    // JavaScript function configs cannot be represented in JSON; fail the group
    // before building config.
    if contains_js_function(&group.config) {
        let reason = format!("JS function in config={}", group.config);
        record_group_level_failure(
            group,
            group_idx,
            slot,
            FailureKind::UnsupportedJsConfig,
            &reason,
            report,
        );
        return;
    }

    // Build the same flat config shape a project would use: target rule plus
    // extra rules and language options.
    let mut rules_object = serde_json::Map::new();
    rules_object.insert(group.rule_name.clone(), group.config.clone());
    if let Some(Value::Object(extra_rules)) = &group.extra_rules {
        for (name, setting) in extra_rules {
            rules_object.insert(name.clone(), setting.clone());
        }
    }
    let mut config_object = serde_json::Map::new();
    config_object.insert("rules".to_string(), Value::Object(rules_object));
    if let Some(language_options) = &group.language_options {
        config_object.insert("languageOptions".to_string(), language_options.clone());
    }
    let config_json = Value::Object(config_object);

    let base_dir = workspace_root();
    // Config construction can panic on malformed fixtures; treat that like any
    // other group-level failure.
    let rules_result = panic::catch_unwind(AssertUnwindSafe(|| {
        LoadedConfig::from_json(config_json, &base_dir, LintPatch::default())
    }));

    let active_rules = match rules_result {
        Err(payload) => {
            let reason = format!(
                "panic building config: {}",
                panic_payload_message(&*payload)
            );
            record_group_level_failure(group, group_idx, slot, FailureKind::Panic, &reason, report);
            return;
        }
        Ok(Err(err)) => {
            let reason = format!("unsupported config={}: {err}", group.config);
            record_group_level_failure(
                group,
                group_idx,
                slot,
                FailureKind::UnsupportedConfig,
                &reason,
                report,
            );
            return;
        }
        Ok(Ok(config)) => {
            // Config warnings are allowed; errors mean oxstyle could not
            // represent this upstream config.
            if let Some(issue) = config.issues().iter().find(|issue| issue.is_error()) {
                let reason = format!("unsupported config={}: {issue}", group.config);
                record_group_level_failure(
                    group,
                    group_idx,
                    slot,
                    FailureKind::UnsupportedConfig,
                    &reason,
                    report,
                );
                return;
            }
            config
        }
    };

    // A disabled rule is valid even though it is absent from active rule names.
    let is_disabled_config = group.config.is_null() || group.config == Value::Bool(false);
    let target_rule_active = active_rules
        .rule_names()
        .any(|name| name == group.rule_name.as_str());
    if !target_rule_active && !is_disabled_config {
        let reason = format!(
            "rule {} inactive for config={}",
            group.rule_name, group.config
        );
        record_group_level_failure(
            group,
            group_idx,
            slot,
            FailureKind::UnsupportedConfig,
            &reason,
            report,
        );
        return;
    }

    // Catch panics per case so one crash cannot abort the rest of the group.
    for (case_idx, tc) in group.accept.iter().enumerate() {
        if tc.skip {
            report.record_skip_flag(slot);
            continue;
        }
        let outcome = panic::catch_unwind(AssertUnwindSafe(|| {
            evaluate_accept_case(tc, group, slot, &active_rules)
        }));
        match outcome {
            Ok(CaseOutcome::StrictPass) => report.record_strict_pass(slot),
            Ok(CaseOutcome::PassWithParseError) => report.record_perr_pass(slot),
            Ok(CaseOutcome::Failed(kind, detail)) => {
                let coord = format!("{}[g{group_idx}.accept#{case_idx}]", group.rule_name);
                report.record_failure(slot, kind, coord, &tc.code, detail);
            }
            Err(payload) => {
                let coord = format!("{}[g{group_idx}.accept#{case_idx}]", group.rule_name);
                let msg = format!("panic: {}", panic_payload_message(&*payload));
                report.record_failure(slot, FailureKind::Panic, coord, &tc.code, msg);
            }
        }
    }

    for (case_idx, tc) in group.reject.iter().enumerate() {
        if tc.skip {
            report.record_skip_flag(slot);
            continue;
        }
        let outcome = panic::catch_unwind(AssertUnwindSafe(|| {
            evaluate_reject_case(tc, group, slot, &active_rules)
        }));
        match outcome {
            Ok(CaseOutcome::StrictPass) => report.record_strict_pass(slot),
            Ok(CaseOutcome::PassWithParseError) => report.record_perr_pass(slot),
            Ok(CaseOutcome::Failed(kind, detail)) => {
                let coord = format!("{}[g{group_idx}.reject#{case_idx}]", group.rule_name);
                report.record_failure(slot, kind, coord, &tc.code, detail);
            }
            Err(payload) => {
                let coord = format!("{}[g{group_idx}.reject#{case_idx}]", group.rule_name);
                let msg = format!("panic: {}", panic_payload_message(&*payload));
                report.record_failure(slot, FailureKind::Panic, coord, &tc.code, msg);
            }
        }
    }
}
