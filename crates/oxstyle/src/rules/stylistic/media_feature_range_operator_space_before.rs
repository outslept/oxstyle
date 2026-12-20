//! `@stylistic/media-feature-range-operator-space-before` - require a single space
//! before media range operators.
//!
//! Recognizes `>=`, `<=`, `>`, `<` and `=` outside function arguments (with two-character
//! operators matched first). The whitespace check reads the escape-masked copy so an
//! escaped space is part of the adjacent word. Warnings point at the character before the
//! operator, and fixes are refused when the write would change the character escaped by
//! an odd trailing backslash.

use serde_json::Value;

use super::common::{
    Expectation, Whitespace, point, report_charset_warning, tree, whitespace_before_violates,
};
use super::media_feature_colon_space_after::{
    edit_keeps_escaped_character, excluded_function_spans, media_operators, media_rules,
    search_copy, whitespace_run_start,
};
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Require a single space or disallow whitespace before media range operators.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/media-feature-range-operator-space-before/README.md>
    ///
    /// ### What it does
    ///
    /// Enforces `"always"` (a single space before the operator) or `"never"` (no whitespace
    /// before it) for `>=`, `<=`, `>`, `<` and `=` in `@media` params. Operators inside
    /// function arguments are ignored.
    ///
    /// ### Why is this bad?
    ///
    /// Consistent spacing around range operators makes media queries easier to read.
    /// Auto-fix rewrites the trailing CSS whitespace run before the operator unless that
    /// write would change the character escaped by a trailing backslash.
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
    /// @media (width <600px) {}
    /// ```
    ///
    /// Examples of **incorrect** code for `"never"`:
    /// ```css
    /// @media (width < 600px) {}
    /// ```
    ///
    /// Examples of **correct** code for `"never"`:
    /// ```css
    /// @media (width< 600px) {}
    /// ```
    "@stylistic/media-feature-range-operator-space-before", style, fix = fix;
    #[derive(Debug, Clone)]
    pub struct StylisticMediaFeatureRangeOperatorSpaceBefore {
        /// `true` for `"always"`, `false` for `"never"`.
        always: bool,
    }
}

impl CssRule for StylisticMediaFeatureRangeOperatorSpaceBefore {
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
            // The before side reads whitespace from the escape-masked copy, matching
            // upstream's whitespaceChecker source.
            let (search, run) = search_copy(rule.params, ctx.syntax);
            let excluded = excluded_function_spans(&search);
            let operators = media_operators(&search, &excluded);
            for (start, _len) in operators {
                let expectation = if self.always {
                    Expectation::Always
                } else {
                    Expectation::Never
                };
                if !whitespace_before_violates(
                    Whitespace::Space,
                    expectation,
                    &run,
                    start,
                    None,
                    false,
                    false,
                    None,
                ) {
                    continue;
                }
                let message = if self.always {
                    "Expected single space before range operator"
                } else {
                    "Unexpected whitespace before range operator"
                };
                // Upstream reports one byte before the operator.
                let problem_index = (rule.offset + start).saturating_sub(1);
                let run_start = whitespace_run_start(&run, start);
                let written = if self.always { " " } else { "" };
                // Refuse to write behind an odd trailing backslash when the first escaped
                // character would change.
                let fixable = edit_keeps_escaped_character(rule.params, run_start, start, written);
                let fix = if fixable {
                    Some(Fix::single(
                        super::common::span(rule.offset + run_start, rule.offset + start),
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

crate::impl_rule_runner!(StylisticMediaFeatureRangeOperatorSpaceBefore, run_once);

// Ported from the upstream stylelint-stylistic testRule suites.
#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::StylisticMediaFeatureRangeOperatorSpaceBefore;
    use crate::tester::{ExpectedWarning, FailCase, Tester, reject, reject_start};

    const NAME: &str = StylisticMediaFeatureRangeOperatorSpaceBefore::NAME;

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
            "@media (width = 600px) {}",
            "@mEdIa (width = 600px) {}",
            "@MEDIA (width = 600px) {}",
            "@media (width >600px) {}",
            "@media (width >= 600px) and (width <= 3em) {}",
            "@media /*(width>=600px) and*/ (width <= 3em) {}",
            "@media (width >= 600px) /*and (width<=3em)*/ {}",
            "@media (width >= /*>*/ 600px) {}",
            "@media (width >= 1px) and (height >= url(a>=b)) { a { b: c; } }",
            "@media (url(http://x) >= 1px) { a { b: c; } }",
        ];
        let fail = [
            reject_start(
                "@media (a\\\n>b) {}",
                None,
                "Expected single space before range operator",
                (1, 11),
            ),
            reject_start(
                "@media (a\\ >b) {}",
                Some("@media (a\\  >b) {}"),
                "Expected single space before range operator",
                (1, 11),
            ),
            reject_start(
                "@media (width< 600px) {}",
                Some("@media (width < 600px) {}"),
                "Expected single space before range operator",
                (1, 13),
            ),
            reject_start(
                "@mEdIa (width< 600px) {}",
                Some("@mEdIa (width < 600px) {}"),
                "Expected single space before range operator",
                (1, 13),
            ),
            reject_start(
                "@MEDIA (width< 600px) {}",
                Some("@MEDIA (width < 600px) {}"),
                "Expected single space before range operator",
                (1, 13),
            ),
            reject_start(
                "@media (width  <= 600px) {}",
                Some("@media (width <= 600px) {}"),
                "Expected single space before range operator",
                (1, 15),
            ),
            reject_start(
                "@media (width\t= 600px) {}",
                Some("@media (width = 600px) {}"),
                "Expected single space before range operator",
                (1, 14),
            ),
            reject_start(
                "@media (width\n> 600px) {}",
                Some("@media (width > 600px) {}"),
                "Expected single space before range operator",
                (1, 14),
            ),
            reject_start(
                "@media (width\r\n> 600px) {}",
                Some("@media (width > 600px) {}"),
                "Expected single space before range operator",
                (1, 15),
            ),
            reject_start(
                "@media (width>= 600px) and (width < 3em) {}",
                Some("@media (width >= 600px) and (width < 3em) {}"),
                "Expected single space before range operator",
                (1, 13),
            ),
            reject_start(
                "@media (width > 600px) and (width= 3em) {}",
                Some("@media (width > 600px) and (width = 3em) {}"),
                "Expected single space before range operator",
                (1, 33),
            ),
            reject_starts(
                "@media (width> 600px) and (width= 3em) {}",
                Some("@media (width > 600px) and (width = 3em) {}"),
                vec![
                    ("Expected single space before range operator", (1, 13)),
                    ("Expected single space before range operator", (1, 32)),
                ],
            ),
            reject_start(
                "@media (width/**/< 600px) {}",
                Some("@media (width/**/ < 600px) {}"),
                "Expected single space before range operator",
                (1, 17),
            ),
            reject_start(
                "@media (url(http://x)>=1px) { a { b: c; } }",
                Some("@media (url(http://x) >=1px) { a { b: c; } }"),
                "Expected single space before range operator",
                (1, 21),
            ),
            reject_start(
                "@media (a//b>=1px) { c { d: e; } }",
                Some("@media (a//b >=1px) { c { d: e; } }"),
                "Expected single space before range operator",
                (1, 12),
            ),
            reject_starts(
                "@media ,a<>=b screen<screen { a { b: c; } }",
                Some("@media ,a < >=b screen <screen { a { b: c; } }"),
                vec![
                    ("Expected single space before range operator", (1, 9)),
                    ("Expected single space before range operator", (1, 10)),
                    ("Expected single space before range operator", (1, 20)),
                ],
            ),
            reject_starts(
                "@media (a<<b) { c { d: e; } }",
                Some("@media (a < <b) { c { d: e; } }"),
                vec![
                    ("Expected single space before range operator", (1, 9)),
                    ("Expected single space before range operator", (1, 10)),
                ],
            ),
        ];
        let mut tester = Tester::new(NAME, json!(["always"]), pass, &fail);
        tester = tester.with_fix(true);
        tester.test();
    }

    #[test]
    fn stylelint_never() {
        let pass = [
            "@media (a\\ >b) {}",
            "@media (width= 600px) {}",
            "@mEdIa (width= 600px) {}",
            "@MEDIA (width= 600px) {}",
            "@media (width>600px) {}",
            "@media (width>= 600px) and (width<= 3em) {}",
            "@media /*(width >= 600px) and*/ (width<= 3em) {}",
            "@media (width>= 600px) /*and (width <= 3em)*/ {}",
            "@media (width>= /* > */ 600px) {}",
        ];
        let fail = [
            reject_start(
                "@media (a\\\n>b) {}",
                None,
                "Unexpected whitespace before range operator",
                (1, 11),
            ),
            reject_start(
                "@media (width < 600px) {}",
                Some("@media (width< 600px) {}"),
                "Unexpected whitespace before range operator",
                (1, 14),
            ),
            reject_start(
                "@mEdIa (width < 600px) {}",
                Some("@mEdIa (width< 600px) {}"),
                "Unexpected whitespace before range operator",
                (1, 14),
            ),
            reject_start(
                "@MEDIA (width < 600px) {}",
                Some("@MEDIA (width< 600px) {}"),
                "Unexpected whitespace before range operator",
                (1, 14),
            ),
            reject_start(
                "@media (width  <= 600px) {}",
                Some("@media (width<= 600px) {}"),
                "Unexpected whitespace before range operator",
                (1, 15),
            ),
            reject_start(
                "@media (width\t= 600px) {}",
                Some("@media (width= 600px) {}"),
                "Unexpected whitespace before range operator",
                (1, 14),
            ),
            reject_start(
                "@media (width\n> 600px) {}",
                Some("@media (width> 600px) {}"),
                "Unexpected whitespace before range operator",
                (1, 14),
            ),
            reject_start(
                "@media (width\r\n> 600px) {}",
                Some("@media (width> 600px) {}"),
                "Unexpected whitespace before range operator",
                (1, 15),
            ),
            reject_start(
                "@media (width>= 600px) and (width < 3em) {}",
                Some("@media (width>= 600px) and (width< 3em) {}"),
                "Unexpected whitespace before range operator",
                (1, 34),
            ),
            reject_start(
                "@media (width > 600px) and (width= 3em) {}",
                Some("@media (width> 600px) and (width= 3em) {}"),
                "Unexpected whitespace before range operator",
                (1, 14),
            ),
            reject_starts(
                "@media (width >= 600px) and (width < 3em) {}",
                Some("@media (width>= 600px) and (width< 3em) {}"),
                vec![
                    ("Unexpected whitespace before range operator", (1, 14)),
                    ("Unexpected whitespace before range operator", (1, 35)),
                ],
            ),
            reject_start(
                "@media (width /**/ = 600px) {}",
                Some("@media (width /**/= 600px) {}"),
                "Unexpected whitespace before range operator",
                (1, 19),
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
            "@media (a\u{b}>= 10px) {}",
            Some("@media (a\u{b} >= 10px) {}"),
            "Expected single space before range operator",
            (1, 10, 1, 11),
        )];
        let mut tester = Tester::new(NAME, json!(["always"]), pass, &fail);
        tester = tester.with_fix(true);
        tester.test();
    }

    #[test]
    fn stylelint_never_vertical_tab() {
        let pass: [&str; 0] = [];
        let fail = [reject(
            "@media (a\u{b} >= 10px) {}",
            Some("@media (a\u{b}>= 10px) {}"),
            "Unexpected whitespace before range operator",
            (1, 11, 1, 12),
        )];
        let mut tester = Tester::new(NAME, json!(["never"]), pass, &fail);
        tester = tester.with_fix(true);
        tester.test();
    }
}
