//! Controls named arguments in `@include` calls (`scss/at-mixin-named-arguments`).

use serde_json::Value;

use super::common::{parse_arguments, tree};
use crate::{context::LintContext, rules::CssRule, utils::secondary_has_flag};

crate::define_oxstyle_rule! {
    /// Require or disallow named arguments in `@include` calls.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/at-mixin-named-arguments/README.md>
    ///
    /// ### What it does
    ///
    /// Checks that arguments in `@include` calls are passed by name.
    ///
    /// ### Why is this bad?
    ///
    /// Named arguments make mixin calls with several parameters easier to read and independent
    /// of parameter order.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// .foo {
    ///   @include animation(250ms, 100ms, infinite);
    /// }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// .foo {
    ///   @include animation($duration: 250ms);
    /// }
    /// ```
    "scss/at-mixin-named-arguments", style;
    #[derive(Debug, Clone)]
    pub struct ScssAtMixinNamedArguments {
        always: bool,
        ignore_single_argument: bool,
    }
}

impl CssRule for ScssAtMixinNamedArguments {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        let always = match primary?.as_str()? {
            "always" => true,
            "never" => false,
            _ => return None,
        };
        let secondary = secondary.and_then(Value::as_object);
        Some(Self {
            always,
            ignore_single_argument: secondary_has_flag(secondary, "ignore", "single-argument"),
        })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        let source = tree.source;
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let Some(rule) = tree.nodes[id].at_rule() else {
                continue;
            };
            if rule.name != "include" {
                continue;
            }
            let params = rule.params;
            let Some(open_rel) = params.find('(') else {
                continue;
            };
            let Some(close_rel) = params.rfind(')') else {
                continue;
            };
            if close_rel <= open_rel + 1 || close_rel + 1 != params.len() {
                continue;
            }
            let open = rule.params_span.start + open_rel as u32;
            let close = rule.params_span.start + close_rel as u32;
            let args = parse_arguments(source, open, close);
            if args.is_empty() || (args.len() == 1 && self.ignore_single_argument) {
                continue;
            }
            for arg in args {
                let report = if self.always {
                    !(arg.key.is_some() && arg.key.is_some_and(|k| k.starts_with('$')))
                } else {
                    arg.key.is_some()
                };
                if !report {
                    continue;
                }
                let message = if self.always {
                    "Expected a named parameter to be used in at-include call"
                } else {
                    "Unexpected a named parameter in at-include call"
                };
                ctx.report(
                    Self::NAME,
                    oxc_css_parser::Span {
                        start: arg.start,
                        end: arg.end,
                    },
                    message,
                );
            }
        }
    }
}

crate::impl_rule_runner!(ScssAtMixinNamedArguments, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::tester::{Tester, reject, reject_warnings};

    const NAME: &str = "scss/at-mixin-named-arguments";
    const EXPECTED: &str = "Expected a named parameter to be used in at-include call";
    const REJECTED: &str = "Unexpected a named parameter in at-include call";

    #[test]
    fn always_requires_named_arguments() {
        let pass = [
            r#"
      .b {
        @include reset;
      }
      "#,
            r#"
      .b {
        @include reset();
      }
      "#,
            r#"
      .b {
        @include reset($value: 40px);
      }
      "#,
            r#"
      .b {
        @include reset(
          $value: 40px,
          $second-value: 10px,
          $color: 'black'
        );
      }
      "#,
            r#"
      @include reset($value: 40px);
      "#,
        ];
        let fail = [
            reject(
                r#"
      .b {
        @include reset(40px);
      }
    "#,
                None,
                EXPECTED,
                (3, 24, 3, 28),
            ),
            reject(
                r#"
      .b {
        @include reset($duration);
      }
    "#,
                None,
                EXPECTED,
                (3, 24, 3, 33),
            ),
            reject_warnings(
                r#"
      .b {
        @include reset(40px, 10px);
      }
    "#,
                None,
                vec![(EXPECTED, (3, 24, 3, 28)), (EXPECTED, (3, 30, 3, 34))],
            ),
            reject_warnings(
                r#"
      .b {
        @include reset(
          40px,
          10px
        );
      }
    "#,
                None,
                vec![(EXPECTED, (4, 11, 4, 15)), (EXPECTED, (5, 11, 5, 15))],
            ),
            reject_warnings(
                r#"
      .b {
        @include reset($value: 40px, 10px, 'black');
      }
    "#,
                None,
                vec![(EXPECTED, (3, 38, 3, 42)), (EXPECTED, (3, 44, 3, 51))],
            ),
            reject_warnings(
                r#"
      .b {
        @include reset(40px, $value: 10px, 'black');
      }
    "#,
                None,
                vec![(EXPECTED, (3, 24, 3, 28)), (EXPECTED, (3, 44, 3, 51))],
            ),
            reject(
                r#"
      @include reset(40px);
    "#,
                None,
                EXPECTED,
                (2, 22, 2, 26),
            ),
        ];
        Tester::new(NAME, json!("always"), pass, fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn never_disallows_named_arguments() {
        let pass = [
            r#"
      .b {
        @include reset;
      }
      "#,
            r#"
      .b {
        @include reset();
      }
      "#,
            r#"
      .b {
        @include reset(40px, 10px);
      }
      "#,
            r#"
      .b {
        @include reset(
          40px,
          10px
        );
      }
      "#,
            r#"
      .b {
        @include reset($duration);
      }
      "#,
            r#"
      @include reset(40px);
      "#,
        ];
        let fail = [
            reject(
                r#"
      .b {
        @include reset($value: 40px);
      }
      "#,
                None,
                REJECTED,
                (3, 24, 3, 36),
            ),
            reject(
                r#"
      .b {
        @include reset($value: $other-value);
      }
      "#,
                None,
                REJECTED,
                (3, 24, 3, 44),
            ),
            reject(
                r#"
      .b {
        @include reset($value: #{$other-value});
      }
      "#,
                None,
                REJECTED,
                (3, 24, 3, 47),
            ),
            reject(
                r#"
      .b {
        @include animation($duration: 30 * 25ms);
      }
      "#,
                None,
                REJECTED,
                (3, 28, 3, 48),
            ),
            reject_warnings(
                r#"
      .b {
        @include reset($value: 40px, $second-value: 10px, $color: 'black');
      }
      "#,
                None,
                vec![
                    (REJECTED, (3, 24, 3, 36)),
                    (REJECTED, (3, 38, 3, 57)),
                    (REJECTED, (3, 59, 3, 74)),
                ],
            ),
            reject(
                r#"
      .b {
        @include reset(40px, $value: 10px, 'black');
      }
    "#,
                None,
                REJECTED,
                (3, 30, 3, 42),
            ),
        ];
        Tester::new(NAME, json!("never"), pass, fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn ignore_single_argument_skips_calls_with_one_argument() {
        let pass = [
            r#"
      .b {
        @include reset;
      }
      "#,
            r#"
      .b {
        @include reset();
      }
      "#,
            r#"
      .b {
        @include reset(40px);
      }
    "#,
            r#"
      .b {
        @include reset($value: 40px);
      }
      "#,
        ];
        let fail = [reject(
            r#"
      .b {
        @include reset($value: 40px, 10px);
      }
    "#,
            None,
            EXPECTED,
            (3, 38, 3, 42),
        )];
        Tester::new(
            NAME,
            json!(["always", { "ignore": ["single-argument"] }]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .test();

        let pass = [
            r#"
      .b {
        @include reset;
      }
      "#,
            r#"
      .b {
        @include reset(40px);
      }
    "#,
            r#"
      .b {
        @include reset($value: 40px);
      }
      "#,
        ];
        let fail = [reject_warnings(
            r#"
      .b {
        @include reset($value: 40px, $second-value: 10px, $color: 'black');
      }
      "#,
            None,
            vec![
                (REJECTED, (3, 24, 3, 36)),
                (REJECTED, (3, 38, 3, 57)),
                (REJECTED, (3, 59, 3, 74)),
            ],
        )];
        Tester::new(
            NAME,
            json!(["never", { "ignore": "single-argument" }]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }
}
