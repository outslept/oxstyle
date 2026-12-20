//! `@stylistic/media-feature-range-operator-space-after` - require a single space
//! after media range operators.
//!
//! Recognizes `>=`, `<=`, `>`, `<` and `=` outside function arguments (with two-character
//! operators matched first). Warnings point at the character after the operator, matching
//! stylelint-stylistic. Fixes rewrite the leading CSS whitespace run after it and are
//! refused when writing there would change how a following bare `url(...)` is tokenized.

use serde_json::Value;

use super::common::{
    Expectation, Whitespace, point, report_charset_warning, tree, whitespace_after_violates,
};
use super::media_feature_colon_space_after::{
    excluded_function_spans, media_operators, media_rules, search_copy, url_rereads_guard,
    whitespace_run_end,
};
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Require a single space or disallow whitespace after media range operators.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/media-feature-range-operator-space-after/README.md>
    ///
    /// ### What it does
    ///
    /// Enforces `"always"` (a single space after the operator) or `"never"` (no whitespace
    /// after it) for `>=`, `<=`, `>`, `<` and `=` in `@media` params. Operators inside
    /// function arguments such as `url(a>=b)` are ignored.
    ///
    /// ### Why is this bad?
    ///
    /// Consistent spacing around range operators makes media queries easier to read.
    /// Auto-fix rewrites the leading CSS whitespace run after the operator unless that
    /// write would switch how a following bare `url(...)` address is tokenized.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for `"always"`:
    /// ```css
    /// @media (width<600px) {}
    /// ```
    ///
    /// Examples of **correct** code for `"always"`:
    /// ```css
    /// @media (width< 600px) {}
    /// ```
    ///
    /// Examples of **incorrect** code for `"never"`:
    /// ```css
    /// @media (width < 600px) {}
    /// ```
    ///
    /// Examples of **correct** code for `"never"`:
    /// ```css
    /// @media (width <600px) {}
    /// ```
    "@stylistic/media-feature-range-operator-space-after", style, fix = fix;
    #[derive(Debug, Clone)]
    pub struct StylisticMediaFeatureRangeOperatorSpaceAfter {
        /// `true` for `"always"`, `false` for `"never"`.
        always: bool,
    }
}

impl CssRule for StylisticMediaFeatureRangeOperatorSpaceAfter {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let always = match primary?.as_str()? {
            "always" => true,
            "never" => false,
            // Other primaries are invalid options for this rule.
            _ => return None,
        };
        Some(Self { always })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        report_charset_warning(ctx, Self::NAME);
        let tree = tree(ctx);
        let rules = media_rules(&tree, ctx.syntax);
        for rule in rules {
            // Operators are found on the search copy; upstream's after side checks
            // whitespace on the original params, not the escape-masked copy.
            let (search, _run) = search_copy(rule.params, ctx.syntax);
            let excluded = excluded_function_spans(&search);
            let operators = media_operators(&search, &excluded);
            for (start, len) in operators {
                let end_index = start + len - 1;
                let expectation = if self.always {
                    Expectation::Always
                } else {
                    Expectation::Never
                };
                if !whitespace_after_violates(
                    Whitespace::Space,
                    expectation,
                    rule.params,
                    end_index,
                    None,
                    false,
                ) {
                    continue;
                }
                let message = if self.always {
                    "Expected single space after range operator"
                } else {
                    "Unexpected whitespace after range operator"
                };
                // Upstream reports the character after the operator, not the operator.
                let problem_index = rule.offset + end_index + 1;
                let run_end = whitespace_run_end(rule.params, end_index + 1);
                let written = if self.always { " " } else { "" };
                // Refuse a write that changes whether a following `url(...)` is read as
                // one address token.
                let fixable = !url_rereads_guard(rule.params, run_end);
                let fix = if fixable {
                    Some(Fix::single(
                        super::common::span(rule.offset + end_index + 1, rule.offset + run_end),
                        written,
                    ))
                } else {
                    None
                };
                ctx.report_with_fix(Self::NAME, point(problem_index), message, fix);
            }
        }
    }
}

crate::impl_rule_runner!(StylisticMediaFeatureRangeOperatorSpaceAfter, run_once);

// Ported from the upstream stylelint-stylistic testRule suites.
#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::StylisticMediaFeatureRangeOperatorSpaceAfter;
    use crate::tester::{ExpectedWarning, FailCase, Tester, reject, reject_start};

    const NAME: &str = StylisticMediaFeatureRangeOperatorSpaceAfter::NAME;

    fn reject_starts<'a, M: Into<String>>(
        code: &'a str,
        fixed: impl Into<Option<&'a str>>,
        warnings: Vec<(M, (usize, usize))>,
    ) -> FailCase<'a> {
        let fixed = fixed.into();
        let unfixable = fixed.is_none() || fixed == Some(code);
        let fixed = if fixed == Some(code) { None } else { fixed };
        FailCase {
            code,
            fixed,
            unfixable,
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

    #[test]
    fn stylelint_always() {
        let pass = [
            "@media (width= 600px) {}",
            "@mEdIa (width= 600px) {}",
            "@MEDIA (width= 600px) {}",
            "@media (width > 600px) {}",
            "@media (width>= 600px) and (width<= 3em) {}",
            "@media /*(width>=600px) and*/ (width <= 3em) {}",
            "@media (width >= 600px) /*and (width<3em)*/ {}",
            "@media (width >= /*>*/ 600px) {}",
            "@media (width >= 1px) and (height >= url(a>=b)) { a { b: c; } }",
            "@media (url(http://x) >= 1px) { a { b: c; } }",
        ];
        let fail = [
            reject_start(
                "@media (width<600px) {}",
                Some("@media (width< 600px) {}"),
                "Expected single space after range operator",
                (1, 15),
            ),
            reject_start(
                "@media 2-(width>=1px) {}",
                Some("@media 2-(width>= 1px) {}"),
                "Expected single space after range operator",
                (1, 18),
            ),
            reject_start(
                "@mEdIa (width<600px) {}",
                Some("@mEdIa (width< 600px) {}"),
                "Expected single space after range operator",
                (1, 15),
            ),
            reject_start(
                "@MEDIA (width<600px) {}",
                Some("@MEDIA (width< 600px) {}"),
                "Expected single space after range operator",
                (1, 15),
            ),
            reject_start(
                "@media (width<=  600px) {}",
                Some("@media (width<= 600px) {}"),
                "Expected single space after range operator",
                (1, 16),
            ),
            reject_start(
                "@media (width=\t600px) {}",
                Some("@media (width= 600px) {}"),
                "Expected single space after range operator",
                (1, 15),
            ),
            reject_start(
                "@media (width>\n600px) {}",
                Some("@media (width> 600px) {}"),
                "Expected single space after range operator",
                (1, 15),
            ),
            reject_start(
                "@media (width>\r\n600px) {}",
                Some("@media (width> 600px) {}"),
                "Expected single space after range operator",
                (1, 15),
            ),
            reject_start(
                "@media (width>=600px) and (width< 3em) {}",
                Some("@media (width>= 600px) and (width< 3em) {}"),
                "Expected single space after range operator",
                (1, 16),
            ),
            reject_start(
                "@media (width> 600px) and (width=3em) {}",
                Some("@media (width> 600px) and (width= 3em) {}"),
                "Expected single space after range operator",
                (1, 34),
            ),
            reject_starts(
                "@media (width>=600px) and (width<3em) {}",
                Some("@media (width>= 600px) and (width< 3em) {}"),
                vec![
                    ("Expected single space after range operator", (1, 16)),
                    ("Expected single space after range operator", (1, 34)),
                ],
            ),
            reject_start(
                "@media (width</**/600px) {}",
                Some("@media (width< /**/600px) {}"),
                "Expected single space after range operator",
                (1, 15),
            ),
            reject_start(
                "@media (url(http://x) >=1px) { a { b: c; } }",
                Some("@media (url(http://x) >= 1px) { a { b: c; } }"),
                "Expected single space after range operator",
                (1, 25),
            ),
            reject_starts(
                "@media ,a<>=b screen<screen { a { b: c; } }",
                Some("@media ,a< >= b screen< screen { a { b: c; } }"),
                vec![
                    ("Expected single space after range operator", (1, 11)),
                    ("Expected single space after range operator", (1, 13)),
                    ("Expected single space after range operator", (1, 22)),
                ],
            ),
            reject_starts(
                "@media (a<<b) { c { d: e; } }",
                Some("@media (a< < b) { c { d: e; } }"),
                vec![
                    ("Expected single space after range operator", (1, 11)),
                    ("Expected single space after range operator", (1, 12)),
                ],
            ),
            reject_start(
                "@media (width>=url(a(b)c)) { a { b: c; } }",
                Some("@media (width>= url(a(b)c)) { a { b: c; } }"),
                "Expected single space after range operator",
                (1, 16),
            ),
            reject_start(
                "@media (a: -(1 >=url(a(b)c:d))) {}",
                None,
                "Expected single space after range operator",
                (1, 18),
            ),
            reject_start(
                "@media (width>=  url(a.png)) { a { b: c; } }",
                Some("@media (width>= url(a.png)) { a { b: c; } }"),
                "Expected single space after range operator",
                (1, 16),
            ),
            reject_start(
                "@media (width>=url(a.png)) { a { b: c; } }",
                Some("@media (width>= url(a.png)) { a { b: c; } }"),
                "Expected single space after range operator",
                (1, 16),
            ),
        ];
        let mut tester = Tester::new(NAME, json!(["always"]), pass, &fail);
        tester = tester.with_fix(true);
        tester.test();
    }

    #[test]
    fn stylelint_never() {
        let pass = [
            "@media (width =600px) {}",
            "@mEdIa (width =600px) {}",
            "@MEDIA (width =600px) {}",
            "@media (width>600px) {}",
            "@media (width >=600px) and (width <=3em) {}",
            "@media /*(width >= 600px) and*/ (width<=3em) {}",
            "@media (width>=600px) /*and (width < 3em)*/ {}",
            "@media (width>=/* > */ 600px) {}",
        ];
        let fail = [
            reject_start(
                "@media (width < 600px) {}",
                Some("@media (width <600px) {}"),
                "Unexpected whitespace after range operator",
                (1, 16),
            ),
            reject_start(
                "@mEdIa (width < 600px) {}",
                Some("@mEdIa (width <600px) {}"),
                "Unexpected whitespace after range operator",
                (1, 16),
            ),
            reject_start(
                "@MEDIA (width < 600px) {}",
                Some("@MEDIA (width <600px) {}"),
                "Unexpected whitespace after range operator",
                (1, 16),
            ),
            reject_start(
                "@media (width <=  600px) {}",
                Some("@media (width <=600px) {}"),
                "Unexpected whitespace after range operator",
                (1, 17),
            ),
            reject_start(
                "@media (width =\t600px) {}",
                Some("@media (width =600px) {}"),
                "Unexpected whitespace after range operator",
                (1, 16),
            ),
            reject_start(
                "@media (width >\n600px) {}",
                Some("@media (width >600px) {}"),
                "Unexpected whitespace after range operator",
                (1, 16),
            ),
            reject_start(
                "@media (width >\r\n600px) {}",
                Some("@media (width >600px) {}"),
                "Unexpected whitespace after range operator",
                (1, 16),
            ),
            reject_start(
                "@media (width >= 600px) and (width <3em) {}",
                Some("@media (width >=600px) and (width <3em) {}"),
                "Unexpected whitespace after range operator",
                (1, 17),
            ),
            reject_start(
                "@media (width >600px) and (width = 3em) {}",
                Some("@media (width >600px) and (width =3em) {}"),
                "Unexpected whitespace after range operator",
                (1, 35),
            ),
            reject_starts(
                "@media (width >= 600px) and (width < 3em) {}",
                Some("@media (width >=600px) and (width <3em) {}"),
                vec![
                    ("Unexpected whitespace after range operator", (1, 17)),
                    ("Unexpected whitespace after range operator", (1, 37)),
                ],
            ),
            reject_start(
                "@media (width = /**/ 600px) {}",
                Some("@media (width =/**/ 600px) {}"),
                "Unexpected whitespace after range operator",
                (1, 16),
            ),
            reject_start(
                "@media (width>= url(a\"b)) { a { b: c; } }",
                None,
                "Unexpected whitespace after range operator",
                (1, 16),
            ),
            reject_start(
                "@media a= url(a\"b) { a { b: c; } }",
                None,
                "Unexpected whitespace after range operator",
                (1, 10),
            ),
            reject_start(
                "@media (width>= url(a.png)) { a { b: c; } }",
                Some("@media (width>=url(a.png)) { a { b: c; } }"),
                "Unexpected whitespace after range operator",
                (1, 16),
            ),
        ];
        let mut tester = Tester::new(NAME, json!(["never"]), pass, &fail);
        tester = tester.with_fix(true);
        tester.test();
    }

    #[test]
    fn stylelint_always_vertical_tab() {
        let pass: [&str; 0] = [];
        let fail = [reject(
            "@media (a >=\u{b}10px) {}",
            Some("@media (a >= \u{b}10px) {}"),
            "Expected single space after range operator",
            (1, 13, 1, 14),
        )];
        let mut tester = Tester::new(NAME, json!(["always"]), pass, &fail);
        tester = tester.with_fix(true);
        tester.test();
    }

    #[test]
    fn stylelint_never_vertical_tab() {
        let pass: [&str; 0] = [];
        let fail = [reject(
            "@media (a >= \u{b}10px) {}",
            Some("@media (a >=\u{b}10px) {}"),
            "Unexpected whitespace after range operator",
            (1, 13, 1, 14),
        )];
        let mut tester = Tester::new(NAME, json!(["never"]), pass, &fail);
        tester = tester.with_fix(true);
        tester.test();
    }
}
