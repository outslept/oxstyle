//! Controls whitespace before `(` in function declarations (`scss/at-function-parentheses-space-before`).

use serde_json::Value;

use super::common::{space_before_violation, tree};
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Require or disallow a space before `(` in `@function`.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/at-function-parentheses-space-before/README.md>
    ///
    /// ### What it does
    ///
    /// Require or disallow a space before `@function` parentheses.
    ///
    /// ### Why is this bad?
    ///
    /// Consistent spacing before `@function` parentheses matches the rest of the file.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// @function foo($arg) { }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// @function foo ($arg) { }
    /// ```
    "scss/at-function-parentheses-space-before", style, fix = fix;
    #[derive(Debug, Clone)]
    pub struct ScssAtFunctionParenthesesSpaceBefore {
        always: bool,
    }
}

impl CssRule for ScssAtFunctionParenthesesSpaceBefore {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let always = match primary?.as_str()? {
            "always" => true,
            "never" => false,
            _ => return None,
        };
        Some(Self { always })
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
            let Some(index) = rule.params.find('(') else {
                continue;
            };
            if !space_before_violation(rule.params, index, self.always) {
                continue;
            }
            let message = if self.always {
                "Expected a single space before parentheses in function declaration"
            } else {
                "Unexpected whitespace before parentheses in function declaration"
            };
            let name = rule.params[..index].trim_end();
            let new_params = format!(
                "{name}{}{}",
                if self.always { " " } else { "" },
                &rule.params[index..]
            );
            let fix = Fix::single(rule.params_span, new_params).with_node(tree.nodes[id].range);
            let report_index = 1 + rule.name.len() + rule.after_name.len() + index;
            ctx.report_with_fix(
                Self::NAME,
                tree.index_span(id, report_index, Some(report_index)),
                message,
                fix,
            );
        }
    }
}

crate::impl_rule_runner!(ScssAtFunctionParenthesesSpaceBefore, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::tester::{Tester, reject};

    const NAME: &str = "scss/at-function-parentheses-space-before";
    const EXPECTED: &str = "Expected a single space before parentheses in function declaration";
    const REJECTED: &str = "Unexpected whitespace before parentheses in function declaration";

    #[test]
    fn always_requires_a_single_space_before_parentheses() {
        let pass = [
            r#"
      @function foo () {
      }
    "#,
            r#"
      @function foo ($links: 10){
      }
    "#,
            r#"
      @function  foo ($n) {
      }
    "#,
            r#"
      @functio1n foo ($n) {
      }
    "#,
        ];
        let fail = [
            reject(
                r#"
      @function foo($n) {
      }
    "#,
                Some(
                    r#"
      @function foo ($n) {
      }
    "#,
                ),
                EXPECTED,
                (2, 20, 2, 21),
            ),
            reject(
                r#"
      @function  foo($n) {
      }
    "#,
                Some(
                    r#"
      @function  foo ($n) {
      }
    "#,
                ),
                EXPECTED,
                (2, 21, 2, 22),
            ),
            reject(
                r#"
      @function foo-bar($n) {
      }
    "#,
                Some(
                    r#"
      @function foo-bar ($n) {
      }
    "#,
                ),
                EXPECTED,
                (2, 24, 2, 25),
            ),
            reject(
                "\n      @function\n      foo\n      ($n) {\n      }\n    ",
                Some("\n      @function\n      foo ($n) {\n      }\n    "),
                EXPECTED,
                (4, 7, 4, 8),
            ),
        ];
        Tester::new(NAME, json!("always"), pass, fail)
            .with_custom_syntax("postcss-scss")
            .with_fix(true)
            .test();
    }

    #[test]
    fn never_rejects_whitespace_before_parentheses() {
        let pass = [
            r#"
      @function foo() {
      }
    "#,
            r#"
      @function foo($links: 10){
      }
    "#,
            r#"
      @function  foo($n) {
      }
    "#,
            r#"
      @functio1n foo($n) {
      }
    "#,
            r#"
      @function foo-bar() {
      }
    "#,
        ];
        let fail = [
            reject(
                r#"
      @function foo ($n) {
      }
    "#,
                Some(
                    r#"
      @function foo($n) {
      }
    "#,
                ),
                REJECTED,
                (2, 21, 2, 22),
            ),
            reject(
                r#"
      @function foo  ($n) {
      }
    "#,
                Some(
                    r#"
      @function foo($n) {
      }
    "#,
                ),
                REJECTED,
                (2, 22, 2, 23),
            ),
            reject(
                r#"
      @function foo-bar ($n) {
      }
    "#,
                Some(
                    r#"
      @function foo-bar($n) {
      }
    "#,
                ),
                REJECTED,
                (2, 25, 2, 26),
            ),
            reject(
                "\n      @function\n      foo\n      ($n) {\n      }\n    ",
                Some("\n      @function\n      foo($n) {\n      }\n    "),
                REJECTED,
                (4, 7, 4, 8),
            ),
        ];
        Tester::new(NAME, json!("never"), pass, fail)
            .with_custom_syntax("postcss-scss")
            .with_fix(true)
            .test();
    }
}
