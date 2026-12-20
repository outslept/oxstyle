//! `@stylistic/value-slash-space-before` - require a single space or reject whitespace before a value solidus.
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
    /// Require a single space or disallow whitespace before the solidus separating parts of a value.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/value-slash-space-before/README.md>
    ///
    /// ### What it does
    ///
    /// Enforces `"always"` (one space before the solidus), `"never"` (no whitespace), or the
    /// `-single-line` variants in single-line declarations only. `ignoreFunctions` and
    /// `ignoreProperties` accept names or `/regex/` patterns; skipped functions are not walked
    /// into.
    ///
    /// ### Why is this bad?
    ///
    /// Values such as grid areas, ratios, font shorthands and color alpha channels read more
    /// consistently when spacing around the separator solidus follows one convention.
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
    /// a { grid-area: 1 /2; }
    /// ```
    "@stylistic/value-slash-space-before", style, fix = fix;
    #[derive(Debug, Clone)]
    pub struct StylisticValueSlashSpaceBefore {
        /// Configured behavior: `"always"`, `"never"`, `"always-single-line"`, or
        /// `"never-single-line"`.
        expectation: Expectation,
        /// Functions whose values are skipped, nested calls included.
        ignore_functions: Vec<OptionMatcher>,
        /// Properties whose values are skipped entirely.
        ignore_properties: Vec<OptionMatcher>,
    }
}

impl CssRule for StylisticValueSlashSpaceBefore {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        let expectation = expectation_from_primary(primary?.as_str()?, true, false)?;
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
            SlashSide::Before,
            Whitespace::Space,
            &self.ignore_functions,
            &self.ignore_properties,
        );
    }
}

crate::impl_rule_runner!(StylisticValueSlashSpaceBefore, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::StylisticValueSlashSpaceBefore;

    use crate::tester::{ExpectedWarning, FailCase, Tester, reject, reject_start};

    const NAME: &str = StylisticValueSlashSpaceBefore::NAME;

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
            "a { grid-area: 1 / 2; }",
            "a { grid-area: 1 /2; }",
            "a { aspect-ratio: 16 / 9; }",
            "a { font: 12px / 1.5 serif; }",
            "a { color: rgb(0 0 0 / 50%); }",
            "a { --a: 1 / 2; }",
            "a { background: url(dir/a.png); }",
            "a { background: url(\"dir/a.png\"); }",
            "a::before { content: \"1/2\"; }",
            "a { width: calc(100%/3); height: CALC(1px/2); margin: -webkit-calc(1px/2); padding: min(1px/2, 3px); top: clamp(1px, 2px/3, 4px); }",
            "a { grid-area: 1 / /* 1/2 */ 2; }",
            "a { grid-area: 1/*c*/ / 2; }",
            "a { --a: (1/2); }",
            "a { grid-area: $a/2; }",
            "a { grid-area: 2/$(a); }",
            "@media (aspect-ratio: 16/9) {}",
            "a { grid-area: 1\u{b} / 2; }",
        ];
        let fail = vec![
            reject_start(
                "a { grid-area:/2 }",
                Some("a { grid-area: /2 }"),
                "Expected single space before \"/\" (@stylistic/value-slash-space-before)",
                (1, 15),
            ),
            reject_start(
                "a { b: 1\\\n/2 }",
                None,
                "Expected single space before \"/\" (@stylistic/value-slash-space-before)",
                (2, 1),
            ),
            reject_start(
                "a { b: a\\ /b; }",
                Some("a { b: a\\  /b; }"),
                "Expected single space before \"/\" (@stylistic/value-slash-space-before)",
                (1, 11),
            ),
            reject_start(
                "a { b: url(\"x\", 1/2); }",
                Some("a { b: url(\"x\", 1 /2); }"),
                "Expected single space before \"/\" (@stylistic/value-slash-space-before)",
                (1, 18),
            ),
            reject_start(
                "a { b: 1/2 red \\/*x*/ 1px; }",
                Some("a { b: 1 /2 red \\/*x*/ 1px; }"),
                "Expected single space before \"/\" (@stylistic/value-slash-space-before)",
                (1, 9),
            ),
            reject_start(
                "a { b: 1/2 url( a\\/* ) */ ) }",
                Some("a { b: 1 /2 url( a\\/* ) */ ) }"),
                "Expected single space before \"/\" (@stylistic/value-slash-space-before)",
                (1, 9),
            ),
            reject_start(
                "a { b: 1/2 url( a /* ) */ ) }",
                Some("a { b: 1 /2 url( a /* ) */ ) }"),
                "Expected single space before \"/\" (@stylistic/value-slash-space-before)",
                (1, 9),
            ),
            reject_start(
                "a { grid-area: 1/2; }",
                Some("a { grid-area: 1 /2; }"),
                "Expected single space before \"/\" (@stylistic/value-slash-space-before)",
                (1, 17),
            ),
            reject_start(
                "a { grid-area: 1\t/ 2; }",
                Some("a { grid-area: 1 / 2; }"),
                "Expected single space before \"/\" (@stylistic/value-slash-space-before)",
                (1, 18),
            ),
            reject_start(
                "a { grid-area: 1  / 2; }",
                Some("a { grid-area: 1 / 2; }"),
                "Expected single space before \"/\" (@stylistic/value-slash-space-before)",
                (1, 19),
            ),
            reject_start(
                "a { grid-area: 1\n/ 2; }",
                Some("a { grid-area: 1 / 2; }"),
                "Expected single space before \"/\" (@stylistic/value-slash-space-before)",
                (2, 1),
            ),
            reject_start(
                "a { grid-area: 1\r\n/ 2; }",
                Some("a { grid-area: 1 / 2; }"),
                "Expected single space before \"/\" (@stylistic/value-slash-space-before)",
                (2, 1),
            ),
            reject_start(
                "a { grid-area: 1/*c*// 2; }",
                Some("a { grid-area: 1/*c*/ / 2; }"),
                "Expected single space before \"/\" (@stylistic/value-slash-space-before)",
                (1, 22),
            ),
            reject_partial(
                "a { grid-area: 1/2/3; }",
                Some("a { grid-area: 1 /2 /3; }"),
                vec![
                    warning(
                        "Expected single space before \"/\" (@stylistic/value-slash-space-before)",
                        Some((1, 17)),
                        None,
                    ),
                    warning(
                        "Expected single space before \"/\" (@stylistic/value-slash-space-before)",
                        Some((1, 19)),
                        None,
                    ),
                ],
            ),
            reject_start(
                "a { color: rgb(0 0 0/50%); }",
                Some("a { color: rgb(0 0 0 /50%); }"),
                "Expected single space before \"/\" (@stylistic/value-slash-space-before)",
                (1, 21),
            ),
            reject_start(
                "a { font: 12px/1.5 serif; }",
                Some("a { font: 12px /1.5 serif; }"),
                "Expected single space before \"/\" (@stylistic/value-slash-space-before)",
                (1, 15),
            ),
            reject_start(
                "a { --a: 1/2; }",
                Some("a { --a: 1 /2; }"),
                "Expected single space before \"/\" (@stylistic/value-slash-space-before)",
                (1, 11),
            ),
            reject_start(
                "a { grid-area: 1/2 !important; }",
                Some("a { grid-area: 1 /2 !important; }"),
                "Expected single space before \"/\" (@stylistic/value-slash-space-before)",
                (1, 17),
            ),
            reject_start(
                "a { grid-area: var(--r)/span 2; }",
                Some("a { grid-area: var(--r) /span 2; }"),
                "Expected single space before \"/\" (@stylistic/value-slash-space-before)",
                (1, 24),
            ),
            reject_start(
                "a { grid-row: 1 / 2; grid-column: 3/4; }",
                Some("a { grid-row: 1 / 2; grid-column: 3 /4; }"),
                "Expected single space before \"/\" (@stylistic/value-slash-space-before)",
                (1, 36),
            ),
            reject(
                "a { grid-area: 1\u{b}/ 2; }",
                Some("a { grid-area: 1\u{b} / 2; }"),
                "Expected single space before \"/\" (@stylistic/value-slash-space-before)",
                (1, 18, 1, 19),
            ),
        ];
        Tester::new(NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_css_never() {
        let pass = vec![
            "a { b: a\\ /b; }",
            "a { grid-area: 1/ 2; }",
            "a { grid-area: 1/2; }",
            "a { color: rgb(0 0 0/ 50%); }",
            "a::before { content: \"1 / 2\"; }",
            "a { background: url(\"dir /a.png\"); }",
            "a { width: calc(100% / 3); }",
            "a { grid-area: 1/*c*// 2; }",
            "a { grid-area: 1\u{b}/2; }",
        ];
        let fail = vec![
            reject_start(
                "a { grid-area:\n/2 }",
                Some("a { grid-area:/2 }"),
                "Unexpected whitespace before \"/\" (@stylistic/value-slash-space-before)",
                (2, 1),
            ),
            reject_start(
                "a { b: 1\\\n/2 }",
                None,
                "Unexpected whitespace before \"/\" (@stylistic/value-slash-space-before)",
                (2, 1),
            ),
            reject_start(
                "a { b: a\\  /b; }",
                Some("a { b: a\\ /b; }"),
                "Unexpected whitespace before \"/\" (@stylistic/value-slash-space-before)",
                (1, 12),
            ),
            reject_start(
                "a { grid-area: 1 /2; }",
                Some("a { grid-area: 1/2; }"),
                "Unexpected whitespace before \"/\" (@stylistic/value-slash-space-before)",
                (1, 18),
            ),
            reject_start(
                "a { grid-area: 1  /2; }",
                Some("a { grid-area: 1/2; }"),
                "Unexpected whitespace before \"/\" (@stylistic/value-slash-space-before)",
                (1, 19),
            ),
            reject_start(
                "a { grid-area: 1\t/ 2; }",
                Some("a { grid-area: 1/ 2; }"),
                "Unexpected whitespace before \"/\" (@stylistic/value-slash-space-before)",
                (1, 18),
            ),
            reject_start(
                "a { grid-area: 1\n/ 2; }",
                Some("a { grid-area: 1/ 2; }"),
                "Unexpected whitespace before \"/\" (@stylistic/value-slash-space-before)",
                (2, 1),
            ),
            reject_start(
                "a { grid-area: 1\r\n/ 2; }",
                Some("a { grid-area: 1/ 2; }"),
                "Unexpected whitespace before \"/\" (@stylistic/value-slash-space-before)",
                (2, 1),
            ),
            reject_start(
                "a { grid-area: 1 /*c*/ /2; }",
                Some("a { grid-area: 1 /*c*//2; }"),
                "Unexpected whitespace before \"/\" (@stylistic/value-slash-space-before)",
                (1, 24),
            ),
            reject_start(
                "a { color: rgb(0 0 0 / 50%); }",
                Some("a { color: rgb(0 0 0/ 50%); }"),
                "Unexpected whitespace before \"/\" (@stylistic/value-slash-space-before)",
                (1, 22),
            ),
            reject_partial(
                "a { grid-area: 1 /2 /3; }",
                Some("a { grid-area: 1/2/3; }"),
                vec![
                    warning(
                        "Unexpected whitespace before \"/\" (@stylistic/value-slash-space-before)",
                        Some((1, 18)),
                        None,
                    ),
                    warning(
                        "Unexpected whitespace before \"/\" (@stylistic/value-slash-space-before)",
                        Some((1, 21)),
                        None,
                    ),
                ],
            ),
            reject(
                "a { grid-area: 1\u{b} /2; }",
                Some("a { grid-area: 1\u{b}/2; }"),
                "Unexpected whitespace before \"/\" (@stylistic/value-slash-space-before)",
                (1, 19, 1, 20),
            ),
        ];
        Tester::new(NAME, json!(["never"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_css_always_single_line() {
        let pass = vec![
            "a { grid-area: 1 /2; }",
            "a {\n\tgrid-area: 1 /2;\n}",
            "a { grid-area: 1\n/ 2; }",
            "a { grid-area: 1\r\n/ 2; }",
        ];
        let fail = vec![
            reject_start(
                "a { grid-area: 1/2; }",
                Some("a { grid-area: 1 /2; }"),
                "Expected single space before \"/\" in a single-line declaration (@stylistic/value-slash-space-before)",
                (1, 17),
            ),
            reject_start(
                "a {\n\tgrid-area: 1/2;\n}",
                Some("a {\n\tgrid-area: 1 /2;\n}"),
                "Expected single space before \"/\" in a single-line declaration (@stylistic/value-slash-space-before)",
                (2, 14),
            ),
            reject_start(
                "a { grid-area: 1  / 2; }",
                Some("a { grid-area: 1 / 2; }"),
                "Expected single space before \"/\" in a single-line declaration (@stylistic/value-slash-space-before)",
                (1, 19),
            ),
        ];
        Tester::new(NAME, json!(["always-single-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_css_never_single_line() {
        let pass = vec![
            "a { grid-area: 1/ 2; }",
            "a {\n\tgrid-area: 1/2;\n}",
            "a { grid-area: 1 /\n2; }",
            "a { grid-area: 1 /\r\n2; }",
        ];
        let fail = vec![
            reject_start(
                "a { grid-area: 1 /2; }",
                Some("a { grid-area: 1/2; }"),
                "Unexpected whitespace before \"/\" in a single-line declaration (@stylistic/value-slash-space-before)",
                (1, 18),
            ),
            reject_start(
                "a {\n\tgrid-area: 1 /2;\n}",
                Some("a {\n\tgrid-area: 1/2;\n}"),
                "Unexpected whitespace before \"/\" in a single-line declaration (@stylistic/value-slash-space-before)",
                (2, 15),
            ),
        ];
        Tester::new(NAME, json!(["never-single-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_css_always_ignorefunctions_rgb_hsl() {
        let pass = vec![
            "a { color: rgb(0 0 0/50%); }",
            "a { color: hsla(0 0% 0%/50%); }",
            "a { color: rgb(var(--c, 1/2)/50%); }",
        ];
        let fail = vec![reject_start(
            "a { color: rgb(0 0 0/50%); grid-area: 1/2; }",
            Some("a { color: rgb(0 0 0/50%); grid-area: 1 /2; }"),
            "Expected single space before \"/\" (@stylistic/value-slash-space-before)",
            (1, 40),
        )];
        Tester::new(
            NAME,
            json!(["always", {"ignoreFunctions": ["rgb", "/^hsl/"]}]),
            pass,
            fail,
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn stylelint_css_always_ignoreproperties_grid_area_font() {
        let pass = vec!["a { grid-area: 1/2; }", "a { font-size: 12px/1.5; }"];
        let fail = vec![reject_start(
            "a { grid-area: 1/2; grid-row: 3/4; }",
            Some("a { grid-area: 1/2; grid-row: 3 /4; }"),
            "Expected single space before \"/\" (@stylistic/value-slash-space-before)",
            (1, 32),
        )];
        Tester::new(
            NAME,
            json!(["always", {"ignoreProperties": ["grid-area", "/^font/"]}]),
            pass,
            fail,
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn stylelint_less_always() {
        let pass = vec![
            "a { b: @a/2; }",
            "@a: 1/2;",
            "a { b: (4/2); }",
            "a { b: 1 / 2; // 1/2\n}",
        ];
        let fail = vec![
            reject_start(
                "a { b: 2/@a; }",
                Some("a { b: 2 /@a; }"),
                "Expected single space before \"/\" (@stylistic/less/value-slash-space-before)",
                (1, 9),
            ),
            reject_start(
                "a { b: 1 // c\n/2; }",
                None,
                "Expected single space before \"/\" (@stylistic/less/value-slash-space-before)",
                (2, 1),
            ),
        ];
        Tester::new(
            "@stylistic/less/value-slash-space-before",
            json!(["always"]),
            pass,
            fail,
        )
        .with_fix(true)
        .with_custom_syntax("postcss-less")
        .test();
    }

    #[test]
    fn stylelint_less_never() {
        let pass: Vec<&str> = Vec::new();
        let fail = vec![reject_start(
            "a { b: 1 // c\n /2; }",
            None,
            "Unexpected whitespace before \"/\" (@stylistic/less/value-slash-space-before)",
            (2, 2),
        )];
        Tester::new(
            "@stylistic/less/value-slash-space-before",
            json!(["never"]),
            pass,
            fail,
        )
        .with_fix(true)
        .with_custom_syntax("postcss-less")
        .test();
    }

    #[test]
    fn stylelint_scss_always() {
        let pass = vec![
            "a { b: 4/$a; }",
            "a { b: fn()/2; }",
            "a { b: 2/math.div(4, 2); }",
            "a { b: (4/2); }",
            "$a: 4/2;",
            "a { b: 1 / 2; // 1/2\n}",
        ];
        let fail = vec![
            reject_start(
                "a { b: 1/2 url(a /* ) / b */ ) }",
                Some("a { b: 1 /2 url(a /* ) / b */ ) }"),
                "Expected single space before \"/\" (@stylistic/scss/value-slash-space-before)",
                (1, 9),
            ),
            reject_start(
                "a { b: var(--x)/2; }",
                Some("a { b: var(--x) /2; }"),
                "Expected single space before \"/\" (@stylistic/scss/value-slash-space-before)",
                (1, 16),
            ),
            reject_start(
                "a { b: 1 // c\n/2; }",
                None,
                "Expected single space before \"/\" (@stylistic/scss/value-slash-space-before)",
                (2, 1),
            ),
        ];
        Tester::new(
            "@stylistic/scss/value-slash-space-before",
            json!(["always"]),
            pass,
            fail,
        )
        .with_fix(true)
        .with_custom_syntax("postcss-scss")
        .test();
    }

    #[test]
    fn stylelint_scss_never() {
        let pass = vec!["a { b: 4 / $a; }", "a { --b: 1//2; }"];
        let fail = vec![
            reject_start(
                "a { b: 1 // c\n /2; }",
                None,
                "Unexpected whitespace before \"/\" (@stylistic/scss/value-slash-space-before)",
                (2, 2),
            ),
            reject_start(
                "a { --b: 1/ /2; }",
                Some("a { --b: 1//2; }"),
                "Unexpected whitespace before \"/\" (@stylistic/scss/value-slash-space-before)",
                (1, 13),
            ),
        ];
        Tester::new(
            "@stylistic/scss/value-slash-space-before",
            json!(["never"]),
            pass,
            fail,
        )
        .with_fix(true)
        .with_custom_syntax("postcss-scss")
        .test();
    }
}
