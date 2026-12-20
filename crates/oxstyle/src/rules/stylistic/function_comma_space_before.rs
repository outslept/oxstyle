//! Requires a single space or disallows whitespace before commas in function arguments
//! (`@stylistic/function-comma-space-before`).
//!
//! Reuses the declaration walk, value parser and shared Stylelint fix guards in
//! `function_comma_space_after.rs`, with the `"before"` comma position and space checks.

use serde_json::Value;

use super::common::{Expectation, report_charset_warning};
use super::function_comma_space_after::{
    CommaConfig, CommaFixPosition, parse_comma_secondary, run_comma_checker,
};
use crate::{context::LintContext, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Require a single space or disallow whitespace before the commas of function arguments.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/function-comma-space-before/README.md>
    ///
    /// ### What it does
    ///
    /// Enforces `"always"`, `"never"`, `"always-single-line"` or `"never-single-line"`
    /// before commas in function arguments. `ignoreFunctions` accepts names and `/regex/`
    /// patterns and skips nested calls inside a matching function. Bare `url(...)`
    /// addresses are ignored; quoted `url("...")` addresses are checked as calls.
    ///
    /// ### Why is this bad?
    ///
    /// Inconsistent spacing before argument commas makes calls uneven. The rule autofixes
    /// violations, except where removing whitespace would pull the comma into an inline
    /// comment or change address tokenization.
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
    /// a { transform: translate(1 ,1) }
    /// ```
    "@stylistic/function-comma-space-before", style, fix = fix;
    #[derive(Debug, Clone)]
    pub struct StylisticFunctionCommaSpaceBefore {
        /// Primary expectation, comma side, and compiled `ignoreFunctions` matchers.
        config: CommaConfig,
    }
}

impl CssRule for StylisticFunctionCommaSpaceBefore {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        let expectation = Expectation::parse(primary?.as_str()?)?;
        if !matches!(
            expectation,
            Expectation::Always
                | Expectation::Never
                | Expectation::AlwaysSingleLine
                | Expectation::NeverSingleLine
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
        run_comma_checker(ctx, Self::NAME, &self.config, false);
    }
}

crate::impl_rule_runner!(StylisticFunctionCommaSpaceBefore, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::tester::{FailCase, Tester, reject_message, reject_messages, reject_start};

    const CSS_RULE_NAME: &str = "@stylistic/function-comma-space-before";
    const SCSS_RULE_NAME: &str = "@stylistic/scss/function-comma-space-before";
    const LESS_RULE_NAME: &str = "@stylistic/less/function-comma-space-before";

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
    fn stylelint_always_an_escaped_space_front_comma_character_word() {
        let pass: &[&str] = &[
            "a::before { content: \"func(foo,bar,baz)\"; }",
            "a::before { background: url('func(foo,bar,baz)'); }",
            "a { background-size: 0, 0, 0; }",
            "a { transform: translate(1 , 1); }",
            "a { transform: translate(1 ,1); }",
            "a { transform: color(rgb(0 , 0 ,0) lightness(50%)); }",
            "a { background: url(data:image/svg+xml;charset=utf8,%3Csvg%20xmlns); }",
            "a { background: image-set(url(//cdn/a.png) 1x ,url(//cdn/b.png) 2x); }",
            "a { b: translate(1px/*k*/ , /*c*/ 2px); }",
            "a {\n\tb: f(1\n\t\t/* comment */ ,2);\n}",
            "a { b: f(x/*/*q,w*/y); }",
        ];
        let fail: &[FailCase] = &[
            reject_start(
                "a { b: f(a\\ ,b); }",
                "a { b: f(a\\  ,b); }",
                "Expected single space before \",\"",
                (1, 13),
            ),
            reject_start(
                "a { b: url(\"x\", f(1)); }",
                "a { b: url(\"x\" , f(1)); }",
                "Expected single space before \",\"",
                (1, 15),
            ),
            reject_start(
                "a { transform: translate(1, 1); }",
                "a { transform: translate(1 , 1); }",
                "Expected single space before \",\"",
                (1, 27),
            ),
            reject_start(
                "a { transform: translate(1  , 1); }",
                "a { transform: translate(1 , 1); }",
                "Expected single space before \",\"",
                (1, 29),
            ),
            reject_start(
                "a { transform: translate(1\n, 1); }",
                "a { transform: translate(1 , 1); }",
                "Expected single space before \",\"",
                (2, 1),
            ),
            reject_start(
                "a { transform: translate(1\r\n, 1); }",
                "a { transform: translate(1 , 1); }",
                "Expected single space before \",\"",
                (2, 1),
            ),
            reject_start(
                "a { transform: translate(1\t, 1); }",
                "a { transform: translate(1 , 1); }",
                "Expected single space before \",\"",
                (1, 28),
            ),
            reject_start(
                "a { transform: color(rgb(0 , 0, 0) lightness(50%)); }",
                "a { transform: color(rgb(0 , 0 , 0) lightness(50%)); }",
                "Expected single space before \",\"",
                (1, 31),
            ),
            reject_start(
                "a { transform: color(lightness(50%) rgb(0 , 0, 0)); }",
                "a { transform: color(lightness(50%) rgb(0 , 0 , 0)); }",
                "Expected single space before \",\"",
                (1, 46),
            ),
            reject_message(
                "a {\n  transform: translate(\n    1px /* comment */\n    ,1px\n  );\n}",
                "a {\n  transform: translate(\n    1px /* comment */ ,1px\n  );\n}",
                "Expected single space before \",\"",
            ),
            reject_start(
                "a {\n\tb: f(1\n\t\t/* comment */,2);\n}",
                "a {\n\tb: f(1\n\t\t/* comment */ ,2);\n}",
                "Expected single space before \",\"",
                (3, 16),
            ),
            reject_start(
                "a { background: image-set(url(//cdn/a.png) 1x,url(//cdn/b.png) 2x); }",
                "a { background: image-set(url(//cdn/a.png) 1x ,url(//cdn/b.png) 2x); }",
                "Expected single space before \",\"",
                (1, 46),
            ),
            reject_start(
                "a { b: translate(myurl(//a),2px); }",
                "a { b: translate(myurl(//a) ,2px); }",
                "Expected single space before \",\"",
                (1, 28),
            ),
            reject_start(
                "a { b: x/*/*a,b*/f(1,2)c; }",
                "a { b: x/*/*a,b*/f(1 ,2)c; }",
                "Expected single space before \",\"",
                (1, 21),
            ),
            reject_start(
                "a { b: f(x/*/*q,w*/y,2); }",
                "a { b: f(x/*/*q,w*/y ,2); }",
                "Expected single space before \",\"",
                (1, 21),
            ),
            reject_start(
                "a { b: f(x/*/*q,w*/,2); }",
                "a { b: f(x/*/*q,w*/ ,2); }",
                "Expected single space before \",\"",
                (1, 20),
            ),
            reject_warnings_start(
                "a { b: f(a,\n,c); }",
                "a { b: f(a , ,c); }",
                vec![
                    ("Expected single space before \",\"".to_owned(), 1, 11),
                    ("Expected single space before \",\"".to_owned(), 2, 1),
                ],
            ),
            reject_start(
                "a { b: f(1 /\n,2); }",
                "a { b: f(1 / ,2); }",
                "Expected single space before \",\"",
                (2, 1),
            ),
            reject_start(
                "a { b: f(1,2) /*/ \" */ \"f(1,2)\"; }",
                "a { b: f(1 ,2) /*/ \" */ \"f(1,2)\"; }",
                "Expected single space before \",\"",
                (1, 11),
            ),
        ];
        Tester::new(CSS_RULE_NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_never_a_space_front_comma() {
        let pass: &[&str] = &[
            "a { b: f(a\\ ,b); }",
            "a::before { content: \"func(foo ,bar ,baz)\"; }",
            "a::before { background: url('func(foo ,bar ,baz)'); }",
            "a { background-size: 0 , 0 , 0; }",
            "a { transform: translate(1, 1); }",
            "a { transform: translate(1,1); }",
            "a { transform: color(rgb(0, 0,0) lightness(50%)); }",
            "a { b: f(x/*/*q ,w*/y,2); }",
        ];
        let fail: &[FailCase] = &[
            reject_start(
                "a { transform: translate(1 , 1); }",
                "a { transform: translate(1, 1); }",
                "Unexpected whitespace before \",\"",
                (1, 28),
            ),
            reject_start(
                "a { transform: translate(1  , 1); }",
                "a { transform: translate(1, 1); }",
                "Unexpected whitespace before \",\"",
                (1, 29),
            ),
            reject_start(
                "a { transform: translate(1\n, 1); }",
                "a { transform: translate(1, 1); }",
                "Unexpected whitespace before \",\"",
                (2, 1),
            ),
            reject_start(
                "a { transform: translate(1\r\n, 1); }",
                "a { transform: translate(1, 1); }",
                "Unexpected whitespace before \",\"",
                (2, 1),
            ),
            reject_start(
                "a { transform: translate(1\t, 1); }",
                "a { transform: translate(1, 1); }",
                "Unexpected whitespace before \",\"",
                (1, 28),
            ),
            reject_start(
                "a { transform: color(rgb(0, 0 , 0) lightness(50%)); }",
                "a { transform: color(rgb(0, 0, 0) lightness(50%)); }",
                "Unexpected whitespace before \",\"",
                (1, 31),
            ),
            reject_start(
                "a { transform: color(lightness(50%) rgb(0, 0 , 0)); }",
                "a { transform: color(lightness(50%) rgb(0, 0, 0)); }",
                "Unexpected whitespace before \",\"",
                (1, 46),
            ),
            reject_start(
                "a { transform: translate(1 /*comment*/ , 1); }",
                "a { transform: translate(1 /*comment*/, 1); }",
                "Unexpected whitespace before \",\"",
                (1, 40),
            ),
            reject_start(
                "a { transform: translate(1 /*c*/ /*c*/ , 1); }",
                "a { transform: translate(1 /*c*/ /*c*/, 1); }",
                "Unexpected whitespace before \",\"",
                (1, 40),
            ),
            reject_start(
                "a { b: f(x/*/*q ,w*/y ,2); }",
                "a { b: f(x/*/*q ,w*/y,2); }",
                "Unexpected whitespace before \",\"",
                (1, 23),
            ),
            reject_start(
                "a { b: f(a, ,c); }",
                "a { b: f(a,,c); }",
                "Unexpected whitespace before \",\"",
                (1, 13),
            ),
            reject_warnings_start(
                "a { b: f(a, , ,c); }",
                "a { b: f(a,,,c); }",
                vec![
                    ("Unexpected whitespace before \",\"".to_owned(), 1, 13),
                    ("Unexpected whitespace before \",\"".to_owned(), 1, 15),
                ],
            ),
            reject_start(
                "a { b: f(1 / ,2); }",
                "a { b: f(1 /,2); }",
                "Unexpected whitespace before \",\"",
                (1, 14),
            ),
        ];
        Tester::new(CSS_RULE_NAME, json!(["never"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_always_single_line_the_last_comma_single_line_nested_call() {
        let pass: &[&str] = &[
            "a::before { content: \"func(foo,bar,baz)\"; }",
            "a::before { background: url('func(foo,bar,baz)'); }",
            "a { background-size: 0, 0, 0; }",
            "a { transform: translate(1 , 1); }",
            "a { transform: translate(1 ,1); }",
            "a { transform: color(rgb(0 , 0 ,0) lightness(50%)); }",
            "a { transform: translate(1,\n1); }",
            "a { transform: translate(1  ,\n1); }",
            "a { transform: translate(1\t,\r\n1); }",
            "a { transform: translate(1\n, 1); }",
            "a { transform: translate(1\n,\n1); }",
            "a { background: linear-gradient(45deg,\nrgba(0 , 0 , 0 ,1)\n,red); }",
            "a { b: f(x/*/*q,w*/y); }",
        ];
        let fail: &[FailCase] = &[
            reject_start(
                "a { transform: color(rgb(0 , 0, 0) lightness(50%)); }",
                "a { transform: color(rgb(0 , 0 , 0) lightness(50%)); }",
                "Expected single space before \",\" in a single-line function",
                (1, 31),
            ),
            reject_start(
                "a { transform: color(lightness(50%) rgb(0 , 0, 0)); }",
                "a { transform: color(lightness(50%) rgb(0 , 0 , 0)); }",
                "Expected single space before \",\" in a single-line function",
                (1, 46),
            ),
            reject_start(
                "a { background: linear-gradient(45deg,\nrgba(0 , 0,0 ,1),red); }",
                "a { background: linear-gradient(45deg,\nrgba(0 , 0 ,0 ,1),red); }",
                "Expected single space before \",\" in a single-line function",
                (2, 11),
            ),
            reject_warnings_start(
                "a { b: f(a,\t\t,c); }",
                "a { b: f(a , ,c); }",
                vec![
                    (
                        "Expected single space before \",\" in a single-line function".to_owned(),
                        1,
                        11,
                    ),
                    (
                        "Expected single space before \",\" in a single-line function".to_owned(),
                        1,
                        14,
                    ),
                ],
            ),
            reject_start(
                "a { b: f(1 /\t\t,2); }",
                "a { b: f(1 / ,2); }",
                "Expected single space before \",\" in a single-line function",
                (1, 15),
            ),
        ];
        Tester::new(CSS_RULE_NAME, json!(["always-single-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_never_single_line_the_second_comma_single_line_nested_call() {
        let pass: &[&str] = &[
            "a::before { content: \"func(foo ,bar ,baz)\"; }",
            "a::before { background: url('func(foo ,bar ,baz)'); }",
            "a { background-size: 0 , 0 , 0; }",
            "a { transform: translate(1, 1); }",
            "a { transform: translate(1,1); }",
            "a { transform: color(rgb(0, 0,0) lightness(50%)); }",
            "a { transform: translate(1 ,\n1); }",
            "a { transform: translate(1  ,\n1); }",
            "a { transform: translate(1\t,\r\n1); }",
            "a { transform: translate(1\n, 1); }",
            "a { transform: translate(1\n,\n1); }",
            "a { b: f(x/*/*q ,w*/y,2); }",
        ];
        let fail: &[FailCase] = &[
            reject_start(
                "a { transform: color(rgb(0, 0 , 0) lightness(50%)); }",
                "a { transform: color(rgb(0, 0, 0) lightness(50%)); }",
                "Unexpected whitespace before \",\" in a single-line function",
                (1, 31),
            ),
            reject_start(
                "a { transform: color(lightness(50%) rgb(0, 0 , 0)); }",
                "a { transform: color(lightness(50%) rgb(0, 0, 0)); }",
                "Unexpected whitespace before \",\" in a single-line function",
                (1, 46),
            ),
            reject_start(
                "a { b: f(a, ,c); }",
                "a { b: f(a,,c); }",
                "Unexpected whitespace before \",\" in a single-line function",
                (1, 13),
            ),
            reject_start(
                "a { b: f(1 / ,2); }",
                "a { b: f(1 /,2); }",
                "Unexpected whitespace before \",\" in a single-line function",
                (1, 14),
            ),
        ];
        Tester::new(CSS_RULE_NAME, json!(["never-single-line"]), pass, fail)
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
            "a { transform: scale(1 ,1); }",
        ];
        let fail: &[FailCase] = &[
            reject_start(
                "a { transform: scale(1,1); }",
                "a { transform: scale(1 ,1); }",
                "Expected single space before \",\"",
                (1, 23),
            ),
            reject_warnings_start(
                "a { background: linear-gradient(45deg,red,blue); }",
                "a { background: linear-gradient(45deg ,red ,blue); }",
                vec![
                    ("Expected single space before \",\"".to_owned(), 1, 38),
                    ("Expected single space before \",\"".to_owned(), 1, 42),
                ],
            ),
            reject_start(
                "a { background: linear-gradient(45deg,rgba(0,0,0,1)); }",
                "a { background: linear-gradient(45deg ,rgba(0,0,0,1)); }",
                "Expected single space before \",\"",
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
    fn stylelint_never_ignore_functions() {
        let pass: &[&str] = &["a { transform: translate(1 , 1); }"];
        let fail: &[FailCase] = &[reject_start(
            "a { transform: scale(1 , 1); }",
            "a { transform: scale(1, 1); }",
            "Unexpected whitespace before \",\"",
            (1, 24),
        )];
        Tester::new(
            CSS_RULE_NAME,
            json!(["never",{"ignoreFunctions":["translate"]}]),
            pass,
            fail,
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn stylelint_always_a_comma_opening_arguments_nothing_front_one() {
        let pass: &[&str] = &["a { b: f(,a); c: f(\n,a); }"];
        let fail: &[FailCase] = &[];
        Tester::new(CSS_RULE_NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_never_a_comma_opening_arguments_space_front_run() {
        let pass: &[&str] = &["a { b: f( ,a); }"];
        let fail: &[FailCase] = &[];
        Tester::new(CSS_RULE_NAME, json!(["never"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_always_single_line_a_comma_opening_arguments_single_line_call() {
        let pass: &[&str] = &["a { b: f(\t\t,a); }"];
        let fail: &[FailCase] = &[];
        Tester::new(CSS_RULE_NAME, json!(["always-single-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_never_single_line_a_comma_opening_arguments_single_line_call() {
        let pass: &[&str] = &["a { b: f( ,a); }"];
        let fail: &[FailCase] = &[];
        Tester::new(CSS_RULE_NAME, json!(["never-single-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_scss_always() {
        let pass: &[&str] = &["$map: (key: value,key2: value2)", "$list: (value, value2)"];
        let fail: &[FailCase] = &[];
        Tester::new(SCSS_RULE_NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn stylelint_scss_never() {
        let pass: &[&str] = &["$map: (key: value ,key2: value2)"];
        let fail: &[FailCase] = &[];
        Tester::new(SCSS_RULE_NAME, json!(["never"]), pass, fail)
            .with_fix(true)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn stylelint_scss_always_single_line() {
        let pass: &[&str] = &["$map: (key: value,key2: value2)"];
        let fail: &[FailCase] = &[];
        Tester::new(SCSS_RULE_NAME, json!(["always-single-line"]), pass, fail)
            .with_fix(true)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn stylelint_scss_never_single_line() {
        let pass: &[&str] = &["$map: (key: value ,key2: value2)"];
        let fail: &[FailCase] = &[];
        Tester::new(SCSS_RULE_NAME, json!(["never-single-line"]), pass, fail)
            .with_fix(true)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn stylelint_less_always() {
        let pass: &[&str] = &[
            "a { t: translate(1px , // a, b\n  2px); }",
            "a { t: image-set(url(//cdn/a.png) 1x , // a, b\n  url(//cdn/b.png) 2x); }",
        ];
        let fail: &[FailCase] = &[
            reject_start(
                "a { t: translate(1px // c\n  ,2px); }",
                None,
                "Expected single space before \",\"",
                (2, 3),
            ),
            reject_start(
                "a { t: image-set(url(\"//cdn/a.png\") 1x // c\n  ,url(\"//cdn/b.png\") 2x); }",
                None,
                "Expected single space before \",\"",
                (2, 3),
            ),
        ];
        Tester::new(LESS_RULE_NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .with_custom_syntax("postcss-less")
            .test();
    }

    #[test]
    fn stylelint_less_never() {
        let pass: &[&str] = &["a { t: translate(1px, // a , b\n  2px); }"];
        let fail: &[FailCase] = &[reject_start(
            "a { t: translate(1px // c\n  ,2px); }",
            None,
            "Unexpected whitespace before \",\"",
            (2, 3),
        )];
        Tester::new(LESS_RULE_NAME, json!(["never"]), pass, fail)
            .with_fix(true)
            .with_custom_syntax("postcss-less")
            .test();
    }
}
