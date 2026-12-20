//! `@stylistic/value-slash-newline-after` - require a newline or reject whitespace after a value solidus.
//!
//! Solidus discovery (skipping math functions, `url()` addresses, strings, comments and Sass
//! division operands), whitespace checks and fix guards live in
//! [`super::value_list_comma_newline_after`] (`run_slash_rule`). This module parses the primary
//! option and the `ignoreFunctions` / `ignoreProperties` secondary options.

use serde_json::Value;

use super::common::{Expectation, Whitespace, report_charset_warning};
use super::value_list_comma_newline_after::{
    SlashSide, expectation_from_primary, parse_ignore_secondary, run_slash_rule,
};
use crate::{context::LintContext, rules::CssRule, utils::OptionMatcher};

crate::define_oxstyle_rule! {
    /// Require a newline or disallow whitespace after the solidus separating parts of a value.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/value-slash-newline-after/README.md>
    ///
    /// ### What it does
    ///
    /// Enforces `"always"` (a newline after the solidus), `"always-multi-line"` (multi-line
    /// declarations only), or `"never-multi-line"` (no whitespace after the solidus in
    /// multi-line declarations). `ignoreFunctions` and `ignoreProperties` accept names or
    /// `/regex/` patterns; skipped functions are not walked into.
    ///
    /// ### Why is this bad?
    ///
    /// Values such as grid areas, ratios, font shorthands and color alpha channels read more
    /// consistently when line breaks around the separator solidus follow one convention.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for `"always"`:
    /// ```css
    /// a { grid-area: 1/2; }
    /// ```
    ///
    /// Examples of **correct** code for `"always"`:
    /// ```css
    /// a { grid-area: 1/
    /// 2; }
    /// ```
    "@stylistic/value-slash-newline-after", style, fix = fix;
    #[derive(Debug, Clone)]
    pub struct StylisticValueSlashNewlineAfter {
        /// Configured behavior: `"always"`, `"always-multi-line"`, or `"never-multi-line"`.
        expectation: Expectation,
        /// Functions whose values are skipped, nested calls included.
        ignore_functions: Vec<OptionMatcher>,
        /// Properties whose values are skipped entirely.
        ignore_properties: Vec<OptionMatcher>,
    }
}

impl CssRule for StylisticValueSlashNewlineAfter {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        let expectation = expectation_from_primary(primary?.as_str()?, false, true)?;
        let (ignore_functions, ignore_properties) = parse_ignore_secondary(secondary)?;
        Some(Self {
            expectation,
            ignore_functions,
            ignore_properties,
        })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        // Plain-CSS `@charset` rules are passed over; enable the core rule to check them.
        report_charset_warning(ctx, Self::NAME);
        run_slash_rule(
            ctx,
            Self::NAME,
            self.expectation,
            SlashSide::After,
            Whitespace::Newline,
            &self.ignore_functions,
            &self.ignore_properties,
        );
    }
}

crate::impl_rule_runner!(StylisticValueSlashNewlineAfter, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::StylisticValueSlashNewlineAfter;

    use crate::tester::{ExpectedWarning, FailCase, Tester, reject_start};

    const NAME: &str = StylisticValueSlashNewlineAfter::NAME;

    fn warning(
        message: &str,
        start: Option<(usize, usize)>,
        end: Option<(usize, usize)>,
    ) -> ExpectedWarning {
        ExpectedWarning {
            message: message.to_owned(),
            span: start.map(|s| (s, end)),
            edit_info: None,
        }
    }

    fn reject_partial<'a>(
        code: &'a str,
        fixed: Option<&'a str>,
        warnings: Vec<ExpectedWarning>,
    ) -> FailCase<'a> {
        FailCase {
            code,
            fixed,
            unfixable: fixed.is_none(),
            warnings,
        }
    }

    #[test]
    fn stylelint_css_always() {
        let pass = vec![
            "a { grid-area: 1 /\n2; }",
            "a { grid-area: 1 /\n\t2; }",
            "a { grid-area: 1 /\r\n2; }",
            "a { grid-area: 1 /\n\n2; }",
            "a { grid-area: 1 / /*c*/\n2; }",
            "a { grid-area: 1 / // c\n2; }",
            "a::before { content: \"1 / 2\"; }",
            "a { background: url(dir/a.png); }",
            "a { width: calc(100% / 3); }",
            "@media (aspect-ratio: 16 / 9) {}",
        ];
        let fail = vec![
            reject_start(
                "a { b: url(\"x\", 1/2); }",
                Some("a { b: url(\"x\", 1/\n2); }"),
                "Expected newline after \"/\" (@stylistic/value-slash-newline-after)",
                (1, 18),
            ),
            reject_start(
                "a { grid-area: 1/2; }",
                Some("a { grid-area: 1/\n2; }"),
                "Expected newline after \"/\" (@stylistic/value-slash-newline-after)",
                (1, 17),
            ),
            reject_start(
                "a { grid-area: 1 / 2; }",
                Some("a { grid-area: 1 /\n 2; }"),
                "Expected newline after \"/\" (@stylistic/value-slash-newline-after)",
                (1, 18),
            ),
            reject_start(
                "a { grid-area: 1 /\t2; }",
                Some("a { grid-area: 1 /\n\t2; }"),
                "Expected newline after \"/\" (@stylistic/value-slash-newline-after)",
                (1, 18),
            ),
            reject_start(
                "a { grid-area: 1 / /*c*/ 2; }",
                Some("a { grid-area: 1 / /*c*/\n 2; }"),
                "Expected newline after \"/\" (@stylistic/value-slash-newline-after)",
                (1, 18),
            ),
            reject_start(
                "a { grid-area: 1\n/ 2; }",
                Some("a { grid-area: 1\n/\n 2; }"),
                "Expected newline after \"/\" (@stylistic/value-slash-newline-after)",
                (2, 1),
            ),
            reject_partial(
                "a { grid-area: 1/2/3; }",
                Some("a { grid-area: 1/\n2/\n3; }"),
                vec![
                    warning(
                        "Expected newline after \"/\" (@stylistic/value-slash-newline-after)",
                        Some((1, 17)),
                        None,
                    ),
                    warning(
                        "Expected newline after \"/\" (@stylistic/value-slash-newline-after)",
                        Some((1, 19)),
                        None,
                    ),
                ],
            ),
            reject_start(
                "a {\n\tgrid-area: 1/2;\n}",
                Some("a {\n\tgrid-area: 1/\n2;\n}"),
                "Expected newline after \"/\" (@stylistic/value-slash-newline-after)",
                (2, 14),
            ),
            reject_start(
                "a { color: rgb(0 0 0 / 50%); }",
                Some("a { color: rgb(0 0 0 /\n 50%); }"),
                "Expected newline after \"/\" (@stylistic/value-slash-newline-after)",
                (1, 22),
            ),
        ];
        Tester::new(NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_css_always_multi_line() {
        let pass = vec![
            "a { grid-area: 1 / 2; }",
            "a {\n\tgrid-area: 1 / 2;\n}",
            "a { grid-area:\n\t1 /\n\t2; }",
        ];
        let fail = vec![reject_start(
            "a { grid-area:\n\t1 / 2; }",
            Some("a { grid-area:\n\t1 /\n 2; }"),
            "Expected newline after \"/\" in a multi-line declaration (@stylistic/value-slash-newline-after)",
            (2, 4),
        )];
        Tester::new(NAME, json!(["always-multi-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_css_never_multi_line() {
        let pass = vec!["a { grid-area: 1 / 2; }", "a { grid-area:\n\t1 /2; }"];
        let fail = vec![
            reject_start(
                "a { grid-area: 1 /\n2; }",
                Some("a { grid-area: 1 /2; }"),
                "Unexpected whitespace after \"/\" in a multi-line declaration (@stylistic/value-slash-newline-after)",
                (1, 18),
            ),
            reject_start(
                "a { grid-area:\n\t1 /\n\t\t2; }",
                Some("a { grid-area:\n\t1 /2; }"),
                "Unexpected whitespace after \"/\" in a multi-line declaration (@stylistic/value-slash-newline-after)",
                (2, 4),
            ),
            reject_start(
                "a { grid-area: 1 / /*c*/\n2; }",
                Some("a { grid-area: 1 / /*c*/2; }"),
                "Unexpected whitespace after \"/\" in a multi-line declaration (@stylistic/value-slash-newline-after)",
                (1, 18),
            ),
            reject_start(
                "a {\n  b: 1/\nurl(a\"b)\n    2px; c: \"d\" }",
                None,
                "Unexpected whitespace after \"/\" in a multi-line declaration (@stylistic/value-slash-newline-after)",
                (2, 7),
            ),
        ];
        Tester::new(NAME, json!(["never-multi-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_css_always_ignorefunctions_rgb_ignoreproperties_grid() {
        let pass = vec!["a { color: rgb(0 0 0 / 50%); }", "a { grid-area: 1 / 2; }"];
        let fail = vec![reject_start(
            "a { font: 12px / 1.5 serif; }",
            Some("a { font: 12px /\n 1.5 serif; }"),
            "Expected newline after \"/\" (@stylistic/value-slash-newline-after)",
            (1, 16),
        )];
        Tester::new(
            NAME,
            json!(["always", {"ignoreFunctions": ["rgb"], "ignoreProperties": ["/^grid-/"]}]),
            pass,
            fail,
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn stylelint_less_always() {
        let pass = vec!["a { b: 1 / // c\n2; }"];
        let fail: Vec<crate::tester::FailCase> = Vec::new();
        Tester::new(
            "@stylistic/less/value-slash-newline-after",
            json!(["always"]),
            pass,
            fail,
        )
        .with_fix(true)
        .with_custom_syntax("postcss-less")
        .test();
    }

    #[test]
    fn stylelint_less_never_multi_line() {
        let pass: Vec<&str> = Vec::new();
        let fail = vec![reject_start(
            "a { b: 1 /\n// c\n2; }",
            None,
            "Unexpected whitespace after \"/\" in a multi-line declaration (@stylistic/less/value-slash-newline-after)",
            (1, 10),
        )];
        Tester::new(
            "@stylistic/less/value-slash-newline-after",
            json!(["never-multi-line"]),
            pass,
            fail,
        )
        .with_fix(true)
        .with_custom_syntax("postcss-less")
        .test();
    }

    #[test]
    fn stylelint_scss_always() {
        let pass = vec!["a { b: 1 / // c\n2; }"];
        let fail = vec![
            reject_start(
                "a { b: url(a(b) // ) / c\n) / 1px; }",
                Some("a { b: url(a(b) // ) / c\n) /\n 1px; }"),
                "Expected newline after \"/\" (@stylistic/scss/value-slash-newline-after)",
                (2, 3),
            ),
            reject_start(
                "a { b: 1px // x\n  url(a(b) // ) / c\n) / 1px; }",
                Some("a { b: 1px // x\n  url(a(b) // ) / c\n) /\n 1px; }"),
                "Expected newline after \"/\" (@stylistic/scss/value-slash-newline-after)",
                (3, 3),
            ),
        ];
        Tester::new(
            "@stylistic/scss/value-slash-newline-after",
            json!(["always"]),
            pass,
            fail,
        )
        .with_fix(true)
        .with_custom_syntax("postcss-scss")
        .test();
    }

    #[test]
    fn stylelint_scss_never_multi_line() {
        let pass: Vec<&str> = Vec::new();
        let fail = vec![reject_start(
            "a { b: 1 /\n// c\n2; }",
            None,
            "Unexpected whitespace after \"/\" in a multi-line declaration (@stylistic/scss/value-slash-newline-after)",
            (1, 10),
        )];
        Tester::new(
            "@stylistic/scss/value-slash-newline-after",
            json!(["never-multi-line"]),
            pass,
            fail,
        )
        .with_fix(true)
        .with_custom_syntax("postcss-scss")
        .test();
    }
}
