//! Disallows risky nested parent selectors in `@mixin` rules
//! (`scss/at-mixin-no-risky-nesting-selector`).

use serde_json::Value;

use super::common::tree;
use crate::{context::LintContext, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Disallow nested parent selectors inside `@mixin` rules.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/at-mixin-no-risky-nesting-selector/README.md>
    ///
    /// ### What it does
    ///
    /// Disallow risky nesting selectors within a mixin. If a mixin contains a parent selector
    /// within another style rule, and is used in a nested context, the output selector may
    /// include the outermost parent selector in an unexpected way.
    ///
    /// ### Why is this bad?
    ///
    /// A mixin that contains a parent selector can produce unexpected selectors when it is
    /// called from a nested rule.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// @mixin foo {
    ///   .bar {
    ///     color: blue;
    ///     .baz & {
    ///       color: red;
    ///     }
    ///   }
    /// }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// .foo {
    ///   .bar {
    ///     color: blue;
    ///     .baz & {
    ///       color: red;
    ///     }
    ///   }
    /// }
    /// ```
    "scss/at-mixin-no-risky-nesting-selector", style;
    #[derive(Debug, Clone)]
    pub struct ScssAtMixinNoRiskyNestingSelector;
}

impl CssRule for ScssAtMixinNoRiskyNestingSelector {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        (primary?.as_bool() == Some(true)).then_some(Self)
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let Some((selector, _)) = tree.nodes[id].rule_selector() else {
                continue;
            };
            if !selector.contains('&')
                || !tree.is_inside_at_rule_named(id, "mixin")
                || !has_nested_parent_selector(selector)
            {
                continue;
            }
            let Some(parent) = tree.nodes[id].parent else {
                continue;
            };
            if tree.nodes[parent].rule_selector().is_none() {
                continue;
            }
            ctx.report(
                Self::NAME,
                tree.nodes[id].range,
                "Unexpected nested parent selector in @mixin rule",
            );
        }
    }
}

fn has_nested_parent_selector(selectors: &str) -> bool {
    selectors.split(',').any(|selector| {
        if !selector.contains('&') {
            return false;
        }
        let bytes = selector.as_bytes();
        for (i, &byte) in bytes.iter().enumerate() {
            if byte != b'&' || i == 0 {
                continue;
            }
            let mut j = i;
            while j > 0 && bytes[j - 1].is_ascii_whitespace() {
                j -= 1;
            }
            if j > 0 {
                return true;
            }
        }
        false
    })
}

crate::impl_rule_runner!(ScssAtMixinNoRiskyNestingSelector, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{ScssAtMixinNoRiskyNestingSelector, has_nested_parent_selector};
    use crate::rules::CssRule;
    use crate::tester::{Tester, reject, reject_message};

    const NAME: &str = "scss/at-mixin-no-risky-nesting-selector";
    const MESSAGE: &str = "Unexpected nested parent selector in @mixin rule";

    #[test]
    fn configuration_requires_true() {
        let on = json!(true);
        let off = json!(false);
        assert!(ScssAtMixinNoRiskyNestingSelector::from_configuration(Some(&on), None).is_some());
        assert!(ScssAtMixinNoRiskyNestingSelector::from_configuration(Some(&off), None).is_none());
        assert!(ScssAtMixinNoRiskyNestingSelector::from_configuration(None, None).is_none());
    }

    #[test]
    fn nested_parent_selector_helper_matches_stylelint() {
        assert!(has_nested_parent_selector(".baz &"));
        assert!(has_nested_parent_selector("& .qux, .baz & .quux"));
        assert!(has_nested_parent_selector("& &"));
        assert!(!has_nested_parent_selector("&"));
        assert!(!has_nested_parent_selector("& .b"));
        assert!(!has_nested_parent_selector("&.context"));
        assert!(!has_nested_parent_selector(".bar, &.baz"));
        assert!(!has_nested_parent_selector(".bar"));
    }

    #[test]
    fn safe_nesting_is_accepted() {
        let pass = [
            ".parent {\n  color: blue;\n  & .b {\n    color: red;\n  }\n}",
            ".bar {\n  .parent {\n    color: blue;\n    & .context {\n      color: red;\n    }\n  }\n}",
            "@mixin foo {\n  &.context {\n    color: red;\n  }\n}",
            "@mixin foo {\n  .bar & {\n    color: red;\n  }\n}",
            "@mixin foo {\n  .parent {\n    .bar, & {\n      color: red;\n    }\n  }\n}",
            "@mixin foo {\n  .bar {\n    .baz {\n      color: red;\n    }\n  }\n}",
            ".parent {\n  .context & {\n    color: red;\n  }\n}",
        ];
        Tester::new(NAME, json!(true), pass, [])
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn nested_parent_selector_in_mixin_is_reported() {
        let pass = ["@mixin foo {\n  .bar {\n    color: blue;\n  }\n}"];
        let fail = [
            reject(
                "@mixin foo {\n  .bar {\n    .baz & {\n      color: red;\n    }\n  }\n}",
                None,
                MESSAGE,
                (3, 5, 5, 6),
            ),
            reject_message(
                "@mixin foo {\n  .bar {\n    & .qux, .baz & .quux {\n      color: red;\n    }\n  }\n}",
                None,
                MESSAGE,
            ),
            reject_message(
                "@mixin foo {\n  .bar {\n    & .qux & {\n      color: red;\n    }\n  }\n}",
                None,
                MESSAGE,
            ),
            reject_message(
                "@mixin foo {\n  .outer {\n    .bar {\n      .baz & {\n        color: red;\n      }\n    }\n  }\n}",
                None,
                MESSAGE,
            ),
        ];
        Tester::new(NAME, json!(true), pass, fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }
}
