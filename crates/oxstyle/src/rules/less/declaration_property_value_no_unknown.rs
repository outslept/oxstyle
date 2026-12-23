//! Disallows unknown property values in Less (`less/declaration-property-value-no-unknown`).

use serde_json::Value;

use crate::{
    context::LintContext,
    lint::semantic::{AstKind, AstNode},
    rules::{
        CssRule,
        standard::declaration_property_value_no_unknown::{
            DeclarationPropertyValueNoUnknown, FileState, hidden_declaration,
        },
    },
    utils::ident_span,
};

crate::define_oxstyle_rule! {
    /// Disallow unknown values for properties within declarations.
    ///
    /// Reference: <https://github.com/stylelint-less/stylelint-less/blob/main/packages/stylelint-less/src/rules/declaration-property-value-no-unknown/README.md>
    ///
    /// ### What it does
    ///
    /// This rule considers values for properties defined within the CSS specifications to be
    /// known. You can use the `propertiesSyntax` and `typesSyntax` secondary options to extend
    /// the syntax.
    ///
    /// ### Why is this bad?
    ///
    /// A value that does not match the property grammar is ignored by browsers; catching it at
    /// lint time avoids silent breakage.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```less
    /// a {
    ///   top: red;
    /// }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```less
    /// a {
    ///   top: 0;
    /// }
    /// ```
    "less/declaration-property-value-no-unknown", correctness;
    #[derive(Debug, Clone)]
    pub struct LessDeclarationPropertyValueNoUnknown {
        inner: DeclarationPropertyValueNoUnknown,
    }
}

impl CssRule for LessDeclarationPropertyValueNoUnknown {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        if primary?.as_bool() != Some(true) {
            return None;
        }
        let secondary = secondary.and_then(Value::as_object);
        Some(Self {
            inner: DeclarationPropertyValueNoUnknown::from_config_for(secondary, Self::NAME, true),
        })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let references = ctx.reference_roots();
        let path = ctx.path();
        let mut state = FileState::new(references, path, ctx.source);
        let nodes = ctx.nodes();
        for node in nodes.iter() {
            let AstKind::Declaration(decl) = node.kind() else {
                continue;
            };
            if hidden_declaration(node) {
                continue;
            }
            self.check_node(node, decl, &mut state, ctx);
        }
    }
}

impl LessDeclarationPropertyValueNoUnknown {
    fn check_node<'a>(
        &self,
        node: &AstNode<'_>,
        decl: &'a oxc_css_parser::ast::Declaration<'a>,
        state: &mut FileState<'_>,
        ctx: &mut LintContext<'a>,
    ) {
        if !ctx.is_standard_declaration(decl) {
            return;
        }
        let prop = ctx.slice(ident_span(&decl.name)).trim();
        if prop.starts_with('@') {
            return;
        }
        let value = ctx
            .source
            .get(decl.colon_span.end as usize..decl.span.end as usize)
            .unwrap_or("");
        if value.contains("@{") || value.contains('@') {
            return;
        }
        self.inner.check_declaration_for(node, decl, state, ctx);
    }
}

crate::impl_rule_runner!(LessDeclarationPropertyValueNoUnknown, run_once);

#[cfg(test)]
mod tests {
    use crate::tester::{Tester, reject, reject_message};
    use serde_json::json;

    const NAME: &str = "less/declaration-property-value-no-unknown";

    #[test]
    fn known_and_unknown_values_are_classified() {
        let pass = [
            "a { top: 0; }",
            "a { top: 10px; }",
            "a { color: red; }",
            "a { color: #fff; }",
            "a { color: rgb(255, 255, 255); }",
            "a { top: var(--foo); }",
            "@spacer-4: 1rem;\na { padding: 0 @spacer-4; }",
            "@blue: #0000ff;\na { border: 1px solid @blue; }",
            "@spacer-3: 0.75rem;\na { transform: translate(-@spacer-3, 0); }",
            "@spacer-3: 0.75rem;\na { width: calc(100% + @spacer-3); }",
            "@var: value;\na { content: ~\"@{var}\"; }",
            "@property --custom { syntax: \"<color>\"; inherits: false; }\na { --custom: red; }",
            "a { display: flex; }",
            "a { position: relative; }",
            "a { margin: 10px 20px; }",
            "a { font-family: \"Helvetica Neue\", Arial, sans-serif; }",
            "a { margin-top: @foo-bar; }",
            "a { width: calc(100% * 2); }",
        ];
        let fail = [
            reject(
                "a { top: red; }",
                None,
                "Unexpected unknown value \"red\" for property \"top\"",
                (1, 10, 1, 13),
            ),
            reject(
                "a { top: unknown; }",
                None,
                "Unexpected unknown value \"unknown\" for property \"top\"",
                (1, 10, 1, 17),
            ),
            reject_message(
                "a { display: shininess; }",
                None,
                "Unexpected unknown value \"shininess\" for property \"display\"",
            ),
            reject_message(
                "a { position: center; }",
                None,
                "Unexpected unknown value \"center\" for property \"position\"",
            ),
            reject_message(
                "a { color: 1; }",
                None,
                "Unexpected unknown value \"1\" for property \"color\"",
            ),
        ];
        Tester::new(NAME, json!([true]), pass, fail)
            .with_custom_syntax("postcss-less")
            .test();
    }

    #[test]
    fn secondary_options_and_primary_option_are_honoured() {
        Tester::new(NAME, json!(false), ["a { top: red; }"], [])
            .with_custom_syntax("postcss-less")
            .test();
        Tester::new(
            NAME,
            json!([
                true,
                {
                    "ignoreProperties": {
                        "top": ["unknown"],
                        "/^margin-/": "/^@/",
                        "padding": "/.+/",
                        "/.+/": "--unknown-value"
                    }
                }
            ]),
            [
                "a { top: unknown; }",
                "a { margin-top: @foo-bar; }",
                "a { padding: invalid; }",
                "a { width: --unknown-value; }",
            ],
            [],
        )
        .with_custom_syntax("postcss-less")
        .test();
        Tester::new(
            NAME,
            json!([true, { "propertiesSyntax": { "size": "<length-percentage>" } }]),
            ["a { size: 0; }", "a { size: 10px; }", "a { size: 50%; }"],
            [reject_message(
                "a { size: red; }",
                None,
                "Unexpected unknown value \"red\" for property \"size\"",
            )],
        )
        .with_custom_syntax("postcss-less")
        .test();
        Tester::new(
            NAME,
            json!([
                true,
                {
                    "propertiesSyntax": { "top": "| <--foo()>" },
                    "typesSyntax": { "--foo()": "--foo( <length-percentage> )" }
                }
            ]),
            [
                "a { top: --foo(0); }",
                "a { top: --foo(10px); }",
                "a { top: 0; }",
            ],
            [reject_message(
                "a { top: --foo(red); }",
                None,
                "Unexpected unknown value \"red\" for property \"top\"",
            )],
        )
        .with_custom_syntax("postcss-less")
        .test();
    }
}
