//! Controls named arguments in SCSS function calls (`scss/at-function-named-arguments`).

use serde_json::Value;

use super::common::{function_calls, parse_arguments, tree};
use crate::{
    context::LintContext,
    rules::CssRule,
    utils::{OptionMatcher, parse_option_matchers, secondary_has_flag},
};

crate::define_oxstyle_rule! {
    /// Require or disallow named arguments in SCSS function calls.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/at-function-named-arguments/README.md>
    ///
    /// ### What it does
    ///
    /// Checks that arguments in calls to user-defined Sass functions are passed by name.
    ///
    /// ### Why is this bad?
    ///
    /// Named arguments make calls with several parameters easier to read and independent of
    /// parameter order.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// .foo {
    ///   animation: animation(250ms, 100ms, infinite);
    /// }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// .foo {
    ///   animation: animation($duration: 250ms);
    /// }
    /// ```
    "scss/at-function-named-arguments", style;
    #[derive(Debug, Clone)]
    pub struct ScssAtFunctionNamedArguments {
        always: bool,
        ignore_single_argument: bool,
        ignore_functions: Vec<OptionMatcher>,
    }
}

impl CssRule for ScssAtFunctionNamedArguments {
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
            ignore_functions: parse_option_matchers(secondary, "ignoreFunctions"),
        })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        let source = tree.source;
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let Some((value, value_span)) = tree.nodes[id]
                .decl()
                .map(|decl| (decl.value, decl.value_span))
            else {
                continue;
            };
            for call in function_calls(source, value_span) {
                if call.name.is_empty()
                    || crate::rules::standard::function_no_unknown::is_known_function(call.name)
                {
                    continue;
                }
                let stripped = call.name.strip_prefix("#{").unwrap_or(call.name);
                if self.ignore_functions.iter().any(|m| m.is_match(stripped)) {
                    continue;
                }
                let args = parse_arguments(source, call.open_paren, call.close_paren);
                if args.len() == 1 && self.ignore_single_argument {
                    continue;
                }
                let _ = value;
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
                        "Expected a named parameter to be used in function call"
                    } else {
                        "Unexpected a named parameter in function call"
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
}

crate::impl_rule_runner!(ScssAtFunctionNamedArguments, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::tester::{Tester, reject, reject_warnings};

    const NAME: &str = "scss/at-function-named-arguments";
    const EXPECTED: &str = "Expected a named parameter to be used in function call";
    const REJECTED: &str = "Unexpected a named parameter in function call";

    #[test]
    fn always_requires_named_arguments() {
        let pass = [
            r#"
      .b {
        border: reset();
      }
      "#,
            r#"
      .b {
        background-image: linear-gradient(0deg, blue, green 40%, red);
      }
      "#,
            r#"
      .b {
        transform: translateX(40px) translatey(10px);
      }
      "#,
            r#"
      .b {
        border: reset($value: 40px);
      }
      "#,
            r#"
      .b {
        border: reset($value: 40px, $second-value: 10px, $color: 'black');
      }
      "#,
            r#"
      $color: #123456;

      $rgb: (
        "r": red($red: $color),
        "g": green($green: $color),
        "b": blue($blue: $color)
      );
      "#,
        ];
        let fail = [
            reject(
                r#"
      .b {
        border: reset(40px);
      }
    "#,
                None,
                EXPECTED,
                (3, 23, 3, 27),
            ),
            reject(
                r#"
      .b {
        border: reset($duration);
      }
    "#,
                None,
                EXPECTED,
                (3, 23, 3, 32),
            ),
            reject(
                r#"
      .b {
        border: reset(30 * 25ms);
      }
    "#,
                None,
                EXPECTED,
                (3, 23, 3, 32),
            ),
            reject_warnings(
                r#"
      .b {
        border: reset(40px, 10px);
      }
    "#,
                None,
                vec![(EXPECTED, (3, 23, 3, 27)), (EXPECTED, (3, 29, 3, 33))],
            ),
            reject_warnings(
                r#"
      .b {
        border: reset(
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
        border: reset($value: 40px, 10px, 'black');
      }
    "#,
                None,
                vec![(EXPECTED, (3, 37, 3, 41)), (EXPECTED, (3, 43, 3, 50))],
            ),
            reject_warnings(
                r#"
      .b {
        border: reset(40px, $value: 10px, 'black');
      }
    "#,
                None,
                vec![(EXPECTED, (3, 23, 3, 27)), (EXPECTED, (3, 43, 3, 50))],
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
        background-image: linear-gradient(0deg, blue, green 40%, red);
      }
      "#,
            r#"
      .b {
        transform: translateX(40px) translatey(10px);
      }
      "#,
            r#"
      .b {
        border: reset();
      }
      "#,
            r#"
      .b {
        border: reset(40px, 10px);
      }
      "#,
            r#"
      .b {
        border: reset(
          40px,
          10px
        );
      }
      "#,
            r#"
      .c {
        background-image: test(url("data:image/svg+xml;charset=utf8,%3C"));
      }
      "#,
            r#"
      $color: #123456;

      $rgb: (
        "r": red($color),
        "g": green($color),
        "b": blue($color)
      );
      "#,
        ];
        let fail = [
            reject(
                r#"
      .b {
        border: reset($value: 40px);
      }
      "#,
                None,
                REJECTED,
                (3, 23, 3, 35),
            ),
            reject(
                r#"
      .b {
        border: reset($value: $other-value);
      }
      "#,
                None,
                REJECTED,
                (3, 23, 3, 43),
            ),
            reject(
                r#"
      .b {
        border: reset($value: #{$other-value});
      }
      "#,
                None,
                REJECTED,
                (3, 23, 3, 46),
            ),
            reject(
                r#"
      .b {
        animation: anim($duration: 30 * 25ms);
      }
      "#,
                None,
                REJECTED,
                (3, 25, 3, 45),
            ),
            reject(
                r#"
      .b {
        border: reset($color: 'black');
      }
      "#,
                None,
                REJECTED,
                (3, 23, 3, 38),
            ),
            reject_warnings(
                r#"
      .b {
        border: reset($value: 40px, $second-value: 10px, $color: 'black');
      }
      "#,
                None,
                vec![
                    (REJECTED, (3, 23, 3, 35)),
                    (REJECTED, (3, 37, 3, 56)),
                    (REJECTED, (3, 58, 3, 73)),
                ],
            ),
            reject(
                r#"
      .b {
        border: reset(40px, $value: 10px, 'black');
      }
    "#,
                None,
                REJECTED,
                (3, 29, 3, 41),
            ),
            reject_warnings(
                r#"
      $color: #123456;

      $rgb: (
        "r": red($red: $color),
        "g": green($green: $color),
        "b": blue($green: $color)
      );
      "#,
                None,
                vec![
                    (REJECTED, (5, 18, 5, 30)),
                    (REJECTED, (6, 20, 6, 34)),
                    (REJECTED, (7, 19, 7, 33)),
                ],
            ),
        ];
        Tester::new(NAME, json!("never"), pass, fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn ignore_single_argument_skips_calls_with_exactly_one_argument() {
        let pass = [
            r#"
      .b {
        border: reset();
      }
      "#,
            r#"
      .b {
        border: reset(40px);
      }
    "#,
            r#"
      .b {
        border: reset($duration);
      }
    "#,
            r#"
      .b {
        border: reset($value: 40px);
      }
      "#,
        ];
        let fail = [reject(
            r#"
      .b {
        border: reset($value: 40px, 10px);
      }
    "#,
            None,
            EXPECTED,
            (3, 37, 3, 41),
        )];
        Tester::new(
            NAME,
            json!(["always", { "ignore": "single-argument" }]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .test();

        let pass = [
            r#"
      .b {
        border: reset();
      }
      "#,
            r#"
      .b {
        border: reset(40px, 10px);
      }
    "#,
            r#"
      .b {
        border: reset($value: 40px);
      }
      "#,
        ];
        let fail = [reject_warnings(
            r#"
      .b {
        border: reset($value: 40px, $second-value: 10px, $color: 'black');
      }
      "#,
            None,
            vec![
                (REJECTED, (3, 23, 3, 35)),
                (REJECTED, (3, 37, 3, 56)),
                (REJECTED, (3, 58, 3, 73)),
            ],
        )];
        Tester::new(
            NAME,
            json!(["never", { "ignore": ["single-argument"] }]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }

    #[test]
    fn ignore_functions_matches_literal_and_regex_names() {
        let pass = [
            r#"
      .b {
        border: reset($value: 40px);
      }
      "#,
            r#"
      .b {
        content: map-get($map, key);
      }
      "#,
            r#"
      .b {
        content: my-func($map, key);
      }
      "#,
            r#"
      .b {
        content: MY-FUNC($map, key);
      }
      "#,
            r#"
      .b {
        content: ffunct($map, key);
      }
      "#,
        ];
        let fail = [
            reject(
                r#"
      .b {
        border: reset(40px);
      }
    "#,
                None,
                EXPECTED,
                (3, 23, 3, 27),
            ),
            reject_warnings(
                r#"
      .b {
        content: FFUNCT($map, key);
      }
    "#,
                None,
                vec![(EXPECTED, (3, 25, 3, 29)), (EXPECTED, (3, 31, 3, 34))],
            ),
            reject_warnings(
                r#"
      .b {
        content: fmap-get($map, key);
      }
    "#,
                None,
                vec![(EXPECTED, (3, 27, 3, 31)), (EXPECTED, (3, 33, 3, 36))],
            ),
        ];
        Tester::new(
            NAME,
            json!(["always", { "ignoreFunctions": ["map-get", "/^my-/i", "/funct$/"] }]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }

    #[test]
    fn ignore_functions_handles_interpolated_function_names() {
        let pass = [
            r#"
      .b {
        --my-var: scale-color(#fff, $lightness: -75%);
    }
    "#,
            r#"
      .b {
        --my-var: #{scale-color(#fff, $lightness: -75%)};
    }
    "#,
        ];
        let fail = [reject(
            r#"
      .b {
        --my-var: color.scale(#fff, $lightness: -75%);
      }
      "#,
            None,
            REJECTED,
            (3, 37, 3, 53),
        )];
        Tester::new(
            NAME,
            json!(["never", { "ignoreFunctions": ["scale-color"] }]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }
}
