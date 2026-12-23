//! Unit-testing harness for individual lint rules.

use crate::project::{
    fix::{lint_and_fix_with, non_overlapping_edit_info},
    pass::lint_once_with,
};
use crate::{
    diagnostic::StylelintWarning,
    lint::{DisableScope, LanguageOptions, LintOptions},
    rules::{RuleSettings, build_rule_set, parse_rule_setting},
};
use oxc_css_parser::Syntax;
use serde_json::Value;

type Position = (usize, usize);
type WarningSpan = (usize, usize, usize, usize);

/// Expected warning assertion for a single diagnostic emitted by a rule.
#[derive(Debug, Clone)]
pub struct ExpectedWarning {
    pub message: String,
    /// 1-based start and optional end positions.
    pub span: Option<(Position, Option<Position>)>,
    /// Optional expected `EditInfo`: `(range_start, range_end, replacement_text)`.
    pub edit_info: Option<(u32, u32, &'static str)>,
}

/// A test case that is expected to produce one or more lint warnings.
#[derive(Debug, Clone)]
pub struct FailCase<'a> {
    pub code: &'a str,
    pub fixed: Option<&'a str>,
    pub unfixable: bool,
    pub warnings: Vec<ExpectedWarning>,
}

impl FailCase<'_> {
    pub fn with_edit_info(
        mut self,
        warning_index: usize,
        edit_info: (u32, u32, &'static str),
    ) -> Self {
        self.warnings[warning_index].edit_info = Some(edit_info);
        self.unfixable = false;
        self
    }
}

/// Constructs a [`FailCase`] expecting a single warning with `(line, col, end_line, end_col)`.
pub fn reject<'a>(
    code: &'a str,
    fixed: impl Into<Option<&'a str>>,
    message: impl Into<String>,
    (line, col, end_line, end_col): WarningSpan,
) -> FailCase<'a> {
    let mut case = reject_message(code, fixed, message);
    case.warnings[0].span = Some(((line, col), Some((end_line, end_col))));
    case
}

pub fn reject_start<'a>(
    code: &'a str,
    fixed: impl Into<Option<&'a str>>,
    message: impl Into<String>,
    start: (usize, usize),
) -> FailCase<'a> {
    let mut case = reject_message(code, fixed, message);
    case.warnings[0].span = Some((start, None));
    case
}

/// Constructs a [`FailCase`] expecting a single warning without asserting its span.
pub fn reject_message<'a>(
    code: &'a str,
    fixed: impl Into<Option<&'a str>>,
    message: impl Into<String>,
) -> FailCase<'a> {
    let fixed = fixed.into();
    FailCase {
        code,
        fixed,
        unfixable: fixed.is_none(),
        warnings: vec![ExpectedWarning {
            message: message.into(),
            span: None,
            edit_info: None,
        }],
    }
}

/// Constructs a [`FailCase`] expecting multiple warnings without asserting spans.
pub fn reject_messages<'a>(
    code: &'a str,
    fixed: impl Into<Option<&'a str>>,
    messages: Vec<String>,
) -> FailCase<'a> {
    let fixed = fixed.into();
    FailCase {
        code,
        fixed,
        unfixable: fixed.is_none(),
        warnings: messages
            .into_iter()
            .map(|message| ExpectedWarning {
                message,
                span: None,
                edit_info: None,
            })
            .collect(),
    }
}

/// Constructs a [`FailCase`] expecting multiple warnings.
pub fn reject_warnings<'a>(
    code: &'a str,
    fixed: impl Into<Option<&'a str>>,
    warnings: Vec<(impl Into<String>, WarningSpan)>,
) -> FailCase<'a> {
    let fixed = fixed.into();
    FailCase {
        code,
        fixed,
        unfixable: fixed.is_none(),
        warnings: warnings
            .into_iter()
            .map(
                |(message, (line, col, end_line, end_col))| ExpectedWarning {
                    message: message.into(),
                    span: Some(((line, col), Some((end_line, end_col)))),
                    edit_info: None,
                },
            )
            .collect(),
    }
}

/// Constructs a [`FailCase`] expecting a single warning with `computeEditInfo` data.
pub fn reject_edit<'a>(
    code: &'a str,
    message: impl Into<String>,
    span: WarningSpan,
    edit_info: (u32, u32, &'static str),
) -> FailCase<'a> {
    reject(code, None, message, span).with_edit_info(0, edit_info)
}

/// Constructs a [`FailCase`] expecting multiple warnings with optional `computeEditInfo` data.
pub fn reject_edit_warnings<'a, E>(
    code: &'a str,
    warnings: Vec<(String, WarningSpan, E)>,
) -> FailCase<'a>
where
    E: Into<Option<(u32, u32, &'static str)>>,
{
    FailCase {
        code,
        fixed: None,
        unfixable: false,
        warnings: warnings
            .into_iter()
            .map(
                |(message, (line, col, end_line, end_col), edit_info)| ExpectedWarning {
                    message,
                    span: Some(((line, col), Some((end_line, end_col)))),
                    edit_info: edit_info.into(),
                },
            )
            .collect(),
    }
}

/// Rule test runner inspired by `oxc_linter::Tester`.
pub struct Tester<'a> {
    rule_name: &'static str,
    config: Option<Value>,
    pass: Vec<&'a str>,
    fail: Vec<FailCase<'a>>,
    custom_syntax: Option<&'static str>,
    extra_rules: Option<Value>,
    fix: bool,
    compute_edit_info: bool,
    language: Option<LanguageOptions>,
}

impl<'a> Tester<'a> {
    pub fn new(
        rule_name: &'static str,
        config: impl Into<Option<Value>>,
        pass: impl AsRef<[&'a str]>,
        fail: impl AsRef<[FailCase<'a>]>,
    ) -> Self {
        Self {
            rule_name,
            config: config.into(),
            pass: pass.as_ref().to_vec(),
            fail: fail.as_ref().to_vec(),
            custom_syntax: None,
            extra_rules: None,
            fix: false,
            compute_edit_info: false,
            language: None,
        }
    }

    pub fn with_custom_syntax(mut self, syntax: &'static str) -> Self {
        self.custom_syntax = Some(syntax);
        self
    }

    /// Configures other rules alongside the rule under test, in order.
    pub fn with_extra_rules(mut self, extra_rules: Value) -> Self {
        self.extra_rules = Some(extra_rules);
        self
    }

    pub fn with_fix(mut self, fix: bool) -> Self {
        self.fix = fix;
        self
    }

    pub fn with_compute_edit_info(mut self, compute_edit_info: bool) -> Self {
        self.compute_edit_info = compute_edit_info;
        self
    }

    /// Sets `languageOptions` for the run, like a Stylelint test case's `languageOptions`.
    /// A `with_fix` run uses the same options.
    pub fn with_language_options(mut self, language_options: Value) -> Self {
        self.language = Some(
            serde_json::from_value(language_options).expect("languageOptions must deserialize"),
        );
        self
    }

    fn test_html(self) {
        let mut rules = serde_json::Map::new();
        if let Some(value) = self.config.clone() {
            rules.insert(self.rule_name.to_owned(), value);
        }
        if let Some(Value::Object(extra)) = &self.extra_rules {
            for (name, value) in extra {
                rules.insert(name.clone(), value.clone());
            }
        }
        let mut root = serde_json::Map::new();
        root.insert("rules".to_owned(), Value::Object(rules));
        let config_text =
            serde_json::to_string(&Value::Object(root)).expect("valid test config JSON");
        let config = crate::config::Config::from_json_str(&config_text).expect("valid test config");
        let store = crate::config::ConfigStore::new(config, crate::lint::LintPatch::default());
        let resolved = store.resolve(None);
        let name = self.rule_name;
        let mut errors: Vec<String> = Vec::new();
        let run = |code: &str, fix: bool| {
            let outcome = crate::project::runner::lint_file_text(
                code,
                crate::project::file_kind::FileKind::Html,
                None,
                &resolved,
                crate::project::runner::RunOptions {
                    quiet: false,
                    fix: fix.then_some(crate::project::runner::FixMode::Lax),
                    compute_edit_info: false,
                    collect_timings: false,
                },
            );
            let mut parse_error = None;
            let mut warnings = Vec::new();
            for warning in outcome.warnings {
                if warning.rule == "CssSyntaxError" {
                    parse_error.get_or_insert(warning);
                } else {
                    warnings.push(warning);
                }
            }
            (warnings, parse_error, outcome.fixed)
        };
        let parse_check =
            |errors: &mut Vec<String>, what: &str, code: &str, err: Option<&StylelintWarning>| {
                let known = KNOWN_PARSE_FAILURES.contains(&(Syntax::Css, code));
                match (err, known) {
                    (Some(err), false) => errors.push(format!(
                        "{what} failed to parse (Css)!\nCode:\n{code}\n{err:?}"
                    )),
                    (None, true) => errors.push(format!(
                        "{what} now parses; remove it from KNOWN_PARSE_FAILURES:\n{code:?}"
                    )),
                    _ => {}
                }
            };

        for (idx, &code) in self.pass.iter().enumerate() {
            let what = format!("pass case #{idx}");
            let (warnings, parse_error, _) = run(code, false);
            parse_check(&mut errors, &what, code, parse_error.as_ref());
            if !warnings.is_empty() {
                errors.push(format!(
                    "{what} failed!\nCode:\n{code}\nUnexpected warnings:\n{warnings:#?}"
                ));
            }
            if self.fix {
                let (_, _, fixed) = run(code, true);
                let fixed = fixed.unwrap_or_else(|| code.to_owned());
                if fixed != code {
                    errors.push(format!(
                        "{what} was changed by autofix!\nCode:\n{code}\nFixed:\n{fixed}"
                    ));
                }
            }
        }
        for (idx, case) in self.fail.iter().enumerate() {
            let code = case.code;
            let what = format!("fail case #{idx}");
            let (warnings, parse_error, _) = run(code, false);
            parse_check(&mut errors, &what, code, parse_error.as_ref());
            let parsed = parse_error.is_none();
            if warnings.len() != case.warnings.len() {
                errors.push(format!(
                    "{what} warning count mismatch!\nCode:\n{code}\nExpected {} warning(s), got {}:\n{warnings:#?}",
                    case.warnings.len(), warnings.len()
                ));
            }
            for (w_idx, (actual, expected)) in warnings.iter().zip(case.warnings.iter()).enumerate()
            {
                let what = format!("{what} warning #{w_idx}");
                let expected_with_rule = format!("{} ({name})", expected.message);
                if actual.text != expected.message && actual.text != expected_with_rule {
                    errors.push(format!(
                        "{what} message mismatch!\nCode:\n{code}\nExpected: {expected_with_rule:?}\nActual:   {:?}",
                        actual.text
                    ));
                }
                if let Some((start, end)) = expected.span {
                    let got = (
                        (actual.line, actual.column),
                        end.map(|_| (actual.end_line, actual.end_column)),
                    );
                    if got != (start, end) {
                        errors.push(format!(
                            "{what} span mismatch!\nCode:\n{code}\nExpected: {:?}\nActual:   {got:?}",
                            (start, end)
                        ));
                    }
                }
            }
            if self.fix {
                let (_, _, fixed) = run(code, true);
                let fixed = fixed.unwrap_or_else(|| code.to_owned());
                if parsed {
                    let (_, after_error, _) = run(&fixed, false);
                    if after_error.is_some() {
                        errors.push(format!(
                            "{what} autofix produced unparsable code!\nFixed:\n{fixed}"
                        ));
                    }
                }
                if case.unfixable {
                    if fixed != code {
                        errors.push(format!(
                            "{what} is unfixable but was changed!\nCode:\n{code}\nFixed:\n{fixed}"
                        ));
                    }
                } else if let Some(expected_fixed) = case.fixed
                    && fixed != expected_fixed
                {
                    errors.push(format!(
                            "{what} autofix mismatch!\nCode:\n{code}\nExpected:\n{expected_fixed}\nActual:\n{fixed}"
                        ));
                }
            }
        }
        assert!(
            errors.is_empty(),
            "[{name}] {} problem(s):\n\n{}",
            errors.len(),
            errors.join("\n\n")
        );
    }

    pub fn test(self) {
        if self.custom_syntax == Some("postcss-html") {
            return self.test_html();
        }
        let Some(syntax) = resolve_syntax(self.custom_syntax) else {
            panic!(
                "[{}] Unsupported customSyntax {:?}",
                self.rule_name, self.custom_syntax
            );
        };

        // A missing or `false` config leaves the rule disabled, so only
        // pass/fail cases with an explicit config exercise it.
        let mut settings = RuleSettings::new();
        let mut issues = Vec::new();
        if let Some(value) = self.config.clone() {
            let setting = parse_rule_setting(self.rule_name, value, &mut issues);
            if let Some(setting) = setting {
                settings.insert(self.rule_name.to_string(), setting);
            }
        }
        if let Some(Value::Object(extra)) = &self.extra_rules {
            for (name, value) in extra {
                if let Some(setting) = parse_rule_setting(name, value.clone(), &mut issues) {
                    settings.insert(name.clone(), setting);
                }
            }
        }
        let config_errors: Vec<String> = issues
            .iter()
            .filter(|issue| issue.is_error())
            .map(ToString::to_string)
            .collect();
        assert!(
            config_errors.is_empty(),
            "[{}] invalid rule config: {config_errors:?}",
            self.rule_name
        );
        let active_rules = build_rule_set(&settings);
        let lint_options = LintOptions {
            language: self.language.unwrap_or_default(),
            compute_edit_info: self.compute_edit_info,
            ..LintOptions::default()
        };
        // Stylelint's reporter ignores `computeEditInfo` while fixing, so the
        // fix pass of a test must not observe the compute-edit-info mutation.
        let fix_options = LintOptions {
            compute_edit_info: false,
            ..lint_options.clone()
        };
        let scope = DisableScope::default();
        let name = self.rule_name;
        let mut errors: Vec<String> = Vec::new();

        let parse_check = |errors: &mut Vec<String>, what: &str, code: &str, err: Option<&_>| {
            let known = KNOWN_PARSE_FAILURES.contains(&(syntax, code));
            match (err, known) {
                (Some(err), false) => errors.push(format!(
                    "{what} failed to parse ({syntax:?})!\nCode:\n{code}\n{err:?}"
                )),
                (None, true) => errors.push(format!(
                    "{what} now parses; remove it from KNOWN_PARSE_FAILURES:\n{code:?}"
                )),
                _ => {}
            }
        };

        for (idx, &code) in self.pass.iter().enumerate() {
            let what = format!("pass case #{idx}");
            let pass = lint_once_with(code, syntax, &active_rules, false, &lint_options, &scope);
            parse_check(&mut errors, &what, code, pass.parse_error.as_ref());
            if !pass.warnings.is_empty() {
                errors.push(format!(
                    "{what} failed!\nCode:\n{code}\nUnexpected warnings:\n{:#?}",
                    pass.warnings
                ));
            }
            if self.fix {
                let (fixed, _) =
                    lint_and_fix_with(code, syntax, &active_rules, false, &fix_options, &scope);
                if fixed != code {
                    errors.push(format!(
                        "{what} was changed by autofix!\nCode:\n{code}\nFixed:\n{fixed}"
                    ));
                }
            }
        }

        for (idx, case) in self.fail.iter().enumerate() {
            let code = case.code;
            let what = format!("fail case #{idx}");
            let pass = lint_once_with(code, syntax, &active_rules, false, &lint_options, &scope);
            parse_check(&mut errors, &what, code, pass.parse_error.as_ref());
            let parsed = pass.parse_error.is_none();
            let warnings = pass.warnings;
            if warnings.len() != case.warnings.len() {
                errors.push(format!(
                    "{what} warning count mismatch!\nCode:\n{code}\nExpected {} warning(s), got {}:\n{warnings:#?}",
                    case.warnings.len(),
                    warnings.len()
                ));
            }
            let mut edit_ranges: Vec<(u32, u32)> = Vec::new();
            for (w_idx, (actual, expected)) in warnings.iter().zip(case.warnings.iter()).enumerate()
            {
                let what = format!("{what} warning #{w_idx}");
                let expected_with_rule = format!("{} ({name})", expected.message);
                if actual.text != expected.message && actual.text != expected_with_rule {
                    errors.push(format!(
                        "{what} message mismatch!\nCode:\n{code}\nExpected: {expected_with_rule:?}\nActual:   {:?}",
                        actual.text
                    ));
                }
                if let Some((start, end)) = expected.span {
                    let got = (
                        (actual.line, actual.column),
                        end.map(|_| (actual.end_line, actual.end_column)),
                    );
                    if got != (start, end) {
                        errors.push(format!(
                            "{what} span mismatch!\nCode:\n{code}\nExpected: {:?}\nActual:   {got:?}",
                            (start, end)
                        ));
                    }
                }
                if self.compute_edit_info {
                    let edit = actual
                        .fix
                        .as_ref()
                        .and_then(|fix| non_overlapping_edit_info(code, fix, &mut edit_ranges));
                    let want = expected.edit_info.map(|(s, e, t)| (s, e, t.to_string()));
                    if edit != want {
                        errors.push(format!(
                            "{what} EditInfo mismatch!\nCode:\n{code}\nExpected: {want:?}\nActual:   {edit:?}"
                        ));
                    }
                }
            }
            if self.fix {
                let (fixed, after) =
                    lint_and_fix_with(code, syntax, &active_rules, false, &fix_options, &scope);
                if parsed
                    && after.parse_error.is_some()
                    && !KNOWN_PARSE_FAILURES.contains(&(syntax, fixed.as_str()))
                {
                    errors.push(format!(
                        "{what} autofix produced unparsable code!\nFixed:\n{fixed}"
                    ));
                }
                if case.unfixable {
                    if fixed != code {
                        errors.push(format!(
                            "{what} is unfixable but was changed!\nCode:\n{code}\nFixed:\n{fixed}"
                        ));
                    }
                } else if let Some(expected_fixed) = case.fixed
                    && fixed != expected_fixed
                {
                    errors.push(format!(
                            "{what} autofix mismatch!\nCode:\n{code}\nExpected:\n{expected_fixed}\nActual:\n{fixed}"
                        ));
                }
            }
        }

        assert!(
            errors.is_empty(),
            "[{name}] {} problem(s):\n\n{}",
            errors.len(),
            errors.join("\n\n")
        );
    }
}

/// Inputs that Stylelint (postcss) accepts but oxc-css-parser rejects.
/// The engine's retry passes (exotic whitespace, blanked `@charset` rules) already ran on them.
// shortcut: per-input allow-list; shrink it as the parser improves (the Tester fails on stale entries).
const KNOWN_PARSE_FAILURES: &[(Syntax, &str)] = &[
    // expect token `<ident>`, but found `;`
    // expect token `{`, but found `;`
    (Syntax::Css, "a { @nest .foo; }"),
    // expect token `{`, but found `,`
    // expect token `;`, but found `<string>`
    // expect token `{`, but found `.`
    // expect token `<ident>`, but found `<hash>`
    // expect token `{`, but found `;`
    // expect token `{`, but found `<eof>`
    // expect token `{`, but found `<eof>`
    // expect token `{`, but found `<ident>`
    // expect token `{`, but found `(`
    // expect token `<ident>`, but found `<eof>`
    // expect token `<ident>`, but found `<eof>`
    // expect token `<ident>`, but found `<eof>`
    // expect token `<ident>`, but found `<eof>`
    // expect token `{`, but found `,`
    // expect token `{`, but found `,`
    // expect token `<ident>`, but found `<at-keyword>`
    // expect token `{`, but found `<ident>`
    // expect token `{`, but found `<ident>`
    // expect token `{`, but found `<ident>`
    // expect token `{`, but found `<ident>`
    // expect token `{`, but found `<eof>`
    // expect token `{`, but found `,`
    (Syntax::Css, "@font-face;"),
    (Syntax::Scss, "a { transform: ${scale}(1); }"),
    (Syntax::Scss, "a { transform: ${fn}(1); }"),
    // max-nesting-depth
    // media-feature-name-value-allowed-list & media-feature-range-notation
    // media-type-no-deprecated
    (Syntax::Css, "@media @{tty} {}"),
    // nesting-selector-no-missing-scoping-root
    (Syntax::Css, "@{amp} & {}"),
    // value-no-invalid
    // unit-disallowed-list
    // selector-type-no-unknown (naive-css-in-js)
    (Syntax::Css, "css` a {} `;"),
    (Syntax::Css, "css` unknown {} `;"),
    // selector-pseudo-class-no-unknown
];

fn resolve_syntax(custom_syntax: Option<&str>) -> Option<Syntax> {
    match custom_syntax {
        None | Some("postcss-html" | "postcss-naive-css-in-js") => Some(Syntax::Css),
        Some("postcss-scss") => Some(Syntax::Scss),
        Some("postcss-sass" | "sugarss") => Some(Syntax::Sass),
        Some("postcss-less") => Some(Syntax::Less),
        Some(_) => None,
    }
}
