//! `@stylistic/value-list-comma-space-before` - require a single space or reject whitespace before value list commas.
//!
//! The shared comma scanner, whitespace expectation checks and fix guards live in
//! [`super::value_list_comma_newline_after`] (`run_comma_rule`). This module only parses the
//! primary option and delegates with [`CommaMode::SpaceBefore`].

use serde_json::Value;

use super::common::{Expectation, report_charset_warning};
use super::value_list_comma_newline_after::{CommaMode, expectation_from_primary, run_comma_rule};
use crate::{context::LintContext, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Require a single space or disallow whitespace before the commas of value lists.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/value-list-comma-space-before/README.md>
    ///
    /// ### What it does
    ///
    /// Enforces `"always"` (one space before every value list comma), `"never"` (no whitespace),
    /// or the `-single-line` variants in single-line value lists only. The fixer replaces the
    /// whole whitespace run before a comma with one space or nothing.
    ///
    /// ### Why is this bad?
    ///
    /// Consistent comma spacing keeps value lists readable and easy to scan.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for `"never"`:
    /// ```css
    /// a { background-size: 0 , 0; }
    /// ```
    ///
    /// Examples of **correct** code for `"never"`:
    /// ```css
    /// a { background-size: 0, 0; }
    /// ```
    "@stylistic/value-list-comma-space-before", style, fix = fix;
    #[derive(Debug, Clone, Copy)]
    pub struct StylisticValueListCommaSpaceBefore {
        /// Configured behavior: `"always"`, `"never"`, `"always-single-line"`, or
        /// `"never-single-line"`.
        expectation: Expectation,
    }
}

impl CssRule for StylisticValueListCommaSpaceBefore {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let expectation = expectation_from_primary(primary?.as_str()?, true, false)?;
        Some(Self { expectation })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        // Plain-CSS `@charset` rules are passed over; enable the core rule to check them.
        report_charset_warning(ctx, Self::NAME);
        run_comma_rule(ctx, Self::NAME, self.expectation, CommaMode::SpaceBefore);
    }
}

crate::impl_rule_runner!(StylisticValueListCommaSpaceBefore, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::StylisticValueListCommaSpaceBefore;

    use crate::tester::{ExpectedWarning, FailCase, Tester, reject, reject_start};

    const NAME: &str = StylisticValueListCommaSpaceBefore::NAME;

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
            "a { b: 1 ,a\\2c ,b; }",
            "a { b: 1 ,a\\,b; }",
            "a { background-size: 0 , 0; }",
            "a { background-size: 0 ,0; }",
            "a::before { content: \"foo,bar,baz\"; }",
            "a { transform: translate(1,1); }",
            "a { background: url(http://x/y.png) ,url(http://x/z.png); }",
        ];
        let fail = vec![
            reject_start(
                "a { b: 1 ,a\\\n,b; }",
                None,
                "Expected single space before \",\" (@stylistic/value-list-comma-space-before)",
                (2, 1),
            ),
            reject_start(
                "a { b: 1 ,a\\ ,b; }",
                Some("a { b: 1 ,a\\  ,b; }"),
                "Expected single space before \",\" (@stylistic/value-list-comma-space-before)",
                (1, 14),
            ),
            reject_start(
                "a { b: a\\\\,b; }",
                Some("a { b: a\\\\ ,b; }"),
                "Expected single space before \",\" (@stylistic/value-list-comma-space-before)",
                (1, 11),
            ),
            reject_start(
                "a { background-size: 0, 0; }",
                Some("a { background-size: 0 , 0; }"),
                "Expected single space before \",\" (@stylistic/value-list-comma-space-before)",
                (1, 23),
            ),
            reject_start(
                "a { background-size: 0  , 0; }",
                Some("a { background-size: 0 , 0; }"),
                "Expected single space before \",\" (@stylistic/value-list-comma-space-before)",
                (1, 25),
            ),
            reject_start(
                "a { background-size: 0\n, 0; }",
                Some("a { background-size: 0 , 0; }"),
                "Expected single space before \",\" (@stylistic/value-list-comma-space-before)",
                (2, 1),
            ),
            reject_start(
                "a { background-size: 0\r\n, 0; }",
                Some("a { background-size: 0 , 0; }"),
                "Expected single space before \",\" (@stylistic/value-list-comma-space-before)",
                (2, 1),
            ),
            reject_start(
                "a { background-size: 0\t, 0; }",
                Some("a { background-size: 0 , 0; }"),
                "Expected single space before \",\" (@stylistic/value-list-comma-space-before)",
                (1, 24),
            ),
            reject_start(
                "a { background-size: 0/*comment*/, 0; }",
                Some("a { background-size: 0/*comment*/ , 0; }"),
                "Expected single space before \",\" (@stylistic/value-list-comma-space-before)",
                (1, 34),
            ),
            reject_start(
                "a { prop:,0; }",
                Some("a { prop: ,0; }"),
                "Expected single space before \",\" (@stylistic/value-list-comma-space-before)",
                (1, 10),
            ),
            reject_start(
                "a { --a:,0; }",
                Some("a { --a: ,0; }"),
                "Expected single space before \",\" (@stylistic/value-list-comma-space-before)",
                (1, 9),
            ),
            reject_partial(
                "a { prop:,0,0; }",
                Some("a { prop: ,0 ,0; }"),
                vec![
                    warning(
                        "Expected single space before \",\" (@stylistic/value-list-comma-space-before)",
                        Some((1, 10)),
                        None,
                    ),
                    warning(
                        "Expected single space before \",\" (@stylistic/value-list-comma-space-before)",
                        Some((1, 12)),
                        None,
                    ),
                ],
            ),
            reject_start(
                "a { prop:/*c*/,0; }",
                Some("a { prop:/*c*/ ,0; }"),
                "Expected single space before \",\" (@stylistic/value-list-comma-space-before)",
                (1, 15),
            ),
            reject_partial(
                "a{b: 0,0,0,0,0,0,0,0; }",
                Some("a{b: 0 ,0 ,0 ,0 ,0 ,0 ,0 ,0; }"),
                vec![
                    warning(
                        "Expected single space before \",\" (@stylistic/value-list-comma-space-before)",
                        Some((1, 7)),
                        None,
                    ),
                    warning(
                        "Expected single space before \",\" (@stylistic/value-list-comma-space-before)",
                        Some((1, 9)),
                        None,
                    ),
                    warning(
                        "Expected single space before \",\" (@stylistic/value-list-comma-space-before)",
                        Some((1, 11)),
                        None,
                    ),
                    warning(
                        "Expected single space before \",\" (@stylistic/value-list-comma-space-before)",
                        Some((1, 13)),
                        None,
                    ),
                    warning(
                        "Expected single space before \",\" (@stylistic/value-list-comma-space-before)",
                        Some((1, 15)),
                        None,
                    ),
                    warning(
                        "Expected single space before \",\" (@stylistic/value-list-comma-space-before)",
                        Some((1, 17)),
                        None,
                    ),
                    warning(
                        "Expected single space before \",\" (@stylistic/value-list-comma-space-before)",
                        Some((1, 19)),
                        None,
                    ),
                ],
            ),
            reject_partial(
                "a { pr,op: 0,0; }",
                Some("a { pr,op: 0 ,0; }"),
                vec![
                    warning(
                        "Expected single space before \",\" (@stylistic/value-list-comma-space-before)",
                        Some((1, 7)),
                        None,
                    ),
                    warning(
                        "Expected single space before \",\" (@stylistic/value-list-comma-space-before)",
                        Some((1, 13)),
                        None,
                    ),
                ],
            ),
            reject_start(
                "a { background: url(http://x/y.png),url(http://x/z.png); }",
                Some("a { background: url(http://x/y.png) ,url(http://x/z.png); }"),
                "Expected single space before \",\" (@stylistic/value-list-comma-space-before)",
                (1, 36),
            ),
            reject_start(
                "a { b: 1px/*x*//*y*/,2px; }",
                Some("a { b: 1px/*x*//*y*/ ,2px; }"),
                "Expected single space before \",\" (@stylistic/value-list-comma-space-before)",
                (1, 21),
            ),
            reject_start(
                "a { b: myurl(//a),2px; }",
                Some("a { b: myurl(//a) ,2px; }"),
                "Expected single space before \",\" (@stylistic/value-list-comma-space-before)",
                (1, 18),
            ),
            reject_start(
                "a { b: url(a//*b*/),2px; }",
                Some("a { b: url(a//*b*/) ,2px; }"),
                "Expected single space before \",\" (@stylistic/value-list-comma-space-before)",
                (1, 20),
            ),
            reject_start(
                "a { b: url(/* c */ a \"),b\" ) 1px/2px, \"; c: \"d\" }",
                Some("a { b: url(/* c */ a \") ,b\" ) 1px/2px, \"; c: \"d\" }"),
                "Expected single space before \",\" (@stylistic/value-list-comma-space-before)",
                (1, 24),
            ),
            reject_start(
                "a { b: 1 url (,b) 2px; }",
                Some("a { b: 1 url ( ,b) 2px; }"),
                "Expected single space before \",\" (@stylistic/value-list-comma-space-before)",
                (1, 15),
            ),
        ];
        Tester::new(NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_css_never() {
        let pass = vec![
            "a { b: 1,a\\ ,b; }",
            "a { background-size: 0, 0; }",
            "a { background-size: 0,0; }",
            "a::before { content: \"foo ,bar ,baz\"; }",
            "a { transform: translate(1 ,1); }",
        ];
        let fail = vec![
            reject_start(
                "a { b: 1 url ( ,\"b)c\") 2px; }",
                None,
                "Unexpected whitespace before \",\" (@stylistic/value-list-comma-space-before)",
                (1, 16),
            ),
            reject_start(
                "a { b: 1,a\\\n,b; }",
                None,
                "Unexpected whitespace before \",\" (@stylistic/value-list-comma-space-before)",
                (2, 1),
            ),
            reject_start(
                "a { b: 1,a\\\\\n,b; }",
                Some("a { b: 1,a\\\\,b; }"),
                "Unexpected whitespace before \",\" (@stylistic/value-list-comma-space-before)",
                (2, 1),
            ),
            reject_start(
                "a { b: 1,a\\2c ,b; }",
                Some("a { b: 1,a\\2c,b; }"),
                "Unexpected whitespace before \",\" (@stylistic/value-list-comma-space-before)",
                (1, 15),
            ),
            reject_start(
                "a { background-size: 0 , 0; }",
                Some("a { background-size: 0, 0; }"),
                "Unexpected whitespace before \",\" (@stylistic/value-list-comma-space-before)",
                (1, 24),
            ),
            reject_start(
                "a { background-size: 0  , 0; }",
                Some("a { background-size: 0, 0; }"),
                "Unexpected whitespace before \",\" (@stylistic/value-list-comma-space-before)",
                (1, 25),
            ),
            reject_start(
                "a { background-size: 0\n, 0; }",
                Some("a { background-size: 0, 0; }"),
                "Unexpected whitespace before \",\" (@stylistic/value-list-comma-space-before)",
                (2, 1),
            ),
            reject_start(
                "a { background-size: 0\r\n, 0; }",
                Some("a { background-size: 0, 0; }"),
                "Unexpected whitespace before \",\" (@stylistic/value-list-comma-space-before)",
                (2, 1),
            ),
            reject_start(
                "a { background-size: 0\t, 0; }",
                Some("a { background-size: 0, 0; }"),
                "Unexpected whitespace before \",\" (@stylistic/value-list-comma-space-before)",
                (1, 24),
            ),
            reject_start(
                "a { background-size: 0 /*comment*/ , 0; }",
                Some("a { background-size: 0 /*comment*/, 0; }"),
                "Unexpected whitespace before \",\" (@stylistic/value-list-comma-space-before)",
                (1, 36),
            ),
            reject_start(
                "a { prop: ,0; }",
                Some("a { prop:,0; }"),
                "Unexpected whitespace before \",\" (@stylistic/value-list-comma-space-before)",
                (1, 11),
            ),
            reject_start(
                "a { prop:  ,0; }",
                Some("a { prop:,0; }"),
                "Unexpected whitespace before \",\" (@stylistic/value-list-comma-space-before)",
                (1, 12),
            ),
            reject_start(
                "a { --a: ,0; }",
                Some("a { --a:,0; }"),
                "Unexpected whitespace before \",\" (@stylistic/value-list-comma-space-before)",
                (1, 10),
            ),
            reject_partial(
                "a { prop: , 0 , 0; }",
                Some("a { prop:, 0, 0; }"),
                vec![
                    warning(
                        "Unexpected whitespace before \",\" (@stylistic/value-list-comma-space-before)",
                        Some((1, 11)),
                        None,
                    ),
                    warning(
                        "Unexpected whitespace before \",\" (@stylistic/value-list-comma-space-before)",
                        Some((1, 15)),
                        None,
                    ),
                ],
            ),
            reject_start(
                "a { prop: /*c*/ ,0; }",
                Some("a { prop: /*c*/,0; }"),
                "Unexpected whitespace before \",\" (@stylistic/value-list-comma-space-before)",
                (1, 17),
            ),
        ];
        Tester::new(NAME, json!(["never"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_css_always_single_line() {
        let pass = vec![
            "a { background-size: 0 , 0; }",
            "a { background-size: 0 ,0; }",
            "a { background-size: 0 ,0;\n}",
            "a { background-size: 0 ,0;\r\n}",
            "a { background-size: 0,\n0; }",
            "a { background-size: 0,\r\n0; }",
            "a::before { content: \"foo,bar,baz\"; }",
            "a { transform: translate(1,1); }",
        ];
        let fail = vec![
            reject_start(
                "a { background-size: 0, 0; }",
                Some("a { background-size: 0 , 0; }"),
                "Expected single space before \",\" in a single-line list (@stylistic/value-list-comma-space-before)",
                (1, 23),
            ),
            reject_start(
                "a { background-size: 0, 0;\n}",
                Some("a { background-size: 0 , 0;\n}"),
                "Expected single space before \",\" in a single-line list (@stylistic/value-list-comma-space-before)",
                (1, 23),
            ),
            reject_start(
                "a { background-size: 0, 0;\r\n}",
                Some("a { background-size: 0 , 0;\r\n}"),
                "Expected single space before \",\" in a single-line list (@stylistic/value-list-comma-space-before)",
                (1, 23),
            ),
            reject_start(
                "a { background-size: 0  , 0; }",
                Some("a { background-size: 0 , 0; }"),
                "Expected single space before \",\" in a single-line list (@stylistic/value-list-comma-space-before)",
                (1, 25),
            ),
            reject_start(
                "a { background-size: 0\t, 0; }",
                Some("a { background-size: 0 , 0; }"),
                "Expected single space before \",\" in a single-line list (@stylistic/value-list-comma-space-before)",
                (1, 24),
            ),
            reject_start(
                "a { prop:,0;\n}",
                Some("a { prop: ,0;\n}"),
                "Expected single space before \",\" in a single-line list (@stylistic/value-list-comma-space-before)",
                (1, 10),
            ),
        ];
        Tester::new(NAME, json!(["always-single-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_css_never_single_line() {
        let pass = vec![
            "a { background-size: 0, 0; }",
            "a { background-size: 0,0; }",
            "a { background-size: 0,0;\n}",
            "a { background-size: 0,0;\r\n}",
            "a { background-size: 0 ,\n0; }",
            "a { background-size: 0 ,\r\n0; }",
            "a::before { content: \"foo ,bar ,baz\"; }",
            "a { transform: translate(1 ,1); }",
        ];
        let fail = vec![
            reject_start(
                "a { background-size: 0 , 0; }",
                Some("a { background-size: 0, 0; }"),
                "Unexpected whitespace before \",\" in a single-line list (@stylistic/value-list-comma-space-before)",
                (1, 24),
            ),
            reject_start(
                "a { background-size: 0 , 0;\n}",
                Some("a { background-size: 0, 0;\n}"),
                "Unexpected whitespace before \",\" in a single-line list (@stylistic/value-list-comma-space-before)",
                (1, 24),
            ),
            reject_start(
                "a { background-size: 0 , 0;\r\n}",
                Some("a { background-size: 0, 0;\r\n}"),
                "Unexpected whitespace before \",\" in a single-line list (@stylistic/value-list-comma-space-before)",
                (1, 24),
            ),
            reject_start(
                "a { background-size: 0  , 0; }",
                Some("a { background-size: 0, 0; }"),
                "Unexpected whitespace before \",\" in a single-line list (@stylistic/value-list-comma-space-before)",
                (1, 25),
            ),
            reject_start(
                "a { background-size: 0\t, 0; }",
                Some("a { background-size: 0, 0; }"),
                "Unexpected whitespace before \",\" in a single-line list (@stylistic/value-list-comma-space-before)",
                (1, 24),
            ),
            reject_start(
                "a { prop: ,0;\n}",
                Some("a { prop:,0;\n}"),
                "Unexpected whitespace before \",\" in a single-line list (@stylistic/value-list-comma-space-before)",
                (1, 11),
            ),
        ];
        Tester::new(NAME, json!(["never-single-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_css_always_vertical_tab() {
        let pass: Vec<&str> = Vec::new();
        let fail = vec![reject(
            "a { b: x\u{b}, y; }",
            Some("a { b: x\u{b} , y; }"),
            "Expected single space before \",\" (@stylistic/value-list-comma-space-before)",
            (1, 10, 1, 11),
        )];
        Tester::new(NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_css_never_vertical_tab() {
        let pass: Vec<&str> = Vec::new();
        let fail = vec![reject(
            "a { b: x\u{b} , y; }",
            Some("a { b: x\u{b}, y; }"),
            "Unexpected whitespace before \",\" (@stylistic/value-list-comma-space-before)",
            (1, 11, 1, 12),
        )];
        Tester::new(NAME, json!(["never"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_css_always_with_colon_space_after_never() {
        let pass: Vec<&str> = Vec::new();
        let fail = vec![reject_start(
            "a { b:,c }",
            None,
            "Expected single space before \",\" (@stylistic/value-list-comma-space-before)",
            (1, 7),
        )];
        Tester::new(NAME, json!(["always"]), pass, fail)
            .with_extra_rules(json!({"@stylistic/declaration-colon-space-after": "never"}))
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_css_never_with_colon_newline_after() {
        let pass: Vec<&str> = Vec::new();
        let fail = vec![reject_start(
            "a { b: /*c*/\n ,d }",
            Some("a { b:\n/*c*/,d }"),
            "Unexpected whitespace before \",\" (@stylistic/value-list-comma-space-before)",
            (2, 2),
        )];
        Tester::new(NAME, json!(["never"]), pass, fail)
            .with_extra_rules(json!({"@stylistic/declaration-colon-newline-after": "always"}))
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_less_always() {
        let pass: Vec<&str> = Vec::new();
        let fail = vec![
            reject_start(
                "a { b: 1px // a , b\n,2px; }",
                None,
                "Expected single space before \",\" (@stylistic/less/value-list-comma-space-before)",
                (2, 1),
            ),
            reject_start(
                "a {\n\tb: 'x' // c\n\t,'y';\n}",
                None,
                "Expected single space before \",\" (@stylistic/less/value-list-comma-space-before)",
                (3, 2),
            ),
            reject_start(
                "a {\n\tb: url(http://x) // c\n\t,'y';\n}",
                None,
                "Expected single space before \",\" (@stylistic/less/value-list-comma-space-before)",
                (3, 2),
            ),
        ];
        Tester::new(
            "@stylistic/less/value-list-comma-space-before",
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
            "a { prop: // c\n ,0; }",
            None,
            "Unexpected whitespace before \",\" (@stylistic/less/value-list-comma-space-before)",
            (2, 2),
        )];
        Tester::new(
            "@stylistic/less/value-list-comma-space-before",
            json!(["never"]),
            pass,
            fail,
        )
        .with_fix(true)
        .with_custom_syntax("postcss-less")
        .test();
    }

    #[test]
    fn stylelint_less_never_2() {
        let pass = vec![
            "a {\n\tb: 'x', // a , b\n\t\t'y';\n}",
            "a {\n\tb: url(http://x), // a , b\n\t\t'y';\n}",
        ];
        let fail = vec![
            reject_start(
                "a { b: \"extend(x)\" ,0; }",
                Some("a { b: \"extend(x)\",0; }"),
                "Unexpected whitespace before \",\" (@stylistic/less/value-list-comma-space-before)",
                (1, 20),
            ),
            reject_start(
                "a {\n\tb: 'x' // c\n\t,'y';\n}",
                None,
                "Unexpected whitespace before \",\" (@stylistic/less/value-list-comma-space-before)",
                (3, 2),
            ),
        ];
        Tester::new(
            "@stylistic/less/value-list-comma-space-before",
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
        let pass: Vec<&str> = Vec::new();
        let fail = vec![reject_start(
            "a { prop: // c\n,0; }",
            None,
            "Expected single space before \",\" (@stylistic/scss/value-list-comma-space-before)",
            (2, 1),
        )];
        Tester::new(
            "@stylistic/scss/value-list-comma-space-before",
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
        let pass: Vec<&str> = Vec::new();
        let fail = vec![reject_start(
            "a { prop: // c\n ,0; }",
            None,
            "Unexpected whitespace before \",\" (@stylistic/scss/value-list-comma-space-before)",
            (2, 2),
        )];
        Tester::new(
            "@stylistic/scss/value-list-comma-space-before",
            json!(["never"]),
            pass,
            fail,
        )
        .with_fix(true)
        .with_custom_syntax("postcss-scss")
        .test();
    }

    #[test]
    fn stylelint_scss_never_2() {
        let pass = vec!["a { prop: 1px \\//c ,\n2px; }"];
        let fail: Vec<crate::tester::FailCase> = Vec::new();
        Tester::new(
            "@stylistic/scss/value-list-comma-space-before",
            json!(["never"]),
            pass,
            fail,
        )
        .with_fix(true)
        .with_custom_syntax("postcss-scss")
        .test();
    }
}
