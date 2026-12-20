//! `@stylistic/media-query-list-comma-newline-before` - require a newline or disallow whitespace before media query list commas.
//!
//! Enforces `"always"`, `"always-multi-line"` or `"never-multi-line"` in front of commas in
//! `@media` preludes. A comma opening the parameters reads its run from `raws.afterName`;
//! the fix keeps trailing spaces and tabs as the comma line's indentation and refuses edits
//! that would close an inline comment or escape a delimiter with a trailing backslash.

use serde_json::Value;

use super::common::{report_charset_warning, tree};
use super::media_query_list_comma_newline_after::{
    EditSpec, Problem, WsKind, break_at_rereads_parentheses, check_before_violation,
    edit_keeps_escaped_character, ends_with_inline_comment, find_list_commas, list_lines,
    media_at_rules, report_problems, resolve_given, run_in_front, trailing_css_ws_len,
    trailing_spaces_tabs_of,
};
use crate::{context::LintContext, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Require a newline or disallow whitespace before the commas of media query lists.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/media-query-list-comma-newline-before/README.md>
    ///
    /// ### What it does
    ///
    /// Enforces `"always"`, `"always-multi-line"` or `"never-multi-line"` before the commas
    /// of `@media` query lists. `"always"` writes a newline before the indentation ending the
    /// run; `"never-multi-line"` removes the CSS whitespace run unless that would close an
    /// inline comment, change an escaped delimiter, or reread an address token.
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
    /// @media screen and (color)
    /// , projection and (color) {}
    /// ```
    "@stylistic/media-query-list-comma-newline-before", style, fix = fix;
    #[derive(Debug, Clone, Copy)]
    pub struct StylisticMediaQueryListCommaNewlineBefore {
        /// The primary option, one of `"always"`, `"always-multi-line"` or `"never-multi-line"`.
        expectation: &'static str,
    }
}

/// Matches Stylelint's `LINE_BREAK` (`\r?\n`): a bare carriage return is not a line break.
fn is_single_line(text: &str) -> bool {
    !text.as_bytes().contains(&b'\n')
}

impl CssRule for StylisticMediaQueryListCommaNewlineBefore {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let expectation = match primary?.as_str()? {
            "always" => "always",
            "always-multi-line" => "always-multi-line",
            "never-multi-line" => "never-multi-line",
            _ => return None,
        };
        Some(Self { expectation })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        report_charset_warning(ctx, Self::NAME);
        let line_break = super::common::line_break(ctx, ctx.source);
        let tree = tree(ctx);
        let at_rules = media_at_rules(&tree, ctx.syntax);
        for (at_rule, analysis) in at_rules {
            let params = at_rule.params;
            let commas = find_list_commas(params, &analysis);
            if commas.is_empty() {
                continue;
            }
            let line_check = list_lines(&at_rule, &analysis, params.starts_with(','));
            // The comma opening the parameters is evaluated last so its edge write can ask
            // whether the other fixes leave the list on one line, then reported first.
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
                    WsKind::Newline,
                    self.expectation,
                    &analysis.run_string,
                    comma,
                    &line_check,
                    false,
                    true,
                    at_rule.after_name,
                ) {
                    continue;
                }
                let text = match self.expectation {
                    "always" => "Expected newline before \",\"",
                    "always-multi-line" => "Expected newline before \",\" in a multi-line list",
                    _ => "Unexpected whitespace before \",\" in a multi-line list",
                };
                let abs_index = at_rule.params_start + comma;
                // Read the run over the escape-masked copy: an escaped space is a character
                // of the word, so the fix inserts after it instead of cutting it.
                let run = run_in_front(&analysis.run_string, comma);
                let indentation = trailing_spaces_tabs_of(run);
                let mut edit = if self.expectation.starts_with("always") {
                    Some(EditSpec {
                        start: comma - indentation.len(),
                        end: comma - indentation.len(),
                        text: line_break.to_owned(),
                    })
                } else {
                    Some(EditSpec {
                        start: comma - run.len(),
                        end: comma,
                        text: String::new(),
                    })
                };
                let mut edge_fix = None;
                if comma == 0 {
                    // A comma at params index 0 owns the trailing CSS whitespace of
                    // `raws.afterName`, not a run inside params.
                    let raw = at_rule.after_name;
                    let run_len = trailing_css_ws_len(raw);
                    let run_text = &raw[raw.len() - run_len..];
                    let head = &raw[..raw.len() - run_len];
                    let fixable = if self.expectation.starts_with("always") {
                        true
                    } else {
                        let probe = format!("@{}{}", at_rule.name, head);
                        !ends_with_inline_comment(&probe, ctx.syntax)
                    };
                    if fixable {
                        let start = at_rule.params_start - run_len;
                        let replacement = if self.expectation.starts_with("always") {
                            format!("{}{}", line_break, trailing_spaces_tabs_of(run_text))
                        } else {
                            " ".to_owned()
                        };
                        edge_fix = Some(EditSpec {
                            start,
                            end: at_rule.params_start,
                            text: replacement,
                        });
                    } else {
                        edit = None;
                    }
                } else if self.expectation == "never-multi-line" {
                    // Removing the run may not take the break closing a `//` comment away or
                    // turn a delimiter after a trailing backslash into an escaped comma.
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
                    abs_index,
                    text,
                    edit,
                    edge_fix,
                });
            }
            if problems.is_empty() {
                continue;
            }
            let given = resolve_given(params, &problems, &mut |problem_idx, edited, mover| {
                let comma = problems[problem_idx].comma;
                // Writing one space at the edge is pointless while another comma's break
                // keeps the list multi-line; `never-multi-line` would report it again.
                if comma == 0 && self.expectation == "never-multi-line" && !is_single_line(edited) {
                    return false;
                }
                if self.expectation.starts_with("always")
                    && break_at_rereads_parentheses(edited, mover(comma), true)
                {
                    return false;
                }
                true
            });
            report_problems(ctx, Self::NAME, &at_rule, &problems, &given);
        }
    }
}

crate::impl_rule_runner!(StylisticMediaQueryListCommaNewlineBefore, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::StylisticMediaQueryListCommaNewlineBefore;
    use crate::tester::{ExpectedWarning, FailCase, Tester, reject_start};

    const NAME: &str = StylisticMediaQueryListCommaNewlineBefore::NAME;
    const LESS_NAME: &str = "@stylistic/less/media-query-list-comma-newline-before";
    const EXPECTED_BEFORE: &str = "Expected newline before \",\"";
    const EXPECTED_BEFORE_MULTI_LINE: &str = "Expected newline before \",\" in a multi-line list";
    const REJECTED_BEFORE_MULTI_LINE: &str =
        "Unexpected whitespace before \",\" in a multi-line list";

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
            "@import url(x.com?a=b,c=d)",
            "@media (max-width: 600px) {}",
            "@mEdIa (max-width: 600px) {}",
            "@MEDIA (max-width: 600px) {}",
            "@media screen and (color)\n, projection and (color) {}",
            "@media screen and (color)\n\n, projection and (color) {}",
            "@media screen and (color)\r\n, projection and (color) {}",
            "@media screen and (color)\r\n\r\n, projection and (color) {}",
            "@media screen and (color)\n     ,  projection and (color) {}",
            "@media screen and (color)\n\t\t,\nprojection and (color) {}",
            "@media screen and (color)\r\n\t\t,\r\nprojection and (color) {}",
            "@media screen and (color)\n\n, projection and (color)",
            "@non-media screen and (color), projection and (color) {}",
            "@media-non screen and (color), projection and (color) {}",
            "@media (min-width: url(http://x/y.png))\n,print { a { b: c; } }",
            "@media (min-width: url(x/a,b.png)) { a { b: c; } }",
            "@media\n,a { b { c: d } }",
            "@media\n\t,a { b { c: d } }",
            "@media /*x*/\n,a { b { c: d } }",
        ];
        let fail = [
            reject_start(
                "@media screen and (color), projection and (color) {}",
                Some("@media screen and (color)\n, projection and (color) {}"),
                EXPECTED_BEFORE,
                (1, 26),
            ),
            reject_start(
                "@mEdIa screen and (color), projection and (color) {}",
                Some("@mEdIa screen and (color)\n, projection and (color) {}"),
                EXPECTED_BEFORE,
                (1, 26),
            ),
            reject_start(
                "@MEDIA screen and (color), projection and (color) {}",
                Some("@MEDIA screen and (color)\n, projection and (color) {}"),
                EXPECTED_BEFORE,
                (1, 26),
            ),
            reject_start(
                "@media screen and (color)  , projection and (color) {}",
                Some("@media screen and (color)\n  , projection and (color) {}"),
                EXPECTED_BEFORE,
                (1, 28),
            ),
            reject_start(
                "@media screen and (color)\t, projection and (color) {}",
                Some("@media screen and (color)\n\t, projection and (color) {}"),
                EXPECTED_BEFORE,
                (1, 27),
            ),
            reject_start(
                "@media (min-width: url(http://x/y.png)),print { a { b: c; } }",
                Some("@media (min-width: url(http://x/y.png))\n,print { a { b: c; } }"),
                EXPECTED_BEFORE,
                (1, 40),
            ),
            reject_start(
                "@media ,screen and (color) {}",
                Some("@media\n ,screen and (color) {}"),
                EXPECTED_BEFORE,
                (1, 8),
            ),
            reject_start(
                "@media screen and (color)/*comment*/, projection and (color) {}",
                Some("@media screen and (color)/*comment*/\n, projection and (color) {}"),
                EXPECTED_BEFORE,
                (1, 37),
            ),
            reject_start(
                "@media screen and (color)/*comment*/ , projection and (color) {}",
                Some("@media screen and (color)/*comment*/\n , projection and (color) {}"),
                EXPECTED_BEFORE,
                (1, 38),
            ),
            reject_start(
                "@media screen and (color)\r, projection and (color) {}",
                Some("@media screen and (color)\r\n, projection and (color) {}"),
                EXPECTED_BEFORE,
                (1, 27),
            ),
            reject_starts(
                "@media tv,tv,tv,print {}",
                Some("@media tv\n,tv\n,tv\n,print {}"),
                &[
                    (EXPECTED_BEFORE, (1, 10)),
                    (EXPECTED_BEFORE, (1, 13)),
                    (EXPECTED_BEFORE, (1, 16)),
                ],
            ),
            reject_start("@media a (a,[b) {}", None, EXPECTED_BEFORE, (1, 12)),
            reject_start(
                "@media url (b[c ,d) {}",
                Some("@media url (b[c\n ,d) {}"),
                EXPECTED_BEFORE,
                (1, 17),
            ),
            reject_start("@media a (a,{b) {}", None, EXPECTED_BEFORE, (1, 12)),
            reject_start(
                "@media (a[b],c) {}",
                Some("@media (a[b]\n,c) {}"),
                EXPECTED_BEFORE,
                (1, 13),
            ),
            reject_start(
                "@media (a{b},c) {}",
                Some("@media (a{b}\n,c) {}"),
                EXPECTED_BEFORE,
                (1, 13),
            ),
        ];
        Tester::new(NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_always_multi_line() {
        let pass = [
            "@media screen and (color)\n, projection and (color) {}",
            "@mEdIa screen and (color)\n, projection and (color) {}",
            "@MEDIA screen and (color)\n, projection and (color) {}",
            "@media screen and (color)\r\n, projection and (color) {}",
            "@media screen and (color)\n, projection and (color) {\n}",
            "@media screen and (color),projection and (color) {}",
            "@media screen and (color),projection and (color) {\n}",
            "@non-media screen and (color),projection and (color)\n, print {}",
            "@media-non screen and (color),projection and (color)\n, print {}",
        ];
        let fail = [
            reject_start(
                "@media a\n,b\\ ,c {}",
                Some("@media a\n,b\\ \n,c {}"),
                EXPECTED_BEFORE_MULTI_LINE,
                (2, 5),
            ),
            reject_start(
                "@media screen and (color),projection and (color)\n, print {}",
                Some("@media screen and (color)\n,projection and (color)\n, print {}"),
                EXPECTED_BEFORE_MULTI_LINE,
                (1, 26),
            ),
            reject_start(
                "@mEdIa screen and (color),projection and (color)\n, print {}",
                Some("@mEdIa screen and (color)\n,projection and (color)\n, print {}"),
                EXPECTED_BEFORE_MULTI_LINE,
                (1, 26),
            ),
            reject_start(
                "@MEDIA screen and (color),projection and (color)\n, print {}",
                Some("@MEDIA screen and (color)\n,projection and (color)\n, print {}"),
                EXPECTED_BEFORE_MULTI_LINE,
                (1, 26),
            ),
            reject_start(
                "@media screen and (color),projection and (color)\r\n, print {}",
                Some("@media screen and (color)\r\n,projection and (color)\r\n, print {}"),
                EXPECTED_BEFORE_MULTI_LINE,
                (1, 26),
            ),
            reject_start(
                "@media screen and (color),projection and (color)\n, print {\n}",
                Some("@media screen and (color)\n,projection and (color)\n, print {\n}"),
                EXPECTED_BEFORE_MULTI_LINE,
                (1, 26),
            ),
            reject_start(
                "@media a (a,[b)\n,b {}",
                None,
                EXPECTED_BEFORE_MULTI_LINE,
                (1, 12),
            ),
        ];
        Tester::new(NAME, json!(["always-multi-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_never_multi_line() {
        let pass = [
            "@media a,b\\ ,(c\n) {}",
            "@media screen and (color),\nprojection and (color) {}",
            "@mEdIa screen and (color),\nprojection and (color) {}",
            "@MEDIA screen and (color),\nprojection and (color) {}",
            "@media screen and (color),\nprojection and (color) {\n}",
            "@media screen and (color),\r\nprojection and (color) {\r\n}",
            "@media screen and (color) ,projection and (color) {}",
            "@media screen and (color) ,projection and (color) {\n}",
            "@non-media screen and (color) ,projection and (color),\nprint {}",
            "@media-non screen and (color) ,projection and (color),\nprint {}",
        ];
        let fail = [
            reject_starts(
                "@media\n,a\n,b {}",
                Some("@media ,a,b {}"),
                &[
                    (REJECTED_BEFORE_MULTI_LINE, (2, 1)),
                    (REJECTED_BEFORE_MULTI_LINE, (3, 1)),
                ],
            ),
            reject_starts(
                "@media\n, url a (y\n,z)(b\"c)d\") { b { c: \"d\" } }",
                None,
                &[
                    (REJECTED_BEFORE_MULTI_LINE, (2, 1)),
                    (REJECTED_BEFORE_MULTI_LINE, (3, 1)),
                ],
            ),
            reject_start(
                "@media a,\nb\\\n,c {}",
                None,
                REJECTED_BEFORE_MULTI_LINE,
                (3, 1),
            ),
            reject_start(
                "@media screen and (color) ,projection and (color),\nprint {}",
                Some("@media screen and (color),projection and (color),\nprint {}"),
                REJECTED_BEFORE_MULTI_LINE,
                (1, 27),
            ),
            reject_start(
                "@mEdIa screen and (color) ,projection and (color),\nprint {}",
                Some("@mEdIa screen and (color),projection and (color),\nprint {}"),
                REJECTED_BEFORE_MULTI_LINE,
                (1, 27),
            ),
            reject_start(
                "@MEDIA screen and (color) ,projection and (color),\nprint {}",
                Some("@MEDIA screen and (color),projection and (color),\nprint {}"),
                REJECTED_BEFORE_MULTI_LINE,
                (1, 27),
            ),
            reject_start(
                "@media screen and (color) ,projection and (color),\nprint {\n}",
                Some("@media screen and (color),projection and (color),\nprint {\n}"),
                REJECTED_BEFORE_MULTI_LINE,
                (1, 27),
            ),
            reject_start(
                "@media screen and (color) ,projection and (color),\r\nprint {\r\n}",
                Some("@media screen and (color),projection and (color),\r\nprint {\r\n}"),
                REJECTED_BEFORE_MULTI_LINE,
                (1, 27),
            ),
            reject_start(
                "@media screen and (color)\n\t,projection and (color),\nprint {}",
                Some("@media screen and (color),projection and (color),\nprint {}"),
                REJECTED_BEFORE_MULTI_LINE,
                (2, 2),
            ),
        ];
        Tester::new(NAME, json!(["never-multi-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn less_always_inline_comment() {
        let pass = ["@media (min-width: 1px) // c\n,(max-width: 2px) { a { color: red; } }"];
        let fail = [
            reject_start(
                "@media (min-width: 1px), // a , b\n(max-width: 2px) { a { color: red; } }",
                Some("@media (min-width: 1px)\n, // a , b\n(max-width: 2px) { a { color: red; } }"),
                EXPECTED_BEFORE,
                (1, 24),
            ),
            reject_start(
                "@media (a) // c\r, (b) { d { e: f; } }",
                Some("@media (a) // c\r\n, (b) { d { e: f; } }"),
                EXPECTED_BEFORE,
                (1, 17),
            ),
        ];
        Tester::new(LESS_NAME, json!(["always"]), pass, fail)
            .with_custom_syntax("postcss-less")
            .with_fix(true)
            .test();
    }

    #[test]
    fn less_never_multi_line_inline_comment() {
        let pass: [&str; 0] = [];
        let fail = [reject_start(
            "@media (min-width: 1px) // c\n,(max-width: 2px) { a { color: red; } }",
            None,
            REJECTED_BEFORE_MULTI_LINE,
            (2, 1),
        )];
        Tester::new(LESS_NAME, json!(["never-multi-line"]), pass, fail)
            .with_custom_syntax("postcss-less")
            .with_fix(true)
            .test();
    }
}
