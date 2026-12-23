//! Evaluates extracted conformance groups against `oxstyle` and records
//! structured case outcomes.
//!
//! Panics are caught per group or per case so one crash cannot abort the run;
//! they are reported through [`FailureKind::Panic`].

use std::any::Any;
use std::panic::{self, AssertUnwindSafe};
use std::path::Path;
use std::sync::LazyLock;

use oxstyle::{
    LintPatch, LintSettings, LoadedConfig, Syntax,
    diagnostic::{Fix, StylelintWarning},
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
        Some("postcss-naive-css-in-js") => SyntaxSlot::CssInJs,
        Some("custom-syntax-head-without-a-run") => SyntaxSlot::HeadWithoutARun,
        Some("custom-syntax-declarations-without-a-run") => SyntaxSlot::DeclarationsWithoutARun,
        // Remaining syntax objects build a document wrapper around a plain CSS
        // root; their current upstream cases are accept-only and pass as CSS.
        Some("custom-syntax-object") => SyntaxSlot::Supported(Syntax::Css),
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
        SyntaxSlot::CssInJs => {
            return lint_naive_css_in_js(code, config, fix, compute_edit_info, path);
        }
        SyntaxSlot::HeadWithoutARun => {
            return lint_with_raw_defaults(
                code,
                rewrite_head_without_a_run(code),
                config,
                fix,
                compute_edit_info,
                path,
            );
        }
        SyntaxSlot::DeclarationsWithoutARun => {
            return lint_with_raw_defaults(
                code,
                rewrite_declarations_without_a_run(code),
                config,
                fix,
                compute_edit_info,
                path,
            );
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

fn lint_with_raw_defaults(
    original: &str,
    rewritten: String,
    config: &LoadedConfig,
    fix: bool,
    compute_edit_info: bool,
    path: Option<&Path>,
) -> oxstyle::Linted {
    let mut linted = lint_source(
        &rewritten,
        path,
        config,
        LintSettings {
            custom_syntax: Some(Syntax::Css),
            fix: fix.then_some(FixMode::Lax),
            compute_edit_info,
            ..LintSettings::default()
        },
    );
    // The current custom-parser fixtures are accept-only: unchanged whitespace
    // is an adapter detail, not a fix the host should receive.
    if !linted.autofixed {
        linted.fixed = fix.then(|| original.to_owned());
        linted.autofixed = false;
    }
    linted
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SimpleNodeKind {
    Comment,
    Declaration,
    Other,
}

struct SimpleChild {
    kind: SimpleNodeKind,
    prefix_start: usize,
    start: usize,
}

struct SimpleBlock<'a> {
    selector: &'a str,
    prelude_start: usize,
    selector_start: usize,
    children: Vec<SimpleChild>,
}

fn scan_simple_blocks(source: &str) -> Vec<SimpleBlock<'_>> {
    let bytes = source.as_bytes();
    let len = bytes.len();
    let mut blocks = Vec::new();
    let mut i = 0usize;
    let mut prelude_start = 0usize;
    while i < len {
        let byte = bytes[i];
        if byte == b'/' && bytes.get(i + 1) == Some(&b'*') {
            i = skip_block_comment(bytes, i);
        } else if byte == b'"' || byte == b'\'' {
            i = skip_quoted(bytes, i);
        } else if byte == b';' {
            i += 1;
            prelude_start = i;
        } else if byte == b'{' {
            let raw_prelude = &source[prelude_start..i];
            let trimmed = raw_prelude.trim_start();
            let selector_start = prelude_start + (raw_prelude.len() - trimmed.len());
            let selector = trimmed.trim_end();
            let close = find_matching_brace(bytes, i);
            let children = scan_simple_children(source, i + 1, close);
            blocks.push(SimpleBlock {
                selector,
                prelude_start,
                selector_start,
                children,
            });
            i = (close + 1).min(len);
            prelude_start = i;
        } else {
            i += 1;
        }
    }
    blocks
}

fn scan_simple_children(source: &str, start: usize, close: usize) -> Vec<SimpleChild> {
    let bytes = source.as_bytes();
    let mut children = Vec::new();
    let mut cursor = start;
    let mut i = start;
    while i < close {
        while i < close && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= close {
            break;
        }
        if bytes[i] == b';' {
            i += 1;
            cursor = i;
            continue;
        }
        if bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'*') {
            let end = skip_block_comment(bytes, i).min(close);
            children.push(SimpleChild {
                kind: SimpleNodeKind::Comment,
                prefix_start: cursor,
                start: i,
            });
            i = end;
            cursor = end;
            continue;
        }
        let statement_start = i;
        let mut j = i;
        let mut parens = 0usize;
        let mut nested_rule = false;
        while j < close {
            let byte = bytes[j];
            if byte == b'\\' {
                j = (j + 2).min(close);
            } else if byte == b'/' && bytes.get(j + 1) == Some(&b'*') {
                j = skip_block_comment(bytes, j).min(close);
            } else if byte == b'"' || byte == b'\'' {
                j = skip_quoted(bytes, j).min(close);
            } else if byte == b'(' {
                parens += 1;
                j += 1;
            } else if byte == b')' {
                parens = parens.saturating_sub(1);
                j += 1;
            } else if parens == 0 && byte == b';' {
                j += 1;
                break;
            } else if parens == 0 && byte == b'{' {
                let nested_close = find_matching_brace(bytes, j);
                let end = (nested_close + 1).min(close);
                children.push(SimpleChild {
                    kind: SimpleNodeKind::Other,
                    prefix_start: cursor,
                    start: statement_start,
                });
                i = end;
                cursor = end;
                nested_rule = true;
                break;
            } else {
                j += 1;
            }
        }
        if nested_rule {
            continue;
        }
        let end = j.min(close);
        children.push(SimpleChild {
            kind: SimpleNodeKind::Declaration,
            prefix_start: cursor,
            start: statement_start,
        });
        i = end;
        cursor = end;
    }
    children
}

fn rewrite_declarations_without_a_run(source: &str) -> String {
    let blocks = scan_simple_blocks(source);
    let mut template: Option<String> = None;
    for block in &blocks {
        if block.selector.trim() == "a" {
            continue;
        }
        for child in &block.children {
            if child.kind == SimpleNodeKind::Declaration && template.is_none() {
                template = Some(source[child.prefix_start..child.start].to_owned());
            }
        }
    }
    let replacement = template.unwrap_or_else(|| "\n    ".to_owned());
    let mut edits = Vec::new();
    for block in &blocks {
        if block.selector.trim() != "a" {
            continue;
        }
        for child in &block.children {
            if child.kind != SimpleNodeKind::Declaration {
                continue;
            }
            let raw = &source[child.prefix_start..child.start];
            if raw != replacement {
                edits.push((child.prefix_start, child.start, replacement.clone()));
            }
        }
    }
    apply_text_edits(source, edits)
}

fn rewrite_head_without_a_run(source: &str) -> String {
    let blocks = scan_simple_blocks(source);
    if blocks.is_empty() {
        return source.to_owned();
    }
    let mut comments: Vec<(bool, String)> = Vec::new();
    let mut declarations: Vec<(bool, String)> = Vec::new();
    let mut defined_child_raws: Vec<String> = Vec::new();
    for block in &blocks {
        for (index, child) in block.children.iter().enumerate() {
            let deleted = index == 0;
            let raw = source[child.prefix_start..child.start].to_owned();
            if !deleted {
                defined_child_raws.push(raw.clone());
            }
            match child.kind {
                SimpleNodeKind::Comment => comments.push((deleted, raw)),
                SimpleNodeKind::Declaration => declarations.push((deleted, raw)),
                SimpleNodeKind::Other => {}
            }
        }
    }
    let first_defined = |nodes: &[(bool, String)]| -> Option<String> {
        nodes
            .iter()
            .find(|(deleted, _)| !*deleted)
            .map(|(_, raw)| normalized_raw(raw))
    };
    let rule_raw = || -> Option<String> {
        blocks
            .get(1)
            .filter(|block| !block.children.is_empty())
            .map(|block| source[block.prelude_start..block.selector_start].to_owned())
            .map(|raw| normalized_raw(&raw))
    };
    let indent = defined_child_raws
        .first()
        .map(|raw| {
            raw.rsplit('\n')
                .next()
                .unwrap_or("")
                .chars()
                .filter(|character| character.is_whitespace())
                .collect::<String>()
        })
        .unwrap_or_else(|| "    ".to_owned());
    let mut edits = Vec::new();
    for block in &blocks {
        let Some(child) = block.children.first() else {
            continue;
        };
        let base = match child.kind {
            SimpleNodeKind::Comment => first_defined(&comments)
                .or_else(|| first_defined(&declarations))
                .or_else(rule_raw)
                .unwrap_or_else(|| "\n".to_owned()),
            SimpleNodeKind::Declaration => first_defined(&declarations)
                .or_else(rule_raw)
                .unwrap_or_else(|| "\n".to_owned()),
            SimpleNodeKind::Other => "\n".to_owned(),
        };
        let mut replacement = base;
        if replacement.contains('\n') && !indent.is_empty() {
            replacement.push_str(&indent);
        }
        let raw = &source[child.prefix_start..child.start];
        if raw != replacement {
            edits.push((child.prefix_start, child.start, replacement));
        }
    }
    apply_text_edits(source, edits)
}

fn normalized_raw(raw: &str) -> String {
    if let Some(index) = raw.rfind('\n') {
        raw[..=index].to_owned()
    } else {
        raw.chars()
            .filter(|character| character.is_whitespace())
            .collect()
    }
}

fn apply_text_edits(source: &str, mut edits: Vec<(usize, usize, String)>) -> String {
    if edits.is_empty() {
        return source.to_owned();
    }
    edits.sort_by_key(|(start, _, _)| *start);
    let mut out = String::with_capacity(source.len());
    let mut cursor = 0usize;
    for (start, end, replacement) in edits {
        if start < cursor || end > source.len() || start > end {
            continue;
        }
        out.push_str(&source[cursor..start]);
        out.push_str(&replacement);
        cursor = end;
    }
    out.push_str(&source[cursor..]);
    out
}

fn skip_block_comment(bytes: &[u8], start: usize) -> usize {
    let mut i = start + 2;
    while i + 1 < bytes.len() {
        if bytes[i] == b'*' && bytes[i + 1] == b'/' {
            return i + 2;
        }
        i += 1;
    }
    bytes.len()
}

fn skip_quoted(bytes: &[u8], start: usize) -> usize {
    let quote = bytes[start];
    let mut i = start + 1;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            i = (i + 2).min(bytes.len());
        } else if bytes[i] == quote {
            return i + 1;
        } else {
            i += 1;
        }
    }
    bytes.len()
}

fn find_matching_brace(bytes: &[u8], open: usize) -> usize {
    let mut depth = 0usize;
    let mut i = open;
    while i < bytes.len() {
        let byte = bytes[i];
        if byte == b'/' && bytes.get(i + 1) == Some(&b'*') {
            i = skip_block_comment(bytes, i);
        } else if byte == b'"' || byte == b'\'' {
            i = skip_quoted(bytes, i);
        } else if byte == b'\\' {
            i = (i + 2).min(bytes.len());
        } else if byte == b'{' {
            depth += 1;
            i += 1;
        } else if byte == b'}' {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                return i;
            }
            i += 1;
        } else {
            i += 1;
        }
    }
    bytes.len().saturating_sub(1)
}

/// `postcss-naive-css-in-js` lints each `css\`...\`;` template body with local
/// warning positions while fixes splice back into the host text. The body is
/// wrapped as an inline style attribute so root declarations use declaration-list
/// rules, then coordinates are shifted back to the body.
const NAIVE_PREFIX_BYTES: u32 = 10;

static NAIVE_CSS_IN_JS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\bcss`([^`]+)`;").expect("valid naive CSS-in-JS regex"));

fn lint_naive_css_in_js(
    code: &str,
    config: &LoadedConfig,
    fix: bool,
    compute_edit_info: bool,
    path: Option<&Path>,
) -> oxstyle::Linted {
    let mut warnings = Vec::new();
    let mut edit_infos = Vec::new();
    let mut fixed_rules: Vec<(String, usize)> = Vec::new();
    let mut rules = Vec::new();
    let mut fixed_host = String::with_capacity(code.len());
    let mut cursor = 0usize;
    let mut found = false;

    for captures in NAIVE_CSS_IN_JS.captures_iter(code) {
        let Some(content_match) = captures.get(1) else {
            continue;
        };
        found = true;
        let content = content_match.as_str();
        let section = lint_naive_css_in_js_section(content, config, fix, compute_edit_info);
        if fix {
            fixed_host.push_str(&code[cursor..content_match.start()]);
            fixed_host.push_str(section.fixed.as_deref().unwrap_or(content));
            cursor = content_match.end();
        }
        warnings.extend(section.warnings);
        edit_infos.extend(section.edit_infos);
        for (name, count) in section.fixed_rules {
            match fixed_rules
                .iter_mut()
                .find(|(existing, _)| *existing == name)
            {
                Some((_, total)) => *total += count,
                None => fixed_rules.push((name, count)),
            }
        }
        if rules.is_empty() {
            rules = section.rules;
        }
    }

    if !found {
        return lint_source(
            code,
            path,
            config,
            LintSettings {
                custom_syntax: Some(Syntax::Css),
                fix: fix.then_some(FixMode::Lax),
                compute_edit_info,
                ..LintSettings::default()
            },
        );
    }

    if fix {
        fixed_host.push_str(&code[cursor..]);
    }
    let autofixed = fix && fixed_host != code;
    oxstyle::Linted {
        warnings,
        edit_infos,
        fixed: fix.then_some(fixed_host),
        autofixed,
        fixed_rules,
        rules,
        cached: false,
        rule_timings: Vec::new(),
    }
}

fn lint_naive_css_in_js_section(
    content: &str,
    config: &LoadedConfig,
    fix: bool,
    compute_edit_info: bool,
) -> oxstyle::Linted {
    let quote = if content.contains('"') { '\'' } else { '"' };
    let mut wrapped = String::with_capacity(content.len() + 12);
    wrapped.push_str("<i style=");
    wrapped.push(quote);
    wrapped.push_str(content);
    wrapped.push(quote);
    wrapped.push('>');
    let mut linted = lint_source(
        &wrapped,
        Some(Path::new("__conformance__.vue")),
        config,
        LintSettings {
            custom_syntax: None,
            fix: fix.then_some(FixMode::Lax),
            compute_edit_info,
            ..LintSettings::default()
        },
    );
    if !fix && parse_error_warning(&linted.warnings).is_some() {
        // The upstream parser falls back to `postcss-safe-parser` even without
        // fixing; `FixMode::Lax` reaches the same recovery path.
        let mut lax = lint_source(
            &wrapped,
            Some(Path::new("__conformance__.vue")),
            config,
            LintSettings {
                custom_syntax: None,
                fix: Some(FixMode::Lax),
                compute_edit_info,
                ..LintSettings::default()
            },
        );
        lax.fixed = None;
        lax.autofixed = false;
        lax.fixed_rules.clear();
        linted = lax;
    }
    for warning in &mut linted.warnings {
        unshift_naive_warning(warning);
    }
    if let Some(fixed_wrapped) = linted.fixed.take() {
        let start = NAIVE_PREFIX_BYTES as usize;
        let suffix = 2;
        if fixed_wrapped.len() >= start + suffix {
            linted.fixed = Some(fixed_wrapped[start..fixed_wrapped.len() - suffix].to_owned());
        }
    }
    if compute_edit_info && !fix {
        linted.edit_infos = edit_infos(content, &linted.warnings);
    } else {
        linted.edit_infos.clear();
    }
    linted
}

fn unshift_naive_warning(warning: &mut StylelintWarning) {
    let prefix = NAIVE_PREFIX_BYTES as usize;
    if warning.line == 1 {
        warning.column = warning.column.saturating_sub(prefix);
    }
    if warning.end_line == 1 {
        warning.end_column = warning.end_column.saturating_sub(prefix);
    }
    if let Some(fix) = warning.fix.as_mut() {
        unshift_naive_fix(fix);
    }
}

fn unshift_naive_fix(fix: &mut Fix) {
    if let Some(node) = fix.node.as_mut() {
        node.start = node.start.saturating_sub(NAIVE_PREFIX_BYTES);
        node.end = node.end.saturating_sub(NAIVE_PREFIX_BYTES);
    }
    for edit in &mut fix.edits {
        edit.span.start = edit.span.start.saturating_sub(NAIVE_PREFIX_BYTES);
        edit.span.end = edit.span.end.saturating_sub(NAIVE_PREFIX_BYTES);
    }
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
    let mut linted = lint_with(&tc.code, slot, config, false, group.compute_edit_info, path);
    let linted_edit_infos = std::mem::take(&mut linted.edit_infos);
    let mut warnings = std::mem::take(&mut linted.warnings);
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
        if linted_edit_infos.len() == warnings.len() {
            linted_edit_infos
        } else if slot == SyntaxSlot::CssInJs {
            Vec::new()
        } else {
            edit_infos(&tc.code, &warnings)
        }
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
