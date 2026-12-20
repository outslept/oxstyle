//! Specifies lowercase or uppercase for properties (`@stylistic/property-case`).
//!
//! # Checked constructs
//!
//! 1. Property names of declarations, including those nested in `@media` and other
//!    standard at-rules.
//! 2. Ignored: custom properties (`--foo`), SCSS variables (`$foo`) and interpolated
//!    names (`#{$foo}`), Less variable/interpolated properties (`@foo`, `@{foo}`,
//!    `+foo`, `+_foo`), and declarations whose enclosing selector matches
//!    `ignoreSelectors` (names and `/regex/` patterns).
//! 3. SCSS nested-property roots (`font: { size: ... }`) parse as declarations with a
//!    block here; postcss-scss builds a rule for them and the rule leaves them alone.
//! 4. Fixes recase ASCII letters only; non-ASCII code points stay unchanged, matching
//!    the upstream fix expectations.

use cow_utils::CowUtils;

use serde_json::Value;

use super::common::{NodeKind, report_charset_warning, tree};
use crate::{
    context::LintContext,
    diagnostic::Fix,
    rules::CssRule,
    utils::{
        OptionMatcher, has_interpolation, is_custom_property, is_scss_variable, options_matches,
        parse_option_matchers,
    },
};

crate::define_oxstyle_rule! {
    /// Specify lowercase or uppercase for properties.
    ///
    /// Primary option: `"lower"` or `"upper"`. Secondary option: `ignoreSelectors`
    /// accepts selector names and `/regex/` patterns whose declarations are ignored.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/property-case/README.md>
    ///
    /// ### What it does
    ///
    /// Enforces the configured case for declaration property names. Custom properties,
    /// preprocessor variables and interpolated names are left alone.
    ///
    /// ### Why is this bad?
    ///
    /// Mixed property casing makes stylesheets inconsistent. This rule enforces one
    /// convention.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for `"lower"`:
    ///
    /// ```css
    /// a { Display: block; }
    /// ```
    ///
    /// Examples of **correct** code for `"lower"`:
    ///
    /// ```css
    /// a { display: block; }
    /// ```
    "@stylistic/property-case", style, fix = fix;
    #[derive(Debug, Clone)]
    pub struct StylisticPropertyCase {
        /// `true` for `"upper"`, `false` for `"lower"`.
        upper: bool,
        /// Matchers from `ignoreSelectors`; a matching parent rule skips its declarations.
        ignore_selectors: Vec<OptionMatcher>,
    }
}

impl CssRule for StylisticPropertyCase {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        let upper = match primary?.as_str()? {
            "lower" => false,
            "upper" => true,
            _ => return None,
        };
        let mut ignore_selectors = Vec::new();
        if let Some(secondary) = secondary {
            let obj = secondary.as_object()?;
            if !obj.is_empty() {
                if obj.keys().any(|k| k != "ignoreSelectors") {
                    return None;
                }
                ignore_selectors = parse_option_matchers(Some(obj), "ignoreSelectors");
            }
        }
        Some(Self {
            upper,
            ignore_selectors,
        })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        report_charset_warning(ctx, Self::NAME);
        let tree = tree(ctx);
        for id in 1..tree.nodes.len() {
            let NodeKind::Declaration {
                prop, prop_span, ..
            } = tree.nodes[id].kind
            else {
                continue;
            };
            // A nested property root (`font: { size: ... }`) parses as a
            // declaration carrying a block in the SCSS tree; postcss-scss
            // builds a rule for it and the rule never checks it as a property.
            if tree.nodes[id].open_brace.is_some() {
                continue;
            }
            // isStandardSyntaxProperty (core) / isStandardLessProperty (less):
            // variables, interpolations and custom properties are not checked.
            if is_scss_variable(prop) || has_interpolation(prop) {
                continue;
            }
            if ctx.syntax == oxc_css_parser::Syntax::Less
                && (prop.starts_with('@') || prop.ends_with('+') || prop.ends_with("+_"))
            {
                continue;
            }
            if is_custom_property(prop) {
                continue;
            }
            if let Some(parent) = tree.parent(id)
                && let NodeKind::Rule { selector, .. } = tree.nodes[parent].kind
                && !selector.is_empty()
                && options_matches(&self.ignore_selectors, selector)
            {
                continue;
            }
            let expected = if self.upper {
                prop.cow_to_ascii_uppercase()
            } else {
                prop.cow_to_ascii_lowercase()
            };
            if prop == expected {
                continue;
            }
            ctx.report_with_fix(
                Self::NAME,
                prop_span,
                format!("Expected \"{prop}\" to be \"{expected}\""),
                Fix::single(prop_span, expected),
            );
        }
    }
}

crate::impl_rule_runner!(StylisticPropertyCase, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::tester::{Tester, reject};

    #[test]
    fn stylelint_css_lower() {
        let pass = vec![
            "a { }",
            "a { display: block; }",
            "a { border-radius: 8px; }",
            "a:hover { display: block; }",
            "a:focus { display: block; }",
            "a:other { display: block; }",
            "a::before { display: block; }",
            "a::other { display: block; }",
            ":root { --custom-property-set: {} }",
            ":root { --custom-property-name: red; }",
            ":root { --custom-PropertyName: red; }",
            "a { -webkit-animation-duration: 3s; }",
            "@media screen and (orientation: landscape) { width: 500px; }",
            "a { property: value; }",
            "a { fİ: 1px; }",
        ];
        let fail = vec![
            reject(
                "a { Display: block; }",
                Some("a { display: block; }"),
                "Expected \"Display\" to be \"display\" (@stylistic/property-case)",
                (1, 5, 1, 12),
            ),
            reject(
                "a { DisplaY: block; }",
                Some("a { display: block; }"),
                "Expected \"DisplaY\" to be \"display\" (@stylistic/property-case)",
                (1, 5, 1, 12),
            ),
            reject(
                "a { DISPLAY: block; }",
                Some("a { display: block; }"),
                "Expected \"DISPLAY\" to be \"display\" (@stylistic/property-case)",
                (1, 5, 1, 12),
            ),
            reject(
                "a { border-Radius: block; }",
                Some("a { border-radius: block; }"),
                "Expected \"border-Radius\" to be \"border-radius\" (@stylistic/property-case)",
                (1, 5, 1, 18),
            ),
            reject(
                "a { border-RADIUS: block; }",
                Some("a { border-radius: block; }"),
                "Expected \"border-RADIUS\" to be \"border-radius\" (@stylistic/property-case)",
                (1, 5, 1, 18),
            ),
            reject(
                "a { BORDER-radius: block; }",
                Some("a { border-radius: block; }"),
                "Expected \"BORDER-radius\" to be \"border-radius\" (@stylistic/property-case)",
                (1, 5, 1, 18),
            ),
            reject(
                "a { BORDER-RADIUS: block; }",
                Some("a { border-radius: block; }"),
                "Expected \"BORDER-RADIUS\" to be \"border-radius\" (@stylistic/property-case)",
                (1, 5, 1, 18),
            ),
            reject(
                "a { -WEBKIT-animation-duration: 3s; }",
                Some("a { -webkit-animation-duration: 3s; }"),
                "Expected \"-WEBKIT-animation-duration\" to be \"-webkit-animation-duration\" (@stylistic/property-case)",
                (1, 5, 1, 31),
            ),
            reject(
                "a { -webkit-Animation-duration: 3s; }",
                Some("a { -webkit-animation-duration: 3s; }"),
                "Expected \"-webkit-Animation-duration\" to be \"-webkit-animation-duration\" (@stylistic/property-case)",
                (1, 5, 1, 31),
            ),
            reject(
                "a:hover { Display: block; }",
                Some("a:hover { display: block; }"),
                "Expected \"Display\" to be \"display\" (@stylistic/property-case)",
                (1, 11, 1, 18),
            ),
            reject(
                "a:focus { Display: block; }",
                Some("a:focus { display: block; }"),
                "Expected \"Display\" to be \"display\" (@stylistic/property-case)",
                (1, 11, 1, 18),
            ),
            reject(
                "a:other { Display: block; }",
                Some("a:other { display: block; }"),
                "Expected \"Display\" to be \"display\" (@stylistic/property-case)",
                (1, 11, 1, 18),
            ),
            reject(
                "a::before { Display: block; }",
                Some("a::before { display: block; }"),
                "Expected \"Display\" to be \"display\" (@stylistic/property-case)",
                (1, 13, 1, 20),
            ),
            reject(
                "a::other { Display: block; }",
                Some("a::other { display: block; }"),
                "Expected \"Display\" to be \"display\" (@stylistic/property-case)",
                (1, 12, 1, 19),
            ),
            reject(
                "@media screen and (orientation: landscape) { Width: 500px; }",
                Some("@media screen and (orientation: landscape) { width: 500px; }"),
                "Expected \"Width\" to be \"width\" (@stylistic/property-case)",
                (1, 46, 1, 51),
            ),
            reject(
                "a { Property: value; }",
                Some("a { property: value; }"),
                "Expected \"Property\" to be \"property\" (@stylistic/property-case)",
                (1, 5, 1, 13),
            ),
            reject(
                "a { Fİ: 1px; }",
                Some("a { fİ: 1px; }"),
                "Expected \"Fİ\" to be \"fİ\" (@stylistic/property-case)",
                (1, 5, 1, 7),
            ),
        ];
        Tester::new("@stylistic/property-case", json!(["lower"]), pass, fail)
            .with_fix(true)
            .test();
    }
    #[test]
    fn stylelint_css_upper() {
        let pass = vec![
            "a { }",
            "a { DISPLAY: block; }",
            "a { BORDER-RADIUS: 8px; }",
            "a:hover { DISPLAY: block; }",
            "a:focus { DISPLAY: block; }",
            "a:other { DISPLAY: block; }",
            "a::before { DISPLAY: block; }",
            "a::other { DISPLAY: block; }",
            ":root { --custom-property-set: {} }",
            ":root { --custom-property-name: red; }",
            ":root { --custom-PropertyName: red; }",
            "a { -WEBKIT-ANIMATION-DURATION: 3s; }",
            "@media screen and (orientation: landscape) { WIDTH: 500px; }",
            "a { PROPERTY: value; }",
            "a { Fß: 1px; }",
        ];
        let fail = vec![
            reject(
                "a { Display: block; }",
                Some("a { DISPLAY: block; }"),
                "Expected \"Display\" to be \"DISPLAY\" (@stylistic/property-case)",
                (1, 5, 1, 12),
            ),
            reject(
                "a { DisplaY: block; }",
                Some("a { DISPLAY: block; }"),
                "Expected \"DisplaY\" to be \"DISPLAY\" (@stylistic/property-case)",
                (1, 5, 1, 12),
            ),
            reject(
                "a { display: block; }",
                Some("a { DISPLAY: block; }"),
                "Expected \"display\" to be \"DISPLAY\" (@stylistic/property-case)",
                (1, 5, 1, 12),
            ),
            reject(
                "a { border-Radius: block; }",
                Some("a { BORDER-RADIUS: block; }"),
                "Expected \"border-Radius\" to be \"BORDER-RADIUS\" (@stylistic/property-case)",
                (1, 5, 1, 18),
            ),
            reject(
                "a { border-RADIUS: block; }",
                Some("a { BORDER-RADIUS: block; }"),
                "Expected \"border-RADIUS\" to be \"BORDER-RADIUS\" (@stylistic/property-case)",
                (1, 5, 1, 18),
            ),
            reject(
                "a { BORDER-radius: block; }",
                Some("a { BORDER-RADIUS: block; }"),
                "Expected \"BORDER-radius\" to be \"BORDER-RADIUS\" (@stylistic/property-case)",
                (1, 5, 1, 18),
            ),
            reject(
                "a { border-radius: block; }",
                Some("a { BORDER-RADIUS: block; }"),
                "Expected \"border-radius\" to be \"BORDER-RADIUS\" (@stylistic/property-case)",
                (1, 5, 1, 18),
            ),
            reject(
                "a { -WEBKIT-animation-duration: 3s; }",
                Some("a { -WEBKIT-ANIMATION-DURATION: 3s; }"),
                "Expected \"-WEBKIT-animation-duration\" to be \"-WEBKIT-ANIMATION-DURATION\" (@stylistic/property-case)",
                (1, 5, 1, 31),
            ),
            reject(
                "a { -webkit-Animation-duration: 3s; }",
                Some("a { -WEBKIT-ANIMATION-DURATION: 3s; }"),
                "Expected \"-webkit-Animation-duration\" to be \"-WEBKIT-ANIMATION-DURATION\" (@stylistic/property-case)",
                (1, 5, 1, 31),
            ),
            reject(
                "a:hover { Display: block; }",
                Some("a:hover { DISPLAY: block; }"),
                "Expected \"Display\" to be \"DISPLAY\" (@stylistic/property-case)",
                (1, 11, 1, 18),
            ),
            reject(
                "a:focus { Display: block; }",
                Some("a:focus { DISPLAY: block; }"),
                "Expected \"Display\" to be \"DISPLAY\" (@stylistic/property-case)",
                (1, 11, 1, 18),
            ),
            reject(
                "a:other { Display: block; }",
                Some("a:other { DISPLAY: block; }"),
                "Expected \"Display\" to be \"DISPLAY\" (@stylistic/property-case)",
                (1, 11, 1, 18),
            ),
            reject(
                "a::before { Display: block; }",
                Some("a::before { DISPLAY: block; }"),
                "Expected \"Display\" to be \"DISPLAY\" (@stylistic/property-case)",
                (1, 13, 1, 20),
            ),
            reject(
                "a::other { Display: block; }",
                Some("a::other { DISPLAY: block; }"),
                "Expected \"Display\" to be \"DISPLAY\" (@stylistic/property-case)",
                (1, 12, 1, 19),
            ),
            reject(
                "@media screen and (orientation: landscape) { Width: 500px; }",
                Some("@media screen and (orientation: landscape) { WIDTH: 500px; }"),
                "Expected \"Width\" to be \"WIDTH\" (@stylistic/property-case)",
                (1, 46, 1, 51),
            ),
            reject(
                "a { Property: value; }",
                Some("a { PROPERTY: value; }"),
                "Expected \"Property\" to be \"PROPERTY\" (@stylistic/property-case)",
                (1, 5, 1, 13),
            ),
            reject(
                "a { fß: 1px; }",
                Some("a { Fß: 1px; }"),
                "Expected \"fß\" to be \"Fß\" (@stylistic/property-case)",
                (1, 5, 1, 7),
            ),
        ];
        Tester::new("@stylistic/property-case", json!(["upper"]), pass, fail)
            .with_fix(true)
            .test();
    }
    #[test]
    fn stylelint_css_lower_ignore_selectors() {
        let pass = vec![":exports { camelCasedColorVariable: blue  }"];
        Tester::new(
            "@stylistic/property-case",
            json!(["lower", {"ignoreSelectors": [":exports"]}]),
            pass,
            [],
        )
        .test();
    }
    #[test]
    fn stylelint_scss_lower() {
        let pass = vec![
            "$width: 5em;",
            "$Width: 5em;",
            "$map: (width: 100px);",
            "$map: (Width: 100px);",
            "a { font: (italic bold 10px/8px) }",
            "&-sidebar { border: 1px solid; }",
            "a { font: { size: 30em; } }",
            "p.#{$name} { #{$attr}-color: blue; }",
            "p.#{$name} { #{$Attr}-color: blue; }",
            "p.#{$name} { #{$attr}-Color: blue; }",
            "#context a%extreme { color: red; }",
            ".parent { @at-root { .child1 { display: block; } } }",
            "@mixin large-text { font-size: 20px; }",
            "p { @if 1 + 1 == 2 { border: 1px solid;  } }",
        ];
        let fail = vec![
            reject(
                "&-sidebar { Border: 1px solid; }",
                Some("&-sidebar { border: 1px solid; }"),
                "Expected \"Border\" to be \"border\" (@stylistic/scss/property-case)",
                (1, 13, 1, 19),
            ),
            reject(
                "a { Font: (italic bold 10px/8px) }",
                Some("a { font: (italic bold 10px/8px) }"),
                "Expected \"Font\" to be \"font\" (@stylistic/scss/property-case)",
                (1, 5, 1, 9),
            ),
            reject(
                "a { font: { Size: 30em; } }",
                Some("a { font: { size: 30em; } }"),
                "Expected \"Size\" to be \"size\" (@stylistic/scss/property-case)",
                (1, 13, 1, 17),
            ),
            reject(
                "#context a%extreme { Color: red; }",
                Some("#context a%extreme { color: red; }"),
                "Expected \"Color\" to be \"color\" (@stylistic/scss/property-case)",
                (1, 22, 1, 27),
            ),
            reject(
                ".parent { @at-root { .child1 { Display: block; } } }",
                Some(".parent { @at-root { .child1 { display: block; } } }"),
                "Expected \"Display\" to be \"display\" (@stylistic/scss/property-case)",
                (1, 32, 1, 39),
            ),
            reject(
                "@mixin large-text { Font-size: 20px; }",
                Some("@mixin large-text { font-size: 20px; }"),
                "Expected \"Font-size\" to be \"font-size\" (@stylistic/scss/property-case)",
                (1, 21, 1, 30),
            ),
            reject(
                "p { @if 1 + 1 == 2 { Border: 1px solid;  } }",
                Some("p { @if 1 + 1 == 2 { border: 1px solid;  } }"),
                "Expected \"Border\" to be \"border\" (@stylistic/scss/property-case)",
                (1, 22, 1, 28),
            ),
        ];
        Tester::new(
            "@stylistic/scss/property-case",
            json!(["lower"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }
    #[test]
    fn stylelint_scss_upper() {
        let pass = vec![
            "$width: 5em;",
            "$Width: 5em;",
            "$map: (width: 100px);",
            "$map: (Width: 100px);",
            "a { FONT: (italic bold 10px/8px) }",
            "&-sidebar { BORDER: 1px solid; }",
            "a { font: { SIZE: 30em; } }",
            "p.#{$name} { #{$attr}-color: blue; }",
            "p.#{$name} { #{$Attr}-color: blue; }",
            "p.#{$name} { #{$attr}-Color: blue; }",
            "#context a%extreme { COLOR: red; }",
            ".parent { @at-root { .child1 { DISPLAY: block; } } }",
            "@mixin large-text { FONT-SIZE: 20px; }",
            "p { @if 1 + 1 == 2 { BORDER: 1px solid;  } }",
        ];
        let fail = vec![
            reject(
                "&-sidebar { Border: 1px solid; }",
                Some("&-sidebar { BORDER: 1px solid; }"),
                "Expected \"Border\" to be \"BORDER\" (@stylistic/scss/property-case)",
                (1, 13, 1, 19),
            ),
            reject(
                "a { Font: (italic bold 10px/8px) }",
                Some("a { FONT: (italic bold 10px/8px) }"),
                "Expected \"Font\" to be \"FONT\" (@stylistic/scss/property-case)",
                (1, 5, 1, 9),
            ),
            reject(
                "a { font: { Size: 30em; } }",
                Some("a { font: { SIZE: 30em; } }"),
                "Expected \"Size\" to be \"SIZE\" (@stylistic/scss/property-case)",
                (1, 13, 1, 17),
            ),
            reject(
                "#context a%extreme { Color: red; }",
                Some("#context a%extreme { COLOR: red; }"),
                "Expected \"Color\" to be \"COLOR\" (@stylistic/scss/property-case)",
                (1, 22, 1, 27),
            ),
            reject(
                ".parent { @at-root { .child1 { Display: block; } } }",
                Some(".parent { @at-root { .child1 { DISPLAY: block; } } }"),
                "Expected \"Display\" to be \"DISPLAY\" (@stylistic/scss/property-case)",
                (1, 32, 1, 39),
            ),
            reject(
                "@mixin large-text { Font-size: 20px; }",
                Some("@mixin large-text { FONT-SIZE: 20px; }"),
                "Expected \"Font-size\" to be \"FONT-SIZE\" (@stylistic/scss/property-case)",
                (1, 21, 1, 30),
            ),
            reject(
                "p { @if 1 + 1 == 2 { Border: 1px solid;  } }",
                Some("p { @if 1 + 1 == 2 { BORDER: 1px solid;  } }"),
                "Expected \"Border\" to be \"BORDER\" (@stylistic/scss/property-case)",
                (1, 22, 1, 28),
            ),
        ];
        Tester::new(
            "@stylistic/scss/property-case",
            json!(["upper"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }
    #[test]
    fn stylelint_less_lower() {
        let pass = vec![
            "@variable: 10px",
            "@Variable: 10px",
            "@VARIABLE: 10px",
            "a { color: @light-blue; }",
            "a { .bordered; }",
            "a { .Bordered; }",
            "a { .Bordered(5px); }",
            ".mixin(@color: black) { color: @color; }",
            ".@{my-selector} { font-weight: bold; }",
            ".widget { @{property}: #0ee; }",
            ".widget { @{Property}: #0ee; }",
            "a { box-shadow+: inset 0 0 10px #555; }",
            "a { box-shadow+_: inset 0 0 10px #555; }",
            ".bucket { tr & { color: blue; } }",
            "a { Box-shadow+: inset 0 0 10px #555; }",
            "a { Transform+_: scale(2); }",
        ];
        let fail = vec![
            reject(
                "a { Color: @light-blue; }",
                Some("a { color: @light-blue; }"),
                "Expected \"Color\" to be \"color\" (@stylistic/less/property-case)",
                (1, 5, 1, 10),
            ),
            reject(
                ".@{my-selector} { Font-weight: bold; }",
                Some(".@{my-selector} { font-weight: bold; }"),
                "Expected \"Font-weight\" to be \"font-weight\" (@stylistic/less/property-case)",
                (1, 19, 1, 30),
            ),
            reject(
                ".mixin(@color: black) { Color: @color; }",
                Some(".mixin(@color: black) { color: @color; }"),
                "Expected \"Color\" to be \"color\" (@stylistic/less/property-case)",
                (1, 25, 1, 30),
            ),
            reject(
                "@media screen { @media (min-width: 768px) { Color: red; }}",
                Some("@media screen { @media (min-width: 768px) { color: red; }}"),
                "Expected \"Color\" to be \"color\" (@stylistic/less/property-case)",
                (1, 45, 1, 50),
            ),
            reject(
                ".bucket { tr & { Color: blue; } }",
                Some(".bucket { tr & { color: blue; } }"),
                "Expected \"Color\" to be \"color\" (@stylistic/less/property-case)",
                (1, 18, 1, 23),
            ),
        ];
        Tester::new(
            "@stylistic/less/property-case",
            json!(["lower"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-less")
        .with_fix(true)
        .test();
    }
    #[test]
    fn stylelint_less_upper() {
        let pass = vec![
            "@variable: 10px",
            "@Variable: 10px",
            "@VARIABLE: 10px",
            "a { COLOR: @light-blue; }",
            "a { .bordered; }",
            "a { .Bordered; }",
            "a { .Bordered(5px); }",
            ".mixin(@color: black) { COLOR: @color; }",
            ".@{my-selector} { FONT-WEIGHT: bold; }",
            ".widget { @{property}: #0ee; }",
            ".widget { @{Property}: #0ee; }",
            "a { BOX_SHADOW+: inset 0 0 10px #555; }",
            "a { BOX-SHADOW+_: inset 0 0 10px #555; }",
            ".bucket { tr & { COLOR: blue; } }",
            "a { Box-shadow+: inset 0 0 10px #555; }",
            "a { Transform+_: scale(2); }",
        ];
        let fail = vec![
            reject(
                "a { Color: @light-blue; }",
                Some("a { COLOR: @light-blue; }"),
                "Expected \"Color\" to be \"COLOR\" (@stylistic/less/property-case)",
                (1, 5, 1, 10),
            ),
            reject(
                ".@{my-selector} { Font-weight: bold; }",
                Some(".@{my-selector} { FONT-WEIGHT: bold; }"),
                "Expected \"Font-weight\" to be \"FONT-WEIGHT\" (@stylistic/less/property-case)",
                (1, 19, 1, 30),
            ),
            reject(
                ".mixin(@color: black) { Color: @color; }",
                Some(".mixin(@color: black) { COLOR: @color; }"),
                "Expected \"Color\" to be \"COLOR\" (@stylistic/less/property-case)",
                (1, 25, 1, 30),
            ),
            reject(
                "@media screen { @media (min-width: 768px) { Color: red; }}",
                Some("@media screen { @media (min-width: 768px) { COLOR: red; }}"),
                "Expected \"Color\" to be \"COLOR\" (@stylistic/less/property-case)",
                (1, 45, 1, 50),
            ),
            reject(
                ".bucket { tr & { Color: blue; } }",
                Some(".bucket { tr & { COLOR: blue; } }"),
                "Expected \"Color\" to be \"COLOR\" (@stylistic/less/property-case)",
                (1, 18, 1, 23),
            ),
        ];
        Tester::new(
            "@stylistic/less/property-case",
            json!(["upper"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-less")
        .with_fix(true)
        .test();
    }
}
