//! Disallows unused private Sass members (`scss/no-unused-private-members`).

use cow_utils::CowUtils;

use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

use super::common::{NodeKind, tree};
use crate::{context::LintContext, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Disallow unused private placeholder selectors, variables, functions, and mixins.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/no-unused-private-members/README.md>
    ///
    /// ### What it does
    ///
    /// Disallow unused private members.
    /// [Private members](https://sass-lang.com/documentation/at-rules/use/#private-members),
    /// such as functions, mixins, variables, and selector placeholders are defined with names
    /// that start with either `-` or `_` (in the case of variables the name follows `$`, and
    /// the same applies to the `%` prefix for selector placeholders). These private members
    /// remain confined within the module, therefore, if they go unused within the module, they
    /// are considered unused.
    ///
    /// ### Why is this bad?
    ///
    /// Private members that nothing references are dead code and make a module harder to
    /// maintain.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// @function _addNums($n1, $n2) {
    ///   @return calc($n1 + $n2);
    /// }
    ///
    /// @function _plusOne($n1) {
    ///   @return $n1 + 1;
    /// }
    ///
    /// .sidebar {
    ///   margin-left: _addNums(4, 6); // _plusOne() is not used.
    /// }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// @function _addNums($n1, $n2) {
    ///   @return calc($n1 + $n2);
    /// }
    ///
    /// @function _plusOne($n1) {
    ///   @return $n1 + 1;
    /// }
    ///
    /// .sidebar {
    ///   margin-left: _addNums(4, 6) + _plusOne(1);
    /// }
    /// ```
    "scss/no-unused-private-members", suspicious;
    #[derive(Debug, Clone)]
    pub struct ScssNoUnusedPrivateMembers;
}

impl CssRule for ScssNoUnusedPrivateMembers {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        (primary?.as_bool() == Some(true)).then_some(Self)
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        if (1..tree.nodes.len()).any(|id| {
            tree.nodes[id]
                .at_rule()
                .is_some_and(|rule| rule.name == "import")
        }) {
            return;
        }
        static MEMBER_RE: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"[$%]*[-_][\w-]+").expect("valid regex"));
        let mut selectors: Vec<(String, usize)> = Vec::new();
        let mut variables: Vec<(String, usize)> = Vec::new();
        let mut functions: Vec<(String, usize)> = Vec::new();
        let mut mixins: Vec<(String, usize)> = Vec::new();

        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            match tree.nodes[id].kind {
                NodeKind::Rule { selector, .. } => {
                    for mat in MEMBER_RE.find_iter(selector) {
                        let value = normalize(mat.as_str());
                        if (value.starts_with("%-") || value.starts_with("%_"))
                            && !selectors.iter().any(|(key, _)| key == &value)
                        {
                            selectors.push((value, id));
                        }
                    }
                }
                NodeKind::Declaration { prop, .. } => {
                    if (prop.starts_with("$-") || prop.starts_with("$_"))
                        && !tree.is_inside_at_rule_named(id, "mixin")
                    {
                        variables.push((normalize(prop), id));
                    }
                }
                NodeKind::AtRule { name, params, .. } => {
                    if name == "function" && (params.starts_with('-') || params.starts_with('_')) {
                        let fn_name = params.split(['(', ' ']).next().unwrap_or(params).trim();
                        functions.retain(|(key, _)| key != &normalize(fn_name));
                        functions.push((normalize(fn_name), id));
                    } else if name == "mixin"
                        && (params.starts_with('-') || params.starts_with('_'))
                    {
                        let mixin_name = params.split(['(', ' ']).next().unwrap_or(params).trim();
                        mixins.push((normalize(mixin_name), id));
                    }
                }
                _ => {}
            }
        }

        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let value = if let NodeKind::Rule { selector, .. } = tree.nodes[id].kind {
                Some(selector)
            } else {
                tree.nodes[id].at_rule().map(|rule| rule.params)
            };
            if let Some(value) = value {
                for mat in MEMBER_RE.find_iter(value) {
                    let member = normalize(mat.as_str());
                    mixins.retain(|(key, node)| key != &member || *node == id);
                    if tree.nodes[id].is_at_rule() {
                        selectors.retain(|(key, node)| key != &member || *node == id);
                    }
                    variables.retain(|(key, node)| key != &member || *node == id);
                    functions.retain(|(key, node)| key != &member || *node == id);
                }
            }
        }
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let Some(decl) = tree.nodes[id].decl() else {
                continue;
            };
            for mat in MEMBER_RE.find_iter(decl.value) {
                let member = normalize(mat.as_str());
                variables.retain(|(key, node)| key != &member || *node == id);
                functions.retain(|(key, node)| key != &member || *node == id);
            }
        }

        for (member, id) in selectors
            .into_iter()
            .chain(variables)
            .chain(functions)
            .chain(mixins)
        {
            let label = if tree.nodes[id].is_declaration()
                && let Some(decl) = tree.nodes[id].decl()
            {
                decl.prop.to_string()
            } else {
                member
            };
            ctx.report(
                Self::NAME,
                tree.nodes[id].range,
                format!("Expected usage of private member \"{label}\" within the stylesheet"),
            );
        }
    }
}

fn normalize(value: &str) -> String {
    value.cow_replace('_', "-").into_owned()
}

crate::impl_rule_runner!(ScssNoUnusedPrivateMembers, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{ScssNoUnusedPrivateMembers, normalize};
    use crate::rules::CssRule;
    use crate::tester::{Tester, reject_messages, reject_start};

    const NAME: &str = "scss/no-unused-private-members";

    fn message(member: &str) -> String {
        format!("Expected usage of private member \"{member}\" within the stylesheet")
    }

    #[test]
    fn configuration_requires_true() {
        let on = json!(true);
        let off = json!(false);
        assert!(ScssNoUnusedPrivateMembers::from_configuration(Some(&on), None).is_some());
        assert!(ScssNoUnusedPrivateMembers::from_configuration(Some(&off), None).is_none());
        assert!(ScssNoUnusedPrivateMembers::from_configuration(None, None).is_none());
    }

    #[test]
    fn normalize_replaces_underscores_with_hyphens() {
        assert_eq!(normalize("$_a-b"), "$-a-b");
        assert_eq!(normalize("%_foo"), "%-foo");
        assert_eq!(normalize("-already-normalized"), "-already-normalized");
    }

    #[test]
    fn used_private_members_are_accepted() {
        let pass = [
            "@function _addNums($n1, $n2) {\n  @return calc($n1 + $n2);\n}\n.sidebar {\n  margin-left: _addNums(4, 6);\n}",
            "@mixin _reset-list($n1) {\n  margin: $n1;\n}\nnav ul {\n  @include _reset-list(2px);\n}",
            "@mixin -dash-mixin($n1) {\n  margin: $n1;\n}\nnav {\n  @include -dash-mixin(2px);\n}",
            "$_a: 5px;\n$-b: 2px;\n.b {\n  margin: $_a $-b;\n}",
            "%-toolbelt:hover {\n  color: red;\n}\n.a.%-b {\n  margin: 1px;\n}\n.action-buttons {\n  @extend %-toolbelt;\n  @extend %-b;\n}",
            "%_toolbelt {\n  color: red;\n}\n.a {\n  @extend %_toolbelt;\n}",
            "@import 'foo';\n@function _unused() {\n  @return 1;\n}\n%_unused {\n  color: red;\n}",
            "@mixin foo {\n  $_a-b: 1px;\n}\n@include foo;",
            "@function _is-small($x) {\n  @return $x < 10px;\n}\n@if _is-small(5px) {\n  .a {\n    color: red;\n  }\n}",
            "$_flag: true;\n@if $_flag {\n  .a {\n    color: red;\n  }\n}",
            "@function _inner() {\n  @return 1;\n}\n@mixin foo($x: _inner()) {\n  color: red;\n}",
            "$_gap: 4px;\n.a {\n  @include foo($_gap);\n}",
            "@function _dup() {\n  @return 1;\n}\n@function _dup() {\n  @return 2;\n}\n.a {\n  width: _dup();\n}",
            "$_total: $_a + 1;\n$-a: 2px;\n.b {\n  margin: $_total;\n}",
        ];
        Tester::new(NAME, json!(true), pass, [])
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn unused_functions_and_mixins_are_reported() {
        let fail = [
            reject_start(
                "@function _addNums($n1, $n2) {\n  @return calc($n1 + $n2);\n}\n@function _one($n1) {\n  @return $n1;\n}\n.sidebar {\n  margin-left: _addNums(4, 6);\n}",
                None,
                message("-one"),
                (4, 1),
            ),
            reject_start(
                "@mixin _reset-list {\n  margin: 0;\n}",
                None,
                message("-reset-list"),
                (1, 1),
            ),
            reject_start(
                "@function -dash-fn() {\n  @return 1;\n}",
                None,
                message("-dash-fn"),
                (1, 1),
            ),
            reject_start(
                "@mixin -dash-mixin {\n  color: red;\n}",
                None,
                message("-dash-mixin"),
                (1, 1),
            ),
        ];
        Tester::new(NAME, json!(true), [], fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn unused_variables_and_placeholders_are_reported() {
        let fail = [
            reject_start(
                "$-radius: 3px;\n\nrounded {\n  border-radius: 0px;\n}",
                None,
                message("$-radius"),
                (1, 1),
            ),
            reject_start("$_unused: 1px;", None, message("$_unused"), (1, 1)),
            reject_start(
                "%_toolbelt {\n  color: red;\n}",
                None,
                message("%-toolbelt"),
                (1, 1),
            ),
            reject_start(
                "%-toolbelt {\n  box-sizing: border-box;\n}\n%-toolbelt:hover {\n  color: red;\n}\n.b.%-toolbelt {\n  color: blue;\n}",
                None,
                message("%-toolbelt"),
                (1, 1),
            ),
            reject_start(
                "%-toolbelt:hover {\n  color: red;\n}\n.a.%-b {\n  margin: 1px;\n}\n.action-buttons {\n  @extend %-toolbelt;\n  color: blue;\n}",
                None,
                message("%-b"),
                (4, 1),
            ),
        ];
        Tester::new(NAME, json!(true), [], fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn reports_all_types_in_selector_variable_function_mixin_order() {
        let fail = [reject_messages(
            "%_unused {\n  color: red;\n}\n$_unused: 1px;\n@function _unused-fn() {\n  @return 1;\n}\n@mixin _unused-mixin {\n  color: red;\n}",
            None,
            vec![
                message("%-unused"),
                message("$_unused"),
                message("-unused-fn"),
                message("-unused-mixin"),
            ],
        )];
        Tester::new(NAME, json!(true), [], fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }
}
