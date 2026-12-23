//! Specifies a pattern for Sass function names (`scss/at-function-pattern`).

use serde_json::Value;

use super::common::tree;
use crate::{context::LintContext, rules::CssRule, utils::PatternMatcher};

crate::define_oxstyle_rule! {
    /// Specify a pattern for Sass function names.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/at-function-pattern/README.md>
    ///
    /// ### What it does
    ///
    /// Specify a pattern for Sass/SCSS-like function names.
    ///
    /// ### Why is this bad?
    ///
    /// A consistent naming pattern makes Sass functions easier to find and distinguishes them
    /// from mixins and variables.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// @function boo-bar ($n) {
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// @function foo-bar ($n){
    /// ```
    "scss/at-function-pattern", style;
    #[derive(Debug, Clone)]
    pub struct ScssAtFunctionPattern {
        matcher: PatternMatcher,
    }
}

impl CssRule for ScssAtFunctionPattern {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let raw = primary?.as_str()?;
        Some(Self {
            matcher: PatternMatcher::new(Some(raw)),
        })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let Some(rule) = tree.nodes[id].at_rule() else {
                continue;
            };
            if rule.name != "function" {
                continue;
            }
            let name = match rule.params.find('(') {
                Some(index) => rule.params[..index].trim_end(),
                None => rule.params,
            };
            if self.matcher.is_match(name) {
                continue;
            }
            ctx.report(
                Self::NAME,
                tree.word_span(id, name),
                format!(
                    "Expected \"{name}\" to match pattern \"{}\"",
                    self.matcher.raw_pattern
                ),
            );
        }
    }
}

crate::impl_rule_runner!(ScssAtFunctionPattern, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::tester::{Tester, reject, reject_message};

    const NAME: &str = "scss/at-function-pattern";

    #[test]
    fn regex_sequence_pattern() {
        let pass = [
            "
        @function foo () {
        }
      ",
            "
        @function foo ($links: 10){
        }
      ",
            "
        @function _foo ($n) {
        }
      ",
            "
        @function food ($n) {
        }
      ",
            "
        @function  foo ($n) {
        }
      ",
            "
        @functio1n fowdo ($n) {
        }
      ",
            "
        @function
        foo
        ($n) {
        }
      ",
            "
        @function
        foo (
          $n
        ) {}
      ",
        ];
        let fail = [reject(
            "
        @function floo ($n) {
        }
      ",
            None,
            "Expected \"floo\" to match pattern \"/foo/\"",
            (2, 19, 2, 23),
        )];
        Tester::new(NAME, json!("/foo/"), pass, fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn string_pattern() {
        let pass = [
            "
        @function foo ($p) {
        }
      ",
            "
        @function _foo ($p) {
        }
      ",
            "
        @function food ($p) {
        }
      ",
        ];
        let fail = [
            reject(
                "
        @function floo ($p) {
        }
      ",
                None,
                "Expected \"floo\" to match pattern \"foo\"",
                (2, 19, 2, 23),
            ),
            reject(
                "
        @function fo ($p) {
        }
      ",
                None,
                "Expected \"fo\" to match pattern \"foo\"",
                (2, 19, 2, 21),
            ),
        ];
        Tester::new(NAME, json!("foo"), pass, fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn strict_regex_pattern_and_multiline_names() {
        let pass = [
            "
        @function foo ($options: ()) {}
      ",
            "
        @function foo ($options: (), $lol: ()) {}
      ",
            "
        @function foo ($a: (), $b: .1meh, $c: foo(buzzz)) {
          color: red;
        }
      ",
            "
        @function foo ($p) {
        }
      ",
            "
        @function
        foo
        ($p) {
        }
      ",
        ];
        let fail = [
            reject(
                "
        @function _foo ($p) {
        }
      ",
                None,
                "Expected \"_foo\" to match pattern \"/^foo$/\"",
                (2, 19, 2, 23),
            ),
            reject(
                "
        @function food ($p) {
        }
      ",
                None,
                "Expected \"food\" to match pattern \"/^foo$/\"",
                (2, 19, 2, 23),
            ),
            reject(
                "
        @function floo ($p) {
        }
      ",
                None,
                "Expected \"floo\" to match pattern \"/^foo$/\"",
                (2, 19, 2, 23),
            ),
            reject(
                "
        @function 1
        foo
        ($p) {
        }
      ",
                None,
                "Expected \"1\n        foo\" to match pattern \"/^foo$/\"",
                (2, 19, 3, 12),
            ),
        ];
        Tester::new(NAME, json!("/^foo$/"), pass, fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn suit_pattern() {
        let pass = ["@function Foo-bar  ( $p: 1 ) {}", "@function Foo-barBaz {}"];
        let fail = [
            reject(
                "@function boo-Foo-bar ( $p) {}",
                None,
                "Expected \"boo-Foo-bar\" to match pattern \"/^[A-Z][a-z]+-[a-z][a-zA-Z]+$/\"",
                (1, 11, 1, 22),
            ),
            reject(
                "@function foo-bar ($p) {}",
                None,
                "Expected \"foo-bar\" to match pattern \"/^[A-Z][a-z]+-[a-z][a-zA-Z]+$/\"",
                (1, 11, 1, 18),
            ),
            reject(
                "@function Foo-Bar ($p) {}",
                None,
                "Expected \"Foo-Bar\" to match pattern \"/^[A-Z][a-z]+-[a-z][a-zA-Z]+$/\"",
                (1, 11, 1, 18),
            ),
        ];
        Tester::new(NAME, json!("/^[A-Z][a-z]+-[a-z][a-zA-Z]+$/"), pass, fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn pattern_at_beginning_and_no_parentheses() {
        let pass = ["@function foo ($p) { }", "@function food ($p) {}"];
        let fail = [
            reject_message(
                "@function _foo ($p) {}",
                None,
                "Expected \"_foo\" to match pattern \"/^foo/\"",
            ),
            reject_message(
                "@function floo ($p) {}",
                None,
                "Expected \"floo\" to match pattern \"/^foo/\"",
            ),
            reject(
                "@function floo {}",
                None,
                "Expected \"floo\" to match pattern \"/^foo/\"",
                (1, 11, 1, 15),
            ),
        ];
        Tester::new(NAME, json!("/^foo/"), pass, fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }
}
