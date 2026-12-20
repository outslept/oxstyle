//! Specifies lowercase or uppercase for at-rule names (`@stylistic/at-rule-name-case`).
//!
//! # Checked Constructs
//!
//! 1. Standard-syntax at-rules at any nesting depth; `@charset` is passed over after the
//!    plugin's charset hint (`report_charset_warning`), leaving its spelling to the core
//!    `at-charset-rule-no-invalid` rule.
//! 2. Preprocessor-only nodes are skipped: Less variables and detached-ruleset calls,
//!    Sass function-like at-rules and mixins (`at_rule.is_variable`, `is_mixin`,
//!    `is_function`), as postcss-less and postcss-scss give them the shape of at-rules
//!    while reading no at-rule name from them.
//! 3. Only ASCII letters are recased (`recase_ascii`), because CSS compares at-rule names
//!    ASCII case-insensitively and a non-ASCII code point such as `İ` or `ß` has no
//!    one-code-point case pair; recasing it would spell a different name.
//! 4. The warning sits at the `@`; the fix replaces only the name span, never the `@`
//!    or the params.

use serde_json::Value;

use super::common::{is_charset_at_rule, point, recase_ascii, report_charset_warning, tree};
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Specify lowercase or uppercase for at-rule names.
    ///
    /// Primary option: `"lower"` or `"upper"`.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/at-rule-name-case/README.md>
    ///
    /// ### What it does
    ///
    /// Enforces the configured case for at-rule names, including vendor prefixes, across
    /// standard at-rules at any nesting depth. `@charset` is skipped with the shared charset
    /// hint, and preprocessor-only at-rule shapes (Less variables and detached rulesets,
    /// Sass mixins/functions) are left alone.
    ///
    /// ### Why is this bad?
    ///
    /// Mixed at-rule name casing makes stylesheets inconsistent. This rule enforces one
    /// convention.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for `"lower"`:
    /// ```css
    /// @Media screen {}
    /// ```
    ///
    /// Examples of **correct** code for `"lower"`:
    /// ```css
    /// @media screen {}
    /// ```
    "@stylistic/at-rule-name-case", style, fix = fix;
    #[derive(Debug, Clone, Copy)]
    pub struct StylisticAtRuleNameCase {
        /// `true` for `"upper"`, `false` for `"lower"`.
        upper: bool,
    }
}

impl CssRule for StylisticAtRuleNameCase {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let upper = match primary?.as_str()? {
            "lower" => false,
            "upper" => true,
            _ => return None,
        };
        Some(Self { upper })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        // The hint reports at offset 0, ahead of any name warning, matching the plugin's
        // report order for a stylesheet holding `@charset`.
        report_charset_warning(ctx, Self::NAME);
        let tree = tree(ctx);
        for node in tree.nodes.iter().skip(1) {
            let Some(at_rule) = node.at_rule() else {
                continue;
            };
            // `@charset` is the core rule's to judge; Less variables/detached rulesets with
            // parentheses and Sass mixins/functions are no at-rule names to recase.
            if is_charset_at_rule(at_rule.name)
                || at_rule.is_variable
                || at_rule.is_mixin
                || at_rule.is_function
            {
                continue;
            }
            let expected = recase_ascii(at_rule.name, self.upper);
            if at_rule.name == expected {
                continue;
            }
            let node = &node;
            // Stylelint reports the at-rule node at its start (the `@`), while the fix edits
            // only the name so the `@` and params keep their original text.
            ctx.report_with_fix(
                Self::NAME,
                point(node.start as usize),
                format!("Expected \"{}\" to be \"{}\"", at_rule.name, expected),
                Fix::single(at_rule.name_span, expected),
            );
        }
    }
}

crate::impl_rule_runner!(StylisticAtRuleNameCase, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::StylisticAtRuleNameCase;
    use crate::{
        rules::{CssRule, stylistic::common::CHARSET_RULE_MESSAGE},
        tester::{Tester, reject},
    };

    const NAME: &str = StylisticAtRuleNameCase::NAME;

    fn expected(actual: &str, expected: &str) -> String {
        format!("Expected \"{actual}\" to be \"{expected}\"")
    }

    #[test]
    fn stylelint_lower_css() {
        let pass = &[
            "@layer base;",
            "@import 'test.css'",
            "@namespace url(XML-namespace-URL);",
            "@media screen {}",
            "@media (min-width: 50em) {}",
            "@media only screen and (min-width: 415px) { @keyframes pace-anim { 100% { opacity: 0; } } }",
            "@supports (animation-name: test) {}",
            "@document url(http://www.w3.org/), url-prefix(http://www.w3.org/Style/), domain(mozilla.org), regexp('https:.*')",
            "@page :first { margin: 1cm; }",
            "@keyframes { 0% { top: 0; } }",
            "@-webkit-keyframes { 0% { top: 0; } }",
            "@viewport { orientation: landscape; }",
            "@counter-style win-list { system: fixed; symbols: url(gold-medal.svg) url(silver-medal.svg) ; suffix: ' ';}",
            "@font-feature-values Font One { @styleset { nice-style: 12; } }",
            "@f\u{0130} screen { }",
        ];
        let fail = &[
            reject(
                "@Layer base;",
                Some("@layer base;"),
                expected("Layer", "layer"),
                (1, 1, 1, 2),
            ),
            reject(
                "@lAyEr base;",
                Some("@layer base;"),
                expected("lAyEr", "layer"),
                (1, 1, 1, 2),
            ),
            reject(
                "@LAYER base;",
                Some("@layer base;"),
                expected("LAYER", "layer"),
                (1, 1, 1, 2),
            ),
            reject(
                "@Charset \"utf-8\";\n@CHARSET \"utf-8\";\n@charset 'utf-8';",
                None,
                CHARSET_RULE_MESSAGE,
                (1, 1, 1, 2),
            ),
            reject(
                "@Media screen {}",
                Some("@media screen {}"),
                expected("Media", "media"),
                (1, 1, 1, 2),
            ),
            reject(
                "@mEdIa screen {}",
                Some("@media screen {}"),
                expected("mEdIa", "media"),
                (1, 1, 1, 2),
            ),
            reject(
                "@MEDIA screen {}",
                Some("@media screen {}"),
                expected("MEDIA", "media"),
                (1, 1, 1, 2),
            ),
            reject(
                "@media only screen and (min-width: 415px) { @Keyframes pace-anim { 100% { opacity: 0; } } }",
                Some(
                    "@media only screen and (min-width: 415px) { @keyframes pace-anim { 100% { opacity: 0; } } }",
                ),
                expected("Keyframes", "keyframes"),
                (1, 45, 1, 46),
            ),
            reject(
                "@media only screen and (min-width: 415px) { @kEyFrAmEs pace-anim { 100% { opacity: 0; } } }",
                Some(
                    "@media only screen and (min-width: 415px) { @keyframes pace-anim { 100% { opacity: 0; } } }",
                ),
                expected("kEyFrAmEs", "keyframes"),
                (1, 45, 1, 46),
            ),
            reject(
                "@media only screen and (min-width: 415px) { @KEYFRAMES pace-anim { 100% { opacity: 0; } } }",
                Some(
                    "@media only screen and (min-width: 415px) { @keyframes pace-anim { 100% { opacity: 0; } } }",
                ),
                expected("KEYFRAMES", "keyframes"),
                (1, 45, 1, 46),
            ),
            reject(
                "@-WEBKIT-keyframes { 0% { top: 0; } }",
                Some("@-webkit-keyframes { 0% { top: 0; } }"),
                expected("-WEBKIT-keyframes", "-webkit-keyframes"),
                (1, 1, 1, 2),
            ),
            reject(
                "@-WEBKIT-KEYFRAMES { 0% { top: 0; } }",
                Some("@-webkit-keyframes { 0% { top: 0; } }"),
                expected("-WEBKIT-KEYFRAMES", "-webkit-keyframes"),
                (1, 1, 1, 2),
            ),
            reject(
                "span { @IMPORT(reference) \"x\"; }",
                Some("span { @import(reference) \"x\"; }"),
                expected("IMPORT", "import"),
                (1, 8, 1, 9),
            ),
            reject(
                "span { @IMPORT (reference) \"x\"; }",
                Some("span { @import (reference) \"x\"; }"),
                expected("IMPORT", "import"),
                (1, 8, 1, 9),
            ),
            // Only the ASCII letter has a one-code-point counterpart, so only it changes.
            reject(
                "@F\u{0130} screen { }",
                Some("@f\u{0130} screen { }"),
                expected("F\u{0130}", "f\u{0130}"),
                (1, 1, 1, 2),
            ),
        ];
        Tester::new(NAME, json!(["lower"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_upper_css() {
        let pass = &[
            "@LAYER base;",
            "@IMPORT 'test.css'",
            "@NAMESPACE url(XML-namespace-URL);",
            "@MEDIA screen {}",
            "@MEDIA (min-width: 50em) {}",
            "@MEDIA only screen and (min-width: 415px) { @KEYFRAMES pace-anim { 100% { opacity: 0; } } }",
            "@SUPPORTS (animation-name: test) {}",
            "@DOCUMENT url(http://www.w3.org/), url-prefix(http://www.w3.org/Style/), domain(mozilla.org), regexp('https:.*')",
            "@PAGE :first { margin: 1cm; }",
            "@KEYFRAMES { 0% { top: 0; } }",
            "@-WEBKIT-KEYFRAMES { 0% { top: 0; } }",
            "@VIEWPORT { orientation: landscape; }",
            "@COUNTER-STYLE win-list { system: fixed; symbols: url(gold-medal.svg) url(silver-medal.svg) ; suffix: ' ';}",
            "@FONT-FEATURE-VALUES Font One { @STYLESET { nice-style: 12; } }",
            "@F\u{00DF} screen { }",
        ];
        let fail = &[
            reject(
                "@Layer base;",
                Some("@LAYER base;"),
                expected("Layer", "LAYER"),
                (1, 1, 1, 2),
            ),
            reject(
                "@lAyEr base;",
                Some("@LAYER base;"),
                expected("lAyEr", "LAYER"),
                (1, 1, 1, 2),
            ),
            reject(
                "@layer base;",
                Some("@LAYER base;"),
                expected("layer", "LAYER"),
                (1, 1, 1, 2),
            ),
            reject(
                "@Media screen {}",
                Some("@MEDIA screen {}"),
                expected("Media", "MEDIA"),
                (1, 1, 1, 2),
            ),
            reject(
                "@mEdIa screen {}",
                Some("@MEDIA screen {}"),
                expected("mEdIa", "MEDIA"),
                (1, 1, 1, 2),
            ),
            reject(
                "@media screen {}",
                Some("@MEDIA screen {}"),
                expected("media", "MEDIA"),
                (1, 1, 1, 2),
            ),
            reject(
                "@MEDIA only screen and (min-width: 415px) { @Keyframes pace-anim { 100% { opacity: 0; } } }",
                Some(
                    "@MEDIA only screen and (min-width: 415px) { @KEYFRAMES pace-anim { 100% { opacity: 0; } } }",
                ),
                expected("Keyframes", "KEYFRAMES"),
                (1, 45, 1, 46),
            ),
            reject(
                "@MEDIA only screen and (min-width: 415px) { @kEyFrAmEs pace-anim { 100% { opacity: 0; } } }",
                Some(
                    "@MEDIA only screen and (min-width: 415px) { @KEYFRAMES pace-anim { 100% { opacity: 0; } } }",
                ),
                expected("kEyFrAmEs", "KEYFRAMES"),
                (1, 45, 1, 46),
            ),
            reject(
                "@MEDIA only screen and (min-width: 415px) { @keyframes pace-anim { 100% { opacity: 0; } } }",
                Some(
                    "@MEDIA only screen and (min-width: 415px) { @KEYFRAMES pace-anim { 100% { opacity: 0; } } }",
                ),
                expected("keyframes", "KEYFRAMES"),
                (1, 45, 1, 46),
            ),
            reject(
                "@-webkit-KEYFRAMES { 0% { top: 0; } }",
                Some("@-WEBKIT-KEYFRAMES { 0% { top: 0; } }"),
                expected("-webkit-KEYFRAMES", "-WEBKIT-KEYFRAMES"),
                (1, 1, 1, 2),
            ),
            reject(
                "@-webkit-keyframes { 0% { top: 0; } }",
                Some("@-WEBKIT-KEYFRAMES { 0% { top: 0; } }"),
                expected("-webkit-keyframes", "-WEBKIT-KEYFRAMES"),
                (1, 1, 1, 2),
            ),
            // Only the ASCII letter has a one-code-point counterpart, so only it changes.
            reject(
                "@f\u{00DF} screen { }",
                Some("@F\u{00DF} screen { }"),
                expected("f\u{00DF}", "F\u{00DF}"),
                (1, 1, 1, 2),
            ),
        ];
        Tester::new(NAME, json!(["upper"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_lower_less() {
        let pass = &[
            ".someMixin() { margin: 0; }\n\nspan { .someMixin(); }",
            "@myVariable: #f7f8f9;\nspan { background-color: @myVariable; }",
            "@detachedRuleset: { margin: 0; };\nspan { @detachedRuleset(); }",
            "@V : pink;\nspan { background-color: @V; }",
            "@V\t: pink;\nspan { background-color: @V; }",
            "@V\n: pink;\nspan { background-color: @V; }",
            "@V:PINK 1px;\nspan { background-color: @V; }",
            "@DR : { margin: 0; };\nspan { @DR(); }",
        ];
        let fail = &[reject(
            "@PAGE :first { margin: 0; }",
            Some("@page :first { margin: 0; }"),
            expected("PAGE", "page"),
            (1, 1, 1, 2),
        )];
        Tester::new(
            "@stylistic/less/at-rule-name-case",
            json!(["lower"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-less")
        .with_fix(true)
        .test();
    }

    #[test]
    fn only_lower_and_upper_enable_the_rule() {
        for primary in [json!("sometimes"), json!(true), json!(1)] {
            assert!(StylisticAtRuleNameCase::from_configuration(Some(&primary), None).is_none());
        }
        assert!(StylisticAtRuleNameCase::from_configuration(None, None).is_none());
        assert!(StylisticAtRuleNameCase::from_configuration(Some(&json!("lower")), None).is_some());
        assert!(StylisticAtRuleNameCase::from_configuration(Some(&json!("upper")), None).is_some());
    }
}
