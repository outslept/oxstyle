//! Requires `color.channel()` instead of deprecated color channel functions (`scss/function-color-channel`).

use serde_json::Value;

use super::common::{function_calls, tree};
use crate::{context::LintContext, rules::CssRule};

const FUNCTIONS: &[&str] = &[
    "color.alpha",
    "color.blackness",
    "color.blue",
    "color.green",
    "color.hue",
    "color.lightness",
    "color.red",
    "color.saturation",
    "color.whiteness",
    "alpha",
    "blackness",
    "blue",
    "green",
    "hue",
    "lightness",
    "opacity",
    "red",
    "saturation",
];

crate::define_oxstyle_rule! {
    /// Require the `color.channel` function.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/function-color-channel/README.md>
    ///
    /// ### What it does
    ///
    /// Prefer `color.channel()` over the legacy color channel helpers such as `color.alpha()`,
    /// `color.red()`, and `color.lightness()`.
    ///
    /// ### Why is this bad?
    ///
    /// `color.channel()` replaces several legacy color helpers with one consistent module API.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// @use "sass:color";
    /// p {
    ///   opacity: color.alpha(rgb(210, 225, 221, 0.4));
    ///   opacity: alpha(#abcdef80);
    ///   opacity: opacity($my-color);
    /// }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// p {
    ///   opacity: color.channel(rgb(210, 225, 221, 0.4), "alpha");
    /// }
    /// ```
    "scss/function-color-channel", style;
    #[derive(Debug, Clone)]
    pub struct ScssFunctionColorChannel;
}

impl CssRule for ScssFunctionColorChannel {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        (primary?.as_bool() == Some(true)).then_some(Self)
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        let source = tree.source;
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let Some(decl) = tree.nodes[id].decl() else {
                continue;
            };
            if decl.prop == "filter" {
                continue;
            }
            for call in function_calls(source, decl.value_span) {
                if !FUNCTIONS.contains(&call.name) {
                    continue;
                }
                ctx.report(
                    Self::NAME,
                    oxc_css_parser::Span {
                        start: call.name_start,
                        end: call.name_start + call.name.len() as u32,
                    },
                    "Expected the color.channel function to be used",
                );
            }
        }
    }
}

crate::impl_rule_runner!(ScssFunctionColorChannel, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::tester::{Tester, reject};

    const NAME: &str = "scss/function-color-channel";
    const MESSAGE: &str = "Expected the color.channel function to be used";

    #[test]
    fn color_channel_functions_are_reported() {
        let pass = [
            "
        @use 'sass:color';
        p {
          opacity: color.channel(hsl(80deg 30% 50%), \"opacity\");
        }
      ",
            "
        p {
          color: scale-color(blue, $alpha: -40%);
        }
      ",
            "
        p {
          filter: opacity(50%);
        }
      ",
            "
        p {
          filter: drop-shadow(0 0 5px black) opacity(50%);
        }
      ",
            "
        p {
          opacity: opacity-lite(#e1d7d2);
        }
      ",
        ];
        let fail = [
            reject(
                "
        @use 'sass:color';
        p {
          opacity: color.alpha(#e1d7d2);
        }
      ",
                None,
                MESSAGE,
                (4, 20, 4, 31),
            ),
            reject(
                "
        p {
          opacity: alpha(#e1d7d2);
        }
      ",
                None,
                MESSAGE,
                (3, 20, 3, 25),
            ),
            reject(
                "
        p {
          opacity: opacity(#e1d7d2);
        }
      ",
                None,
                MESSAGE,
                (3, 20, 3, 27),
            ),
            reject(
                "
        @use 'sass:color';
        p {
          opacity: color.blackness(#e1d7d2);
        }
      ",
                None,
                MESSAGE,
                (4, 20, 4, 35),
            ),
            reject(
                "
        p {
          opacity: blackness(#e1d7d2);
        }
      ",
                None,
                MESSAGE,
                (3, 20, 3, 29),
            ),
            reject(
                "
        @use 'sass:color';
        p {
          opacity: color.blue(#e1d7d2);
        }
      ",
                None,
                MESSAGE,
                (4, 20, 4, 30),
            ),
            reject(
                "
        p {
          opacity: blue(#e1d7d2);
        }
      ",
                None,
                MESSAGE,
                (3, 20, 3, 24),
            ),
            reject(
                "
        @use 'sass:color';
        p {
          opacity: color.green(#e1d7d2);
        }
      ",
                None,
                MESSAGE,
                (4, 20, 4, 31),
            ),
            reject(
                "
        p {
          opacity: green(#e1d7d2);
        }
      ",
                None,
                MESSAGE,
                (3, 20, 3, 25),
            ),
            reject(
                "
        @use 'sass:color';
        p {
          opacity: color.hue(#e1d7d2);
        }
      ",
                None,
                MESSAGE,
                (4, 20, 4, 29),
            ),
            reject(
                "
        p {
          opacity: hue(#e1d7d2);
        }
      ",
                None,
                MESSAGE,
                (3, 20, 3, 23),
            ),
            reject(
                "
        @use 'sass:color';
        p {
          opacity: color.lightness(#e1d7d2);
        }
      ",
                None,
                MESSAGE,
                (4, 20, 4, 35),
            ),
            reject(
                "
        p {
          opacity: lightness(#e1d7d2);
        }
      ",
                None,
                MESSAGE,
                (3, 20, 3, 29),
            ),
            reject(
                "
        @use 'sass:color';
        p {
          opacity: color.red(#e1d7d2);
        }
      ",
                None,
                MESSAGE,
                (4, 20, 4, 29),
            ),
            reject(
                "
        p {
          opacity: red(#e1d7d2);
        }
      ",
                None,
                MESSAGE,
                (3, 20, 3, 23),
            ),
            reject(
                "
        @use 'sass:color';
        p {
          opacity: color.saturation(#e1d7d2);
        }
      ",
                None,
                MESSAGE,
                (4, 20, 4, 36),
            ),
            reject(
                "
        p {
          opacity: saturation(#e1d7d2);
        }
      ",
                None,
                MESSAGE,
                (3, 20, 3, 30),
            ),
            reject(
                "
        @use 'sass:color';
        p {
          opacity: color.whiteness(#e1d7d2);
        }
      ",
                None,
                MESSAGE,
                (4, 20, 4, 35),
            ),
        ];
        Tester::new(NAME, json!(true), pass, fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn multiple_calls_in_one_declaration_are_reported() {
        use crate::tester::reject_messages;

        let fail = [reject_messages(
            "a { color: color.red(red(#fff)); }",
            None,
            vec![
                "Expected the color.channel function to be used".to_string(),
                "Expected the color.channel function to be used".to_string(),
            ],
        )];
        Tester::new(NAME, json!(true), [], fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }
}
