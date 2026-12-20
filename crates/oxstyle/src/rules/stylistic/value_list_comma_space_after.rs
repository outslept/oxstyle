//! `@stylistic/value-list-comma-space-after` - require a single space or reject whitespace after value list commas.
//!
//! The shared comma scanner, whitespace expectation checks and fix guards live in
//! [`super::value_list_comma_newline_after`] (`run_comma_rule`). This module only parses the
//! primary option and delegates with [`CommaMode::SpaceAfter`].

use serde_json::Value;

use super::common::{Expectation, report_charset_warning};
use super::value_list_comma_newline_after::{CommaMode, expectation_from_primary, run_comma_rule};
use crate::{context::LintContext, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Require a single space or disallow whitespace after the commas of value lists.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/value-list-comma-space-after/README.md>
    ///
    /// ### What it does
    ///
    /// Enforces `"always"` (one space after every value list comma), `"never"` (no whitespace),
    /// or the `-single-line` variants in single-line value lists only. The fixer replaces the
    /// whole leading whitespace run after a comma with one space or nothing.
    ///
    /// ### Why is this bad?
    ///
    /// Consistent comma spacing keeps value lists readable and easy to scan.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for `"always"`:
    /// ```css
    /// a { background-size: 0,0; }
    /// ```
    ///
    /// Examples of **correct** code for `"always"`:
    /// ```css
    /// a { background-size: 0, 0; }
    /// ```
    "@stylistic/value-list-comma-space-after", style, fix = fix;
    #[derive(Debug, Clone, Copy)]
    pub struct StylisticValueListCommaSpaceAfter {
        /// Configured behavior: `"always"`, `"never"`, `"always-single-line"`, or
        /// `"never-single-line"`.
        expectation: Expectation,
    }
}

impl CssRule for StylisticValueListCommaSpaceAfter {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let expectation = expectation_from_primary(primary?.as_str()?, true, false)?;
        Some(Self { expectation })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        // Plain-CSS `@charset` rules are passed over; enable the core rule to check them.
        report_charset_warning(ctx, Self::NAME);
        run_comma_rule(ctx, Self::NAME, self.expectation, CommaMode::SpaceAfter);
    }
}

crate::impl_rule_runner!(StylisticValueListCommaSpaceAfter, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::StylisticValueListCommaSpaceAfter;

    use crate::tester::{ExpectedWarning, FailCase, Tester, reject, reject_start};

    const NAME: &str = StylisticValueListCommaSpaceAfter::NAME;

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
            "a { b: url (a(b,c).png) 1px; }",
            "a { b: 1, a\\,b; }",
            "a { b: 1, fo\\6f(1,2); }",
            "a { background-size: 0 , 0; }",
            "a { background-size: 0, 0; }",
            "a::before { content: \"foo,bar,baz\"; }",
            "a { transform: translate(1,1); }",
            "a { background: url(http://x/y.png), url(http://x/z.png); }",
        ];
        let fail = vec![
            reject_start(
                "a { b: 1, a\\\\,b; }",
                Some("a { b: 1, a\\\\, b; }"),
                "Expected single space after \",\" (@stylistic/value-list-comma-space-after)",
                (1, 14),
            ),
            reject_start(
                "a { background-size: 0,0; }",
                Some("a { background-size: 0, 0; }"),
                "Expected single space after \",\" (@stylistic/value-list-comma-space-after)",
                (1, 23),
            ),
            reject_start(
                "a { background-size:\n\t0,  0; }",
                Some("a { background-size:\n\t0, 0; }"),
                "Expected single space after \",\" (@stylistic/value-list-comma-space-after)",
                (2, 3),
            ),
            reject_start(
                "a { background-size: 0,\n0; }",
                Some("a { background-size: 0, 0; }"),
                "Expected single space after \",\" (@stylistic/value-list-comma-space-after)",
                (1, 23),
            ),
            reject_start(
                "a { background-size: 0,\r\n0; }",
                Some("a { background-size: 0, 0; }"),
                "Expected single space after \",\" (@stylistic/value-list-comma-space-after)",
                (1, 23),
            ),
            reject_start(
                "a { background-size: 0,\t0; }",
                Some("a { background-size: 0, 0; }"),
                "Expected single space after \",\" (@stylistic/value-list-comma-space-after)",
                (1, 23),
            ),
            reject_start(
                "a { background-size: 0,/*1*/0; }",
                Some("a { background-size: 0, /*1*/0; }"),
                "Expected single space after \",\" (@stylistic/value-list-comma-space-after)",
                (1, 23),
            ),
            reject_partial(
                "a { background-size: 0,0,0,0; }",
                Some("a { background-size: 0, 0, 0, 0; }"),
                vec![
                    warning(
                        "Expected single space after \",\" (@stylistic/value-list-comma-space-after)",
                        Some((1, 23)),
                        None,
                    ),
                    warning(
                        "Expected single space after \",\" (@stylistic/value-list-comma-space-after)",
                        Some((1, 25)),
                        None,
                    ),
                    warning(
                        "Expected single space after \",\" (@stylistic/value-list-comma-space-after)",
                        Some((1, 27)),
                        None,
                    ),
                ],
            ),
            reject_start(
                ":root { --variable: 0,0; }",
                Some(":root { --variable: 0, 0; }"),
                "Expected single space after \",\" (@stylistic/value-list-comma-space-after)",
                (1, 22),
            ),
            reject_start(
                "a { prop: ,0; }",
                Some("a { prop: , 0; }"),
                "Expected single space after \",\" (@stylistic/value-list-comma-space-after)",
                (1, 11),
            ),
            reject_start(
                "a { --a: ,0; }",
                Some("a { --a: , 0; }"),
                "Expected single space after \",\" (@stylistic/value-list-comma-space-after)",
                (1, 10),
            ),
            reject_partial(
                "a { pr,op: 0,0; }",
                Some("a { pr,op: 0, 0; }"),
                vec![
                    warning(
                        "Expected single space after \",\" (@stylistic/value-list-comma-space-after)",
                        Some((1, 7)),
                        None,
                    ),
                    warning(
                        "Expected single space after \",\" (@stylistic/value-list-comma-space-after)",
                        Some((1, 13)),
                        None,
                    ),
                ],
            ),
            reject_partial(
                "a{b: 0,0,0,0,0,0,0,0; }",
                Some("a{b: 0, 0, 0, 0, 0, 0, 0, 0; }"),
                vec![
                    warning(
                        "Expected single space after \",\" (@stylistic/value-list-comma-space-after)",
                        Some((1, 7)),
                        None,
                    ),
                    warning(
                        "Expected single space after \",\" (@stylistic/value-list-comma-space-after)",
                        Some((1, 9)),
                        None,
                    ),
                    warning(
                        "Expected single space after \",\" (@stylistic/value-list-comma-space-after)",
                        Some((1, 11)),
                        None,
                    ),
                    warning(
                        "Expected single space after \",\" (@stylistic/value-list-comma-space-after)",
                        Some((1, 13)),
                        None,
                    ),
                    warning(
                        "Expected single space after \",\" (@stylistic/value-list-comma-space-after)",
                        Some((1, 15)),
                        None,
                    ),
                    warning(
                        "Expected single space after \",\" (@stylistic/value-list-comma-space-after)",
                        Some((1, 17)),
                        None,
                    ),
                    warning(
                        "Expected single space after \",\" (@stylistic/value-list-comma-space-after)",
                        Some((1, 19)),
                        None,
                    ),
                ],
            ),
            reject_start(
                "a { background: url(http://x/y.png),url(http://x/z.png); }",
                Some("a { background: url(http://x/y.png), url(http://x/z.png); }"),
                "Expected single space after \",\" (@stylistic/value-list-comma-space-after)",
                (1, 36),
            ),
            reject_start(
                "a { b: a//b,2px; }",
                Some("a { b: a//b, 2px; }"),
                "Expected single space after \",\" (@stylistic/value-list-comma-space-after)",
                (1, 12),
            ),
            reject_start(
                "a { b: url(x'y),c; }",
                Some("a { b: url(x'y), c; }"),
                "Expected single space after \",\" (@stylistic/value-list-comma-space-after)",
                (1, 16),
            ),
            reject_start(
                "a { b: url(x(y),c; }",
                Some("a { b: url(x(y), c; }"),
                "Expected single space after \",\" (@stylistic/value-list-comma-space-after)",
                (1, 16),
            ),
            reject_start(
                "a { b: url(x\\)(y),c; }",
                Some("a { b: url(x\\)(y), c; }"),
                "Expected single space after \",\" (@stylistic/value-list-comma-space-after)",
                (1, 18),
            ),
            reject_start(
                "a { b: \"a\\\\\",c; }",
                Some("a { b: \"a\\\\\", c; }"),
                "Expected single space after \",\" (@stylistic/value-list-comma-space-after)",
                (1, 13),
            ),
            reject_start(
                "a { b: 1,url(a(b)c.png) 2px; }",
                Some("a { b: 1, url(a(b)c.png) 2px; }"),
                "Expected single space after \",\" (@stylistic/value-list-comma-space-after)",
                (1, 9),
            ),
            reject_start(
                "a { --b: 1,url(a(b)c:d) 2px; }",
                Some("a { --b: 1, url(a(b)c:d) 2px; }"),
                "Expected single space after \",\" (@stylistic/value-list-comma-space-after)",
                (1, 11),
            ),
            reject_start(
                "a { b: 1,url (a \")\" b) 2px; }",
                None,
                "Expected single space after \",\" (@stylistic/value-list-comma-space-after)",
                (1, 9),
            ),
        ];
        Tester::new(NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_css_never() {
        let pass = vec![
            "a { background-size: 0 ,0; }",
            "a { background-size: 0,0; }",
            "a::before { content: \"foo, bar, baz\"; }",
            "a { transform: translate(1, 1); }",
        ];
        let fail = vec![
            reject_start(
                "a { b: url a (y,\nz)(b\"c)d\") 1; }",
                None,
                "Unexpected whitespace after \",\" (@stylistic/value-list-comma-space-after)",
                (1, 16),
            ),
            reject_start(
                "a { background-size: 0, 0; }",
                Some("a { background-size: 0,0; }"),
                "Unexpected whitespace after \",\" (@stylistic/value-list-comma-space-after)",
                (1, 23),
            ),
            reject_start(
                "a { prop: , 0; }",
                Some("a { prop: ,0; }"),
                "Unexpected whitespace after \",\" (@stylistic/value-list-comma-space-after)",
                (1, 11),
            ),
            reject_start(
                "a { background-size: 0,  0; }",
                Some("a { background-size: 0,0; }"),
                "Unexpected whitespace after \",\" (@stylistic/value-list-comma-space-after)",
                (1, 23),
            ),
            reject_start(
                "a { background-size: 0,\n0; }",
                Some("a { background-size: 0,0; }"),
                "Unexpected whitespace after \",\" (@stylistic/value-list-comma-space-after)",
                (1, 23),
            ),
            reject_start(
                "a { background-size: 0,\r\n0; }",
                Some("a { background-size: 0,0; }"),
                "Unexpected whitespace after \",\" (@stylistic/value-list-comma-space-after)",
                (1, 23),
            ),
            reject_start(
                "a { background-size: 0,\t0; }",
                Some("a { background-size: 0,0; }"),
                "Unexpected whitespace after \",\" (@stylistic/value-list-comma-space-after)",
                (1, 23),
            ),
            reject_start(
                "a { background-size: 0, /*1*/ 0; }",
                Some("a { background-size: 0,/*1*/ 0; }"),
                "Unexpected whitespace after \",\" (@stylistic/value-list-comma-space-after)",
                (1, 23),
            ),
            reject_partial(
                "a { background-size: 0, 0, 0, 0 ; }",
                Some("a { background-size: 0,0,0,0 ; }"),
                vec![
                    warning(
                        "Unexpected whitespace after \",\" (@stylistic/value-list-comma-space-after)",
                        Some((1, 23)),
                        None,
                    ),
                    warning(
                        "Unexpected whitespace after \",\" (@stylistic/value-list-comma-space-after)",
                        Some((1, 26)),
                        None,
                    ),
                    warning(
                        "Unexpected whitespace after \",\" (@stylistic/value-list-comma-space-after)",
                        Some((1, 29)),
                        None,
                    ),
                ],
            ),
            reject_start(
                ":root { --variable: 0, 0; }",
                Some(":root { --variable: 0,0; }"),
                "Unexpected whitespace after \",\" (@stylistic/value-list-comma-space-after)",
                (1, 22),
            ),
            reject_start(
                "a { b: 1, url(a\"b) 2px; }",
                None,
                "Unexpected whitespace after \",\" (@stylistic/value-list-comma-space-after)",
                (1, 9),
            ),
            reject_start(
                "a { b: url(/* c */ a \") , b\" ) 1px/2px, \"; c: \"d\" }",
                Some("a { b: url(/* c */ a \") ,b\" ) 1px/2px, \"; c: \"d\" }"),
                "Unexpected whitespace after \",\" (@stylistic/value-list-comma-space-after)",
                (1, 25),
            ),
            reject_start(
                "a { b: x $url(a\"/*)\"b) 1px, 3px; }",
                Some("a { b: x $url(a\"/*)\"b) 1px,3px; }"),
                "Unexpected whitespace after \",\" (@stylistic/value-list-comma-space-after)",
                (1, 27),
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
            "a { background-size: 0, 0; }",
            "a { background-size: 0, 0;\n}",
            "a { background-size: 0, 0;\r\n}",
            "a { background-size: 0\n,0}",
            "a { background-size: 0\r\n,0}",
            "a::before { content: \"foo,bar,baz\"; }",
            "a { transform: translate(1,1); }",
        ];
        let fail = vec![
            reject_start(
                "a { prop: ,0; }",
                Some("a { prop: , 0; }"),
                "Expected single space after \",\" in a single-line list (@stylistic/value-list-comma-space-after)",
                (1, 11),
            ),
            reject_start(
                "a { background-size: 0,0; }",
                Some("a { background-size: 0, 0; }"),
                "Expected single space after \",\" in a single-line list (@stylistic/value-list-comma-space-after)",
                (1, 23),
            ),
            reject_start(
                "a { background-size: 0,0;\n}",
                Some("a { background-size: 0, 0;\n}"),
                "Expected single space after \",\" in a single-line list (@stylistic/value-list-comma-space-after)",
                (1, 23),
            ),
            reject_start(
                "a { background-size: 0,0;\r\n}",
                Some("a { background-size: 0, 0;\r\n}"),
                "Expected single space after \",\" in a single-line list (@stylistic/value-list-comma-space-after)",
                (1, 23),
            ),
            reject_start(
                "a { background-size: 0,  0; }",
                Some("a { background-size: 0, 0; }"),
                "Expected single space after \",\" in a single-line list (@stylistic/value-list-comma-space-after)",
                (1, 23),
            ),
            reject_start(
                "a { background-size: 0,\t0; }",
                Some("a { background-size: 0, 0; }"),
                "Expected single space after \",\" in a single-line list (@stylistic/value-list-comma-space-after)",
                (1, 23),
            ),
        ];
        Tester::new(NAME, json!(["always-single-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_css_never_single_line() {
        let pass = vec![
            "a { background-size: 0 ,0; }",
            "a { background-size: 0,0; }",
            "a { background-size: 0,0;\n}",
            "a { background-size: 0,0;\r\n}",
            "a { background-size: 0\n,  0}",
            "a { background-size: 0\r\n,  0}",
            "a::before { content: \"foo, bar, baz\"; }",
            "a { transform: translate(1, 1); }",
        ];
        let fail = vec![
            reject_start(
                "a { prop: , 0; }",
                Some("a { prop: ,0; }"),
                "Unexpected whitespace after \",\" in a single-line list (@stylistic/value-list-comma-space-after)",
                (1, 11),
            ),
            reject_start(
                "a { background-size: 0, 0; }",
                Some("a { background-size: 0,0; }"),
                "Unexpected whitespace after \",\" in a single-line list (@stylistic/value-list-comma-space-after)",
                (1, 23),
            ),
            reject_start(
                "a { background-size: 0, 0;\n}",
                Some("a { background-size: 0,0;\n}"),
                "Unexpected whitespace after \",\" in a single-line list (@stylistic/value-list-comma-space-after)",
                (1, 23),
            ),
            reject_start(
                "a { background-size: 0, 0;\r\n}",
                Some("a { background-size: 0,0;\r\n}"),
                "Unexpected whitespace after \",\" in a single-line list (@stylistic/value-list-comma-space-after)",
                (1, 23),
            ),
            reject_start(
                "a { background-size: 0,  0; }",
                Some("a { background-size: 0,0; }"),
                "Unexpected whitespace after \",\" in a single-line list (@stylistic/value-list-comma-space-after)",
                (1, 23),
            ),
            reject_start(
                "a { background-size: 0,\t0; }",
                Some("a { background-size: 0,0; }"),
                "Unexpected whitespace after \",\" in a single-line list (@stylistic/value-list-comma-space-after)",
                (1, 23),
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
            "a { b: x,\u{b}y; }",
            Some("a { b: x, \u{b}y; }"),
            "Expected single space after \",\" (@stylistic/value-list-comma-space-after)",
            (1, 9, 1, 10),
        )];
        Tester::new(NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_css_never_no_break_space() {
        let pass: Vec<&str> = Vec::new();
        let fail = vec![reject(
            "a { b: x, \u{a0}y; }",
            Some("a { b: x,\u{a0}y; }"),
            "Unexpected whitespace after \",\" (@stylistic/value-list-comma-space-after)",
            (1, 9, 1, 10),
        )];
        Tester::new(NAME, json!(["never"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_less_always() {
        let pass: Vec<&str> = Vec::new();
        let fail = vec![reject_start(
            "a { b: c\\/ / d 1px,2px; }",
            Some("a { b: c\\/ / d 1px, 2px; }"),
            "Expected single space after \",\" (@stylistic/less/value-list-comma-space-after)",
            (1, 19),
        )];
        Tester::new(
            "@stylistic/less/value-list-comma-space-after",
            json!(["always"]),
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
        let fail = vec![
            reject_start(
                "a { b: url(#{f(a)}//c/a.png),url(d); }",
                Some("a { b: url(#{f(a)}//c/a.png), url(d); }"),
                "Expected single space after \",\" (@stylistic/scss/value-list-comma-space-after)",
                (1, 29),
            ),
            reject_partial(
                "a { b: 1px // c\u{c},2px ,3px; }",
                Some("a { b: 1px // c\u{c}, 2px , 3px; }"),
                vec![
                    warning(
                        "Expected single space after \",\" (@stylistic/scss/value-list-comma-space-after)",
                        Some((1, 17)),
                        None,
                    ),
                    warning(
                        "Expected single space after \",\" (@stylistic/scss/value-list-comma-space-after)",
                        Some((1, 22)),
                        None,
                    ),
                ],
            ),
        ];
        Tester::new(
            "@stylistic/scss/value-list-comma-space-after",
            json!(["always"]),
            pass,
            fail,
        )
        .with_fix(true)
        .with_custom_syntax("postcss-scss")
        .test();
    }
}
