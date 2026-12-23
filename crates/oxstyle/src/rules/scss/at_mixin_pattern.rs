//! Specifies a pattern for Sass mixin names (`scss/at-mixin-pattern`).

use serde_json::Value;

use super::common::tree;
use crate::{context::LintContext, rules::CssRule, utils::PatternMatcher};

crate::define_oxstyle_rule! {
    /// Specify a pattern for Sass mixin names.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/at-mixin-pattern/README.md>
    ///
    /// ### What it does
    ///
    /// Specify a pattern for Sass/SCSS-like mixin names.
    ///
    /// ### Why is this bad?
    ///
    /// A consistent naming pattern makes mixins easier to find and distinguishes them from
    /// functions and variables.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// @mixin boo-bar {
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// @mixin foo-bar {
    /// ```
    "scss/at-mixin-pattern", style;
    #[derive(Debug, Clone)]
    pub struct ScssAtMixinPattern {
        matcher: PatternMatcher,
    }
}

impl CssRule for ScssAtMixinPattern {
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
            if rule.name != "mixin" {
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

crate::impl_rule_runner!(ScssAtMixinPattern, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::tester::{Tester, reject, reject_message};

    const NAME: &str = "scss/at-mixin-pattern";

    #[test]
    fn regex_sequence_pattern() {
        let pass = [
            "
        @mixin foo {
        }
      ",
            "
        @mixin foo () {
        }
      ",
            "
        @mixin foo ($links: 10){
        }
      ",
            "
        @mixin _foo ($n) {
        }
      ",
            "
        @mixin food ($n) {
        }
      ",
            "
        @mixin  foo ($n) {
        }
      ",
            "
        @mix4in fowdo ($n) {
        }
      ",
            "
        @mixin
        foo
        ($n) {
        }
      ",
            "
        @function floo ($n) {
        }
      ",
        ];
        let fail = [reject(
            "
        @mixin floo ($n) {
        }
      ",
            None,
            "Expected \"floo\" to match pattern \"/foo/\"",
            (2, 16, 2, 20),
        )];
        Tester::new(NAME, json!("/foo/"), pass, fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn string_pattern() {
        let pass = [
            "
        @mixin foo ($p) {
        }
      ",
            "
        @mixin _foo ($p) {
        }
      ",
            "
        @mixin food ($p) {
        }
      ",
        ];
        let fail = [
            reject(
                "
        @mixin floo ($p) {
        }
      ",
                None,
                "Expected \"floo\" to match pattern \"foo\"",
                (2, 16, 2, 20),
            ),
            reject(
                "
        @mixin fo ($p) {
        }
      ",
                None,
                "Expected \"fo\" to match pattern \"foo\"",
                (2, 16, 2, 18),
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
        @mixin foo ($options: ()) {}
      ",
            "
        @mixin foo ($options: (), $lol: ()) {}
      ",
            "
        @mixin foo ($a: (), $b: .1meh, $c: foo(buzzz)) {
          color: red;
        }
      ",
            "
        @mixin foo {
        }
      ",
            "
        @mixin
        foo
        ($p) {
        }
      ",
            "
        @mixin
        foo (
          $p
        ) {}
      ",
        ];
        let fail = [
            reject(
                "
        @mixin _foo {
        }
      ",
                None,
                "Expected \"_foo\" to match pattern \"/^foo$/\"",
                (2, 16, 2, 20),
            ),
            reject(
                "
        @mixin food {
        }
      ",
                None,
                "Expected \"food\" to match pattern \"/^foo$/\"",
                (2, 16, 2, 20),
            ),
            reject(
                "
        @mixin floo {
        }
      ",
                None,
                "Expected \"floo\" to match pattern \"/^foo$/\"",
                (2, 16, 2, 20),
            ),
            reject(
                "
        @mixin 1
        foo
        ($p) {
        }
      ",
                None,
                "Expected \"1\n        foo\" to match pattern \"/^foo$/\"",
                (2, 16, 3, 12),
            ),
        ];
        Tester::new(NAME, json!("/^foo$/"), pass, fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn suit_pattern() {
        let pass = ["@mixin Foo-bar  ( $p: 1 ) {}", "@mixin Foo-barBaz {}"];
        let fail = [
            reject(
                "@mixin boo-Foo-bar ( $p) {}",
                None,
                "Expected \"boo-Foo-bar\" to match pattern \"/^[A-Z][a-z]+-[a-z][a-zA-Z]+$/\"",
                (1, 8, 1, 19),
            ),
            reject(
                "@mixin foo-bar ($p) {}",
                None,
                "Expected \"foo-bar\" to match pattern \"/^[A-Z][a-z]+-[a-z][a-zA-Z]+$/\"",
                (1, 8, 1, 15),
            ),
            reject(
                "@mixin Foo-Bar ($p) {}",
                None,
                "Expected \"Foo-Bar\" to match pattern \"/^[A-Z][a-z]+-[a-z][a-zA-Z]+$/\"",
                (1, 8, 1, 15),
            ),
        ];
        Tester::new(NAME, json!("/^[A-Z][a-z]+-[a-z][a-zA-Z]+$/"), pass, fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn pattern_at_beginning_and_argumentless_mixin() {
        let pass = ["@mixin foo { }", "@mixin food {}"];
        let fail = [
            reject_message(
                "@mixin _foo ($p) {}",
                None,
                "Expected \"_foo\" to match pattern \"/^foo/\"",
            ),
            reject_message(
                "@mixin floo ($p) {}",
                None,
                "Expected \"floo\" to match pattern \"/^foo/\"",
            ),
            reject(
                "@mixin floo {}",
                None,
                "Expected \"floo\" to match pattern \"/^foo/\"",
                (1, 8, 1, 12),
            ),
        ];
        Tester::new(NAME, json!("/^foo/"), pass, fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }
}
