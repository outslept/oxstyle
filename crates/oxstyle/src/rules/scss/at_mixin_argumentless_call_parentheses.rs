//! Controls parentheses in argumentless mixin calls (`scss/at-mixin-argumentless-call-parentheses`).

use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

use super::common::tree;
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Require or disallow parentheses in argumentless mixin calls.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/at-mixin-argumentless-call-parentheses/README.md>
    ///
    /// ### What it does
    ///
    /// Require or disallow parentheses in argumentless mixin calls.
    ///
    /// ### Why is this bad?
    ///
    /// Mixing `.mixin()` and `.mixin` call styles makes call sites harder to scan.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// @include mixin-name;
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// @include mixin-name();
    /// ```
    "scss/at-mixin-argumentless-call-parentheses", style, fix = fix;
    #[derive(Debug, Clone)]
    pub struct ScssAtMixinArgumentlessCallParentheses {
        always: bool,
    }
}

impl CssRule for ScssAtMixinArgumentlessCallParentheses {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let always = match primary?.as_str()? {
            "always" => true,
            "never" => false,
            _ => return None,
        };
        Some(Self { always })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        static USING_RE: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"([) ]+)(using\s*\([^)]+\)+\s*)$").expect("valid regex"));
        static EMPTY_PARENS: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"\(\s*\)\s*$").expect("valid regex"));
        static STRIP_PARENS: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"\s*\([\s\S]*?\)\s*$").expect("valid regex"));
        let tree = tree(ctx);
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let Some(rule) = tree.nodes[id].at_rule() else {
                continue;
            };
            if rule.name != "include" {
                continue;
            }
            let using_clause = USING_RE
                .captures(rule.params)
                .and_then(|caps| caps.get(2))
                .map_or(String::new(), |m| m.as_str().to_string());
            let call_params = USING_RE.replace(rule.params, "$1").trim().to_string();
            if !self.always && !EMPTY_PARENS.is_match(&call_params) {
                continue;
            }
            if self.always && call_params.contains('(') {
                continue;
            }
            let mixin_name = call_params
                .trim_start()
                .split(|c: char| c.is_whitespace() || c == '(')
                .next()
                .unwrap_or("")
                .to_string();
            let mut new_params = if self.always {
                format!("{call_params}()")
            } else {
                STRIP_PARENS.replace(&call_params, "").into_owned()
            };
            if !using_clause.is_empty() {
                new_params.push(' ');
                new_params.push_str(&using_clause);
            }
            let message = if self.always {
                format!("Expected parentheses in mixin \"{mixin_name}\" call")
            } else {
                format!("Unexpected parentheses in argumentless mixin \"{mixin_name}\" call")
            };
            let fix = Fix::single(rule.params_span, new_params).with_node(tree.nodes[id].range);
            ctx.report_with_fix(Self::NAME, tree.word_span(id, &mixin_name), message, fix);
        }
    }
}

crate::impl_rule_runner!(ScssAtMixinArgumentlessCallParentheses, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::tester::{Tester, reject};

    const NAME: &str = "scss/at-mixin-argumentless-call-parentheses";

    fn expected(name: &str) -> String {
        format!("Expected parentheses in mixin \"{name}\" call")
    }

    fn rejected(name: &str) -> String {
        format!("Unexpected parentheses in argumentless mixin \"{name}\" call")
    }

    #[test]
    fn never_disallows_parentheses_without_arguments() {
        let pass = [
            "\n        @include foo ;\n      ",
            "\n        @include foo;\n      ",
            "\n        @include foo using ($argument) ;\n      ",
            "\n        @include foo using($argument) ;\n      ",
            "\n        @include foo (\"()\") ;\n      ",
            "\n        @include foo (\"()\") using($argument) ;\n      ",
            "\n        @include using using ($argument);\n      ",
            "\n        @include focusing using ($argument);\n      ",
            "\n        @include focusing (\"()\") using ($argument);\n      ",
        ];
        let fail = [
            reject(
                "\n        @include foo () ;\n      ",
                Some("\n        @include foo ;\n      "),
                rejected("foo"),
                (2, 18, 2, 21),
            ),
            reject(
                "\n        @include foo () using ($argument) ;\n      ",
                Some("\n        @include foo using ($argument) ;\n      "),
                rejected("foo"),
                (2, 18, 2, 21),
            ),
            reject(
                "\n        @include foo ()using($argument) ;\n      ",
                Some("\n        @include foo using($argument) ;\n      "),
                rejected("foo"),
                (2, 18, 2, 21),
            ),
            reject(
                "\n        @include foo()using($argument) ;\n      ",
                Some("\n        @include foo using($argument) ;\n      "),
                rejected("foo"),
                (2, 18, 2, 21),
            ),
            reject(
                "\n        @include using () ;\n      ",
                Some("\n        @include using ;\n      "),
                rejected("using"),
                (2, 18, 2, 23),
            ),
            reject(
                "\n        @include using ( ) using ($argument) ;\n      ",
                Some("\n        @include using using ($argument) ;\n      "),
                rejected("using"),
                (2, 18, 2, 23),
            ),
            reject(
                "\n        @include using()using($argument) ;\n      ",
                Some("\n        @include using using($argument) ;\n      "),
                rejected("using"),
                (2, 18, 2, 23),
            ),
            reject(
                "\n        @include foo(\n        ) ;\n      ",
                Some("\n        @include foo ;\n      "),
                rejected("foo"),
                (2, 18, 2, 21),
            ),
        ];
        Tester::new(NAME, json!("never"), pass, fail)
            .with_custom_syntax("postcss-scss")
            .with_fix(true)
            .test();
    }

    #[test]
    fn always_requires_parentheses_when_no_arguments_are_passed() {
        let pass = [
            "\n        @include foo ();\n      ",
            "\n        @include foo () using ($argument);\n      ",
            "\n        @include foo ()using($argument);\n      ",
            "\n        @include foo ( );\n      ",
            "\n        @include foo( 10)\n      ",
            "\n        @include foo( 10) using ($argument)\n      ",
            "\n        @include foo\n        (10) using ($argument)\n      ",
            "\n        @include foo\n        (10)\n        using ($argument)\n      ",
        ];
        let fail = [
            reject(
                "\n        @include foo;\n      ",
                Some("\n        @include foo();\n      "),
                expected("foo"),
                (2, 18, 2, 21),
            ),
            reject(
                "\n        @include foo ;\n      ",
                Some("\n        @include foo() ;\n      "),
                expected("foo"),
                (2, 18, 2, 21),
            ),
            reject(
                "\n        @include foo\n      ",
                Some("\n        @include foo()\n      "),
                expected("foo"),
                (2, 18, 2, 21),
            ),
            reject(
                "\n        @include foo using ($argument);\n      ",
                Some("\n        @include foo() using ($argument);\n      "),
                expected("foo"),
                (2, 18, 2, 21),
            ),
            reject(
                "\n        @include foo using($argument);\n      ",
                Some("\n        @include foo() using($argument);\n      "),
                expected("foo"),
                (2, 18, 2, 21),
            ),
            reject(
                "\n        @include using;\n      ",
                Some("\n        @include using();\n      "),
                expected("using"),
                (2, 18, 2, 23),
            ),
            reject(
                "\n        @include focusing;\n      ",
                Some("\n        @include focusing();\n      "),
                expected("focusing"),
                (2, 18, 2, 26),
            ),
            reject(
                "\n        @include focusing using($argument);\n      ",
                Some("\n        @include focusing() using($argument);\n      "),
                expected("focusing"),
                (2, 18, 2, 26),
            ),
        ];
        Tester::new(NAME, json!("always"), pass, fail)
            .with_custom_syntax("postcss-scss")
            .with_fix(true)
            .test();
    }
}
