//! Disallows Sass variables (`scss/no-dollar-variables`).

use serde_json::Value;

use super::common::{NodeKind, tree};
use crate::{context::LintContext, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Disallow Sass variables.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/no-dollar-variables/README.md>
    ///
    /// ### What it does
    ///
    /// Disallow dollar variables within a stylesheet.
    ///
    /// ### Why is this bad?
    ///
    /// Dollar variables are Sass state; disallowing them keeps stylesheets plain and avoids
    /// hidden configuration.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// $a: 1;
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// a {
    ///   color: blue;
    /// }
    /// ```
    "scss/no-dollar-variables", restriction;
    #[derive(Debug, Clone)]
    pub struct ScssNoDollarVariables;
}

impl CssRule for ScssNoDollarVariables {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        (primary?.as_bool() == Some(true)).then_some(Self)
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let NodeKind::Declaration { prop, .. } = tree.nodes[id].kind else {
                continue;
            };
            if !prop.starts_with('$') {
                continue;
            }
            ctx.report(
                Self::NAME,
                tree.word_span(id, prop),
                format!("Unexpected dollar variable {prop}"),
            );
        }
    }
}

crate::impl_rule_runner!(ScssNoDollarVariables, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::tester::{Tester, reject_messages, reject_start};

    const NAME: &str = "scss/no-dollar-variables";

    #[test]
    fn dollar_variables_are_reported() {
        let pass = [
            "a { color: blue; }",
            "a { @less: 0; @less: @less + 1; }",
            "a { --custom-property: 0; --custom-property: 1; }",
        ];
        let fail = [
            reject_start(
                "
      $a: 1;
    ",
                None,
                "Unexpected dollar variable $a",
                (2, 7),
            ),
            reject_messages(
                "
      $a: 1;

      $b: 2;
    ",
                None,
                vec![
                    "Unexpected dollar variable $a".to_owned(),
                    "Unexpected dollar variable $b".to_owned(),
                ],
            ),
            reject_start(
                "
      .b {
        $a: 1;
      }
    ",
                None,
                "Unexpected dollar variable $a",
                (3, 9),
            ),
            reject_start(
                "
      %b {
        $a: 1;
      }
    ",
                None,
                "Unexpected dollar variable $a",
                (3, 9),
            ),
            reject_start(
                "
      @mixin test() {
        $a: 1;
      }
    ",
                None,
                "Unexpected dollar variable $a",
                (3, 9),
            ),
            reject_start(
                "
      .b {
        .c {
          $a: 1;
        }
      }
    ",
                None,
                "Unexpected dollar variable $a",
                (4, 11),
            ),
        ];
        Tester::new(NAME, json!(true), pass, fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }
}
