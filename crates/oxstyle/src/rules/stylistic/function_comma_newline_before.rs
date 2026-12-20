//! Requires a newline or disallows whitespace before commas in function arguments
//! (`@stylistic/function-comma-newline-before`).
//!
//! Shares the declaration walk, value parser and address/comment fix guards in
//! `function_comma_space_after.rs`, configured with the `"before"` comma position.

use serde_json::Value;

use super::common::{Expectation, report_charset_warning};
use super::function_comma_space_after::{
    CommaConfig, CommaFixPosition, parse_comma_secondary, run_comma_checker,
};
use crate::{context::LintContext, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Require a newline before the commas of function arguments.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/function-comma-newline-before/README.md>
    ///
    /// ### What it does
    ///
    /// Enforces `"always"`, `"always-multi-line"` or `"never-multi-line"` before commas
    /// in function arguments. `ignoreFunctions` accepts names and `/regex/` patterns and
    /// skips nested calls inside a matching function. Bare `url(...)` addresses are
    /// ignored; quoted `url("...")` addresses are checked as calls.
    ///
    /// ### Why is this bad?
    ///
    /// Arguments with inconsistent breaks before their separating commas are hard to
    /// scan. The rule autofixes violations with the file's line-break style, except where
    /// removing whitespace would pull the comma into an inline comment or change address
    /// tokenization.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for `"always"`:
    /// ```css
    /// a { transform: translate(1,1) }
    /// ```
    ///
    /// Examples of **correct** code for `"always"`:
    /// ```css
    /// a { transform: translate(1
    ///   ,1) }
    /// ```
    "@stylistic/function-comma-newline-before", style, fix = fix;
    #[derive(Debug, Clone)]
    pub struct StylisticFunctionCommaNewlineBefore {
        /// Primary expectation, comma side, and compiled `ignoreFunctions` matchers.
        config: CommaConfig,
    }
}

impl CssRule for StylisticFunctionCommaNewlineBefore {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        let expectation = Expectation::parse(primary?.as_str()?)?;
        if !matches!(
            expectation,
            Expectation::Always | Expectation::AlwaysMultiLine | Expectation::NeverMultiLine
        ) {
            return None;
        }
        let ignore_functions = parse_comma_secondary(secondary, &["ignoreFunctions"])?;
        Some(Self {
            config: CommaConfig {
                expectation,
                position: CommaFixPosition::Before,
                ignore_functions,
            },
        })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        // Stylistic reports the charset warning from every rule run for parity.
        report_charset_warning(ctx, Self::NAME);
        run_comma_checker(ctx, Self::NAME, &self.config, true);
    }
}

crate::impl_rule_runner!(StylisticFunctionCommaNewlineBefore, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::tester::{FailCase, Tester, reject_message, reject_messages, reject_start};

    const CSS_RULE_NAME: &str = "@stylistic/function-comma-newline-before";
    const SCSS_RULE_NAME: &str = "@stylistic/scss/function-comma-newline-before";
    const LESS_RULE_NAME: &str = "@stylistic/less/function-comma-newline-before";

    fn reject_warnings_start<'a>(
        code: &'a str,
        fixed: impl Into<Option<&'a str>>,
        warnings: Vec<(String, usize, usize)>,
    ) -> FailCase<'a> {
        let messages = warnings
            .iter()
            .map(|(message, _, _)| message.clone())
            .collect();
        let mut case = reject_messages(code, fixed, messages);
        for (warning, (_, line, column)) in case.warnings.iter_mut().zip(warnings) {
            warning.span = Some(((line, column), None));
        }
        case
    }

    #[test]
    fn stylelint_always_a_comment_own_line_front_comma_single() {
        let pass: &[&str] = &[
            "a::before { content: \"func(foo ,bar ,baz)\"; }",
            "a::before { background: url('func(foo,bar,baz)'); }",
            "a { background-size: 0\n, 0\n, 0; }",
            "a { transform: translate(1\n,1); }",
            "a { transform: translate(1\r\n, 1); }",
            "a { transform: translate(1\n\n,1); }",
            "a { transform: translate(1\r\n\r\n, 1); }",
            "a { transform: color(rgb(0\n\t, 0\n\t,0) lightness(50%)); }",
            "a { transform: color(rgb(0\n  , 0\n  ,0) lightness(50%)); }",
            "a {\n  transform: translate(\n    1px /* comment */\n    ,1px\n  );\n}",
            "a { background: image-set(url(//cdn/a.png) 1x\n,url(//cdn/b.png) 2x); }",
            "a { b: f(x/*/*q,w*/y); }",
        ];
        let fail: &[FailCase] = &[
            reject_start(
                "a {\n\tb: f(1\n\t\t/* comment */ ,2);\n}",
                "a {\n\tb: f(1\n\t\t/* comment */\n,2);\n}",
                "Expected newline before \",\"",
                (3, 17),
            ),
            reject_start(
                "a { b: url(\"x\", f(1)); }",
                "a { b: url(\"x\"\n, f(1)); }",
                "Expected newline before \",\"",
                (1, 15),
            ),
            reject_start(
                "a { transform: translate(1,1); }",
                "a { transform: translate(1\n,1); }",
                "Expected newline before \",\"",
                (1, 27),
            ),
            reject_start(
                "a\r\n{ transform: translate(1,1); }",
                "a\r\n{ transform: translate(1\r\n,1); }",
                "Expected newline before \",\"",
                (2, 25),
            ),
            reject_start(
                "a { transform: translate(1  ,1); }",
                "a { transform: translate(1\n,1); }",
                "Expected newline before \",\"",
                (1, 29),
            ),
            reject_start(
                "a { transform: translate(1 ,1); }",
                "a { transform: translate(1\n,1); }",
                "Expected newline before \",\"",
                (1, 28),
            ),
            reject_start(
                "a { transform: translate(1\t,1); }",
                "a { transform: translate(1\n,1); }",
                "Expected newline before \",\"",
                (1, 28),
            ),
            reject_start(
                "a { transform: color(rgb(0 , 0 \n,0) lightness(50%)); }",
                "a { transform: color(rgb(0\n, 0 \n,0) lightness(50%)); }",
                "Expected newline before \",\"",
                (1, 28),
            ),
            reject_start(
                "a { transform: color(lightness(50%) rgb(0\n, 0,0)); }",
                "a { transform: color(lightness(50%) rgb(0\n, 0\n,0)); }",
                "Expected newline before \",\"",
                (2, 4),
            ),
            reject_start(
                "a { background: image-set(url(//cdn/a.png) 1x,url(//cdn/b.png) 2x); }",
                "a { background: image-set(url(//cdn/a.png) 1x\n,url(//cdn/b.png) 2x); }",
                "Expected newline before \",\"",
                (1, 46),
            ),
            reject_start(
                "a { b: x/*/*a,b*/f(1,2)c; }",
                "a { b: x/*/*a,b*/f(1\n,2)c; }",
                "Expected newline before \",\"",
                (1, 21),
            ),
            reject_start(
                "a { b: f(x/*/*q,w*/y,2); }",
                "a { b: f(x/*/*q,w*/y\n,2); }",
                "Expected newline before \",\"",
                (1, 21),
            ),
            reject_start(
                "a { b: f(x/*/*q,w*/,2); }",
                "a { b: f(x/*/*q,w*/\n,2); }",
                "Expected newline before \",\"",
                (1, 20),
            ),
            reject_warnings_start(
                "a { b: f(a, ,c); }",
                "a { b: f(a\n,\n,c); }",
                vec![
                    ("Expected newline before \",\"".to_owned(), 1, 11),
                    ("Expected newline before \",\"".to_owned(), 1, 13),
                ],
            ),
            reject_start(
                "a { b: f(1 / ,2); }",
                "a { b: f(1 /\n,2); }",
                "Expected newline before \",\"",
                (1, 14),
            ),
            reject_start(
                "a { b: f(1,2) /*/ \" */ \"f(1,2)\"; }",
                "a { b: f(1\n,2) /*/ \" */ \"f(1,2)\"; }",
                "Expected newline before \",\"",
                (1, 11),
            ),
            reject_start(
                "a { b: 1 f(a,[b) 2px; }",
                None,
                "Expected newline before \",\"",
                (1, 13),
            ),
            reject_start(
                "a { --b: f(a,{b); }",
                None,
                "Expected newline before \",\"",
                (1, 13),
            ),
            reject_start(
                "a { b: f(a[b],c); }",
                "a { b: f(a[b]\n,c); }",
                "Expected newline before \",\"",
                (1, 14),
            ),
            reject_start(
                "a { b: f(a{b,c); }",
                "a { b: f(a{b\n,c); }",
                "Expected newline before \",\"",
                (1, 13),
            ),
        ];
        Tester::new(CSS_RULE_NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_always_multi_line() {
        let pass: &[&str] = &[
            "a::before { content: \"func(foo ,bar ,baz)\"; }",
            "a::before { background: url('func(foo,bar,baz)'); }",
            "a { background-size: 0\n, 0\n, 0; }",
            "a { transform: translate(1\n,1); }",
            "a { transform: translate(1\r\n, 1); }",
            "a { transform: color(rgb(0\n\t, 0\n\t,0) lightness(50%)); }",
            "a { transform: color(rgb(0\n  , 0\n  ,0) lightness(50%)); }",
            "a { transform: translate(1,1); }",
            "a { transform: translate(1  ,1); }",
            "a { transform: translate(1 , 1); }",
            "a { transform: translate(1\t,1); }",
            "a { background: linear-gradient(45deg\n, rgba(0, 0, 0, 1)\n, red); }",
            "a {\n  transform: translate(\n    1px /* comment */\n    ,1px\n  );\n}",
        ];
        let fail: &[FailCase] = &[
            reject_start(
                "a { transform: color(rgb(0\n, 0, 0) lightness(50%)); }",
                "a { transform: color(rgb(0\n, 0\n, 0) lightness(50%)); }",
                "Expected newline before \",\" in a multi-line function",
                (2, 4),
            ),
            reject_start(
                "a { transform: color(rgb(0\r\n, 0, 0) lightness(50%)); }",
                "a { transform: color(rgb(0\r\n, 0\r\n, 0) lightness(50%)); }",
                "Expected newline before \",\" in a multi-line function",
                (2, 4),
            ),
            reject_start(
                "a { transform: color(lightness(50%) rgb(0,0\n,0)); }",
                "a { transform: color(lightness(50%) rgb(0\n,0\n,0)); }",
                "Expected newline before \",\" in a multi-line function",
                (1, 42),
            ),
            reject_start(
                "a { background: linear-gradient(45deg\n, rgba(0\n, 0, 0\n, 1)\n, red); }",
                "a { background: linear-gradient(45deg\n, rgba(0\n, 0\n, 0\n, 1)\n, red); }",
                "Expected newline before \",\" in a multi-line function",
                (3, 4),
            ),
            reject_start(
                "a { b: f(x/*/*q,w*/y,2\n); }",
                "a { b: f(x/*/*q,w*/y\n,2\n); }",
                "Expected newline before \",\" in a multi-line function",
                (1, 21),
            ),
        ];
        Tester::new(CSS_RULE_NAME, json!(["always-multi-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_never_multi_line_a_break_front_last_comma_nested_call() {
        let pass: &[&str] = &[
            "a::before { content: \"func(foo\n,bar\n,baz)\"; }",
            "a::before { background: url('func(foo\n,bar,baz)'); }",
            "a { transform: translate(1,1); }",
            "a { transform: translate(1  ,1); }",
            "a { transform: translate(1 , 1); }",
            "a { transform: translate(1\t,1); }",
            "a { b: f(x/*/*q\n,w*/y,2); }",
        ];
        let fail: &[FailCase] = &[
            reject_start(
                "a { transform: color(rgb(0,0\n,0) lightness(50%)); }",
                "a { transform: color(rgb(0,0,0) lightness(50%)); }",
                "Unexpected whitespace before \",\" in a multi-line function",
                (2, 1),
            ),
            reject_start(
                "a { transform: color(rgb(0,0\r\n,0) lightness(50%)); }",
                "a { transform: color(rgb(0,0,0) lightness(50%)); }",
                "Unexpected whitespace before \",\" in a multi-line function",
                (2, 1),
            ),
            reject_start(
                "a { transform: color(lightness(50%) rgb(0\n, 0, 0)); }",
                "a { transform: color(lightness(50%) rgb(0, 0, 0)); }",
                "Unexpected whitespace before \",\" in a multi-line function",
                (2, 1),
            ),
            reject_start(
                "a { transform: color(rgb(0\n,0,\n0) lightness(50%)); }",
                "a { transform: color(rgb(0,0,\n0) lightness(50%)); }",
                "Unexpected whitespace before \",\" in a multi-line function",
                (2, 1),
            ),
            reject_start(
                "a { transform: color(lightness(50%) rgb(0,\n 0\n,0)); }",
                "a { transform: color(lightness(50%) rgb(0,\n 0,0)); }",
                "Unexpected whitespace before \",\" in a multi-line function",
                (3, 1),
            ),
            reject_message(
                "a {\n  transform: translate(\n    1px /* comment */\n    , 1px\n  );\n}",
                "a {\n  transform: translate(\n    1px /* comment */, 1px\n  );\n}",
                "Unexpected whitespace before \",\" in a multi-line function",
            ),
            reject_start(
                "a { b: f(a,\n,c); }",
                "a { b: f(a,,c); }",
                "Unexpected whitespace before \",\" in a multi-line function",
                (2, 1),
            ),
            reject_start(
                "a { b: f(1 /\n,2); }",
                "a { b: f(1 /,2); }",
                "Unexpected whitespace before \",\" in a multi-line function",
                (2, 1),
            ),
        ];
        Tester::new(CSS_RULE_NAME, json!(["never-multi-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_always_ignore_functions() {
        let pass: &[&str] = &[
            "a { transform: translate(1,1); }",
            "a { color: rgb(0,0,0); }",
            "a { color: rgba(0,0,0,1); }",
            "a { color: hsl(0,0%,0%); }",
            "a { transform: translate(min(1px,2px),1); }",
            "a {\n\ttransform: scale(1\n\t,1);\n}",
        ];
        let fail: &[FailCase] = &[
            reject_start(
                "a { transform: scale(1,1); }",
                "a { transform: scale(1\n,1); }",
                "Expected newline before \",\"",
                (1, 23),
            ),
            reject_warnings_start(
                "a { background: linear-gradient(45deg,red,blue); }",
                "a { background: linear-gradient(45deg\n,red\n,blue); }",
                vec![
                    ("Expected newline before \",\"".to_owned(), 1, 38),
                    ("Expected newline before \",\"".to_owned(), 1, 42),
                ],
            ),
            reject_start(
                "a { background: linear-gradient(45deg,rgba(0,0,0,1)); }",
                "a { background: linear-gradient(45deg\n,rgba(0,0,0,1)); }",
                "Expected newline before \",\"",
                (1, 38),
            ),
        ];
        Tester::new(
            CSS_RULE_NAME,
            json!(["always",{"ignoreFunctions":["translate","/^rgba?$/","/^hsl$/u"]}]),
            pass,
            fail,
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn stylelint_never_multi_line_ignore_functions() {
        let pass: &[&str] = &["a {\n\ttransform: translate(1\n\t, 1);\n}"];
        let fail: &[FailCase] = &[reject_start(
            "a {\n\ttransform: scale(1\n\t, 1);\n}",
            "a {\n\ttransform: scale(1, 1);\n}",
            "Unexpected whitespace before \",\" in a multi-line function",
            (3, 2),
        )];
        Tester::new(
            CSS_RULE_NAME,
            json!(["never-multi-line",{"ignoreFunctions":["translate"]}]),
            pass,
            fail,
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn stylelint_always_a_comma_opening_arguments_space_front_run() {
        let pass: &[&str] = &["a { b: f( ,a); }"];
        let fail: &[FailCase] = &[];
        Tester::new(CSS_RULE_NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_never_multi_line_a_comma_opening_arguments_multi_line_call() {
        let pass: &[&str] = &["a { b: f(\n,a); }"];
        let fail: &[FailCase] = &[];
        Tester::new(CSS_RULE_NAME, json!(["never-multi-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_scss_always() {
        let pass: &[&str] = &["$map: (key: value, key2: value2)", "$list: (value, value2)"];
        let fail: &[FailCase] = &[];
        Tester::new(SCSS_RULE_NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn stylelint_scss_always_multi_line() {
        let pass: &[&str] = &["$map: (key: value,\nkey2: value2)"];
        let fail: &[FailCase] = &[];
        Tester::new(SCSS_RULE_NAME, json!(["always-multi-line"]), pass, fail)
            .with_fix(true)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn stylelint_scss_never_multi_line() {
        let pass: &[&str] = &["$map: (key: value\n,key2: value2)"];
        let fail: &[FailCase] = &[reject_start(
            "a { b: image-set(url(//a) 1x , // c\n url(//b) 2x); }",
            "a { b: image-set(url(//a) 1x, // c\n url(//b) 2x); }",
            "Unexpected whitespace before \",\" in a multi-line function",
            (1, 30),
        )];
        Tester::new(SCSS_RULE_NAME, json!(["never-multi-line"]), pass, fail)
            .with_fix(true)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn stylelint_less_never_multi_line() {
        let pass: &[&str] = &["a { t: translate(1px, // a , b\n  2px); }"];
        let fail: &[FailCase] = &[reject_start(
            "a { t: translate(1px // c\n  ,2px); }",
            None,
            "Unexpected whitespace before \",\" in a multi-line function",
            (2, 3),
        )];
        Tester::new(LESS_RULE_NAME, json!(["never-multi-line"]), pass, fail)
            .with_fix(true)
            .with_custom_syntax("postcss-less")
            .test();
    }

    #[test]
    fn stylelint_less_always() {
        let pass: &[&str] = &["a { t: translate(1px\n, // a, b\n  2px); }"];
        let fail: &[FailCase] = &[];
        Tester::new(LESS_RULE_NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .with_custom_syntax("postcss-less")
            .test();
    }
}
