//! Requires `!default` on Sass variables (`scss/dollar-variable-default`).

use cow_utils::CowUtils;

use serde_json::Value;

use super::common::tree;
use crate::{context::LintContext, rules::CssRule, utils::secondary_has_flag};

crate::define_oxstyle_rule! {
    /// Require `!default` flags on Sass variables.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/dollar-variable-default/README.md>
    ///
    /// ### What it does
    ///
    /// Require `!default` flag for `$`-variable declarations.
    ///
    /// ### Why is this bad?
    ///
    /// Values meant to be overridden by consumers need `!default`; without it a later import
    /// replaces the configured value.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// $var: 10px;
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// $var: 10px !default;
    /// ```
    "scss/dollar-variable-default", style;
    #[derive(Debug, Clone)]
    pub struct ScssDollarVariableDefault {
        ignore_local: bool,
    }
}

impl CssRule for ScssDollarVariableDefault {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        if primary?.as_bool() != Some(true) {
            return None;
        }
        Some(Self {
            ignore_local: secondary_has_flag(
                secondary.and_then(Value::as_object),
                "ignore",
                "local",
            ),
        })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let Some((prop, value, ..)) = tree.nodes[id]
                .decl()
                .map(|decl| (decl.prop, decl.value, decl.prop_span, decl.value_span))
            else {
                continue;
            };
            if !prop.starts_with('$') {
                continue;
            }
            if self.ignore_local && !tree.parent_is_root(id) {
                continue;
            }
            if value.cow_to_ascii_lowercase().contains("!default") {
                continue;
            }
            ctx.report(
                Self::NAME,
                tree.nodes[id].range,
                format!("Expected !default flag for \"{prop}\""),
            );
        }
    }
}

crate::impl_rule_runner!(ScssDollarVariableDefault, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::tester::{Tester, reject_start};

    const NAME: &str = "scss/dollar-variable-default";

    #[test]
    fn variables_need_default_flag() {
        let pass = [
            "a { color: blue }",
            "$var: 10px !default",
            "a { $var: 10px !default }",
            ".class { a { $var: 10px !default } }",
        ];
        let fail = [
            reject_start(
                "$var: 10px",
                None,
                "Expected !default flag for \"$var\"",
                (1, 1),
            ),
            reject_start(
                "
        $global: 10px !default;
        a {
          $local-var: 10px;
        }
      ",
                None,
                "Expected !default flag for \"$local-var\"",
                (4, 11),
            ),
            reject_start(
                "
        $global: 10px !default;
        .class {
          a {
            $nested-var: 10px;
          }
        }
      ",
                None,
                "Expected !default flag for \"$nested-var\"",
                (5, 13),
            ),
        ];
        Tester::new(NAME, json!(true), pass, fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn ignoring_local_variables() {
        let pass = [
            "a { color: blue }",
            "$var: 10px !default",
            "a { $var: 10px !default }",
            ".class { a { $var: 10px !default } }",
            "a { $var: 10px }",
            ".class { a { $var: 10px } }",
        ];
        let fail = [reject_start(
            "$var: 10px",
            None,
            "Expected !default flag for \"$var\"",
            (1, 1),
        )];
        Tester::new(NAME, json!([true, { "ignore": "local" }]), pass, fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }
}
