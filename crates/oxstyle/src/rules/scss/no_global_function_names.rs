//! Disallows global Sass function names in favor of module-qualified ones
//! (`scss/no-global-function-names`).

use serde_json::Value;

use super::common::{function_calls, tree};
use crate::{context::LintContext, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Prefer module-qualified built-in Sass functions.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/no-global-function-names/README.md>
    ///
    /// ### What it does
    ///
    /// Disallows the use of global function names, as these global functions are now located
    /// inside built-in Sass modules. A full list of disallowed names (and their alternatives)
    /// is located
    /// [here](https://github.com/sass/sass/blob/main/accepted/module-system.md#built-in-modules-1).
    ///
    /// ### Why is this bad?
    ///
    /// Global Sass functions are deprecated in favor of module-qualified calls such as
    /// `color.adjust()`, and unqualified names can conflict with CSS functions.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// a {
    ///     background: adjust-color(#6b717f, $red: 15);
    /// }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// @use "sass:color";
    /// a {
    ///     background: color.adjust(#6b717f, $red: 15);
    /// }
    /// ```
    "scss/no-global-function-names", style;
    #[derive(Debug, Clone)]
    pub struct ScssNoGlobalFunctionNames;
}

impl CssRule for ScssNoGlobalFunctionNames {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        (primary?.as_bool() == Some(true)).then_some(Self)
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        let source = tree.source;
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let span = if let Some(decl) = tree.nodes[id].decl() {
                decl.value_span
            } else if let Some(rule) = tree.nodes[id].at_rule() {
                rule.params_span
            } else {
                continue;
            };
            for call in function_calls(source, span) {
                let clean = call.name.trim_start_matches("#{").trim();
                if clean.is_empty() {
                    continue;
                }
                if let Some(message) = error_message(clean) {
                    ctx.report(Self::NAME, tree.word_span(id, clean), message);
                }
            }
        }
    }
}

fn error_message(name: &str) -> Option<String> {
    let package = package_of(name)?;
    if let Some((old_rule, new_rule)) = rule_mapping(name) {
        return Some(format!(
            "Expected {package}.{new_rule} instead of {old_rule}"
        ));
    }
    if let Some(rename) = renamed(name) {
        return Some(format!("Expected {package}.{rename} instead of {name}"));
    }
    Some(format!("Expected {package}.{name} instead of {name}"))
}

fn package_of(name: &str) -> Option<&'static str> {
    Some(match name {
        "red" | "blue" | "green" | "mix" | "hue" | "saturation" | "lightness" | "complement"
        | "adjust-color" | "scale-color" | "change-color" | "ie-hex-str" | "lighten"
        | "adjust-hue" | "darken" | "desaturate" | "opacify" | "transparentize" => "color",
        "map-get" | "map-merge" | "map-remove" | "map-keys" | "map-values" | "map-has-key" => "map",
        "unquote" | "quote" | "str-length" | "str-insert" | "str-index" | "str-slice"
        | "to-upper-case" | "to-lower-case" | "unique-id" => "string",
        "percentage" | "ceil" | "floor" | "abs" | "random" | "unit" | "unitless" | "comparable" => {
            "math"
        }
        "length" | "nth" | "set-nth" | "join" | "append" | "zip" | "index" | "list-separator" => {
            "list"
        }
        "feature-exists"
        | "variable-exists"
        | "global-variable-exists"
        | "function-exists"
        | "mixin-exists"
        | "inspect"
        | "get-function"
        | "type-of"
        | "call"
        | "content-exists"
        | "keywords" => "meta",
        "selector-nest" | "selector-append" | "selector-replace" | "selector-unify"
        | "is-superselector" | "simple-selectors" | "selector-parse" | "selector-extend" => {
            "selector"
        }
        _ => return None,
    })
}

fn renamed(name: &str) -> Option<&'static str> {
    Some(match name {
        "adjust-color" => "adjust",
        "scale-color" => "scale",
        "change-color" => "change",
        "map-get" => "get",
        "map-merge" => "merge",
        "map-remove" => "remove",
        "map-keys" => "keys",
        "map-values" => "values",
        "map-has-key" => "has-key",
        "str-length" => "length",
        "str-insert" => "insert",
        "str-index" => "index",
        "str-slice" => "slice",
        "unitless" => "is-unitless",
        "comparable" => "compatible",
        "list-separator" => "separator",
        "selector-nest" => "nest",
        "selector-append" => "append",
        "selector-replace" => "replace",
        "selector-unify" => "unify",
        "selector-parse" => "parse",
        "selector-extend" => "extend",
        "lighten" | "adjust-hue" | "darken" | "desaturate" | "opacify" | "saturate"
        | "transparentize" => "adjust",
        _ => return None,
    })
}

fn rule_mapping(name: &str) -> Option<(&'static str, &'static str)> {
    Some(match name {
        "lighten" => (
            "lighten($color, $amount)",
            "adjust($color, $lightness: $amount)",
        ),
        "adjust-hue" => (
            "adjust-hue($color, $amount)",
            "adjust($color, $hue: $amount)",
        ),
        "darken" => (
            "darken($color, $amount)",
            "adjust($color, $lightness: -$amount)",
        ),
        "desaturate" => (
            "desaturate($color, $amount)",
            "adjust($color, $saturation: -$amount)",
        ),
        "opacify" => (
            "opacify($color, $amount)",
            "adjust($color, $alpha: -$amount)",
        ),
        "saturate" => (
            "saturate($color, $amount)",
            "adjust($color, $saturation: $amount)",
        ),
        "transparentize" => (
            "transparentize($color, $amount)",
            "adjust($color, $alpha: -$amount)",
        ),
        _ => return None,
    })
}

crate::impl_rule_runner!(ScssNoGlobalFunctionNames, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{ScssNoGlobalFunctionNames, error_message, package_of, renamed, rule_mapping};
    use crate::rules::CssRule;
    use crate::tester::{Tester, reject, reject_messages};

    const NAME: &str = "scss/no-global-function-names";

    #[test]
    fn configuration_requires_true() {
        let on = json!(true);
        let off = json!(false);
        assert!(ScssNoGlobalFunctionNames::from_configuration(Some(&on), None).is_some());
        assert!(ScssNoGlobalFunctionNames::from_configuration(Some(&off), None).is_none());
        assert!(ScssNoGlobalFunctionNames::from_configuration(None, None).is_none());
    }

    #[test]
    fn error_messages_cover_packages_renames_and_rule_mappings() {
        let generic = [
            ("red", "Expected color.red instead of red"),
            ("mix", "Expected color.mix instead of mix"),
            ("map-get", "Expected map.get instead of map-get"),
            ("map-merge", "Expected map.merge instead of map-merge"),
            ("map-remove", "Expected map.remove instead of map-remove"),
            ("map-keys", "Expected map.keys instead of map-keys"),
            ("map-values", "Expected map.values instead of map-values"),
            ("map-has-key", "Expected map.has-key instead of map-has-key"),
            (
                "adjust-color",
                "Expected color.adjust instead of adjust-color",
            ),
            ("scale-color", "Expected color.scale instead of scale-color"),
            (
                "change-color",
                "Expected color.change instead of change-color",
            ),
            ("quote", "Expected string.quote instead of quote"),
            ("unquote", "Expected string.unquote instead of unquote"),
            ("str-length", "Expected string.length instead of str-length"),
            (
                "percentage",
                "Expected math.percentage instead of percentage",
            ),
            ("unitless", "Expected math.is-unitless instead of unitless"),
            (
                "comparable",
                "Expected math.compatible instead of comparable",
            ),
            ("length", "Expected list.length instead of length"),
            (
                "list-separator",
                "Expected list.separator instead of list-separator",
            ),
            ("inspect", "Expected meta.inspect instead of inspect"),
            (
                "selector-nest",
                "Expected selector.nest instead of selector-nest",
            ),
            (
                "selector-append",
                "Expected selector.append instead of selector-append",
            ),
            (
                "selector-replace",
                "Expected selector.replace instead of selector-replace",
            ),
            (
                "selector-unify",
                "Expected selector.unify instead of selector-unify",
            ),
            (
                "selector-parse",
                "Expected selector.parse instead of selector-parse",
            ),
            (
                "selector-extend",
                "Expected selector.extend instead of selector-extend",
            ),
            (
                "lighten",
                "Expected color.adjust($color, $lightness: $amount) instead of lighten($color, $amount)",
            ),
            (
                "adjust-hue",
                "Expected color.adjust($color, $hue: $amount) instead of adjust-hue($color, $amount)",
            ),
            (
                "darken",
                "Expected color.adjust($color, $lightness: -$amount) instead of darken($color, $amount)",
            ),
            (
                "desaturate",
                "Expected color.adjust($color, $saturation: -$amount) instead of desaturate($color, $amount)",
            ),
            (
                "opacify",
                "Expected color.adjust($color, $alpha: -$amount) instead of opacify($color, $amount)",
            ),
            (
                "transparentize",
                "Expected color.adjust($color, $alpha: -$amount) instead of transparentize($color, $amount)",
            ),
        ];
        for (name, expected) in generic {
            assert_eq!(error_message(name).as_deref(), Some(expected), "{name}");
        }

        for name in [
            "rgb",
            "rgba",
            "hsla",
            "hsa",
            "min",
            "max",
            "invert",
            "alpha",
            "round",
            "var",
            "saturate",
            "color.red",
            "map.get",
            "foo",
            "",
        ] {
            assert_eq!(error_message(name), None, "{name}");
        }
        assert_eq!(package_of("red"), Some("color"));
        assert_eq!(package_of("saturate"), None);
        assert_eq!(renamed("map-get"), Some("get"));
        assert_eq!(renamed("saturate"), Some("adjust"));
        assert_eq!(renamed("red"), None);
        assert_eq!(
            rule_mapping("saturate"),
            Some((
                "saturate($color, $amount)",
                "adjust($color, $saturation: $amount)"
            ))
        );
        assert_eq!(rule_mapping("red"), None);
    }

    #[test]
    fn allowed_functions_are_accepted() {
        let pass = [
            "a {\n  background: rgb(27, 224, 63);\n}",
            "a {\n  background: rgba(27, 224, 63, 0);\n}",
            "a {\n  background: hsla(27, 224, 63, 0);\n}",
            "a {\n  background: hsa(27, 224, 63);\n}",
            "a {\n  min-width: min(30vw, 300px);\n}",
            "a {\n  min-width: max(30vw, 300px);\n}",
            "a {\n  filter: invert(1);\n}",
            "a {\n  filter: saturate(140%);\n}",
            "a {\n  filter: alpha(opacity=50);\n}",
            "@use \"sass:color\";\na {\n  background: color.red(#6b717f);\n}",
            "@use \"sass:map\";\na {\n  b: map.get((), 1);\n}",
            "@use \"sass:meta\";\n@function is-number($value) {\n  @return meta.type-of($value) == 'number';\n}",
            "a {\n  margin: round(to-zero, -105px, 10px);\n}",
            "a {\n  content: \"red(1)\";\n}",
            "a {\n  /* red(1) */\n  width: var(--red);\n}",
        ];
        Tester::new(NAME, json!(true), pass, [])
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn global_functions_in_declarations_and_at_rules_are_reported() {
        let fail = [
            reject(
                "a {\n  background: red(#6b717f);\n}",
                None,
                "Expected color.red instead of red",
                (2, 15, 2, 18),
            ),
            reject_messages(
                "a {\n  background: adjust-color(#6b717f, $red: 15);\n}",
                None,
                vec!["Expected color.adjust instead of adjust-color".to_string()],
            ),
            reject_messages(
                "a {\n  background: map-get($m, red(#fff));\n}",
                None,
                vec![
                    "Expected map.get instead of map-get".to_string(),
                    "Expected color.red instead of red".to_string(),
                ],
            ),
            reject_messages(
                "@debug map-get($m, \"a\");",
                None,
                vec!["Expected map.get instead of map-get".to_string()],
            ),
            reject_messages(
                "@if type-of($x) == 'number' {\n  .a {\n    color: red;\n  }\n}",
                None,
                vec!["Expected meta.type-of instead of type-of".to_string()],
            ),
            reject_messages(
                "a {\n  background: lighten(#6b717f, 10%);\n}",
                None,
                vec![
                    "Expected color.adjust($color, $lightness: $amount) instead of lighten($color, $amount)"
                        .to_string(),
                ],
            ),
            reject_messages(
                "a {\n  width: str-length(\"a\");\n}",
                None,
                vec!["Expected string.length instead of str-length".to_string()],
            ),
        ];
        Tester::new(NAME, json!(true), [], fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }
}
