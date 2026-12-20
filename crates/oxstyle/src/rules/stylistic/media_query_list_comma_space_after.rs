//! `@stylistic/media-query-list-comma-space-after` - require a single space or disallow whitespace after media query list commas.
//!
//! Enforces one space (`"always"`, `"always-single-line"`) or no whitespace (`"never"`,
//! `"never-single-line"`) after the commas of `@media` query lists. Fixes replace only the
//! leading run of CSS whitespace, leaving characters PostCSS tokenizes as words (such as a
//! vertical tab) in place, and are withheld when they would reread an address token.

use serde_json::Value;

use super::common::{report_charset_warning, tree};
use super::media_query_list_comma_newline_after::{
    EditSpec, Problem, WsKind, check_after_violation, find_list_commas, list_lines, media_at_rules,
    report_problems, resolve_given, run_behind,
};
use crate::{context::LintContext, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Require a single space or disallow whitespace after the commas of media query lists.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/media-query-list-comma-space-after/README.md>
    ///
    /// ### What it does
    ///
    /// Enforces `"always"`, `"never"`, `"always-single-line"` or `"never-single-line"` after
    /// the commas of `@media` query lists. The `-single-line` options ask the list's
    /// lineness from the comma's own list, not from the at-rule's block. The fix replaces
    /// the whole CSS whitespace run after a comma with one space or nothing.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for `"always"`:
    /// ```css
    /// @media screen and (color),projection and (color) {}
    /// ```
    ///
    /// Examples of **correct** code for `"always"`:
    /// ```css
    /// @media screen and (color), projection and (color) {}
    /// ```
    "@stylistic/media-query-list-comma-space-after", style, fix = fix;
    #[derive(Debug, Clone, Copy)]
    pub struct StylisticMediaQueryListCommaSpaceAfter {
        /// The primary option: `"always"`, `"never"`, `"always-single-line"` or
        /// `"never-single-line"`.
        expectation: &'static str,
    }
}

impl CssRule for StylisticMediaQueryListCommaSpaceAfter {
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
                if !check_after_violation(
                    WsKind::Space,
                    self.expectation,
                    &analysis.run_string,
                    comma,
                    &line_check,
                    false,
                ) {
                    continue;
                }
                let text = match self.expectation {
                    "always" => "Expected single space after \",\"",
                    "never" => "Unexpected whitespace after \",\"",
                    "always-single-line" => {
                        "Expected single space after \",\" in a single-line list"
                    }
                    _ => "Unexpected whitespace after \",\" in a single-line list",
                };
                // Only tokenizer whitespace (` \t\n\r\f`) is part of the run; a vertical tab
                // or no-break space is a word character and stays where it stands.
                let run = run_behind(params, comma);
                let replacement = if self.expectation.starts_with("always") {
                    " "
                } else {
                    ""
                };
                let edit = Some(EditSpec {
                    start: comma + 1,
                    end: comma + 1 + run.len(),
                    text: replacement.to_owned(),
                });
                problems.push(Problem {
                    checked: comma,
                    comma,
                    abs_index: at_rule.params_start + comma,
                    text,
                    edit,
                    edge_fix: None,
                });
            }
            if problems.is_empty() {
                continue;
            }
            // `resolve_given` still runs the shared address guard, which refuses a write
            // that changes how a bare `url()` address is tokenized (for example gluing the
            // comma to the name or dropping whitespace behind its `(`).
            let given = resolve_given(params, &problems, &mut |_, _, _| true);
            report_problems(ctx, Self::NAME, &at_rule, &problems, &given);
        }
    }
}

crate::impl_rule_runner!(StylisticMediaQueryListCommaSpaceAfter, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::StylisticMediaQueryListCommaSpaceAfter;
    use crate::tester::{ExpectedWarning, FailCase, Tester, reject, reject_start};

    const NAME: &str = StylisticMediaQueryListCommaSpaceAfter::NAME;
    const EXPECTED_AFTER: &str = "Expected single space after \",\"";
    const REJECTED_AFTER: &str = "Unexpected whitespace after \",\"";
    const EXPECTED_AFTER_SINGLE_LINE: &str =
        "Expected single space after \",\" in a single-line list";
    const REJECTED_AFTER_SINGLE_LINE: &str =
        "Unexpected whitespace after \",\" in a single-line list";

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
            "@media screen and (color), projection and (color) {}",
            "@media screen and (color) , projection and (color) {}",
            "@media screen and (color)\n, projection and (color) {}",
            "@media screen and (color)\r\n, projection and (color) {}",
            "@non-media screen and (color),projection and (color) {}",
            "@media-non screen and (color),projection and (color) {}",
            "@media (min-width: url(http://x/y.png)), print { a { b: c; } }",
            "@media (min-width: url(x/a,b.png)) { a { b: c; } }",
            "@media (min-width: url(a\\)b,c)) { a { b: c; } }",
        ];
        let fail = [
            reject_start(
                "@media screen and (color),projection and (color) {}",
                Some("@media screen and (color), projection and (color) {}"),
                EXPECTED_AFTER,
                (1, 26),
            ),
            reject_start(
                "@media 2and(a,b) {}",
                Some("@media 2and(a, b) {}"),
                EXPECTED_AFTER,
                (1, 14),
            ),
            reject_start(
                "@mEdIa screen and (color),projection and (color) {}",
                Some("@mEdIa screen and (color), projection and (color) {}"),
                EXPECTED_AFTER,
                (1, 26),
            ),
            reject_start(
                "@MEDIA screen and (color),projection and (color) {}",
                Some("@MEDIA screen and (color), projection and (color) {}"),
                EXPECTED_AFTER,
                (1, 26),
            ),
            reject_start(
                "@media screen and (color),  projection and (color) {}",
                Some("@media screen and (color), projection and (color) {}"),
                EXPECTED_AFTER,
                (1, 26),
            ),
            reject_start(
                "@media screen and (color),\nprojection and (color) {}",
                Some("@media screen and (color), projection and (color) {}"),
                EXPECTED_AFTER,
                (1, 26),
            ),
            reject_start(
                "@media screen and (color),\r\nprojection and (color) {}",
                Some("@media screen and (color), projection and (color) {}"),
                EXPECTED_AFTER,
                (1, 26),
            ),
            reject_start(
                "@media screen and (color),\tprojection and (color) {}",
                Some("@media screen and (color), projection and (color) {}"),
                EXPECTED_AFTER,
                (1, 26),
            ),
            reject_start(
                "@media screen and (color),/*comment*/projection and (color) {}",
                Some("@media screen and (color), /*comment*/projection and (color) {}"),
                EXPECTED_AFTER,
                (1, 26),
            ),
            reject_starts(
                "@media tv,tv,tv,, print {}",
                Some("@media tv, tv, tv, , print {}"),
                &[
                    (EXPECTED_AFTER, (1, 10)),
                    (EXPECTED_AFTER, (1, 13)),
                    (EXPECTED_AFTER, (1, 16)),
                ],
            ),
            reject_start(
                "@media (min-width: url(http://x/y.png)),print { a { b: c; } }",
                Some("@media (min-width: url(http://x/y.png)), print { a { b: c; } }"),
                EXPECTED_AFTER,
                (1, 40),
            ),
            reject_start(
                "@media (a: \"b\\\\\"),print { a { b: c; } }",
                Some("@media (a: \"b\\\\\"), print { a { b: c; } }"),
                EXPECTED_AFTER,
                (1, 18),
            ),
            reject_start(
                "@media a,url(a(b)c) {}",
                Some("@media a, url(a(b)c) {}"),
                EXPECTED_AFTER,
                (1, 9),
            ),
            reject_start("@media (a,url(a(b)c:d)) {}", None, EXPECTED_AFTER, (1, 10)),
            reject_start(
                "@media (a: 1a(1,url(a(b)c:d))) {}",
                None,
                EXPECTED_AFTER,
                (1, 16),
            ),
        ];
        Tester::new(NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_never() {
        let pass = [
            "@import url(x.com?a=b, c=d)",
            "@media (max-width: 600px) {}",
            "@mEdIa (max-width: 600px) {}",
            "@MEDIA (max-width: 600px) {}",
            "@media screen and (color),projection and (color) {}",
            "@media screen and (color) ,projection and (color) {}",
            "@media screen and (color)\n,projection and (color) {}",
            "@media screen and (color)\r\n,projection and (color) {}",
            "@non-media screen and (color), projection and (color) {}",
            "@media-non screen and (color), projection and (color) {}",
        ];
        let fail = [
            reject_start(
                "@media url a (y,\nz)(b\"c)d\") {}",
                None,
                REJECTED_AFTER,
                (1, 16),
            ),
            reject_start(
                "@media screen and (color), projection and (color) {}",
                Some("@media screen and (color),projection and (color) {}"),
                REJECTED_AFTER,
                (1, 26),
            ),
            reject_start(
                "@mEdIa screen and (color), projection and (color) {}",
                Some("@mEdIa screen and (color),projection and (color) {}"),
                REJECTED_AFTER,
                (1, 26),
            ),
            reject_start(
                "@MEDIA screen and (color), projection and (color) {}",
                Some("@MEDIA screen and (color),projection and (color) {}"),
                REJECTED_AFTER,
                (1, 26),
            ),
            reject_start(
                "@media screen and (color),  projection and (color) {}",
                Some("@media screen and (color),projection and (color) {}"),
                REJECTED_AFTER,
                (1, 26),
            ),
            reject_start(
                "@media screen and (color),\nprojection and (color) {}",
                Some("@media screen and (color),projection and (color) {}"),
                REJECTED_AFTER,
                (1, 26),
            ),
            reject_start(
                "@media screen and (color),\r\nprojection and (color) {}",
                Some("@media screen and (color),projection and (color) {}"),
                REJECTED_AFTER,
                (1, 26),
            ),
            reject_start(
                "@media screen and (color),\tprojection and (color) {}",
                Some("@media screen and (color),projection and (color) {}"),
                REJECTED_AFTER,
                (1, 26),
            ),
            reject_start(
                "@media screen and (color), /*comment*/ projection and (color) {}",
                Some("@media screen and (color),/*comment*/ projection and (color) {}"),
                REJECTED_AFTER,
                (1, 26),
            ),
            reject_start("@media a, url(a\"b) {}", None, REJECTED_AFTER, (1, 9)),
        ];
        Tester::new(NAME, json!(["never"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_always_single_line() {
        let pass = [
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
                Some("@media screen and (color) , projection and (color) {}"),
                EXPECTED_AFTER_SINGLE_LINE,
                (1, 27),
            ),
            reject_start(
                "@mEdIa screen and (color) ,projection and (color) {}",
                Some("@mEdIa screen and (color) , projection and (color) {}"),
                EXPECTED_AFTER_SINGLE_LINE,
                (1, 27),
            ),
            reject_start(
                "@MEDIA screen and (color) ,projection and (color) {}",
                Some("@MEDIA screen and (color) , projection and (color) {}"),
                EXPECTED_AFTER_SINGLE_LINE,
                (1, 27),
            ),
            reject_start(
                "@media screen and (color) ,projection and (color) {\n}",
                Some("@media screen and (color) , projection and (color) {\n}"),
                EXPECTED_AFTER_SINGLE_LINE,
                (1, 27),
            ),
            reject_start(
                "@media screen and (color) ,projection and (color) {\r\n}",
                Some("@media screen and (color) , projection and (color) {\r\n}"),
                EXPECTED_AFTER_SINGLE_LINE,
                (1, 27),
            ),
        ];
        Tester::new(NAME, json!(["always-single-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_never_single_line() {
        let pass = [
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
                Some("@media screen and (color),projection and (color) {}"),
                REJECTED_AFTER_SINGLE_LINE,
                (1, 26),
            ),
            reject_start(
                "@mEdIa screen and (color), projection and (color) {}",
                Some("@mEdIa screen and (color),projection and (color) {}"),
                REJECTED_AFTER_SINGLE_LINE,
                (1, 26),
            ),
            reject_start(
                "@MEDIA screen and (color), projection and (color) {}",
                Some("@MEDIA screen and (color),projection and (color) {}"),
                REJECTED_AFTER_SINGLE_LINE,
                (1, 26),
            ),
            reject_start(
                "@media screen and (color), projection and (color) {\n}",
                Some("@media screen and (color),projection and (color) {\n}"),
                REJECTED_AFTER_SINGLE_LINE,
                (1, 26),
            ),
            reject_start(
                "@media screen and (color), projection and (color) {\r\n}",
                Some("@media screen and (color),projection and (color) {\r\n}"),
                REJECTED_AFTER_SINGLE_LINE,
                (1, 26),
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
            "@media a,\u{b}b {}",
            Some("@media a, \u{b}b {}"),
            EXPECTED_AFTER,
            (1, 9, 1, 10),
        )];
        Tester::new(NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_never_vertical_tab() {
        let pass: [&str; 0] = [];
        let fail = [reject(
            "@media a, \u{b}b {}",
            Some("@media a,\u{b}b {}"),
            REJECTED_AFTER,
            (1, 9, 1, 10),
        )];
        Tester::new(NAME, json!(["never"]), pass, fail)
            .with_fix(true)
            .test();
    }
}
