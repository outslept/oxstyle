//! `@stylistic/media-query-list-comma-space-before` - require a single space or disallow whitespace before media query list commas.
//!
//! Enforces one space (`"always"`, `"always-single-line"`) or no whitespace (`"never"`,
//! `"never-single-line"`) before the commas of `@media` query lists. Fixes replace the CSS
//! whitespace run before a comma; a comma opening the parameters writes into
//! `raws.afterName`, and `"never"` leaves that edge warning unfixed because emptying the raw
//! would join the at-rule name to its parameters.

use serde_json::Value;

use super::common::{report_charset_warning, tree};
use super::media_query_list_comma_newline_after::{
    EditSpec, Problem, WsKind, check_before_violation, edit_keeps_escaped_character,
    ends_with_inline_comment, find_list_commas, list_lines, media_at_rules, report_problems,
    resolve_given, run_in_front, trailing_css_ws_len,
};
use crate::{context::LintContext, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Require a single space or disallow whitespace before the commas of media query lists.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/media-query-list-comma-space-before/README.md>
    ///
    /// ### What it does
    ///
    /// Enforces `"always"`, `"never"`, `"always-single-line"` or `"never-single-line"` before
    /// the commas of `@media` query lists. The fix replaces the CSS whitespace run in front
    /// of a comma with one space or nothing and leaves warnings unfixed where a write would
    /// close an inline comment, change an escaped character, or reread an address token.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for `"always"`:
    /// ```css
    /// @media screen and (color), projection and (color) {}
    /// ```
    ///
    /// Examples of **correct** code for `"always"`:
    /// ```css
    /// @media screen and (color) , projection and (color) {}
    /// ```
    "@stylistic/media-query-list-comma-space-before", style, fix = fix;
    #[derive(Debug, Clone, Copy)]
    pub struct StylisticMediaQueryListCommaSpaceBefore {
        /// The primary option: `"always"`, `"never"`, `"always-single-line"` or
        /// `"never-single-line"`.
        expectation: &'static str,
    }
}

impl CssRule for StylisticMediaQueryListCommaSpaceBefore {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let expectation = match primary?.as_str()? {
            "always" => "always",
            "never" => "never",
            "always-single-line" => "always-single-line",
            "never-single-line" => "never-single-line",
            _ => return None,
        };
        Some(Self { expectation })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        report_charset_warning(ctx, Self::NAME);
        let tree = tree(ctx);
        let at_rules = media_at_rules(&tree, ctx.syntax);
        for (at_rule, analysis) in at_rules {
            let params = at_rule.params;
            let commas = find_list_commas(params, &analysis);
            if commas.is_empty() {
                continue;
            }
            let line_check = list_lines(&at_rule, &analysis, params.starts_with(','));
            // Stylelint checks the comma opening params last and reports it first.
            let edge_idx = commas
                .first()
                .is_some_and(|c| c.comma == 0)
                .then_some(0usize);
            let mut order: Vec<usize> =
                (0..commas.len()).filter(|&i| Some(i) != edge_idx).collect();
            if let Some(e) = edge_idx {
                order.push(e);
            }
            let mut problems: Vec<Problem> = Vec::new();
            for &idx in &order {
                let comma = commas[idx].comma;
                if !check_before_violation(
                    WsKind::Space,
                    self.expectation,
                    &analysis.run_string,
                    comma,
                    &line_check,
                    false,
                    false,
                    at_rule.after_name,
                ) {
                    continue;
                }
                let text = match self.expectation {
                    "always" => "Expected single space before \",\"",
                    "never" => "Unexpected whitespace before \",\"",
                    "always-single-line" => {
                        "Expected single space before \",\" in a single-line list"
                    }
                    _ => "Unexpected whitespace before \",\" in a single-line list",
                };
                // The run is read over the escape-masked copy, so an escaped space before
                // the comma is part of the word and the edit lands after its actual bytes.
                let run = run_in_front(&analysis.run_string, comma);
                let replacement = if self.expectation.starts_with("always") {
                    " "
                } else {
                    ""
                };
                let mut edit = Some(EditSpec {
                    start: comma - run.len(),
                    end: comma,
                    text: replacement.to_owned(),
                });
                let mut edge_fix = None;
                if comma == 0 {
                    // The run before a comma opening params lives in `raws.afterName`.
                    let raw = at_rule.after_name;
                    if self.expectation.starts_with("always") {
                        let run_len = trailing_css_ws_len(raw);
                        let head = &raw[..raw.len() - run_len];
                        let probe = format!("@{}{}", at_rule.name, head);
                        if !ends_with_inline_comment(&probe, ctx.syntax) {
                            edge_fix = Some(EditSpec {
                                start: at_rule.params_start - run_len,
                                end: at_rule.params_start,
                                text: " ".to_owned(),
                            });
                        } else {
                            edit = None;
                        }
                    } else {
                        // `never` has no edge write: the warning stands unfixed.
                        edit = None;
                        edge_fix = None;
                    }
                } else {
                    // A fix must not put a comma into an inline comment's line or change the
                    // character covered by a trailing backslash delimiter.
                    let closes_comment = ends_with_inline_comment(&params[..comma], ctx.syntax);
                    let keeps_escape = edit.as_ref().is_none_or(|e| {
                        edit_keeps_escaped_character(params, e.start, e.end, &e.text)
                    });
                    if closes_comment || !keeps_escape {
                        edit = None;
                    }
                }
                problems.push(Problem {
                    checked: comma,
                    comma,
                    abs_index: at_rule.params_start + comma,
                    text,
                    edit,
                    edge_fix,
                });
            }
            if problems.is_empty() {
                continue;
            }
            // The shared resolver rejects a write that switches how `url(` parentheses are
            // read or drops an address token's opening whitespace.
            let given = resolve_given(params, &problems, &mut |_, _, _| true);
            report_problems(ctx, Self::NAME, &at_rule, &problems, &given);
        }
    }
}

crate::impl_rule_runner!(StylisticMediaQueryListCommaSpaceBefore, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::StylisticMediaQueryListCommaSpaceBefore;
    use crate::tester::{ExpectedWarning, FailCase, Tester, reject, reject_start};

    const NAME: &str = StylisticMediaQueryListCommaSpaceBefore::NAME;
    const LESS_NAME: &str = "@stylistic/less/media-query-list-comma-space-before";
    const EXPECTED_BEFORE: &str = "Expected single space before \",\"";
    const REJECTED_BEFORE: &str = "Unexpected whitespace before \",\"";
    const EXPECTED_BEFORE_SINGLE_LINE: &str =
        "Expected single space before \",\" in a single-line list";
    const REJECTED_BEFORE_SINGLE_LINE: &str =
        "Unexpected whitespace before \",\" in a single-line list";

    /// Builds a reject case asserting only start line/column for each warning, like the upstream fixtures.
    fn reject_starts<'a>(
        code: &'a str,
        fixed: impl Into<Option<&'a str>>,
        warnings: &[(&str, (usize, usize))],
    ) -> FailCase<'a> {
        let fixed = fixed.into();
        FailCase {
            code,
            fixed,
            unfixable: fixed.is_none(),
            warnings: warnings
                .iter()
                .map(|&(message, (line, column))| ExpectedWarning {
                    message: message.to_owned(),
                    span: Some(((line, column), None)),
                    edit_info: None,
                })
                .collect(),
        }
    }

    #[test]
    fn stylelint_always() {
        let pass = [
            "@media a ,b\\,c {}",
            "@import url(x.com?a=b,c=d)",
            "@media (max-width: 600px) {}",
            "@mEdIa (max-width: 600px) {}",
            "@MEDIA (max-width: 600px) {}",
            "@media screen and (color) , projection and (color) {}",
            "@media screen and (color) ,  projection and (color) {}",
            "@media screen and (color) ,\nprojection and (color) {}",
            "@media screen and (color) ,\r\nprojection and (color) {}",
            "@non-media screen and (color), projection and (color) {}",
            "@media-non screen and (color), projection and (color) {}",
            "@media (min-width: url(http://x/y.png)) ,print { a { b: c; } }",
            "@media (min-width: url(x/a,b.png)) { a { b: c; } }",
        ];
        let fail = [
            reject_start(
                "@media\n,a { b { c: d } }",
                Some("@media ,a { b { c: d } }"),
                EXPECTED_BEFORE,
                (2, 1),
            ),
            reject_start("@media a ,b\\\n,c {}", None, EXPECTED_BEFORE, (2, 1)),
            reject_start(
                "@media a ,b\\ ,c {}",
                Some("@media a ,b\\  ,c {}"),
                EXPECTED_BEFORE,
                (1, 14),
            ),
            reject_start(
                "@media a ,b\\\\,c {}",
                Some("@media a ,b\\\\ ,c {}"),
                EXPECTED_BEFORE,
                (1, 14),
            ),
            reject_start(
                "@media screen and (color), projection and (color) {}",
                Some("@media screen and (color) , projection and (color) {}"),
                EXPECTED_BEFORE,
                (1, 26),
            ),
            reject_start(
                "@mEdIa screen and (color), projection and (color) {}",
                Some("@mEdIa screen and (color) , projection and (color) {}"),
                EXPECTED_BEFORE,
                (1, 26),
            ),
            reject_start(
                "@MEDIA screen and (color), projection and (color) {}",
                Some("@MEDIA screen and (color) , projection and (color) {}"),
                EXPECTED_BEFORE,
                (1, 26),
            ),
            reject_start(
                "@media screen and (color)  , projection and (color) {}",
                Some("@media screen and (color) , projection and (color) {}"),
                EXPECTED_BEFORE,
                (1, 28),
            ),
            reject_start(
                "@media screen and (color)\n, projection and (color) {}",
                Some("@media screen and (color) , projection and (color) {}"),
                EXPECTED_BEFORE,
                (2, 1),
            ),
            reject_start(
                "@media screen and (color)\r\n, projection and (color) {}",
                Some("@media screen and (color) , projection and (color) {}"),
                EXPECTED_BEFORE,
                (2, 1),
            ),
            reject_start(
                "@media screen and (color)\t, projection and (color) {}",
                Some("@media screen and (color) , projection and (color) {}"),
                EXPECTED_BEFORE,
                (1, 27),
            ),
            reject_start(
                "@media screen and (color)/*comment*/, projection and (color) {}",
                Some("@media screen and (color)/*comment*/ , projection and (color) {}"),
                EXPECTED_BEFORE,
                (1, 37),
            ),
            reject_starts(
                "@media tv,tv,tv,print {}",
                Some("@media tv ,tv ,tv ,print {}"),
                &[
                    (EXPECTED_BEFORE, (1, 10)),
                    (EXPECTED_BEFORE, (1, 13)),
                    (EXPECTED_BEFORE, (1, 16)),
                ],
            ),
            reject_start(
                "@media (min-width: url(http://x/y.png)),print { a { b: c; } }",
                Some("@media (min-width: url(http://x/y.png)) ,print { a { b: c; } }"),
                EXPECTED_BEFORE,
                (1, 40),
            ),
            reject_start(
                "@media (a//b),(c) { d { e: f; } }",
                Some("@media (a//b) ,(c) { d { e: f; } }"),
                EXPECTED_BEFORE,
                (1, 14),
            ),
            reject_start(
                "@media url (,\nb[c) { a { b: c; } }",
                None,
                EXPECTED_BEFORE,
                (1, 13),
            ),
        ];
        Tester::new(NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_never() {
        let pass = [
            "@media a,b\\ ,c {}",
            "@import url(x.com?a=b ,c=d)",
            "@media (max-width: 600px) {}",
            "@mEdIa (max-width: 600px) {}",
            "@MEDIA (max-width: 600px) {}",
            "@media screen and (color),projection and (color) {}",
            "@media screen and (color), projection and (color) {}",
            "@media screen and (color),\nprojection and (color) {}",
            "@media screen and (color),\r\nprojection and (color) {}",
            "@non-media screen and (color) , projection and (color) {}",
            "@media-non screen and (color) , projection and (color) {}",
        ];
        let fail = [
            reject_start(
                "@media url ( ,\"b)c\") { a { b: c; } }",
                None,
                REJECTED_BEFORE,
                (1, 14),
            ),
            reject_start("@media ,a { b { c: d } }", None, REJECTED_BEFORE, (1, 8)),
            reject_start("@media a,b\\\n,c {}", None, REJECTED_BEFORE, (2, 1)),
            reject_start(
                "@media screen and (color) , projection and (color) {}",
                Some("@media screen and (color), projection and (color) {}"),
                REJECTED_BEFORE,
                (1, 27),
            ),
            reject_start(
                "@mEdIa screen and (color) , projection and (color) {}",
                Some("@mEdIa screen and (color), projection and (color) {}"),
                REJECTED_BEFORE,
                (1, 27),
            ),
            reject_start(
                "@MEDIA screen and (color) , projection and (color) {}",
                Some("@MEDIA screen and (color), projection and (color) {}"),
                REJECTED_BEFORE,
                (1, 27),
            ),
            reject_start(
                "@media screen and (color)  , projection and (color) {}",
                Some("@media screen and (color), projection and (color) {}"),
                REJECTED_BEFORE,
                (1, 28),
            ),
            reject_start(
                "@media screen and (color)\n, projection and (color) {}",
                Some("@media screen and (color), projection and (color) {}"),
                REJECTED_BEFORE,
                (2, 1),
            ),
            reject_start(
                "@media screen and (color)\r\n, projection and (color) {}",
                Some("@media screen and (color), projection and (color) {}"),
                REJECTED_BEFORE,
                (2, 1),
            ),
            reject_start(
                "@media screen and (color)\t, projection and (color) {}",
                Some("@media screen and (color), projection and (color) {}"),
                REJECTED_BEFORE,
                (1, 27),
            ),
            reject_start(
                "@media screen and (color) /*comment*/ , projection and (color) {}",
                Some("@media screen and (color) /*comment*/, projection and (color) {}"),
                REJECTED_BEFORE,
                (1, 39),
            ),
            reject_starts(
                "@media tv ,tv ,tv ,print {}",
                Some("@media tv,tv,tv,print {}"),
                &[
                    (REJECTED_BEFORE, (1, 11)),
                    (REJECTED_BEFORE, (1, 15)),
                    (REJECTED_BEFORE, (1, 19)),
                ],
            ),
        ];
        Tester::new(NAME, json!(["never"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_always_single_line() {
        let pass = [
            "@media\n,a {}",
            "@media screen and (color) ,projection and (color) {}",
            "@mEdIa screen and (color) ,projection and (color) {}",
            "@MEDIA screen and (color) ,projection and (color) {}",
            "@media screen and (color) ,projection and (color) {\n}",
            "@media screen and (color) ,projection and (color) {\r\n}",
            "@media screen and (color),\nprojection and (color) {}",
            "@media screen and (color),\r\nprojection and (color) {}",
            "@non-media screen and (color), projection and (color) {}",
            "@media-non screen and (color), projection and (color) {}",
        ];
        let fail = [
            reject_start(
                "@media screen and (color), projection and (color) {}",
                Some("@media screen and (color) , projection and (color) {}"),
                EXPECTED_BEFORE_SINGLE_LINE,
                (1, 26),
            ),
            reject_start(
                "@mEdIa screen and (color), projection and (color) {}",
                Some("@mEdIa screen and (color) , projection and (color) {}"),
                EXPECTED_BEFORE_SINGLE_LINE,
                (1, 26),
            ),
            reject_start(
                "@MEDIA screen and (color), projection and (color) {}",
                Some("@MEDIA screen and (color) , projection and (color) {}"),
                EXPECTED_BEFORE_SINGLE_LINE,
                (1, 26),
            ),
            reject_start(
                "@media screen and (color), projection and (color) {\n}",
                Some("@media screen and (color) , projection and (color) {\n}"),
                EXPECTED_BEFORE_SINGLE_LINE,
                (1, 26),
            ),
            reject_start(
                "@media screen and (color), projection and (color) {\r\n}",
                Some("@media screen and (color) , projection and (color) {\r\n}"),
                EXPECTED_BEFORE_SINGLE_LINE,
                (1, 26),
            ),
        ];
        Tester::new(NAME, json!(["always-single-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_never_single_line() {
        let pass = [
            "@media\n,a {}",
            "@media screen and (color), projection and (color) {}",
            "@mEdIa screen and (color), projection and (color) {}",
            "@MEDIA screen and (color), projection and (color) {}",
            "@media screen and (color), projection and (color) {\n}",
            "@media screen and (color), projection and (color) {\r\n}",
            "@media screen and (color)\n,projection and (color) {}",
            "@media screen and (color)\r\n,projection and (color) {}",
            "@non-media screen and (color) ,projection and (color) {}",
            "@media-non screen and (color) ,projection and (color) {}",
        ];
        let fail = [
            reject_start(
                "@media screen and (color) ,projection and (color) {}",
                Some("@media screen and (color),projection and (color) {}"),
                REJECTED_BEFORE_SINGLE_LINE,
                (1, 27),
            ),
            reject_start(
                "@mEdIa screen and (color) ,projection and (color) {}",
                Some("@mEdIa screen and (color),projection and (color) {}"),
                REJECTED_BEFORE_SINGLE_LINE,
                (1, 27),
            ),
            reject_start(
                "@MEDIA screen and (color) ,projection and (color) {}",
                Some("@MEDIA screen and (color),projection and (color) {}"),
                REJECTED_BEFORE_SINGLE_LINE,
                (1, 27),
            ),
            reject_start(
                "@media screen and (color) ,projection and (color) {\n}",
                Some("@media screen and (color),projection and (color) {\n}"),
                REJECTED_BEFORE_SINGLE_LINE,
                (1, 27),
            ),
            reject_start(
                "@media screen and (color) ,projection and (color) {\r\n}",
                Some("@media screen and (color),projection and (color) {\r\n}"),
                REJECTED_BEFORE_SINGLE_LINE,
                (1, 27),
            ),
        ];
        Tester::new(NAME, json!(["never-single-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_always_vertical_tab() {
        let pass: [&str; 0] = [];
        let fail = [reject(
            "@media a\u{b}, b {}",
            Some("@media a\u{b} , b {}"),
            EXPECTED_BEFORE,
            (1, 10, 1, 11),
        )];
        Tester::new(NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_never_vertical_tab() {
        let pass: [&str; 0] = [];
        let fail = [reject(
            "@media a\u{b} , b {}",
            Some("@media a\u{b}, b {}"),
            REJECTED_BEFORE,
            (1, 11, 1, 12),
        )];
        Tester::new(NAME, json!(["never"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_always_with_space_after_twin() {
        let pass: [&str; 0] = [];
        let fail = [reject_starts(
            "@media a url (,\nb[c) {}",
            Some("@media a url ( ,b[c) {}"),
            &[
                (EXPECTED_BEFORE, (1, 15)),
                (
                    "Unexpected whitespace after \",\" (@stylistic/media-query-list-comma-space-after)",
                    (1, 15),
                ),
            ],
        )];
        Tester::new(NAME, json!(["always"]), pass, fail)
            .with_extra_rules(json!({"@stylistic/media-query-list-comma-space-after": "never"}))
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_never_with_space_after_twin() {
        let pass: [&str; 0] = [];
        let fail = [reject_starts(
            "@media a url ( ,\nb[c) {}",
            Some("@media a url (, b[c) {}"),
            &[
                (REJECTED_BEFORE, (1, 16)),
                (
                    "Expected single space after \",\" (@stylistic/media-query-list-comma-space-after)",
                    (1, 16),
                ),
            ],
        )];
        Tester::new(NAME, json!(["never"]), pass, fail)
            .with_extra_rules(json!({"@stylistic/media-query-list-comma-space-after": "always"}))
            .with_fix(true)
            .test();
    }

    #[test]
    fn less_always_inline_comment_before_comma() {
        let pass: [&str; 0] = [];
        let fail = [reject_start(
            "@media (min-width: 1px) // c\n,(max-width: 2px) { a { color: red; } }",
            None,
            EXPECTED_BEFORE,
            (2, 1),
        )];
        Tester::new(LESS_NAME, json!(["always"]), pass, fail)
            .with_custom_syntax("postcss-less")
            .with_fix(true)
            .test();
    }

    #[test]
    fn less_never_inline_comment_before_comma() {
        let pass = ["@media (min-width: 1px), // a , b\n(max-width: 2px) { a { color: red; } }"];
        let fail = [reject_start(
            "@media (min-width: 1px) // c\n,(max-width: 2px) { a { color: red; } }",
            None,
            REJECTED_BEFORE,
            (2, 1),
        )];
        Tester::new(LESS_NAME, json!(["never"]), pass, fail)
            .with_custom_syntax("postcss-less")
            .with_fix(true)
            .test();
    }
}
