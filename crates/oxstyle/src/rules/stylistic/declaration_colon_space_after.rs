//! Requires or disallows whitespace after declaration colons (`@stylistic/declaration-colon-space-after`).
//!
//! # Checked Constructs
//!
//! 1. Standard declarations, using the PostCSS property token length to place the
//!    warning at `prop.length + 1` behind the declaration start, as Stylelint does.
//! 2. `always` requires a single space after the colon, `never` forbids whitespace,
//!    and `always-single-line` applies only where the value as spelled has no line
//!    break (breaks inside comments count, while a trailing run before the
//!    semicolon or closing brace is excluded).
//! 3. A root-level last declaration whose value is whitespace only is skipped,
//!    because that run is the file's tail. Custom-property whitespace runs and
//!    declaration values with comments are read from source so they stay exact.
//! 4. Fixes replace the leading tokenizer whitespace run after the colon with one
//!    space or nothing; non-tokenizer whitespace stays.

use serde_json::Value;

use super::{
    common::{
        Expectation, NodeKind, Whitespace, point, report_charset_warning, span, tree,
        whitespace_after_violates,
    },
    declaration_colon_space_before::{is_standard_declaration, postcss_prop_len},
};
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Requires or disallows whitespace after the colon of declarations.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/declaration-colon-space-after/README.md>
    ///
    /// ### What it does
    ///
    /// Enforces a single space after a declaration's colon under `always`,
    /// disallows whitespace under `never`, and requires the space only in
    /// single-line declarations under `always-single-line`.
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to keep spacing after declaration colons consistent.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a { color:pink; }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a { color: pink; }
    /// ```
    "@stylistic/declaration-colon-space-after", style, fix = fix;
    #[derive(Debug, Clone, Copy)]
    pub struct StylisticDeclarationColonSpaceAfter {
        /// `always`, `never`, or `always-single-line`.
        expectation: Expectation,
    }
}

impl CssRule for StylisticDeclarationColonSpaceAfter {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let expectation = match primary?.as_str()? {
            "always" => Expectation::Always,
            "never" => Expectation::Never,
            "always-single-line" => Expectation::AlwaysSingleLine,
            _ => return None,
        };
        Some(Self { expectation })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        report_charset_warning(ctx, Self::NAME);
        let tree = tree(ctx);
        let source = tree.source;
        let mut reports = Vec::new();
        for id in 1..tree.nodes.len() {
            let node = &tree.nodes[id];
            let NodeKind::Declaration {
                prop,
                prop_span,
                value_span,
                ..
            } = node.kind
            else {
                continue;
            };
            if !is_standard_declaration(&tree, ctx.syntax, id, prop) {
                continue;
            }
            let between = source
                .get(prop_span.end as usize..value_span.start as usize)
                .unwrap_or("");
            let Some(colon_in_between) = between.find(':') else {
                continue;
            };
            if between.is_empty() {
                continue;
            }
            let colon = prop_span.end as usize + colon_in_between;
            let decl_start = node.start as usize;

            // Root tail runs that print nothing behind the colon are not this rule's.
            if root_tail_whitespace_only(&tree, id, node, source, colon, ctx.inline_style_root()) {
                continue;
            }

            // `always-single-line` reads the value as spelled, where comments keep
            // their own line breaks and the run before `;`/`}` is not a value line.
            let line_check = declaration_value_as_spelled(&tree, id, source, colon);
            let after_text = &source[colon..];
            if !whitespace_after_violates(
                Whitespace::Space,
                self.expectation,
                after_text,
                0,
                Some(&line_check),
                false,
            ) {
                continue;
            }

            let message = match self.expectation {
                Expectation::Never => "Unexpected whitespace after \":\"",
                Expectation::AlwaysSingleLine => {
                    "Expected single space after \":\" with a single-line declaration"
                }
                _ => "Expected single space after \":\"",
            };
            // Stylelint reports at `decl.prop.length + 1` from the declaration
            // start, which is not always the colon when spaces precede it.
            let prop_len = postcss_prop_len(source, decl_start, colon);
            let report_span = point(decl_start + prop_len + 1);
            let run_len = leading_css_whitespace_len(&source[colon + 1..]);
            let replacement = if self.expectation == Expectation::Never {
                ""
            } else {
                " "
            };
            let fix = Some(Fix::single(
                span(colon + 1, colon + 1 + run_len),
                replacement,
            ));
            reports.push((report_span, message.to_string(), fix));
        }
        for (report_span, message, fix) in reports {
            ctx.report_with_fix(Self::NAME, report_span, message, fix);
        }
    }
}

crate::impl_rule_runner!(StylisticDeclarationColonSpaceAfter, run_once);

/// Length of the leading CSS tokenizer whitespace (`[ \t\n\r\f]`).
fn leading_css_whitespace_len(text: &str) -> usize {
    text.as_bytes()
        .iter()
        .take_while(|&&b| matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0c))
        .count()
}

/// Whether a root-level last declaration ends its stylesheet with a whitespace
/// run behind the colon and no flag; the rule leaves the file's tail alone.
fn root_tail_whitespace_only(
    tree: &crate::rules::scss::common::Tree<'_>,
    id: usize,
    node: &crate::rules::scss::common::Node<'_>,
    source: &str,
    colon: usize,
    inline_style_root: bool,
) -> bool {
    if inline_style_root
        || tree.parent(id) != Some(0)
        || tree.next_sibling(id).is_some()
        || node.has_semicolon
    {
        return false;
    }
    let end = (node.end as usize).max(colon + 1);
    let text = &source[colon + 1..end];
    if !text.chars().all(crate::utils::is_whitespace) {
        return false;
    }
    // A flag parts the run from the file's end.
    let rest = source.get(end..).unwrap_or("");
    let rest_trim = rest.trim_start_matches(|c: char| crate::utils::is_whitespace(c));
    !rest_trim.starts_with('!')
}

/// Reads the value as spelled for `always-single-line`, including comments and
/// excluding the trailing whitespace run before `;`/`}`.
fn declaration_value_as_spelled(
    tree: &crate::rules::scss::common::Tree<'_>,
    id: usize,
    source: &str,
    colon: usize,
) -> String {
    let node = &tree.nodes[id];
    let end = if node.has_semicolon {
        node.range.end.saturating_sub(1) as usize
    } else {
        node.end as usize
    };
    let raw = source.get(colon + 1..end.max(colon + 1)).unwrap_or("");
    raw.trim_matches(|c: char| crate::utils::is_whitespace(c))
        .to_owned()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::StylisticDeclarationColonSpaceAfter;
    use crate::rules::CssRule;
    use crate::tester::{ExpectedWarning, FailCase, Tester, reject, reject_start};

    const NAME: &str = StylisticDeclarationColonSpaceAfter::NAME;

    fn reject_start_warnings<'a, M: Into<String>>(
        code: &'a str,
        fixed: Option<&'a str>,
        warnings: Vec<(M, (usize, usize))>,
    ) -> FailCase<'a> {
        FailCase {
            code,
            fixed,
            unfixable: fixed.is_none(),
            warnings: warnings
                .into_iter()
                .map(|(message, (line, column))| ExpectedWarning {
                    message: message.into(),
                    span: Some(((line, column), None)),
                    edit_info: None,
                })
                .collect(),
        }
    }

    fn test_with_extra_rules(
        rule_name: &'static str,
        config: serde_json::Value,
        extra_rules: serde_json::Value,
        pass: &[&str],
        fail: &[FailCase<'_>],
        custom_syntax: Option<&'static str>,
    ) {
        use crate::lint::{DisableScope, LintOptions};
        use crate::project::{fix::lint_and_fix_with, pass::lint_once_with};
        use crate::rules::{RuleSettings, build_rule_set, parse_rule_setting};
        use oxc_css_parser::Syntax;

        let mut settings = RuleSettings::new();
        let mut issues = Vec::new();
        let mut all = vec![(rule_name.to_owned(), config)];
        if let Some(extra) = extra_rules.as_object() {
            for (name, setting) in extra {
                all.push((name.clone(), setting.clone()));
            }
        }
        for (name, value) in all {
            if let Some(setting) = parse_rule_setting(&name, value, &mut issues) {
                settings.insert(name, setting);
            }
        }
        assert!(
            issues.iter().all(|issue| !issue.is_error()),
            "[{rule_name}] invalid rule config: {issues:?}"
        );
        let active_rules = build_rule_set(&settings);
        let syntax = match custom_syntax {
            Some("postcss-scss") => Syntax::Scss,
            Some("postcss-less") => Syntax::Less,
            _ => Syntax::Css,
        };
        let lint_options = LintOptions::default();
        let scope = DisableScope::default();

        for (idx, &code) in pass.iter().enumerate() {
            let result = lint_once_with(code, syntax, &active_rules, false, &lint_options, &scope);
            assert!(
                result.parse_error.is_none(),
                "[{rule_name}] pass case #{idx} failed to parse:\n{code}\n{:?}",
                result.parse_error
            );
            assert!(
                result.warnings.is_empty(),
                "[{rule_name}] pass case #{idx} unexpected warnings:\n{code}\n{:#?}",
                result.warnings
            );
            let (fixed, _) =
                lint_and_fix_with(code, syntax, &active_rules, false, &lint_options, &scope);
            assert_eq!(
                fixed, code,
                "[{rule_name}] pass case #{idx} was changed by autofix"
            );
        }

        for (idx, case) in fail.iter().enumerate() {
            let result = lint_once_with(
                case.code,
                syntax,
                &active_rules,
                false,
                &lint_options,
                &scope,
            );
            assert!(
                result.parse_error.is_none(),
                "[{rule_name}] fail case #{idx} failed to parse:\n{}\n{:?}",
                case.code,
                result.parse_error
            );
            assert_eq!(
                result.warnings.len(),
                case.warnings.len(),
                "[{rule_name}] fail case #{idx} warning count mismatch for {:?}: {:#?}",
                case.code,
                result.warnings
            );
            for (w_idx, (actual, expected)) in
                result.warnings.iter().zip(&case.warnings).enumerate()
            {
                let expected_with_rule = format!("{} ({rule_name})", expected.message);
                assert!(
                    actual.text == expected.message || actual.text == expected_with_rule,
                    "[{rule_name}] fail case #{idx} warning #{w_idx} message mismatch: expected {expected_with_rule:?}, got {:?}",
                    actual.text
                );
                if let Some((start, end)) = expected.span {
                    let got = (
                        (actual.line, actual.column),
                        end.map(|_| (actual.end_line, actual.end_column)),
                    );
                    assert_eq!(
                        got,
                        (start, end),
                        "[{rule_name}] fail case #{idx} warning #{w_idx} span mismatch: {:#?}",
                        case.code
                    );
                }
                let _ = w_idx;
            }
            let (fixed, _) = lint_and_fix_with(
                case.code,
                syntax,
                &active_rules,
                false,
                &lint_options,
                &scope,
            );
            if case.unfixable {
                assert_eq!(
                    fixed, case.code,
                    "[{rule_name}] fail case #{idx} is unfixable but was changed"
                );
            } else if let Some(expected_fixed) = case.fixed {
                assert_eq!(
                    fixed, expected_fixed,
                    "[{rule_name}] fail case #{idx} autofix mismatch for {:?}",
                    case.code
                );
                assert_ne!(
                    fixed, case.code,
                    "[{rule_name}] fail case #{idx} expected a fix, code is unchanged"
                );
            }
        }
    }

    fn expected_after() -> String {
        "Expected single space after \":\"".to_owned()
    }

    fn expected_after_single_line() -> String {
        "Expected single space after \":\" with a single-line declaration".to_owned()
    }

    fn rejected_after() -> String {
        "Unexpected whitespace after \":\"".to_owned()
    }

    #[test]
    fn from_configuration_accepts_valid_options_and_rejects_invalid_ones() {
        assert!(
            StylisticDeclarationColonSpaceAfter::from_configuration(Some(&json!("always")), None)
                .is_some()
        );
        assert!(
            StylisticDeclarationColonSpaceAfter::from_configuration(Some(&json!("never")), None)
                .is_some()
        );
        assert!(
            StylisticDeclarationColonSpaceAfter::from_configuration(
                Some(&json!("always-single-line")),
                None
            )
            .is_some()
        );
        assert!(
            StylisticDeclarationColonSpaceAfter::from_configuration(Some(&json!("unknown")), None)
                .is_none()
        );
        assert!(StylisticDeclarationColonSpaceAfter::from_configuration(None, None).is_none());
    }

    #[test]
    fn stylelint_always() {
        let pass = &[
            "a { --a: ; }",
            "a { --a: ; color: red; }",
            "a { color: pink }",
            "a { color : pink }",
            "a { color\n: pink }",
            "a { color\r\n: pink }",
            "$map:(key:value)",
            "$list:('value1', 'value2')",
            "a { background: url(data:application/font-woff;...); }",
            "a { color/* https://foo.bar/ */: pink; }",
            "a { --a: /*comment*/; }",
            "a { --a: /*comment*/ }",
            "a { --a: /*comment*/ !important; }",
            "a { --a: red /*comment*/; }",
            "a { --a : /*comment*/ !important; }",
            "a { --a\t: /*comment*/; }",
            "a { color: !important; }",
            "a { color: /*comment*/\t!important; }",
            "a { color: ; }",
            "a { b\\:c: pink; }",
            "a { color: }",
            "a { color: /*comment*/ }",
            "color: ",
            "color:  ",
            "color:\n",
            "color:",
            "--a:  ",
            "--a: \n",
            "--a:\n",
        ];
        let fail = &[
            reject_start(
                "a { color//c:\nurl(data:x); }",
                Some("a { color//c: url(data:x); }"),
                expected_after(),
                (1, 14),
            ),
            reject_start(
                "a { b\\:c:  !important; }",
                Some("a { b\\:c: !important; }"),
                expected_after(),
                (1, 10),
            ),
            reject_start(
                "a { --a:; }",
                Some("a { --a: ; }"),
                expected_after(),
                (1, 9),
            ),
            reject_start(
                "a { --a:  ; }",
                Some("a { --a: ; }"),
                expected_after(),
                (1, 9),
            ),
            reject_start(
                "a {\n\t--a:;\n}",
                Some("a {\n\t--a: ;\n}"),
                expected_after(),
                (2, 6),
            ),
            reject_start(
                "a {\n\t--a:  ;\n}",
                Some("a {\n\t--a: ;\n}"),
                expected_after(),
                (2, 6),
            ),
            reject_start(
                "a {\n\t--a:\n\t;\n}",
                Some("a {\n\t--a: ;\n}"),
                expected_after(),
                (2, 6),
            ),
            reject_start(
                "a { color :pink; }",
                Some("a { color : pink; }"),
                expected_after(),
                (1, 11),
            ),
            reject_start(
                "a { color :  pink; }",
                Some("a { color : pink; }"),
                expected_after(),
                (1, 11),
            ),
            reject_start(
                "a { color :\tpink; }",
                Some("a { color : pink; }"),
                expected_after(),
                (1, 11),
            ),
            reject_start(
                "a { color :\npink; }",
                Some("a { color : pink; }"),
                expected_after(),
                (1, 11),
            ),
            reject_start(
                "a { color :\r\npink; }",
                Some("a { color : pink; }"),
                expected_after(),
                (1, 11),
            ),
            reject_start(
                "a { color:pink; }",
                Some("a { color: pink; }"),
                expected_after(),
                (1, 11),
            ),
            reject_start(
                "a { color/*comment*/:/*comment*/pink; }",
                Some("a { color/*comment*/: /*comment*/pink; }"),
                expected_after(),
                (1, 11),
            ),
            reject_start(
                "a { color/* https://foo.bar/ */:pink; }",
                Some("a { color/* https://foo.bar/ */: pink; }"),
                expected_after(),
                (1, 11),
            ),
            reject_start(
                "a { b/*x\\*/:pink; }",
                Some("a { b/*x\\*/: pink; }"),
                expected_after(),
                (1, 7),
            ),
            reject_start(
                "a { b/*x*//*y*/:pink; }",
                Some("a { b/*x*//*y*/: pink; }"),
                expected_after(),
                (1, 7),
            ),
            reject_start(
                "a { b //\"x:\":pink; }",
                Some("a { b //\"x:\": pink; }"),
                expected_after(),
                (1, 7),
            ),
            reject_start(
                "a { color/* a:b */:pink; }",
                Some("a { color/* a:b */: pink; }"),
                expected_after(),
                (1, 11),
            ),
            reject_start(
                "a { --a:/*comment*/; }",
                Some("a { --a: /*comment*/; }"),
                expected_after(),
                (1, 9),
            ),
            reject_start(
                "a { --a:/*comment*/ !important; }",
                Some("a { --a: /*comment*/ !important; }"),
                expected_after(),
                (1, 9),
            ),
            reject_start(
                "a { --a:  /*comment*/; }",
                Some("a { --a: /*comment*/; }"),
                expected_after(),
                (1, 9),
            ),
            reject_start(
                "a { --a:\t/*comment*/ !important; }",
                Some("a { --a: /*comment*/ !important; }"),
                expected_after(),
                (1, 9),
            ),
            reject_start(
                "a { --a :/*comment*/ !important; }",
                Some("a { --a : /*comment*/ !important; }"),
                expected_after(),
                (1, 9),
            ),
            reject_start(
                "a { color:  !important; }",
                Some("a { color: !important; }"),
                expected_after(),
                (1, 11),
            ),
            reject_start(
                "a { color:!important; }",
                Some("a { color: !important; }"),
                expected_after(),
                (1, 11),
            ),
            reject_start(
                "a { color:\n!important; }",
                Some("a { color: !important; }"),
                expected_after(),
                (1, 11),
            ),
            reject_start(
                "a { color:  /*comment*/\t!important; }",
                Some("a { color: /*comment*/\t!important; }"),
                expected_after(),
                (1, 11),
            ),
            reject_start(
                "a { color:\t\t; }",
                Some("a { color: ; }"),
                expected_after(),
                (1, 11),
            ),
            reject_start(
                "a { color:  }",
                Some("a { color: }"),
                expected_after(),
                (1, 11),
            ),
            reject_start(
                "a { color:  /*comment*/ }",
                Some("a { color: /*comment*/ }"),
                expected_after(),
                (1, 11),
            ),
            reject_start(
                "@media all {\n\ta {\n\t\tcolor:\n\t}\n}",
                Some("@media all {\n\ta {\n\t\tcolor: }\n}"),
                expected_after(),
                (3, 9),
            ),
            reject_start(
                "color:  /*comment*/",
                Some("color: /*comment*/"),
                expected_after(),
                (1, 7),
            ),
            reject_start("a {--a: \n}", Some("a {--a: }"), expected_after(), (1, 8)),
            reject_start(
                "--a:  !important\n",
                Some("--a: !important\n"),
                expected_after(),
                (1, 5),
            ),
        ];
        Tester::new(NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_never() {
        let pass = &[
            "a { --a:; color:red; }",
            "a { color:}",
            "a { color:/*comment*/ }",
            "color: ",
            "color:\n",
            "--a: ",
            "--a: \n",
            "a { color:pink }",
            "a { color :pink }",
            "a { color\n:pink }",
            "a { color\r\n:pink }",
            "$map: (key: value)",
            "a { color/* https://foo.bar/ */:pink; }",
            "a { --a:/*comment*/; }",
            "a { --a:/*comment*/ }",
            "a { --a:/*comment*/ !important; }",
            "a { --a:red /*comment*/; }",
            "a { --a :/*comment*/ !important; }",
            "a { color:!important; }",
        ];
        let fail = &[
            reject_start(
                "a { --a: ; color:red; }",
                Some("a { --a:; color:red; }"),
                rejected_after(),
                (1, 9),
            ),
            reject_start(
                "a { color : pink; }",
                Some("a { color :pink; }"),
                rejected_after(),
                (1, 11),
            ),
            reject_start(
                "a { color:  pink; }",
                Some("a { color:pink; }"),
                rejected_after(),
                (1, 11),
            ),
            reject_start(
                "a { color :\tpink; }",
                Some("a { color :pink; }"),
                rejected_after(),
                (1, 11),
            ),
            reject_start(
                "a { color :\npink; }",
                Some("a { color :pink; }"),
                rejected_after(),
                (1, 11),
            ),
            reject_start(
                "a { color :\r\npink; }",
                Some("a { color :pink; }"),
                rejected_after(),
                (1, 11),
            ),
            reject_start(
                "a { color/*comment*/ : /*comment*/pink; }",
                Some("a { color/*comment*/ :/*comment*/pink; }"),
                rejected_after(),
                (1, 11),
            ),
            reject_start(
                "a { color/* https://foo.bar/ */: pink; }",
                Some("a { color/* https://foo.bar/ */:pink; }"),
                rejected_after(),
                (1, 11),
            ),
            reject_start(
                "a { color/* a:b */: pink; }",
                Some("a { color/* a:b */:pink; }"),
                rejected_after(),
                (1, 11),
            ),
            reject_start(
                "a { --a: /*comment*/; }",
                Some("a { --a:/*comment*/; }"),
                rejected_after(),
                (1, 9),
            ),
            reject_start(
                "a { --a: /*comment*/ }",
                Some("a { --a:/*comment*/ }"),
                rejected_after(),
                (1, 9),
            ),
            reject_start(
                "a { --a: /*comment*/ !important; }",
                Some("a { --a:/*comment*/ !important; }"),
                rejected_after(),
                (1, 9),
            ),
            reject_start(
                "a { --a: red /*comment*/; }",
                Some("a { --a:red /*comment*/; }"),
                rejected_after(),
                (1, 9),
            ),
            reject_start(
                "a { --a: 10px/*comment*/ !important; }",
                Some("a { --a:10px/*comment*/ !important; }"),
                rejected_after(),
                (1, 9),
            ),
            reject_start(
                "a { --a : /*comment*/; }",
                Some("a { --a :/*comment*/; }"),
                rejected_after(),
                (1, 9),
            ),
            reject_start(
                "a { color: !important; }",
                Some("a { color:!important; }"),
                rejected_after(),
                (1, 11),
            ),
            reject_start(
                "a { color:  /*comment*/\t!important; }",
                Some("a { color:/*comment*/\t!important; }"),
                rejected_after(),
                (1, 11),
            ),
            reject_start(
                "a { color:  ; }",
                Some("a { color:; }"),
                rejected_after(),
                (1, 11),
            ),
            reject_start(
                "a { color: }",
                Some("a { color:}"),
                rejected_after(),
                (1, 11),
            ),
            reject_start(
                "a { color:  /*comment*/ }",
                Some("a { color:/*comment*/ }"),
                rejected_after(),
                (1, 11),
            ),
            reject_start(
                "color: /*comment*/",
                Some("color:/*comment*/"),
                rejected_after(),
                (1, 7),
            ),
            reject_start(
                "--a: !important\n",
                Some("--a:!important\n"),
                rejected_after(),
                (1, 5),
            ),
        ];
        Tester::new(NAME, json!(["never"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_always_single_line() {
        let pass = &[
            "a { --a: ; color: red; }",
            "a { color: }",
            "color:  ",
            "a { --a: ; }",
            "--a:  ",
            "a { color: pink }",
            "a { transition: color 1s,\n\twidth 2s; }",
            "a { transition:color 1s,\n\twidth 2s; }",
            "a { transition:color 1s,\r\n\twidth 2s; }",
            "a { transition:\tcolor 1s,\n\twidth 2s; }",
            "a { --a: /*comment*/; }",
            "a { --a: /*comment*/ !important; }",
            "a { --a: red /*comment*/; }",
            "a { --a : /*comment*/ !important; }",
            "a { --a\t: /*comment*/; }",
            "a { color: !important; }",
            "a { color:  /*c*/\nx; }",
            "a { color:  /*c\n*/ x; }",
            "a { color:  x /*c\n*/ y; }",
            "a { color:  x /*c\n*/; }",
            "a { color:  x /*c\n*/ !important; }",
            "a { color:  /*c\n*/; }",
        ];
        let fail = &[
            reject_start(
                "a { --a:; }",
                Some("a { --a: ; }"),
                expected_after_single_line(),
                (1, 9),
            ),
            reject_start(
                "a { color:  x\n; }",
                Some("a { color: x\n; }"),
                expected_after_single_line(),
                (1, 11),
            ),
            reject_start(
                "a { --a:  ; }",
                Some("a { --a: ; }"),
                expected_after_single_line(),
                (1, 9),
            ),
            reject_start(
                "a { --a:  ; color: red; }",
                Some("a { --a: ; color: red; }"),
                expected_after_single_line(),
                (1, 9),
            ),
            reject_start(
                "a { color :pink; }",
                Some("a { color : pink; }"),
                expected_after_single_line(),
                (1, 11),
            ),
            reject_start(
                "a { color :  pink; }",
                Some("a { color : pink; }"),
                expected_after_single_line(),
                (1, 11),
            ),
            reject_start(
                "a { color :\tpink; }",
                Some("a { color : pink; }"),
                expected_after_single_line(),
                (1, 11),
            ),
            reject_start(
                "a { color :\npink; }",
                Some("a { color : pink; }"),
                expected_after_single_line(),
                (1, 11),
            ),
            reject_start(
                "a { color :\r\npink; }",
                Some("a { color : pink; }"),
                expected_after_single_line(),
                (1, 11),
            ),
            reject_start(
                "a { color:pink; }",
                Some("a { color: pink; }"),
                expected_after_single_line(),
                (1, 11),
            ),
            reject_start(
                "a { color/*comment*/:/*comment*/pink; }",
                Some("a { color/*comment*/: /*comment*/pink; }"),
                expected_after_single_line(),
                (1, 11),
            ),
            reject_start(
                "a { --a:/*comment*/; }",
                Some("a { --a: /*comment*/; }"),
                expected_after_single_line(),
                (1, 9),
            ),
            reject_start(
                "a { --a:/*comment*/ }",
                Some("a { --a: /*comment*/ }"),
                expected_after_single_line(),
                (1, 9),
            ),
            reject_start(
                "a { --a:/*comment*/ !important; }",
                Some("a { --a: /*comment*/ !important; }"),
                expected_after_single_line(),
                (1, 9),
            ),
            reject_start(
                "a { --a:  /*comment*/; }",
                Some("a { --a: /*comment*/; }"),
                expected_after_single_line(),
                (1, 9),
            ),
            reject_start(
                "a { --a:\t/*comment*/ !important; }",
                Some("a { --a: /*comment*/ !important; }"),
                expected_after_single_line(),
                (1, 9),
            ),
            reject_start(
                "a { --a :/*comment*/ !important; }",
                Some("a { --a : /*comment*/ !important; }"),
                expected_after_single_line(),
                (1, 9),
            ),
            reject_start(
                "a { color:  !important; }",
                Some("a { color: !important; }"),
                expected_after_single_line(),
                (1, 11),
            ),
            reject_start(
                "a { color:\n!important; }",
                Some("a { color: !important; }"),
                expected_after_single_line(),
                (1, 11),
            ),
            reject_start(
                "a { color:  }",
                Some("a { color: }"),
                expected_after_single_line(),
                (1, 11),
            ),
            reject_start(
                "color:  /*comment*/",
                Some("color: /*comment*/"),
                expected_after_single_line(),
                (1, 7),
            ),
            reject_start(
                "a {\n\t--x:pink\n}",
                Some("a {\n\t--x: pink\n}"),
                expected_after_single_line(),
                (2, 6),
            ),
            reject_start(
                "--x:pink\n",
                Some("--x: pink\n"),
                expected_after_single_line(),
                (1, 5),
            ),
        ];
        Tester::new(NAME, json!(["always-single-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_always_postcss_html() {
        let pass = &[
            "<p style=\"color: \"></p>",
            "<style>\ncolor:  \n</style>",
            "<style>color:  </style>",
            "<style>\n--a: \n</style>",
            "<style>--a:  </style>",
        ];
        let fail = &[
            reject_start(
                "<p style=\"color:  \"></p>",
                Some("<p style=\"color: \"></p>"),
                expected_after(),
                (1, 17),
            ),
            reject_start(
                "<p style=\"color:  /*comment*/\"></p>",
                Some("<p style=\"color: /*comment*/\"></p>"),
                expected_after(),
                (1, 17),
            ),
            reject_start(
                "<style>color:  /*comment*/</style>",
                Some("<style>color: /*comment*/</style>"),
                expected_after(),
                (1, 14),
            ),
        ];
        Tester::new(NAME, json!(["always"]), pass, fail)
            .with_custom_syntax("postcss-html")
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_never_postcss_html() {
        let pass: &[&str] = &[];
        let fail = &[reject_start(
            "<p style=\"color: \"></p>",
            Some("<p style=\"color:\"></p>"),
            rejected_after(),
            (1, 17),
        )];
        Tester::new(NAME, json!(["never"]), pass, fail)
            .with_custom_syntax("postcss-html")
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_always_comment_after_break_on_own_line() {
        let pass: &[&str] = &[];
        let fail = &[
            reject(
                "a { b:\n/*c*/\nx; }",
                Some("a { b: /*c*/\nx; }"),
                expected_after(),
                (1, 7, 1, 8),
            ),
            reject(
                "a { --b:\n/*c\n */ ; }",
                Some("a { --b: /*c\n */ ; }"),
                expected_after(),
                (1, 9, 1, 10),
            ),
        ];
        Tester::new(NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_never_comment_after_break_on_own_line() {
        let pass: &[&str] = &[];
        let fail = &[reject(
            "a { b:\n/*c*/\nx; }",
            Some("a { b:/*c*/\nx; }"),
            rejected_after(),
            (1, 7, 1, 8),
        )];
        Tester::new(NAME, json!(["never"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_never_with_value_list_comma_space_before() {
        let pass: &[&str] = &[];
        let fail = &[reject_start("a { b: ,c }", None, rejected_after(), (1, 7))];
        test_with_extra_rules(
            NAME,
            json!(["never"]),
            json!({"@stylistic/value-list-comma-space-before":"always"}),
            pass,
            fail,
            None,
        );
    }

    #[test]
    fn stylelint_always_with_value_list_comma_space_before() {
        let pass: &[&str] = &[];
        let fail = &[reject_start_warnings(
            "a { b:,c }",
            Some("a { b: ,c }"),
            vec![
                (expected_after(), (1, 7)),
                (
                    "Expected single space before \",\" (@stylistic/value-list-comma-space-before)"
                        .to_owned(),
                    (1, 7),
                ),
            ],
        )];
        test_with_extra_rules(
            NAME,
            json!(["always"]),
            json!({"@stylistic/value-list-comma-space-before":"always"}),
            pass,
            fail,
            None,
        );
    }

    #[test]
    fn stylelint_always_scss() {
        let pass = &["a { font: 2px/3px { family: } }"];
        let fail = &[
            reject_start(
                "a { color:  // c\n!important; }",
                Some("a { color: // c\n!important; }"),
                expected_after(),
                (1, 11),
            ),
            reject_start(
                "a { font: 2px/3px { family:  } }",
                Some("a { font: 2px/3px { family: } }"),
                expected_after(),
                (1, 28),
            ),
            reject_start(
                "a { font: 2px/3px { family:  // c\n} }",
                Some("a { font: 2px/3px { family: // c\n} }"),
                expected_after(),
                (1, 28),
            ),
            reject_start(
                "color:  // c",
                Some("color: // c"),
                expected_after(),
                (1, 7),
            ),
        ];
        Tester::new(
            "@stylistic/scss/declaration-colon-space-after",
            json!(["always"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }

    #[test]
    fn stylelint_never_scss() {
        let pass: &[&str] = &[];
        let fail = &[
            reject_start(
                "a { color:  // c\n!important; }",
                Some("a { color:// c\n!important; }"),
                rejected_after(),
                (1, 11),
            ),
            reject_start("color: // c", Some("color:// c"), rejected_after(), (1, 7)),
        ];
        Tester::new(
            "@stylistic/scss/declaration-colon-space-after",
            json!(["never"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }

    #[test]
    fn stylelint_always_single_line_scss() {
        let pass = &["a { color:  // c\n x; }"];
        let fail = &[reject_start(
            "a {\n\t--x:pink // c\n}",
            Some("a {\n\t--x: pink // c\n}"),
            expected_after_single_line(),
            (2, 6),
        )];
        Tester::new(
            "@stylistic/scss/declaration-colon-space-after",
            json!(["always-single-line"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }
}
