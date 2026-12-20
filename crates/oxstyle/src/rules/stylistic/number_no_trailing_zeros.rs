//! `@stylistic/number-no-trailing-zeros` - disallow trailing zeros in numbers.
//!
//! Checks declaration values and at-rule parameters (skipping `@import` paths) with the same
//! `postcss-value-parser`-like word scanner as [`super::number_leading_zero`]. The first
//! fraction ending in zeros in each word is reported at the first trailing zero; a fraction
//! made only of zeros also takes its decimal point with it on autofix.

use oxc_css_parser::Span;
use serde_json::Value;

use super::common::{NodeKind, point, report_charset_warning, span, tree};
use super::number_leading_zero::{find_fraction_with_trailing_zeros, number_words};
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Disallow trailing zeros in numbers.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/number-no-trailing-zeros/README.md>
    ///
    /// ### What it does
    ///
    /// Rejects fractions whose last digits are zeros in declaration values and at-rule
    /// parameters. Comments, strings and bare `url()` addresses are ignored; autofix removes
    /// the trailing zero run (and the decimal point when no other fractional digits remain).
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a { padding: 1.0px; }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a { padding: 1px; }
    /// ```
    "@stylistic/number-no-trailing-zeros", style, fix = fix;
    #[derive(Debug, Clone, Copy)]
    pub struct StylisticNumberNoTrailingZeros {}
}

impl CssRule for StylisticNumberNoTrailingZeros {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        if primary?.as_bool()? {
            Some(Self {})
        } else {
            None
        }
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        report_charset_warning(ctx, Self::NAME);
        let tree = tree(ctx);
        let syntax = ctx.syntax;
        let mut jobs: Vec<(Span, String)> = Vec::new();
        for node in tree.nodes.iter().skip(1) {
            match node.kind {
                NodeKind::AtRule {
                    name, params_span, ..
                } => {
                    // `@import` paths hold dots/digits that are file names, not numbers.
                    if name.eq_ignore_ascii_case("import") {
                        continue;
                    }
                    if params_span.end > params_span.start {
                        let text = tree
                            .source
                            .get(params_span.start as usize..params_span.end as usize)
                            .unwrap_or("");
                        jobs.push((params_span, text.to_owned()));
                    }
                }
                NodeKind::Declaration { value_span, .. } if value_span.end > value_span.start => {
                    let text = tree
                        .source
                        .get(value_span.start as usize..value_span.end as usize)
                        .unwrap_or("");
                    jobs.push((value_span, text.to_owned()));
                }
                _ => {}
            }
        }
        for (node_span, text) in jobs {
            let base = node_span.start as usize;
            let words = number_words(&text, syntax);
            for (wstart, wend) in words {
                let word = &text[wstart..wend];
                if !word.contains('.') {
                    continue;
                }
                let Some((digits_start, group1_len, zeros_len)) =
                    find_fraction_with_trailing_zeros(word)
                else {
                    continue;
                };
                let dot_pos = digits_start - 1;
                let zeros_start = digits_start + group1_len;
                let index = wstart + zeros_start;
                // The fix removes the trailing zero run; when no non-zero fractional digit
                // precedes it, the decimal point goes too (`1.0` -> `1`).
                let start_abs = base
                    + if group1_len > 0 {
                        index
                    } else {
                        wstart + dot_pos
                    };
                let end_abs = base + index + zeros_len;
                ctx.report_with_fix(
                    Self::NAME,
                    point(base + index),
                    "Unexpected trailing zero(s)",
                    Fix::delete(span(start_abs, end_abs)),
                );
            }
        }
    }
}

crate::impl_rule_runner!(StylisticNumberNoTrailingZeros, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::StylisticNumberNoTrailingZeros;
    use crate::tester::{ExpectedWarning, FailCase, Tester, reject_start};

    const NAME: &str = StylisticNumberNoTrailingZeros::NAME;
    const SCSS_NAME: &str = "@stylistic/scss/number-no-trailing-zeros";
    const LESS_NAME: &str = "@stylistic/less/number-no-trailing-zeros";
    const REJECTED: &str = "Unexpected trailing zero(s)";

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
    fn stylelint_true() {
        let pass = [
            "a { padding: 1px; }",
            "a { padding: 10px; }",
            "a { padding: 10.01px; }",
            "a { padding: 10px 1px 1.05px 3.00003em; }",
            "a { padding: 0.01px; }",
            "a { padding: .01px; }",
            "@media (min-width: 100px) {}",
            "@import \"0.10.css\";",
            "@iMpOrT \"0.10.css\";",
            "@IMPORT \"0.10.css\";",
            "@import url(0.10.css);",
            "a { background: url(data:image/svg+xml;...1.0); }",
            "a { background: uRl(data:image/svg+xml;...1.0); }",
            "a { background: URL(data:image/svg+xml;...1.0); }",
            "a { margin: 0.5em /* 1.600em */ 0.7em; }",
            "a::before { content: \".90em\"; }",
            "a { my-string: \"1.00\"; }",
        ];
        let fail = [
            reject_start(
                "a { b: url(\"x\", f(1.50)); }",
                Some("a { b: url(\"x\", f(1.5)); }"),
                REJECTED,
                (1, 22),
            ),
            reject_start(
                "a { padding: 1.0px; }",
                Some("a { padding: 1px; }"),
                REJECTED,
                (1, 16),
            ),
            reject_start(
                "a { padding: 1.000px; }",
                Some("a { padding: 1px; }"),
                REJECTED,
                (1, 16),
            ),
            reject_start(
                "a { padding: 10.0px; }",
                Some("a { padding: 10px; }"),
                REJECTED,
                (1, 17),
            ),
            reject_start(
                "a { padding: 10.010px; }",
                Some("a { padding: 10.01px; }"),
                REJECTED,
                (1, 19),
            ),
            reject_start(
                "a { padding: 0.010px; }",
                Some("a { padding: 0.01px; }"),
                REJECTED,
                (1, 18),
            ),
            reject_start(
                "a { padding: .010px; }",
                Some("a { padding: .01px; }"),
                REJECTED,
                (1, 17),
            ),
            reject_start(
                "a { transform: translate(2px, 0.40px); }",
                Some("a { transform: translate(2px, 0.4px); }"),
                REJECTED,
                (1, 34),
            ),
            reject_starts(
                "a { transform: translate(2.0px, 0.40px); }",
                Some("a { transform: translate(2px, 0.4px); }"),
                &[(REJECTED, (1, 28)), (REJECTED, (1, 36))],
            ),
            reject_start(
                "a { padding: 10px 1px 10.010px 3.00003em; }",
                Some("a { padding: 10px 1px 10.01px 3.00003em; }"),
                REJECTED,
                (1, 28),
            ),
            reject_start(
                "a { padding: 10px 1px 10.01px 3.000030em; }",
                Some("a { padding: 10px 1px 10.01px 3.00003em; }"),
                REJECTED,
                (1, 38),
            ),
            reject_starts(
                "a { padding: 10px 1px 10.010px 3.000030em; }",
                Some("a { padding: 10px 1px 10.01px 3.00003em; }"),
                &[(REJECTED, (1, 28)), (REJECTED, (1, 39))],
            ),
            reject_start(
                "@media (min-width: 100.0px) {}",
                Some("@media (min-width: 100px) {}"),
                REJECTED,
                (1, 24),
            ),
            reject_start(
                "a { b: 1px /* c */ 0.50em; }",
                Some("a { b: 1px /* c */ 0.5em; }"),
                REJECTED,
                (1, 23),
            ),
            reject_starts(
                "a { b: 1.50px /* c */ 2.50em 3.50rem; }",
                Some("a { b: 1.5px /* c */ 2.5em 3.5rem; }"),
                &[
                    (REJECTED, (1, 11)),
                    (REJECTED, (1, 26)),
                    (REJECTED, (1, 33)),
                ],
            ),
            reject_start(
                "@media (min-width: 100.0px /* c */) { a { b: c; } }",
                Some("@media (min-width: 100px /* c */) { a { b: c; } }"),
                REJECTED,
                (1, 24),
            ),
            reject_start(
                "a { b: 1.50px /*/ 1.50px */ 3; }",
                Some("a { b: 1.5px /*/ 1.50px */ 3; }"),
                REJECTED,
                (1, 11),
            ),
            reject_start(
                "a { b: 1.50px /*/ \" */ \"1.50px\"; }",
                Some("a { b: 1.5px /*/ \" */ \"1.50px\"; }"),
                REJECTED,
                (1, 11),
            ),
        ];
        Tester::new(NAME, json!([true]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn scss_trailing_zeros_and_comments() {
        let pass = [
            "a { b: 1.5px // 1.50px\n\t1.5em; }",
            "@media (min-width: 100px // 1.50px\n) { a { b: c } }",
        ];
        let fail = [reject_start(
            "a { b: 1px // c\n\t0.50em; }",
            Some("a { b: 1px // c\n\t0.5em; }"),
            REJECTED,
            (2, 5),
        )];
        Tester::new(SCSS_NAME, json!([true]), pass, fail)
            .with_custom_syntax("postcss-scss")
            .with_fix(true)
            .test();
    }

    #[test]
    fn less_trailing_zeros_and_comments() {
        let pass = [
            "a { b: u\\rl(1.50px); }",
            "a { b: \\75 rl(1.50px); }",
            "a { b: 1.5px // 1.50px\n\t1.5em; }",
            "a { b: 1px // url(\n\t0.50px); }",
            "@media (min-width: 100px // 1.50px\n) { a { b: c } }",
        ];
        let fail = [
            reject_starts(
                "a { b: f(1.50px // c) calc(\n\t1.50em); }",
                Some("a { b: f(1.5px // c) calc(\n\t1.5em); }"),
                &[(REJECTED, (1, 13)), (REJECTED, (2, 5))],
            ),
            reject_starts(
                "a { b: 1.50px // 1.50px\n\t1.50em; }",
                Some("a { b: 1.5px // 1.50px\n\t1.5em; }"),
                &[(REJECTED, (1, 11)), (REJECTED, (2, 5))],
            ),
            reject_start("@foo: 1.50px;", Some("@foo: 1.5px;"), REJECTED, (1, 10)),
            reject_start(
                "a { b: 1.50px // c\n\t; }",
                Some("a { b: 1.5px // c\n\t; }"),
                REJECTED,
                (1, 11),
            ),
            reject_starts(
                "@foo: 1.50px /* c */ 2.50em;",
                Some("@foo: 1.5px /* c */ 2.5em;"),
                &[(REJECTED, (1, 10)), (REJECTED, (1, 25))],
            ),
        ];
        Tester::new(LESS_NAME, json!([true]), pass, fail)
            .with_custom_syntax("postcss-less")
            .with_fix(true)
            .test();
    }

    #[test]
    fn less_colon_prefixed_value() {
        let pass: [&str; 0] = [];
        let fail = [reject_start(
            "@v: : 10.50px;",
            Some("@v: : 10.5px;"),
            REJECTED,
            (1, 11),
        )];
        Tester::new(LESS_NAME, json!([true]), pass, fail)
            .with_custom_syntax("postcss-less")
            .with_fix(true)
            .test();
    }
}
