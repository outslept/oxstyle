//! Controls nested properties (`scss/declaration-nested-properties`).

use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

use super::common::{NodeKind, parse_nested_prop_name, tree};
use crate::{context::LintContext, rules::CssRule, utils::secondary_has_flag};

crate::define_oxstyle_rule! {
    /// Require or disallow nested property syntax.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/declaration-nested-properties/README.md>
    ///
    /// ### What it does
    ///
    /// Require or disallow properties with `-` in their names to be in a form of a nested
    /// group.
    ///
    /// ### Why is this bad?
    ///
    /// Nested property groups make related longhand declarations easier to scan and avoid
    /// repeating the namespace prefix.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// a {
    ///   margin-left: 10px;
    /// }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// a {
    ///   margin: {
    ///     left: 10px;
    ///   }
    /// }
    /// ```
    "scss/declaration-nested-properties", style;
    #[derive(Debug, Clone)]
    pub struct ScssDeclarationNestedProperties {
        always: bool,
        except_only_of_namespace: bool,
    }
}

impl CssRule for ScssDeclarationNestedProperties {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        let always = match primary?.as_str()? {
            "always" => true,
            "never" => false,
            _ => return None,
        };
        Some(Self {
            always,
            except_only_of_namespace: secondary_has_flag(
                secondary.and_then(Value::as_object),
                "except",
                "only-of-namespace",
            ),
        })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        if !self.always {
            for (id, _) in tree.nodes.iter().enumerate().skip(1) {
                match tree.nodes[id].kind {
                    NodeKind::Rule { selector, .. } => {
                        if let Some(name) = parse_nested_prop_name(selector) {
                            ctx.report(
                                Self::NAME,
                                tree.word_span(id, &name),
                                format!("Unexpected nested property \"{name}\""),
                            );
                        }
                    }
                    NodeKind::Declaration { prop, .. } if tree.nodes[id].open_brace.is_some() => {
                        ctx.report(
                            Self::NAME,
                            tree.nodes[id]
                                .decl()
                                .map_or(tree.nodes[id].range, |decl| decl.prop_span),
                            format!("Unexpected nested property \"{prop}\""),
                        );
                    }
                    _ => {}
                }
            }
            return;
        }
        static NAMESPACE_RE: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"(?i)^([a-z\d]+)-").expect("valid regex"));
        for container in 1..tree.nodes.len() {
            if !tree.nodes[container].is_rule() && !tree.nodes[container].is_at_rule() {
                continue;
            }
            let mut candidates: Vec<(String, Vec<(usize, bool)>)> = Vec::new();
            for &child_id in &tree.nodes[container].children {
                match tree.nodes[child_id].kind {
                    NodeKind::Declaration { prop, .. } => {
                        if tree.nodes[child_id].open_brace.is_some() {
                            push_candidate(&mut candidates, prop.to_string(), child_id, true);
                        } else if super::common::is_standard_syntax_property_scss(prop)
                            && let Some(caps) = NAMESPACE_RE.captures(prop)
                            && let Some(namespace) = caps.get(1)
                        {
                            push_candidate(
                                &mut candidates,
                                namespace.as_str().to_string(),
                                child_id,
                                false,
                            );
                        }
                    }
                    NodeKind::Rule { selector, .. } => {
                        if let Some(name) = parse_nested_prop_name(selector) {
                            push_candidate(&mut candidates, name, child_id, true);
                        }
                    }
                    _ => {}
                }
            }
            for (namespace, list) in candidates {
                let has_multiple = list.len() > 1;
                for (child_id, nested) in list {
                    if nested {
                        if !self.except_only_of_namespace
                            || tree.nodes[child_id].children.len() != 1
                        {
                            continue;
                        }
                        ctx.report(
                            Self::NAME,
                            tree.word_span(child_id, &namespace),
                            format!("Unexpected nested property \"{namespace}\""),
                        );
                    } else {
                        if self.except_only_of_namespace && !has_multiple {
                            continue;
                        }
                        let Some(prop) = tree.nodes[child_id].decl().map(|decl| decl.prop) else {
                            continue;
                        };
                        ctx.report(
                            Self::NAME,
                            tree.nodes[child_id]
                                .decl()
                                .map_or(tree.nodes[child_id].range, |decl| decl.prop_span),
                            format!("Expected property \"{prop}\" to be in a nested form"),
                        );
                    }
                }
            }
        }
    }
}

fn push_candidate(
    candidates: &mut Vec<(String, Vec<(usize, bool)>)>,
    namespace: String,
    child_id: usize,
    nested: bool,
) {
    if let Some((_, list)) = candidates.iter_mut().find(|(name, _)| *name == namespace) {
        list.push((child_id, nested));
        return;
    }
    candidates.push((namespace, vec![(child_id, nested)]));
}

crate::impl_rule_runner!(ScssDeclarationNestedProperties, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::tester::{Tester, reject_start, reject_warnings};

    const NAME: &str = "scss/declaration-nested-properties";

    #[test]
    fn always_requires_namespaced_properties_to_be_nested() {
        let pass = [
            ".funky { background: no-repeat; margin: 1px; }",
            ".funky { -webkit-box-sizing: border-box; -webkit-box-shadow: 1px 0 0 red; }",
            "a { font: { size: 10px; weight: 400; } }",
            "a { background: { color: red; }; }",
            "a { background: red { color: red; } }",
            "a { background: red { color: red; } background: blue { color: blue; } }",
        ];
        let fail = [
            reject_warnings(
                "a {\n  background-color: red;\n  background-repeat: no-repeat;\n}",
                None,
                vec![
                    (
                        "Expected property \"background-color\" to be in a nested form",
                        (2, 3, 2, 19),
                    ),
                    (
                        "Expected property \"background-repeat\" to be in a nested form",
                        (3, 3, 3, 20),
                    ),
                ],
            ),
            reject_start(
                "a {\n  background: red {\n    color: red;\n  }\n  background-position: center;\n}",
                None,
                "Expected property \"background-position\" to be in a nested form",
                (5, 3),
            ),
        ];
        Tester::new(NAME, json!("always"), pass, fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn always_except_only_of_namespace_reverses_single_members() {
        let pass = [
            "a { position: absolute; background-color: red; }",
            "a { background: red { origin: padding-box; repeat: no-repeat; } }",
            "a { background: red { origin: padding-box; repeat: no-repeat; } }",
        ];
        let fail = [
            reject_warnings(
                "a {\n  background-color: red;\n  background-repeat: no-repeat;\n}",
                None,
                vec![
                    (
                        "Expected property \"background-color\" to be in a nested form",
                        (2, 3, 2, 19),
                    ),
                    (
                        "Expected property \"background-repeat\" to be in a nested form",
                        (3, 3, 3, 20),
                    ),
                ],
            ),
            reject_start(
                "a {\n  background: red {\n    origin: padding-box;\n  }\n}",
                None,
                "Unexpected nested property \"background\"",
                (2, 3),
            ),
            reject_warnings(
                "a {\n  background: {\n    origin: padding-box;\n  }\n  background: {\n    color: red;\n  }\n}",
                None,
                vec![
                    ("Unexpected nested property \"background\"", (2, 3, 2, 13)),
                    ("Unexpected nested property \"background\"", (5, 3, 5, 13)),
                ],
            ),
            reject_start(
                "a {\n  background: red {\n    origin: padding-box;\n    repeat: repeat-x;\n  }\n  background-position: center;\n}",
                None,
                "Expected property \"background-position\" to be in a nested form",
                (6, 3),
            ),
        ];
        Tester::new(
            NAME,
            json!(["always", { "except": "only-of-namespace" }]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }

    #[test]
    fn never_rejects_nested_property_syntax() {
        let pass = [
            "a { background: red; }",
            "a { background-color: red; background-repeat: no-repeat; }",
            "a { background:red { repeat: no-repeat; color: blue; } }",
            ".class { &:not(.other-class) { } }",
        ];
        let fail = [
            reject_start(
                "a {\n  background: red {\n    repeat: no-repeat;\n  }\n}",
                None,
                "Unexpected nested property \"background\"",
                (2, 3),
            ),
            reject_start(
                "a {\n  background: {\n    repeat: no-repeat;\n  }\n}",
                None,
                "Unexpected nested property \"background\"",
                (2, 3),
            ),
            reject_start(
                "a {\n  b {\n    @media (color) {\n      background: {\n        repeat: no-repeat;\n      }\n    }\n  }\n}",
                None,
                "Unexpected nested property \"background\"",
                (4, 7),
            ),
            reject_start(
                "a {\n  -webkit: {\n    box-sizing: border-box;\n  }\n}",
                None,
                "Unexpected nested property \"-webkit\"",
                (2, 3),
            ),
        ];
        Tester::new(NAME, json!("never"), pass, fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }
}
