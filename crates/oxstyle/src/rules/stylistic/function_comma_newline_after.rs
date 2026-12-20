//! Requires a newline or disallows whitespace after commas in function arguments
//! (`@stylistic/function-comma-newline-after`).
//!
//! Declaration walking, value parsing and the shared Stylelint fix guards live in
//! `function_comma_space_after.rs`; this module supplies the `"after"` position and the
//! newline expectation.

use serde_json::Value;

use super::common::{Expectation, report_charset_warning};
use super::function_comma_space_after::{
    CommaConfig, CommaFixPosition, parse_comma_secondary, run_comma_checker,
};
use crate::{context::LintContext, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Require a newline after the commas of function arguments.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/function-comma-newline-after/README.md>
    ///
    /// ### What it does
    ///
    /// Enforces `"always"`, `"always-multi-line"` or `"never-multi-line"` after commas in
    /// function arguments. `ignoreFunctions` accepts names and `/regex/` patterns and skips
    /// nested calls inside a matching function. A bare `url(...)` address is not a call and
    /// is left alone; a quoted `url("...")` address is checked like any other call.
    ///
    /// ### Why is this bad?
    ///
    /// A multi-line function with inconsistent whitespace after its commas is hard to
    /// scan. The rule autofixes violations using the file's line-break style, except where
    /// a fix would change address tokenization or leave an open parser group.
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
    /// a { transform: translate(1,
    ///   1) }
    /// ```
    "@stylistic/function-comma-newline-after", style, fix = fix;
    #[derive(Debug, Clone)]
    pub struct StylisticFunctionCommaNewlineAfter {
        /// Primary expectation, comma side, and compiled `ignoreFunctions` matchers.
        config: CommaConfig,
    }
}

impl CssRule for StylisticFunctionCommaNewlineAfter {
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
                position: CommaFixPosition::After,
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

crate::impl_rule_runner!(StylisticFunctionCommaNewlineAfter, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::tester::{FailCase, Tester, reject_message, reject_messages, reject_start};

    const CSS_RULE_NAME: &str = "@stylistic/function-comma-newline-after";
    const SCSS_RULE_NAME: &str = "@stylistic/scss/function-comma-newline-after";
    const LESS_RULE_NAME: &str = "@stylistic/less/function-comma-newline-after";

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
    fn stylelint_always_a_comment_behind_comma_break_behind_comment() {
        let pass: &[&str] = &[
            "a::before { content: \"func(foo, bar, baz)\"; }",
            "a::before { background: url('func(foo,bar,baz)'); }",
            "a { background-size: 0,\n  0,\n  0; }",
            "a { transform: translate(1 ,\n1); }",
            "a { transform: translate(1 ,\n\n1); }",
            "a { transform: translate(\n  1,\n  1\n); }",
            "a { transform: translate(1,\r\n1); }",
            "a { transform: translate(1,\r\n\r\n1); }",
            "a { transform: color(rgb(0 ,\n\t0,\n\t0) lightness(50%)); }",
            "a { background: linear-gradient(45deg,\n rgba(0,\n 0,\n 0,\n 1),\n red); }",
            "a { background: image-set(url(//cdn/a.png) 1x,\nurl(//cdn/b.png) 2x); }",
            "a { b: translate(1px/*k*/,\n/*c*/ 2px); }",
            "a { b: f(x/*/*q,w*/y); }",
        ];
        let fail: &[FailCase] = &[
            reject_start(
                "a {\n  transform: translate(\n    1px, /* comment */\n    1px\n  );\n}",
                "a {\n  transform: translate(\n    1px,\n/* comment */\n    1px\n  );\n}",
                "Expected newline after \",\"",
                (3, 8),
            ),
            reject_start(
                "a { b: url(\"x\", f(1)); }",
                "a { b: url(\"x\",\nf(1)); }",
                "Expected newline after \",\"",
                (1, 15),
            ),
            reject_start(
                "a { transform: translate(1,1); }",
                "a { transform: translate(1,\n1); }",
                "Expected newline after \",\"",
                (1, 27),
            ),
            reject_start(
                "a { transform: translate(1,  1); }",
                "a { transform: translate(1,\n1); }",
                "Expected newline after \",\"",
                (1, 27),
            ),
            reject_start(
                "a { transform: translate(1, 1); }",
                "a { transform: translate(1,\n1); }",
                "Expected newline after \",\"",
                (1, 27),
            ),
            reject_start(
                "a\r\n{ transform: translate(1, 1); }",
                "a\r\n{ transform: translate(1,\r\n1); }",
                "Expected newline after \",\"",
                (2, 25),
            ),
            reject_start(
                "a { transform: translate(1,\t1); }",
                "a { transform: translate(1,\n1); }",
                "Expected newline after \",\"",
                (1, 27),
            ),
            reject_start(
                "a { transform: color(rgb(0 , 0 ,\n0) lightness(50%)); }",
                "a { transform: color(rgb(0 ,\n0 ,\n0) lightness(50%)); }",
                "Expected newline after \",\"",
                (1, 28),
            ),
            reject_start(
                "a { transform: color(lightness(50%) rgb(0 ,\n 0 ,0)); }",
                "a { transform: color(lightness(50%) rgb(0 ,\n 0 ,\n0)); }",
                "Expected newline after \",\"",
                (2, 4),
            ),
            reject_start(
                "a { background: linear-gradient(45deg,\n rgba(0,\n 0, 0,\n 1),\n red); }",
                "a { background: linear-gradient(45deg,\n rgba(0,\n 0,\n0,\n 1),\n red); }",
                "Expected newline after \",\"",
                (3, 3),
            ),
            reject_start(
                "a { transform: translate(\n  1,1\n); }",
                "a { transform: translate(\n  1,\n1\n); }",
                "Expected newline after \",\"",
                (2, 4),
            ),
            reject_message(
                "a {\n  transform: translate(\n    1px,  /* comment (with trailing space) */  \n    1px\n  );\n}",
                "a {\n  transform: translate(\n    1px,\n/* comment (with trailing space) */  \n    1px\n  );\n}",
                "Expected newline after \",\"",
            ),
            reject_start(
                "a { background: image-set(url(//cdn/a.png) 1x, url(//cdn/b.png) 2x); }",
                "a { background: image-set(url(//cdn/a.png) 1x,\nurl(//cdn/b.png) 2x); }",
                "Expected newline after \",\"",
                (1, 46),
            ),
            reject_start(
                "a { b: x/*/*a,b*/f(1,2)c; }",
                "a { b: x/*/*a,b*/f(1,\n2)c; }",
                "Expected newline after \",\"",
                (1, 21),
            ),
            reject_start(
                "a { b: f(x/*/*q,w*/y,2); }",
                "a { b: f(x/*/*q,w*/y,\n2); }",
                "Expected newline after \",\"",
                (1, 21),
            ),
            reject_start(
                "a { b: f(1,2) /*/ \" */ \"f(1,2)\"; }",
                "a { b: f(1,\n2) /*/ \" */ \"f(1,2)\"; }",
                "Expected newline after \",\"",
                (1, 11),
            ),
            reject_start(
                "a { b: 1 f(a,[b) 2px; }",
                None,
                "Expected newline after \",\"",
                (1, 13),
            ),
            reject_start(
                "a { --b: f(a,{b); }",
                None,
                "Expected newline after \",\"",
                (1, 13),
            ),
            reject_start(
                "a { b: f(a[b],c); }",
                "a { b: f(a[b],\nc); }",
                "Expected newline after \",\"",
                (1, 14),
            ),
            reject_start(
                "a { b: f(a{b,c); }",
                "a { b: f(a{b,\nc); }",
                "Expected newline after \",\"",
                (1, 13),
            ),
        ];
        Tester::new(CSS_RULE_NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_always_multi_line_a_comment_behind_comma_multi_line_call() {
        let pass: &[&str] = &[
            "a::before { content: \"func(foo, bar, baz)\"; }",
            "a::before { background: url('func(foo,bar,baz)'); }",
            "a { background-size: 0,\n  0,\n  0; }",
            "a { transform: translate(1 ,\n1); }",
            "a { transform: translate(1,\r\n1); }",
            "a { transform: color(rgb(0 ,\n\t0,\n\t0) lightness(50%)); }",
            "a { transform: translate(1,1); }",
            "a { transform: translate(1,  1); }",
            "a { transform: translate(1, 1); }",
            "a { transform: translate(1,\t1); }",
            "a {\r\n  transform:\r\n    translate(1,1)\r\n  scale(3);\r\n}",
            ".foo {\n  box-shadow:\n    inset 0 8px 8px -8px rgba(0, 0, 0, 1)\n    inset 0 -10px 12px 0 #f00;\n}",
            ".foo {\n  background-image:\n    repeating-linear-gradient(\n      -45deg,\n      transparent,\n      rgba(0, 0, 0, 1) 5px\n    );\n  }",
        ];
        let fail: &[FailCase] = &[
            reject_start(
                "a {\n  transform: translate(\n    1px, /* comment */\n    1px\n  );\n}",
                "a {\n  transform: translate(\n    1px,\n/* comment */\n    1px\n  );\n}",
                "Expected newline after \",\" in a multi-line function",
                (3, 8),
            ),
            reject_start(
                "a { transform: color(rgb(0 , 0 ,\n0) lightness(50%)); }",
                "a { transform: color(rgb(0 ,\n0 ,\n0) lightness(50%)); }",
                "Expected newline after \",\" in a multi-line function",
                (1, 28),
            ),
            reject_start(
                "a\r\n{ transform: color(rgb(0 , 0 ,\r\n0) lightness(50%)); }",
                "a\r\n{ transform: color(rgb(0 ,\r\n0 ,\r\n0) lightness(50%)); }",
                "Expected newline after \",\" in a multi-line function",
                (2, 26),
            ),
            reject_start(
                "a { transform: color(lightness(50%) rgb(0 ,\n 0 ,0)); }",
                "a { transform: color(lightness(50%) rgb(0 ,\n 0 ,\n0)); }",
                "Expected newline after \",\" in a multi-line function",
                (2, 4),
            ),
            reject_start(
                "a { background-image: repeating-linear-gradient(\n-45deg,\ntransparent, rgba(0, 0, 0, 1) 5px\n);}",
                "a { background-image: repeating-linear-gradient(\n-45deg,\ntransparent,\nrgba(0, 0, 0, 1) 5px\n);}",
                "Expected newline after \",\" in a multi-line function",
                (3, 12),
            ),
            reject_start(
                "a { background: linear-gradient(45deg,rgba(0,\n0 ,\n 0 ,\n 1)); }",
                "a { background: linear-gradient(45deg,\nrgba(0,\n0 ,\n 0 ,\n 1)); }",
                "Expected newline after \",\" in a multi-line function",
                (1, 38),
            ),
            reject_start(
                "a { transform: translate(\n  1,1\n); }",
                "a { transform: translate(\n  1,\n1\n); }",
                "Expected newline after \",\" in a multi-line function",
                (2, 4),
            ),
            reject_message(
                "a {\n  transform: translate(\n    1px,  /* comment (with trailing space) */  \n    1px\n  );\n}",
                "a {\n  transform: translate(\n    1px,\n/* comment (with trailing space) */  \n    1px\n  );\n}",
                "Expected newline after \",\" in a multi-line function",
            ),
            reject_start(
                "a { b: f(x/*/*q,w*/y,2\n); }",
                "a { b: f(x/*/*q,w*/y,\n2\n); }",
                "Expected newline after \",\" in a multi-line function",
                (1, 21),
            ),
        ];
        Tester::new(CSS_RULE_NAME, json!(["always-multi-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_never_multi_line_a_break_behind_last_comma_nested_call() {
        let pass: &[&str] = &[
            "a::before { content: \"func(foo,\n bar,\n baz)\"; }",
            "a::before { background: url('func(foo,\nbar,\nbaz)'); }",
            "a { background-size: 0\n, 0\n, 0; }",
            "a { transform: translate(1\r\n,1); }",
            "a { transform: color(rgb(0\n\t,0\n\t,0) lightness(50%)); }",
            "a { transform: translate(1,1); }",
            "a { transform: translate(1,  1); }",
            "a { transform: translate(1, 1); }",
            "a { transform: translate(1,\t1); }",
            "a { background: linear-gradient(45deg\n,rgba(0, 0, 0, 1),red); }",
            "a {\n  transform: translate(1px, 1px); /* comment */\n}",
            "a { b: f(x/*/*q,\nw*/y,2); }",
        ];
        let fail: &[FailCase] = &[
            reject_start(
                "a { transform: color(rgb(0 ,0 ,\n0) lightness(50%)); }",
                "a { transform: color(rgb(0 ,0 ,0) lightness(50%)); }",
                "Unexpected whitespace after \",\" in a multi-line function",
                (1, 31),
            ),
            reject_start(
                "a { transform: color(rgb(0 ,0 ,\r\n0) lightness(50%)); }",
                "a { transform: color(rgb(0 ,0 ,0) lightness(50%)); }",
                "Unexpected whitespace after \",\" in a multi-line function",
                (1, 31),
            ),
            reject_start(
                "a { transform: color(lightness(50%) rgb(0 ,\n 0 ,0)); }",
                "a { transform: color(lightness(50%) rgb(0 ,0 ,0)); }",
                "Unexpected whitespace after \",\" in a multi-line function",
                (1, 43),
            ),
            reject_start(
                "a { transform: color(rgb(0\n,0 ,\n0) lightness(50%)); }",
                "a { transform: color(rgb(0\n,0 ,0) lightness(50%)); }",
                "Unexpected whitespace after \",\" in a multi-line function",
                (2, 4),
            ),
            reject_start(
                "a { transform: color(lightness(50%) rgb(0 ,\n 0\n,0)); }",
                "a { transform: color(lightness(50%) rgb(0 ,0\n,0)); }",
                "Unexpected whitespace after \",\" in a multi-line function",
                (1, 43),
            ),
            reject_start(
                "a { background: linear-gradient(45deg\n,rgba(0,0 , 0, 1), red); }",
                "a { background: linear-gradient(45deg\n,rgba(0,0 , 0, 1),red); }",
                "Unexpected whitespace after \",\" in a multi-line function",
                (2, 18),
            ),
            reject_start(
                "a { b: f(1,\nurl(a\"b)); }",
                None,
                "Unexpected whitespace after \",\" in a multi-line function",
                (1, 11),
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
            "a {\n\ttransform: scale(1,\n\t1);\n}",
        ];
        let fail: &[FailCase] = &[
            reject_start(
                "a { transform: scale(1,1); }",
                "a { transform: scale(1,\n1); }",
                "Expected newline after \",\"",
                (1, 23),
            ),
            reject_warnings_start(
                "a { background: linear-gradient(45deg,red,blue); }",
                "a { background: linear-gradient(45deg,\nred,\nblue); }",
                vec![
                    ("Expected newline after \",\"".to_owned(), 1, 38),
                    ("Expected newline after \",\"".to_owned(), 1, 42),
                ],
            ),
            reject_start(
                "a { background: linear-gradient(45deg,rgba(0,0,0,1)); }",
                "a { background: linear-gradient(45deg,\nrgba(0,0,0,1)); }",
                "Expected newline after \",\"",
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
            "a {\n\ttransform: scale(1\n\t,1);\n}",
            "Unexpected whitespace after \",\" in a multi-line function",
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
    fn stylelint_always_a_comma_closing_arguments_space_behind_empty() {
        let pass: &[&str] = &["a { b: f(a, ); c: var(--x,); }"];
        let fail: &[FailCase] = &[];
        Tester::new(CSS_RULE_NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_always_multi_line_a_comma_closing_arguments_multi_line_call() {
        let pass: &[&str] = &["a { b: f(\n\ta, ); }"];
        let fail: &[FailCase] = &[];
        Tester::new(CSS_RULE_NAME, json!(["always-multi-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_never_multi_line_a_comma_closing_arguments_multi_line_call() {
        let pass: &[&str] = &["a { b: f(a,\n); }"];
        let fail: &[FailCase] = &[];
        Tester::new(CSS_RULE_NAME, json!(["never-multi-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_scss_always_an_scss_map_parentheses_open_no_call() {
        let pass: &[&str] = &[
            "$map: (key: value, key2: value2)",
            "$list: (value, value2)",
            "a { b: fn(url(a // ) , b\n), 1px); }",
        ];
        let fail: &[FailCase] = &[];
        Tester::new(SCSS_RULE_NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn stylelint_scss_always_multi_line_an_scss_map_broken_front_comma() {
        let pass: &[&str] = &["$map: (key: value\n, key2: value2)"];
        let fail: &[FailCase] = &[];
        Tester::new(SCSS_RULE_NAME, json!(["always-multi-line"]), pass, fail)
            .with_fix(true)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn stylelint_scss_never_multi_line_an_scss_map_broken_behind_comma() {
        let pass: &[&str] = &[
            "$map: (key: value,\nkey2: value2)",
            "a {\n  transform: translate(1px, 1px); // line comment\n}",
        ];
        let fail: &[FailCase] = &[];
        Tester::new(SCSS_RULE_NAME, json!(["never-multi-line"]), pass, fail)
            .with_fix(true)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn stylelint_scss_always_an_inline_comment_behind_comma_break_behind() {
        let pass: &[&str] = &[];
        let fail: &[FailCase] = &[reject_start(
            "a {\n  transform: translate(\n    1px, // line comment\n    1px\n  );\n}",
            "a {\n  transform: translate(\n    1px,\n// line comment\n    1px\n  );\n}",
            "Expected newline after \",\"",
            (3, 8),
        )];
        Tester::new(SCSS_RULE_NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn stylelint_scss_always_multi_line_the_same_comment_call_file_breaks_across() {
        let pass: &[&str] = &[];
        let fail: &[FailCase] = &[reject_start(
            "a {\n  transform: translate(\n    1px, // line comment\n    1px\n  );\n}",
            "a {\n  transform: translate(\n    1px,\n// line comment\n    1px\n  );\n}",
            "Expected newline after \",\" in a multi-line function",
            (3, 8),
        )];
        Tester::new(SCSS_RULE_NAME, json!(["always-multi-line"]), pass, fail)
            .with_fix(true)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn stylelint_scss_never_multi_line_a_single_space_behind_comma_end_line() {
        let pass: &[&str] = &[];
        let fail: &[FailCase] = &[reject_start(
            "a {\n\tb: f(1, // c\n\t\t2);\n}",
            "a {\n\tb: f(1,// c\n\t\t2);\n}",
            "Unexpected whitespace after \",\" in a multi-line function",
            (2, 8),
        )];
        Tester::new(SCSS_RULE_NAME, json!(["never-multi-line"]), pass, fail)
            .with_fix(true)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn stylelint_less_always() {
        let pass: &[&str] = &["a { t: translate(1px,\n  2px // a, b\n  ); }"];
        let fail: &[FailCase] = &[];
        Tester::new(LESS_RULE_NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .with_custom_syntax("postcss-less")
            .test();
    }

    #[test]
    fn stylelint_less_never_multi_line_a_comma_inside_text_inline_comment_no() {
        let pass: &[&str] = &["a { t: translate(1px,2px // a, b\n  ); }"];
        let fail: &[FailCase] = &[];
        Tester::new(LESS_RULE_NAME, json!(["never-multi-line"]), pass, fail)
            .with_fix(true)
            .with_custom_syntax("postcss-less")
            .test();
    }

    #[test]
    fn stylelint_less_never_multi_line_a_single_space_behind_comma_end_line() {
        let pass: &[&str] = &[];
        let fail: &[FailCase] = &[reject_start(
            "a {\n\tb: f(1, // c\n\t\t2);\n}",
            "a {\n\tb: f(1,/* c*/\n\t\t2);\n}",
            "Unexpected whitespace after \",\" in a multi-line function",
            (2, 8),
        )];
        Tester::new(LESS_RULE_NAME, json!(["never-multi-line"]), pass, fail)
            .with_fix(true)
            .with_custom_syntax("postcss-less")
            .test();
    }
}
