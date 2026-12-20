//! Requires a newline after declaration colons (`@stylistic/declaration-colon-newline-after`).
//!
//! # Checked Constructs
//!
//! 1. Standard declarations. `always` requires a newline directly after the
//!    colon; `always-multi-line` asks only when the declaration value spans lines.
//! 2. When a block comment opens the value behind the colon on the colon's line,
//!    the index checked is the comment's closing slash instead of the colon.
//! 3. A root-level last declaration whose run behind the colon is only whitespace
//!    ends the stylesheet and is passed over.
//! 4. Fixes keep an existing line break (dropping only non-break whitespace in
//!    front of it), preserve trailing indentation, and write the file's line
//!    break otherwise. A value opening directly on a comma is left to the
//!    value-list comma rules.

use serde_json::Value;

use super::{
    common::{Expectation, NodeKind, line_break, point, report_charset_warning, span, tree},
    declaration_colon_space_before::is_standard_declaration,
};
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule, utils::is_whitespace};

crate::define_oxstyle_rule! {
    /// Requires a newline after the colon of declarations.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/declaration-colon-newline-after/README.md>
    ///
    /// ### What it does
    ///
    /// Enforces a line break after the colon of a declaration under `always`, or
    /// only for multi-line values under `always-multi-line`.
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to keep multi-line values aligned below their property.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a {
    ///   color: pink;
    /// }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a {
    ///   color:
    ///     pink;
    /// }
    /// ```
    "@stylistic/declaration-colon-newline-after", style, fix = fix;
    #[derive(Debug, Clone, Copy)]
    pub struct StylisticDeclarationColonNewlineAfter {
        /// `always` or `always-multi-line`.
        expectation: Expectation,
    }
}

impl CssRule for StylisticDeclarationColonNewlineAfter {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let expectation = match primary?.as_str()? {
            "always" => Expectation::Always,
            "always-multi-line" => Expectation::AlwaysMultiLine,
            _ => return None,
        };
        Some(Self { expectation })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        report_charset_warning(ctx, Self::NAME);
        let tree = tree(ctx);
        let source = tree.source;
        let line_break = line_break(ctx, source);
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
            let semi_index = if node.has_semicolon {
                node.range.end.saturating_sub(1) as usize
            } else {
                node.end as usize
            };
            let decl_end = semi_index.max(colon + 1);
            let decl_text = &source[decl_start..decl_end.min(source.len())];
            let colon_rel = colon - decl_start;

            // Root tail runs that print nothing behind the colon are not this rule's.
            if root_tail_whitespace_only(&tree, id, node, source, colon) {
                continue;
            }

            // Find the index checked: the closing slash of a block comment
            // opening the declaration's text behind the colon, else the colon.
            // `decl_text` stops at this declaration's semicolon, so a comment
            // sibling after a wordless declaration is not mistaken for its value.
            let after_colon = &decl_text[colon_rel + 1..];
            let comment_end = comment_closing_slash_after(after_colon);
            let check_rel = if let Some(comment_end) = comment_end {
                colon_rel + 1 + comment_end
            } else {
                colon_rel
            };
            let check_abs = decl_start + check_rel;
            let rest_start = (check_abs + 1).min(source.len());
            let rest = &source[rest_start..];

            let line_check = declaration_value_as_spelled(node, source, colon);
            if self.expectation == Expectation::AlwaysMultiLine
                && crate::utils::is_single_line_string(&line_check)
            {
                continue;
            }

            // Behind a block comment opening the value, a comma opening the value shares
            // the run behind the comment with `value-list-comma-*-before`. When a
            // configured comma rule asks for a spelling that cannot be a newline, this
            // rule writes its break in front of the comment instead of contending over
            // the shared run.
            let writes_in_front = comment_end.is_some_and(|comment_end| {
                let tail = &after_colon[comment_end + 1..];
                let run_len = leading_css_whitespace_len(tail);
                tail.as_bytes().get(run_len) == Some(&b',')
                    && colon_writes_in_front_of_comment(ctx, &tail[..run_len])
            });

            // The sentinel in the upstream checker gives anything but a newline
            // behind the checked position something to find; no text behind the
            // position at all is the sentinel's `x`.
            let immediately_newline = !writes_in_front
                && (rest.starts_with('\n')
                    || (rest.starts_with('\r') && rest.as_bytes().get(1) == Some(&b'\n')));
            if immediately_newline {
                continue;
            }

            let message = if self.expectation == Expectation::AlwaysMultiLine {
                "Expected newline after \":\" with a multi-line declaration"
            } else {
                "Expected newline after \":\""
            };
            let report_span = point(check_abs);
            let run_len = leading_css_whitespace_len(rest);
            let run = &rest[..run_len];
            // A comma opening the value shares the run with the comma rules;
            // leave the write to the rule that owns it unless the comment case above
            // moves the break in front of the comment.
            let opens_on_comma = rest.as_bytes().get(run_len).is_some_and(|&b| b == b',');
            let fix = if writes_in_front {
                let lead = after_colon
                    .bytes()
                    .take_while(|&b| matches!(b, b' ' | b'\t' | 0x0c | b'\r'))
                    .count();
                let comment_start = colon + 1 + lead;
                Some(Fix::single(
                    span(colon + 1, comment_start),
                    line_break.to_owned(),
                ))
            } else {
                (!opens_on_comma).then(|| {
                    let replacement = write_newline_run(run, line_break);
                    Fix::single(span(rest_start, rest_start + run_len), replacement)
                })
            };
            reports.push((report_span, message.to_string(), fix));
        }
        for (report_span, message, fix) in reports {
            ctx.report_with_fix(Self::NAME, report_span, message, fix);
        }
    }
}

crate::impl_rule_runner!(StylisticDeclarationColonNewlineAfter, run_once);

fn leading_css_whitespace_len(text: &str) -> usize {
    text.as_bytes()
        .iter()
        .take_while(|&&b| matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0c))
        .count()
}

/// Whether the configured value-list comma rules leave the run behind a comment to this
/// rule, deciding whether the break belongs in front of the comment instead.
///
/// Mirrors the shared-run gate for the comment tail: a comma rule behind this one that
/// does not accept a break refuses the shared write; an ahead comma rule that already
/// accepts the standing run and refuses a break also blocks it, while one that rejects the
/// standing run has already warned and frees this rule's write.
fn colon_writes_in_front_of_comment(ctx: &LintContext<'_>, tail_run: &str) -> bool {
    let rules = ctx.configured_rules();
    let Some(position) = rules
        .iter()
        .position(|rule| rule.name == "@stylistic/declaration-colon-newline-after")
    else {
        return false;
    };
    let spelling = if tail_run.is_empty() {
        "none"
    } else if tail_run.contains('\n') {
        "newline"
    } else if tail_run == " " {
        "space"
    } else {
        "other"
    };
    for (index, rule) in rules.iter().enumerate() {
        if rule.fix_disabled || index == position {
            continue;
        }
        let Some(option) = rule.option.as_deref() else {
            continue;
        };
        let comma_space = rule.name == "@stylistic/value-list-comma-space-before";
        let comma_newline = rule.name == "@stylistic/value-list-comma-newline-before";
        if !comma_space && !comma_newline {
            continue;
        }
        if comma_newline && option.starts_with("always") {
            continue;
        }
        let accepts = |candidate: &str| {
            if option.starts_with("always") {
                if comma_newline {
                    candidate == "newline"
                } else {
                    candidate == "space"
                }
            } else {
                candidate == "none"
            }
        };
        if index > position {
            return true;
        }
        // Ahead of this rule: when it rejects the standing run it has already warned, so
        // this rule's write is not held back for that run.
        if accepts("newline") || !accepts(spelling) {
            continue;
        }
        return true;
    }
    false
}

/// Keeps the first line break already in `run`, dropping non-break whitespace
/// in front of it; otherwise prepends the file's configured line break.
fn write_newline_run(run: &str, line_break: &str) -> String {
    let bytes = run.as_bytes();
    if let Some(nl) = bytes.iter().position(|&b| b == b'\n') {
        let start = if nl > 0 && bytes[nl - 1] == b'\r' {
            nl - 1
        } else {
            nl
        };
        return run[start..].to_owned();
    }
    format!("{line_break}{run}")
}

/// Returns the index in `after_colon` of the closing slash of a block comment
/// that opens the declaration text after optional non-break whitespace.
///
/// The upstream `OPENS_WITH_BLOCK_COMMENT` allows spaces, tabs, form feeds and
/// bare carriage returns in front of `/*`; a line feed starts a new line, so the
/// comment there is not treated as opening the colon's line.
fn comment_closing_slash_after(after_colon: &str) -> Option<usize> {
    let start = after_colon
        .bytes()
        .take_while(|&b| matches!(b, b' ' | b'\t' | 0x0c | b'\r'))
        .count();
    // A bare CR before a line feed is a break and does not lead to a comment.
    if after_colon.as_bytes().get(start) == Some(&b'\n') {
        return None;
    }
    if after_colon[start..].starts_with("\r\n") {
        return None;
    }
    if !after_colon[start..].starts_with("/*") {
        return None;
    }
    let close = after_colon[start + 2..].find("*/")?;
    Some(start + 2 + close + 1)
}

/// Whether a root-level last declaration ends the stylesheet with only
/// whitespace behind its colon and no flag.
///
/// PostCSS keeps such a run in the root's trailing raw, which this rule does
/// not write.
fn root_tail_whitespace_only(
    tree: &crate::rules::scss::common::Tree<'_>,
    id: usize,
    node: &crate::rules::scss::common::Node<'_>,
    source: &str,
    colon: usize,
) -> bool {
    if tree.parent(id) != Some(0) || tree.next_sibling(id).is_some() || node.has_semicolon {
        return false;
    }
    let end = node.end as usize;
    if end > colon + 1 && !source[colon + 1..end].chars().all(is_whitespace) {
        return false;
    }
    let rest = source.get(end.max(colon + 1)..).unwrap_or("");
    let rest_trim = rest.trim_start_matches(is_whitespace);
    !rest_trim.starts_with('!')
}

/// Reads the value as spelled for `-multi-line` lineness checks: leading and
/// trailing tokenizer whitespace is dropped, while comments and their breaks
/// stay. A semicolon's run is excluded because it is not a line of the value.
fn declaration_value_as_spelled(
    node: &crate::rules::scss::common::Node<'_>,
    source: &str,
    colon: usize,
) -> String {
    let end = if node.has_semicolon {
        node.range.end.saturating_sub(1) as usize
    } else {
        node.end as usize
    };
    let raw = source.get(colon + 1..end.max(colon + 1)).unwrap_or("");
    raw.trim_matches(is_whitespace).to_owned()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::StylisticDeclarationColonNewlineAfter;
    use crate::rules::CssRule;
    use crate::tester::{ExpectedWarning, FailCase, Tester, reject_start};

    const NAME: &str = StylisticDeclarationColonNewlineAfter::NAME;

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
        "Expected newline after \":\"".to_owned()
    }

    fn expected_after_multi_line() -> String {
        "Expected newline after \":\" with a multi-line declaration".to_owned()
    }

    #[test]
    fn from_configuration_accepts_valid_options_and_rejects_invalid_ones() {
        assert!(
            StylisticDeclarationColonNewlineAfter::from_configuration(Some(&json!("always")), None)
                .is_some()
        );
        assert!(
            StylisticDeclarationColonNewlineAfter::from_configuration(
                Some(&json!("always-multi-line")),
                None
            )
            .is_some()
        );
        assert!(
            StylisticDeclarationColonNewlineAfter::from_configuration(
                Some(&json!("unknown")),
                None
            )
            .is_none()
        );
        assert!(StylisticDeclarationColonNewlineAfter::from_configuration(None, None).is_none());
    }

    #[test]
    fn stylelint_always() {
        let pass = &[
            "a {\n  color:\n    pink\n}",
            "a { color :\npink }",
            "a { color\n:\npink }",
            "a { color\r\n:\r\npink }",
            "a { color\n\n:\n\npink }",
            "a { color\r\n\r\n:\r\n\r\npink }",
            "$map: (key: value)",
            "a { background:\n  url(data:application/font-woff;...); }",
            "a { color:\n!important; }",
            "a { color: /*comment*/\n\t!important; }",
            "a { color:\n; }",
            "a { background  :\n        url(data:x); }",
            "a { b:\n/*x:y*/ red; }",
            "a { b /*x:y*/ /*z:w*/:\n red; }",
            "a { color:\n }",
            "a { color:\n /*comment*/ }",
            "color: ",
            "color:\n",
            "color:",
        ];
        let fail = &[
            reject_start(
                "a { color :pink; }",
                Some("a { color :\npink; }"),
                expected_after(),
                (1, 11),
            ),
            reject_start(
                "a { color :  pink; }",
                Some("a { color :\n  pink; }"),
                expected_after(),
                (1, 11),
            ),
            reject_start(
                "a { color :\tpink; }",
                Some("a { color :\n\tpink; }"),
                expected_after(),
                (1, 11),
            ),
            reject_start(
                "a { color : pink; }",
                Some("a { color :\n pink; }"),
                expected_after(),
                (1, 11),
            ),
            reject_start(
                "a { color : \npink; }",
                Some("a { color :\npink; }"),
                expected_after(),
                (1, 11),
            ),
            reject_start(
                "a { color : \r\npink; }",
                Some("a { color :\r\npink; }"),
                expected_after(),
                (1, 11),
            ),
            reject_start(
                "a { color : \t\n\t\npink; }",
                Some("a { color :\n\t\npink; }"),
                expected_after(),
                (1, 11),
            ),
            reject_start(
                "a { color :/*comment*/pink; }",
                Some("a { color :/*comment*/\npink; }"),
                expected_after(),
                (1, 22),
            ),
            reject_start(
                "a { color : /*comment*/ pink; }",
                Some("a { color : /*comment*/\n pink; }"),
                expected_after(),
                (1, 23),
            ),
            reject_start(
                "a { color : \n/*comment*/ pink; }",
                Some("a { color :\n/*comment*/ pink; }"),
                expected_after(),
                (1, 11),
            ),
            reject_start(
                "a { color        :    pink; }",
                Some("a { color        :\n    pink; }"),
                expected_after(),
                (1, 18),
            ),
            reject_start(
                "a { color: !important; }",
                Some("a { color:\n !important; }"),
                expected_after(),
                (1, 10),
            ),
            reject_start(
                "a { color:!important; }",
                Some("a { color:\n!important; }"),
                expected_after(),
                (1, 10),
            ),
            reject_start(
                "a { color: /*comment*/\t!important; }",
                Some("a { color: /*comment*/\n\t!important; }"),
                expected_after(),
                (1, 22),
            ),
            reject_start(
                "a { color:  ; }",
                Some("a { color:\n  ; }"),
                expected_after(),
                (1, 10),
            ),
            reject_start(
                "a { color: /*/ c */pink; }",
                Some("a { color: /*/ c */\npink; }"),
                expected_after(),
                (1, 19),
            ),
            reject_start(
                "a { color: /*/ c */!important; }",
                Some("a { color: /*/ c */\n!important; }"),
                expected_after(),
                (1, 19),
            ),
            reject_start(
                "a { background  :        url(data:x); }",
                Some("a { background  :\n        url(data:x); }"),
                expected_after(),
                (1, 17),
            ),
            reject_start(
                "a { b\\:c:/*c*/pink; }",
                Some("a { b\\:c:/*c*/\npink; }"),
                expected_after(),
                (1, 14),
            ),
            reject_start(
                "a { b/*x:y*/:  x; }",
                Some("a { b/*x:y*/:\n  x; }"),
                expected_after(),
                (1, 13),
            ),
            reject_start(
                "a { b: /*x:y*/ red; }",
                Some("a { b: /*x:y*/\n red; }"),
                expected_after(),
                (1, 14),
            ),
            reject_start(
                "a { --b:/*x:y*/ red; }",
                Some("a { --b:/*x:y*/\n red; }"),
                expected_after(),
                (1, 15),
            ),
            reject_start(
                "a { b \"x:\":pink; }",
                Some("a { b \"x:\":\npink; }"),
                expected_after(),
                (1, 11),
            ),
            reject_start(
                "a { b (x:y):pink; }",
                Some("a { b (x:y):\npink; }"),
                expected_after(),
                (1, 12),
            ),
            reject_start(
                "a { b/*x\\*/: red; }",
                Some("a { b/*x\\*/:\n red; }"),
                expected_after(),
                (1, 12),
            ),
            reject_start(
                "a { color: }",
                Some("a { color:\n }"),
                expected_after(),
                (1, 10),
            ),
            reject_start(
                "a { color:  /*comment*/ }",
                Some("a { color:\n  /*comment*/ }"),
                expected_after(),
                (1, 10),
            ),
            reject_start(
                "a { color: \n}",
                Some("a { color:\n}"),
                expected_after(),
                (1, 10),
            ),
            reject_start(
                "a { color: \n /*comment*/ }",
                Some("a { color:\n /*comment*/ }"),
                expected_after(),
                (1, 10),
            ),
            reject_start(
                "color: /*comment*/",
                Some("color:\n /*comment*/"),
                expected_after(),
                (1, 6),
            ),
        ];
        Tester::new(NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_always_multi_line() {
        let pass = &[
            "a { color:\u{c}pink }",
            "a {\n  color: pink\n}",
            "a {\n  box-shadow:\n    0 0 0 1px #5b9dd9\n    0 0 2px 1px rgba(30, 140, 190, 0.8);\n}",
            "$map\n: (\nkey: value,\nkey2 :value2)",
            "$list: (\n'value1',\n'value2',\n)",
            "a { color:pink }",
            "a { color :\tpink }",
            "a { color\n: pink }",
            "a { color\r\n:  pink }",
            "a { color:\n/*comment*/\t!important; }",
            "a { color:  /*c*/\n/*d*/\t!important; }",
            "a { b:\n/*x:y*/ red\n blue; }",
            "a { color:  /*c*/\nx; }",
            "a { color: x\n; }",
            "a {\n\t--x: pink\n}",
            "a {\n\t--x: pink /* c */\n}",
            "--x: pink\n",
        ];
        let fail = &[
            reject_start(
                "a {\n  box-shadow: 0 0 0 1px #5b9dd9\n    0 0 2px 1px rgba(30, 140, 190, 0.8);\n}",
                Some(
                    "a {\n  box-shadow:\n 0 0 0 1px #5b9dd9\n    0 0 2px 1px rgba(30, 140, 190, 0.8);\n}",
                ),
                expected_after_multi_line(),
                (2, 13),
            ),
            reject_start(
                "a {\n  box-shadow:0 0 0 1px #5b9dd9\n    0 0 2px 1px rgba(30, 140, 190, 0.8);\n}",
                Some(
                    "a {\n  box-shadow:\n0 0 0 1px #5b9dd9\n    0 0 2px 1px rgba(30, 140, 190, 0.8);\n}",
                ),
                expected_after_multi_line(),
                (2, 13),
            ),
            reject_start(
                "a { color:  /*c*/ \nx; }",
                Some("a { color:  /*c*/\nx; }"),
                expected_after_multi_line(),
                (1, 17),
            ),
            reject_start(
                "a { color: /*c\n*/ x; }",
                Some("a { color: /*c\n*/\n x; }"),
                expected_after_multi_line(),
                (2, 2),
            ),
            reject_start(
                "a { color: x /*c\n*/ y; }",
                Some("a { color:\n x /*c\n*/ y; }"),
                expected_after_multi_line(),
                (1, 10),
            ),
            reject_start(
                "a { color: x /*c\n*/; }",
                Some("a { color:\n x /*c\n*/; }"),
                expected_after_multi_line(),
                (1, 10),
            ),
            reject_start(
                "a { color: x /*c\n*/ !important; }",
                Some("a { color:\n x /*c\n*/ !important; }"),
                expected_after_multi_line(),
                (1, 10),
            ),
            reject_start(
                "a { color: /*c\n*/; }",
                Some("a { color: /*c\n*/\n; }"),
                expected_after_multi_line(),
                (2, 2),
            ),
            reject_start(
                "a {\n\t--x: pink,\n\t\tred\n}",
                Some("a {\n\t--x:\n pink,\n\t\tred\n}"),
                expected_after_multi_line(),
                (2, 5),
            ),
        ];
        Tester::new(NAME, json!(["always-multi-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_always_with_value_list_comma_newline_before() {
        let pass: &[&str] = &[];
        let fail = &[reject_start("a { b:,c }", None, expected_after(), (1, 6))];
        test_with_extra_rules(
            NAME,
            json!(["always"]),
            json!({"@stylistic/value-list-comma-newline-before":"never-multi-line"}),
            pass,
            fail,
            None,
        );
    }

    #[test]
    fn stylelint_always_with_value_list_comma_space_before() {
        let pass: &[&str] = &[];
        let fail = &[reject_start(
            "a { b: /*c*/ ,d }",
            Some("a { b:\n/*c*/ ,d }"),
            expected_after(),
            (1, 12),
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
    fn stylelint_always_with_value_list_comma_newline_before_both_write() {
        let pass: &[&str] = &[];
        let fail = &[reject_start_warnings(
            "a { b: /*c*/ ,d }",
            Some("a { b: /*c*/\n ,d }"),
            vec![
                (expected_after(), (1, 12)),
                (
                    "Expected newline before \",\" (@stylistic/value-list-comma-newline-before)"
                        .to_owned(),
                    (1, 14),
                ),
            ],
        )];
        test_with_extra_rules(
            NAME,
            json!(["always"]),
            json!({"@stylistic/value-list-comma-newline-before":"always"}),
            pass,
            fail,
            None,
        );
    }

    #[test]
    fn stylelint_always_scss() {
        let pass: &[&str] = &[];
        let fail = &[
            reject_start(
                "a { color:  // c\n!important; }",
                Some("a { color:\n  // c\n!important; }"),
                expected_after(),
                (1, 10),
            ),
            reject_start(
                "a { color: //x:y\n red; }",
                Some("a { color:\n //x:y\n red; }"),
                expected_after(),
                (1, 10),
            ),
            reject_start(
                "a { b $//:  red; }",
                Some("a { b $//:\n  red; }"),
                expected_after(),
                (1, 10),
            ),
            reject_start(
                "a { b //x:y\n: red; }",
                Some("a { b //x:y\n:\n red; }"),
                expected_after(),
                (2, 1),
            ),
            reject_start(
                "color: // c",
                Some("color:\n // c"),
                expected_after(),
                (1, 6),
            ),
        ];
        Tester::new(
            "@stylistic/scss/declaration-colon-newline-after",
            json!(["always"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }

    #[test]
    fn stylelint_always_multi_line_scss() {
        let pass = &["a {\n\t--x: pink // c\n}"];
        let fail = &[reject_start(
            "a { color:  // c\n x; }",
            Some("a { color:\n  // c\n x; }"),
            expected_after_multi_line(),
            (1, 10),
        )];
        Tester::new(
            "@stylistic/scss/declaration-colon-newline-after",
            json!(["always-multi-line"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }

    #[test]
    fn stylelint_always_less() {
        let pass = &["a {\n\tcolor:\n\t\tpink // ; .b { c: d }\n}"];
        let fail: Vec<FailCase> = Vec::new();
        Tester::new(
            "@stylistic/less/declaration-colon-newline-after",
            json!(["always"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-less")
        .test();
    }
}
