//! `@stylistic/value-list-comma-newline-before` - require or reject whitespace before value list commas.
//!
//! The shared comma scanner, whitespace expectation checks and fix guards live in
//! [`super::value_list_comma_newline_after`] (`run_comma_rule`). This module only parses the
//! primary option and delegates with [`CommaMode::NewlineBefore`].

use serde_json::Value;

use super::common::{Expectation, report_charset_warning};
use super::value_list_comma_newline_after::{CommaMode, expectation_from_primary, run_comma_rule};
use crate::{context::LintContext, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Require or disallow whitespace before the commas of value lists.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/value-list-comma-newline-before/README.md>
    ///
    /// ### What it does
    ///
    /// Enforces `"always"` (a newline before every value list comma),
    /// `"always-multi-line"` (a newline before commas of multi-line declarations only),
    /// or `"never-multi-line"` (no whitespace before commas of multi-line declarations).
    /// For `"always"` options, spaces and tabs in front of the comma are treated as its
    /// indentation and stay after the inserted line break.
    ///
    /// ### Why is this bad?
    ///
    /// Choose one comma placement convention for value lists so multi-line values read
    /// consistently.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for `"always"`:
    /// ```css
    /// a { background-size: 0, 0; }
    /// ```
    ///
    /// Examples of **correct** code for `"always"`:
    /// ```css
    /// a { background-size: 0
    /// , 0; }
    /// ```
    "@stylistic/value-list-comma-newline-before", style, fix = fix;
    #[derive(Debug, Clone, Copy)]
    pub struct StylisticValueListCommaNewlineBefore {
        /// Configured behavior: `"always"`, `"always-multi-line"`, or `"never-multi-line"`.
        expectation: Expectation,
    }
}

impl CssRule for StylisticValueListCommaNewlineBefore {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let expectation = expectation_from_primary(primary?.as_str()?, false, true)?;
        Some(Self { expectation })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        // Plain-CSS `@charset` rules are passed over; enable the core rule to check them.
        report_charset_warning(ctx, Self::NAME);
        run_comma_rule(ctx, Self::NAME, self.expectation, CommaMode::NewlineBefore);
    }
}

crate::impl_rule_runner!(StylisticValueListCommaNewlineBefore, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::StylisticValueListCommaNewlineBefore;

    use crate::tester::{ExpectedWarning, FailCase, Tester, reject_start};

    const NAME: &str = StylisticValueListCommaNewlineBefore::NAME;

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
            "a { b: 1\n,a\\\n,b; }",
            "a { background-size: 0\n,0\n,0; }",
            "a { background-size: 0\n\n,0\n\n,0; }",
            "a { background-size: 0\n,  0\n,\t0; }",
            "a { background-size: 0\r\n,  0\r\n,\t0; }",
            "a { background-size: 0\r\n\r\n,  0\r\n,\t0; }",
            "a { background-size: 0\n    ,0\n,0; }",
            "a { background-size: 0\n\t\t,0\n,0; }",
            "a { background-size: 0\r\n\t\t,0\r\n,0; }",
            "a::before { content: \"foo,bar,baz\"; }",
            "a { transform: translate(1,1); }",
            "a { background: url(http://x/y.png)\n,url(http://x/z.png); }",
        ];
        let fail = vec![
            reject_start(
                "a { background-size: 0, 0; }",
                Some("a { background-size: 0\n, 0; }"),
                "Expected newline before \",\" (@stylistic/value-list-comma-newline-before)",
                (1, 23),
            ),
            reject_start(
                "a { background-size: 0 , 0; }",
                Some("a { background-size: 0\n , 0; }"),
                "Expected newline before \",\" (@stylistic/value-list-comma-newline-before)",
                (1, 24),
            ),
            reject_start(
                "a { background-size: 0  , 0; }",
                Some("a { background-size: 0\n  , 0; }"),
                "Expected newline before \",\" (@stylistic/value-list-comma-newline-before)",
                (1, 25),
            ),
            reject_start(
                "a { background-size: 0\t, 0; }",
                Some("a { background-size: 0\n\t, 0; }"),
                "Expected newline before \",\" (@stylistic/value-list-comma-newline-before)",
                (1, 24),
            ),
            reject_start(
                "a { background: url(http://x/y.png),url(http://x/z.png); }",
                Some("a { background: url(http://x/y.png)\n,url(http://x/z.png); }"),
                "Expected newline before \",\" (@stylistic/value-list-comma-newline-before)",
                (1, 36),
            ),
            reject_start(
                "a { background-size: 0/*comment*/, 0; }",
                Some("a { background-size: 0/*comment*/\n, 0; }"),
                "Expected newline before \",\" (@stylistic/value-list-comma-newline-before)",
                (1, 34),
            ),
            reject_start(
                "a { prop:,0; }",
                Some("a { prop:\n,0; }"),
                "Expected newline before \",\" (@stylistic/value-list-comma-newline-before)",
                (1, 10),
            ),
            reject_start(
                "a { prop: ,0; }",
                Some("a { prop:\n ,0; }"),
                "Expected newline before \",\" (@stylistic/value-list-comma-newline-before)",
                (1, 11),
            ),
            reject_start(
                "a { --a:,0; }",
                Some("a { --a:\n,0; }"),
                "Expected newline before \",\" (@stylistic/value-list-comma-newline-before)",
                (1, 9),
            ),
            reject_partial(
                "a { prop:,0,0; }",
                Some("a { prop:\n,0\n,0; }"),
                vec![
                    warning(
                        "Expected newline before \",\" (@stylistic/value-list-comma-newline-before)",
                        Some((1, 10)),
                        None,
                    ),
                    warning(
                        "Expected newline before \",\" (@stylistic/value-list-comma-newline-before)",
                        Some((1, 12)),
                        None,
                    ),
                ],
            ),
            reject_start(
                "a { prop:/*c*/,0; }",
                Some("a { prop:/*c*/\n,0; }"),
                "Expected newline before \",\" (@stylistic/value-list-comma-newline-before)",
                (1, 15),
            ),
            reject_partial(
                "a { pr,op: 0,0; }",
                Some("a { pr,op: 0\n,0; }"),
                vec![
                    warning(
                        "Expected newline before \",\" (@stylistic/value-list-comma-newline-before)",
                        Some((1, 7)),
                        None,
                    ),
                    warning(
                        "Expected newline before \",\" (@stylistic/value-list-comma-newline-before)",
                        Some((1, 13)),
                        None,
                    ),
                ],
            ),
            reject_start(
                "a { b: 1 (a,[b) 2px; }",
                None,
                "Expected newline before \",\" (@stylistic/value-list-comma-newline-before)",
                (1, 12),
            ),
            reject_start(
                "a { --b: (a,{b); }",
                None,
                "Expected newline before \",\" (@stylistic/value-list-comma-newline-before)",
                (1, 12),
            ),
            reject_start(
                "a { b: (a[b],c); }",
                Some("a { b: (a[b]\n,c); }"),
                "Expected newline before \",\" (@stylistic/value-list-comma-newline-before)",
                (1, 13),
            ),
            reject_start(
                "a { b: (a{b,c); }",
                Some("a { b: (a{b\n,c); }"),
                "Expected newline before \",\" (@stylistic/value-list-comma-newline-before)",
                (1, 12),
            ),
        ];
        Tester::new(NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_css_always_multi_line() {
        let pass = vec![
            "a { background-size: 0\n,0\n,0; }",
            "a { background-size: 0\n,  0\n,\t0; }",
            "a { background-size: 0\r\n,  0\r\n,\t0; }",
            "a { background-size: 0, 0; }",
            "a { background-size: 0, 0;\n}",
            "a { background-size: 0, 0;\r\n}",
        ];
        let fail = vec![
            reject_start(
                "a { b: 1\n,a\\ ,b; }",
                Some("a { b: 1\n,a\\ \n,b; }"),
                "Expected newline before \",\" in a multi-line list (@stylistic/value-list-comma-newline-before)",
                (2, 5),
            ),
            reject_start(
                "a { background-size: 0\n, 0, 0; }",
                Some("a { background-size: 0\n, 0\n, 0; }"),
                "Expected newline before \",\" in a multi-line list (@stylistic/value-list-comma-newline-before)",
                (2, 4),
            ),
            reject_start(
                "a { background-size: 0\n, 0 , 0; }",
                Some("a { background-size: 0\n, 0\n , 0; }"),
                "Expected newline before \",\" in a multi-line list (@stylistic/value-list-comma-newline-before)",
                (2, 5),
            ),
            reject_start(
                "a { background-size: 0\r\n, 0 , 0; }",
                Some("a { background-size: 0\r\n, 0\r\n , 0; }"),
                "Expected newline before \",\" in a multi-line list (@stylistic/value-list-comma-newline-before)",
                (2, 5),
            ),
            reject_start(
                "a { background-size: 0\n, 0\t, 0; }",
                Some("a { background-size: 0\n, 0\n\t, 0; }"),
                "Expected newline before \",\" in a multi-line list (@stylistic/value-list-comma-newline-before)",
                (2, 5),
            ),
            reject_start(
                "a { b: 1 (a,[b) 2px\n,3px; }",
                None,
                "Expected newline before \",\" in a multi-line list (@stylistic/value-list-comma-newline-before)",
                (1, 12),
            ),
        ];
        Tester::new(NAME, json!(["always-multi-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_css_never_multi_line() {
        let pass = vec![
            "a { b: 1,a\\ ,b\n2px; }",
            "a { background-size: 0,\n0,\n0; }",
            "a { background-size: 0 ,0; }",
            "a { background-size: 0 ,0;\n}",
        ];
        let fail = vec![
            reject_start(
                "a { b: url a (y\n,z)(b\"c)d\") 1; }",
                None,
                "Unexpected whitespace before \",\" in a multi-line list (@stylistic/value-list-comma-newline-before)",
                (2, 1),
            ),
            reject_start(
                "a { b: 1 url (\n,\"b)c\") 2px; }",
                None,
                "Unexpected whitespace before \",\" in a multi-line list (@stylistic/value-list-comma-newline-before)",
                (2, 1),
            ),
            reject_start(
                "a { b: 1,\n a\\\n,b; }",
                None,
                "Unexpected whitespace before \",\" in a multi-line list (@stylistic/value-list-comma-newline-before)",
                (3, 1),
            ),
            reject_start(
                "a { background-size: 0,\n0\n, 0; }",
                Some("a { background-size: 0,\n0, 0; }"),
                "Unexpected whitespace before \",\" in a multi-line list (@stylistic/value-list-comma-newline-before)",
                (3, 1),
            ),
            reject_start(
                "a { background-size: 0,\r\n0\r\n, 0; }",
                Some("a { background-size: 0,\r\n0, 0; }"),
                "Unexpected whitespace before \",\" in a multi-line list (@stylistic/value-list-comma-newline-before)",
                (3, 1),
            ),
            reject_start(
                "a { background-size: 0\n,\t0,\n0; }",
                Some("a { background-size: 0,\t0,\n0; }"),
                "Unexpected whitespace before \",\" in a multi-line list (@stylistic/value-list-comma-newline-before)",
                (2, 1),
            ),
            reject_start(
                "a { background-size: 0\r\n,\t0,\r\n0; }",
                Some("a { background-size: 0,\t0,\r\n0; }"),
                "Unexpected whitespace before \",\" in a multi-line list (@stylistic/value-list-comma-newline-before)",
                (2, 1),
            ),
            reject_start(
                "a { prop:\n,0,\n0; }",
                Some("a { prop:,0,\n0; }"),
                "Unexpected whitespace before \",\" in a multi-line list (@stylistic/value-list-comma-newline-before)",
                (2, 1),
            ),
        ];
        Tester::new(NAME, json!(["never-multi-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_css_always_with_colon_space_after() {
        let pass: Vec<&str> = Vec::new();
        let fail = vec![reject_start(
            "a { b: ,c }",
            None,
            "Expected newline before \",\" (@stylistic/value-list-comma-newline-before)",
            (1, 8),
        )];
        Tester::new(NAME, json!(["always"]), pass, fail)
            .with_extra_rules(json!({"@stylistic/declaration-colon-space-after": "always"}))
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_css_always_with_colon_space_after_single_line() {
        let pass: Vec<&str> = Vec::new();
        let fail = vec![reject_partial(
            "a { b:,c,d }",
            Some("a { b:\n,c\n,d }"),
            vec![
                warning(
                    "Expected newline before \",\" (@stylistic/value-list-comma-newline-before)",
                    Some((1, 7)),
                    None,
                ),
                warning(
                    "Expected newline before \",\" (@stylistic/value-list-comma-newline-before)",
                    Some((1, 9)),
                    None,
                ),
                warning(
                    "Expected single space after \":\" with a single-line declaration (@stylistic/declaration-colon-space-after)",
                    Some((1, 7)),
                    None,
                ),
            ],
        )];
        Tester::new(NAME, json!(["always"]), pass, fail)
            .with_extra_rules(
                json!({"@stylistic/declaration-colon-space-after": "always-single-line"}),
            )
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_css_never_multi_line_with_colon_newline_after() {
        let pass: Vec<&str> = Vec::new();
        let fail = vec![reject_partial(
            "a { b: /*c*/\n,d }",
            Some("a { b:\n/*c*/,d }"),
            vec![
                warning(
                    "Expected newline after \":\" (@stylistic/declaration-colon-newline-after)",
                    Some((1, 12)),
                    Some((1, 13)),
                ),
                warning(
                    "Unexpected whitespace before \",\" in a multi-line list (@stylistic/value-list-comma-newline-before)",
                    Some((2, 1)),
                    None,
                ),
            ],
        )];
        Tester::new(NAME, json!(["never-multi-line"]), pass, fail)
            .with_extra_rules(json!({"@stylistic/declaration-colon-newline-after": "always"}))
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_css_never_multi_line_with_comma_space_before_single_line() {
        let pass: Vec<&str> = Vec::new();
        let fail = vec![reject_start(
            "a { b: 1 url (\n,\"b)c\") 2px; }",
            None,
            "Unexpected whitespace before \",\" in a multi-line list (@stylistic/value-list-comma-newline-before)",
            (2, 1),
        )];
        Tester::new(NAME, json!(["never-multi-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_less_always() {
        let pass = vec![
            "a { b: 1px // a , b\n,2px; }",
            "a {\n\tb: url(http://x) // c\n\t,'y';\n}",
        ];
        let fail = vec![
            reject_start(
                "a { b: \"extend(x)\",0; }",
                Some("a { b: \"extend(x)\"\n,0; }"),
                "Expected newline before \",\" (@stylistic/less/value-list-comma-newline-before)",
                (1, 19),
            ),
            reject_start(
                "a {\n\tb: 'x', // a , b\n\t\t'y';\n}",
                Some("a {\n\tb: 'x'\n, // a , b\n\t\t'y';\n}"),
                "Expected newline before \",\" (@stylistic/less/value-list-comma-newline-before)",
                (2, 8),
            ),
        ];
        Tester::new(
            "@stylistic/less/value-list-comma-newline-before",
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
        let fail = vec![
            reject_start(
                "a {\n\tb: 'x' // c\n\t,'y';\n}",
                None,
                "Unexpected whitespace before \",\" in a multi-line list (@stylistic/less/value-list-comma-newline-before)",
                (3, 2),
            ),
            reject_start(
                "a { prop: // c\n ,0,\n1; }",
                None,
                "Unexpected whitespace before \",\" in a multi-line list (@stylistic/less/value-list-comma-newline-before)",
                (2, 2),
            ),
        ];
        Tester::new(
            "@stylistic/less/value-list-comma-newline-before",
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
        let pass = vec!["a { prop: // c\n,0; }"];
        let fail = vec![
            reject_start(
                "a { prop: 1px // c\r,0; }",
                Some("a { prop: 1px // c\r\n,0; }"),
                "Expected newline before \",\" (@stylistic/scss/value-list-comma-newline-before)",
                (1, 20),
            ),
            reject_start(
                "a { prop: url (,b[c) 2px; }",
                Some("a { prop: url (\n,b[c) 2px; }"),
                "Expected newline before \",\" (@stylistic/scss/value-list-comma-newline-before)",
                (1, 16),
            ),
        ];
        Tester::new(
            "@stylistic/scss/value-list-comma-newline-before",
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
        let pass = vec!["a { prop: 1px \\//c ,\n2px; }"];
        let fail = vec![reject_start(
            "a { prop: // c\n ,0,\n1; }",
            None,
            "Unexpected whitespace before \",\" in a multi-line list (@stylistic/scss/value-list-comma-newline-before)",
            (2, 2),
        )];
        Tester::new(
            "@stylistic/scss/value-list-comma-newline-before",
            json!(["never-multi-line"]),
            pass,
            fail,
        )
        .with_fix(true)
        .with_custom_syntax("postcss-scss")
        .test();
    }
}
