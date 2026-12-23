//! Controls whitespace before `(` in `@else if` (`scss/at-else-if-parentheses-space-before`).

use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

use super::common::{newline, space_before_violation, tree};
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Require or disallow a space before `(` in `@else if`.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/at-else-if-parentheses-space-before/README.md>
    ///
    /// ### What it does
    ///
    /// Require or disallow a space before `@else if` parentheses.
    ///
    /// ### Why is this bad?
    ///
    /// The space before `@else if` parentheses should follow the same convention everywhere.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// @else if($condition) { }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// @else if ($condition) { }
    /// ```
    "scss/at-else-if-parentheses-space-before", style, fix = fix;
    #[derive(Debug, Clone)]
    pub struct ScssAtElseIfParenthesesSpaceBefore {
        always: bool,
    }
}

impl CssRule for ScssAtElseIfParenthesesSpaceBefore {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let always = match primary?.as_str()? {
            "always" => true,
            "never" => false,
            _ => return None,
        };
        Some(Self { always })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        static ELSE_IF_RE: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"^if\s*\(").expect("valid regex"));
        let tree = tree(ctx);
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let Some(rule) = tree.nodes[id].at_rule() else {
                continue;
            };
            if rule.name != "else" || !ELSE_IF_RE.is_match(rule.params) {
                continue;
            }
            let Some(index) = rule.params.find('(') else {
                continue;
            };
            if !space_before_violation(rule.params, index, self.always) {
                continue;
            }
            let message = if self.always {
                "Expected a single space before parentheses in else-if declaration"
            } else {
                "Unexpected whitespace before parentheses in else-if declaration"
            };
            let new_params = format!(
                "{}{}",
                if self.always { "if (" } else { "if(" },
                &rule.params[index + 1..]
            );
            let fix = Fix::single(rule.params_span, new_params).with_node(tree.nodes[id].range);
            ctx.report_with_fix(
                Self::NAME,
                tree.index_span(
                    id,
                    1 + rule.name.len() + rule.after_name.len() + index,
                    Some(1 + rule.name.len() + rule.after_name.len() + index),
                ),
                message,
                fix,
            );
            let _ = newline;
        }
    }
}

crate::impl_rule_runner!(ScssAtElseIfParenthesesSpaceBefore, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::tester::{Tester, reject};

    const NAME: &str = "scss/at-else-if-parentheses-space-before";
    const EXPECTED: &str = "Expected a single space before parentheses in else-if declaration";
    const REJECTED: &str = "Unexpected whitespace before parentheses in else-if declaration";

    #[test]
    fn always_requires_a_single_space_before_parentheses() {
        let pass = [
            r#"
      @else if ($bar) {
      }
    "#,
            r#"
      @else if $bar {
      }
    "#,
            r#"
      @else if ($bar == 0 or ($bar > 5 and $bar < 10)) {
      }
    "#,
            r#"
      @else if $bar == 0 or($bar > 5 and $bar < 10) {
      }
    "#,
            r#"
      @bar foo ($n) {
      }
    "#,
        ];
        let fail = [
            reject(
                r#"
      @else if($foo) {
      }
    "#,
                Some(
                    r#"
      @else if ($foo) {
      }
    "#,
                ),
                EXPECTED,
                (2, 15, 2, 16),
            ),
            reject(
                r#"
      @else if  ($foo) {
      }
    "#,
                Some(
                    r#"
      @else if ($foo) {
      }
    "#,
                ),
                EXPECTED,
                (2, 17, 2, 18),
            ),
            reject(
                r#"
      @else if($bar == 0 or ($bar > 5 and $bar < 10)) {
      }
    "#,
                Some(
                    r#"
      @else if ($bar == 0 or ($bar > 5 and $bar < 10)) {
      }
    "#,
                ),
                EXPECTED,
                (2, 15, 2, 16),
            ),
            reject(
                "\n      @else\n      if\n      ($foo) {\n      }\n    ",
                Some("\n      @else\n      if ($foo) {\n      }\n    "),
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
      @else if($bar) {
      }
    "#,
            r#"
      @else if $bar {
      }
    "#,
            r#"
      @else if($bar == 0 or ($bar > 5 and $bar < 10)) {
      }
    "#,
            r#"
      @else if $bar == 0 or($bar > 5 and $bar < 10) {
      }
    "#,
            r#"
      @bar foo($n) {
      }
    "#,
        ];
        let fail = [
            reject(
                r#"
      @else if ($foo) {
      }
    "#,
                Some(
                    r#"
      @else if($foo) {
      }
    "#,
                ),
                REJECTED,
                (2, 16, 2, 17),
            ),
            reject(
                r#"
      @else if ($bar == 0 or ($bar > 5 and $bar < 10)) {
      }
    "#,
                Some(
                    r#"
      @else if($bar == 0 or ($bar > 5 and $bar < 10)) {
      }
    "#,
                ),
                REJECTED,
                (2, 16, 2, 17),
            ),
            reject(
                r#"
      @else if  ($foo) {
      }
    "#,
                Some(
                    r#"
      @else if($foo) {
      }
    "#,
                ),
                REJECTED,
                (2, 17, 2, 18),
            ),
            reject(
                "\n      @else\n      if\n      ($foo) {\n      }\n    ",
                Some("\n      @else\n      if($foo) {\n      }\n    "),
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
