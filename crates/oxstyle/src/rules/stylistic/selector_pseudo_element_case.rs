//! Specifies lowercase or uppercase for pseudo-element selectors (`@stylistic/selector-pseudo-element-case`).
//!
//! # Checked Constructs
//!
//! 1. Double-colon pseudo-elements (`::before`, `::-moz-placeholder`, unknown and standalone
//!    `::selection` forms) and the legacy single-colon pseudo-elements (`:before`, `:after`,
//!    `:first-line`, `:first-letter`) in standard rule selectors.
//! 2. Pseudo-classes and single-colon names outside the legacy four are left to
//!    `selector-pseudo-class-case`. The shared [`super::selector_pseudo_class_case::scan_pseudos`]
//!    scanner descends into arguments, skips strings, comments, escapes and attribute blocks,
//!    and reports whether each pseudo begins with `::`.
//! 3. Non-standard selectors and interpolated pseudo names (`::#{$var}`) are skipped through
//!    the shared `is_standard_rule_selector` / `is_standard_pseudo` guards.
//! 4. Only ASCII letters are recased (`to_ascii_uppercase`/`to_ascii_lowercase`), because CSS
//!    compares pseudo-element names ASCII case-insensitively and a non-ASCII code point such
//!    as `İ` or `ß` has no one-code-point case pair.
//! 5. The warning is zero-width at the leading colon; the fix replaces the whole pseudo name
//!    span so comments behind it stay untouched.

use cow_utils::CowUtils;

use serde_json::Value;

use super::{
    common::{report_charset_warning, span, tree},
    selector_pseudo_class_case::{
        is_legacy_pseudo_element, is_standard_pseudo, is_standard_rule_selector, scan_pseudos,
    },
};
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Specify lowercase or uppercase for pseudo-element selectors.
    ///
    /// Primary option: `"lower"` or `"upper"`.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/selector-pseudo-element-case/README.md>
    ///
    /// ### What it does
    ///
    /// Enforces the configured case for pseudo-element names in rule selectors. Both
    /// double-colon forms and the legacy single-colon forms are checked, while pseudo-classes
    /// and interpolated names are ignored.
    ///
    /// ### Why is this bad?
    ///
    /// Mixed pseudo-element casing makes selectors inconsistent. This rule enforces one
    /// convention.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for `"lower"`:
    /// ```css
    /// a::Before { color: pink; }
    /// ```
    ///
    /// Examples of **correct** code for `"lower"`:
    /// ```css
    /// a::before { color: pink; }
    /// ```
    "@stylistic/selector-pseudo-element-case", style, fix = fix;
    #[derive(Debug, Clone, Copy)]
    pub struct StylisticSelectorPseudoElementCase {
        /// `true` for `"upper"`, `false` for `"lower"`.
        upper: bool,
    }
}

impl CssRule for StylisticSelectorPseudoElementCase {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let upper = match primary?.as_str()? {
            "lower" => false,
            "upper" => true,
            _ => return None,
        };
        Some(Self { upper })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        report_charset_warning(ctx, Self::NAME);
        let tree = tree(ctx);
        let syntax = ctx.syntax;
        for node in tree.nodes.iter().skip(1) {
            let Some((_, selector_span)) = node.rule_selector() else {
                continue;
            };
            let raw = ctx.slice(selector_span);
            let trimmed = raw.trim();
            if trimmed.is_empty() || !is_standard_rule_selector(syntax, trimmed) {
                continue;
            }
            // Shift offsets past leading whitespace inside the selector span so absolute
            // warning positions land on the colon in the original source.
            let leading = raw.len() - raw.trim_start().len();
            let base = selector_span.start as usize + leading;
            if !trimmed.contains(':') {
                continue;
            }
            for (pseudo_start, pseudo_end, _name_start, _name_end, is_element) in
                scan_pseudos(trimmed)
            {
                let pseudo = &trimmed[pseudo_start..pseudo_end];
                // Only double-colon pseudos and legacy single-colon pseudo-elements belong
                // to this rule; ordinary pseudo-classes are `selector-pseudo-class-case`'s.
                if !is_element && !is_legacy_pseudo_element(pseudo) {
                    continue;
                }
                if !is_standard_pseudo(syntax, pseudo) {
                    continue;
                }
                let expected = if self.upper {
                    pseudo.cow_to_ascii_uppercase()
                } else {
                    pseudo.cow_to_ascii_lowercase()
                };
                if pseudo == expected {
                    continue;
                }
                let start = base + pseudo_start;
                // The warning is zero-width at the leading colon; the fix replaces only the
                // pseudo name (including its `::` or legacy `:`), preserving any following
                // comment or `(`.
                ctx.report_with_fix(
                    Self::NAME,
                    span(start, start),
                    format!("Expected \"{pseudo}\" to be \"{expected}\""),
                    Fix::single(span(start, base + pseudo_end), expected),
                );
            }
        }
    }
}

crate::impl_rule_runner!(StylisticSelectorPseudoElementCase, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::StylisticSelectorPseudoElementCase;
    use crate::{
        rules::CssRule,
        tester::{Tester, reject},
    };

    const NAME: &str = StylisticSelectorPseudoElementCase::NAME;

    fn expected(actual: &str, expected: &str) -> String {
        format!("Expected \"{actual}\" to be \"{expected}\"")
    }

    #[test]
    fn stylelint_lower_css() {
        let pass = &[
            "a { color: pink; }",
            "a:before { color: pink; }",
            "a:after { color: pink; }",
            "a:first-letter { color: pink; }",
            "a:first-line { color: pink; }",
            "a:before, a[data-before='BEFORE'] { color: pink; }",
            "a::before { color: pink; }",
            "a::after { color: pink; }",
            "a::first-letter { color: pink; }",
            "a::first-line { color: pink; }",
            "::selection { }",
            "a::spelling-error { color: pink; }",
            "a::grammar-error { color: pink; }",
            "li::marker { font-variant-numeric: tabular-nums; }",
            "a::some-pseudo-element { }",
            "p:first-child:before { }",
            "h1:not(h2, h3) { }",
            "h1:NOT(h2, h3) { }",
            "a:focus { }",
            "a:FOCUS { }",
            "input::-moz-placeholder { color: pink; }",
            ":root { --foo: 1px; }",
            "html { --foo: 1px; }",
            ":root { --custom-property-set: {} }",
            "html { --custom-property-set: {} }",
            "html/*comment*/ { }",
            "a::f\u{0130} { color: pink; }",
        ];
        let fail = &[
            reject(
                "a:Before { color: pink; }",
                Some("a:before { color: pink; }"),
                expected(":Before", ":before"),
                (1, 2, 1, 3),
            ),
            reject(
                "a:bEfOrE { color: pink; }",
                Some("a:before { color: pink; }"),
                expected(":bEfOrE", ":before"),
                (1, 2, 1, 3),
            ),
            reject(
                "a:BEFORE { color: pink; }",
                Some("a:before { color: pink; }"),
                expected(":BEFORE", ":before"),
                (1, 2, 1, 3),
            ),
            reject(
                "a:After { color: pink; }",
                Some("a:after { color: pink; }"),
                expected(":After", ":after"),
                (1, 2, 1, 3),
            ),
            reject(
                "a:First-letter { color: pink; }",
                Some("a:first-letter { color: pink; }"),
                expected(":First-letter", ":first-letter"),
                (1, 2, 1, 3),
            ),
            reject(
                "a:First-line { color: pink; }",
                Some("a:first-line { color: pink; }"),
                expected(":First-line", ":first-line"),
                (1, 2, 1, 3),
            ),
            reject(
                "a::Before { color: pink; }",
                Some("a::before { color: pink; }"),
                expected("::Before", "::before"),
                (1, 2, 1, 3),
            ),
            reject(
                "a::bEfOrE { color: pink; }",
                Some("a::before { color: pink; }"),
                expected("::bEfOrE", "::before"),
                (1, 2, 1, 3),
            ),
            reject(
                "a::BEFORE { color: pink; }",
                Some("a::before { color: pink; }"),
                expected("::BEFORE", "::before"),
                (1, 2, 1, 3),
            ),
            reject(
                "a::After { color: pink; }",
                Some("a::after { color: pink; }"),
                expected("::After", "::after"),
                (1, 2, 1, 3),
            ),
            reject(
                "a::First-letter { color: pink; }",
                Some("a::first-letter { color: pink; }"),
                expected("::First-letter", "::first-letter"),
                (1, 2, 1, 3),
            ),
            reject(
                "a::First-line { color: pink; }",
                Some("a::first-line { color: pink; }"),
                expected("::First-line", "::first-line"),
                (1, 2, 1, 3),
            ),
            reject(
                "::Selection { }",
                Some("::selection { }"),
                expected("::Selection", "::selection"),
                (1, 1, 1, 2),
            ),
            reject(
                "::sElEcTiOn { }",
                Some("::selection { }"),
                expected("::sElEcTiOn", "::selection"),
                (1, 1, 1, 2),
            ),
            reject(
                "::SELECTION { }",
                Some("::selection { }"),
                expected("::SELECTION", "::selection"),
                (1, 1, 1, 2),
            ),
            reject(
                "a::Spelling-error { color: pink; }",
                Some("a::spelling-error { color: pink; }"),
                expected("::Spelling-error", "::spelling-error"),
                (1, 2, 1, 3),
            ),
            reject(
                "a::Grammar-error { color: pink; }",
                Some("a::grammar-error { color: pink; }"),
                expected("::Grammar-error", "::grammar-error"),
                (1, 2, 1, 3),
            ),
            reject(
                "li::Marker { font-variant-numeric: tabular-nums; }",
                Some("li::marker { font-variant-numeric: tabular-nums; }"),
                expected("::Marker", "::marker"),
                (1, 3, 1, 4),
            ),
            reject(
                "a::Some-pseudo-element { }",
                Some("a::some-pseudo-element { }"),
                expected("::Some-pseudo-element", "::some-pseudo-element"),
                (1, 2, 1, 3),
            ),
            reject(
                "a::sOmE-pSeUdO-eLeMenT { }",
                Some("a::some-pseudo-element { }"),
                expected("::sOmE-pSeUdO-eLeMenT", "::some-pseudo-element"),
                (1, 2, 1, 3),
            ),
            reject(
                "a::SOME-PSEUDO-ELEMENT { }",
                Some("a::some-pseudo-element { }"),
                expected("::SOME-PSEUDO-ELEMENT", "::some-pseudo-element"),
                (1, 2, 1, 3),
            ),
            reject(
                "p:first-child:Before { }",
                Some("p:first-child:before { }"),
                expected(":Before", ":before"),
                (1, 14, 1, 15),
            ),
            reject(
                "p:First-child:Before { }",
                Some("p:First-child:before { }"),
                expected(":Before", ":before"),
                (1, 14, 1, 15),
            ),
            reject(
                "p:first-child::Before { }",
                Some("p:first-child::before { }"),
                expected("::Before", "::before"),
                (1, 14, 1, 15),
            ),
            reject(
                "p:First-child::Before { }",
                Some("p:First-child::before { }"),
                expected("::Before", "::before"),
                (1, 14, 1, 15),
            ),
            reject(
                "input::-MOZ-PLACEHOLDER { color: pink; }",
                Some("input::-moz-placeholder { color: pink; }"),
                expected("::-MOZ-PLACEHOLDER", "::-moz-placeholder"),
                (1, 6, 1, 7),
            ),
            reject(
                "a::bEfOrE/*comment*/ { color: pink; }",
                Some("a::before/*comment*/ { color: pink; }"),
                expected("::bEfOrE", "::before"),
                (1, 2, 1, 3),
            ),
            // Only the ASCII letter has a one-code-point counterpart, so only it changes.
            reject(
                "a::F\u{0130} { color: pink; }",
                Some("a::f\u{0130} { color: pink; }"),
                expected("::F\u{0130}", "::f\u{0130}"),
                (1, 2, 1, 3),
            ),
        ];
        Tester::new(NAME, json!(["lower"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_upper_css() {
        let pass = &[
            "a { color: pink; }",
            "a:BEFORE { color: pink; }",
            "a:AFTER { color: pink; }",
            "a:FIRST-LETTER { color: pink; }",
            "a:FIRST-LINE { color: pink; }",
            "a:BEFORE, a[data-before='before'] { color: pink; }",
            "a::BEFORE { color: pink; }",
            "a::AFTER { color: pink; }",
            "a::FIRST-LETTER { color: pink; }",
            "a::FIRST-LINE { color: pink; }",
            "::SELECTION { }",
            "a::SPELLING-ERROR { color: pink; }",
            "a::GRAMMAR-ERROR { color: pink; }",
            "li::MARKER { font-variant-numeric: tabular-nums; }",
            "a::SOME-PSEUDO-ELEMENT { }",
            "p:first-child:BEFORE { }",
            "h1:not(h2, h3) { }",
            "h1:NOT(h2, h3) { }",
            "a:focus { }",
            "a:FOCUS { }",
            "input::-MOZ-PLACEHOLDER { color: pink; }",
            "a:FOCUS/*comment*/ { }",
            "a::F\u{00DF} { color: pink; }",
        ];
        let fail = &[
            reject(
                "a:Before { color: pink; }",
                Some("a:BEFORE { color: pink; }"),
                expected(":Before", ":BEFORE"),
                (1, 2, 1, 3),
            ),
            reject(
                "a:bEfOrE { color: pink; }",
                Some("a:BEFORE { color: pink; }"),
                expected(":bEfOrE", ":BEFORE"),
                (1, 2, 1, 3),
            ),
            reject(
                "a:before { color: pink; }",
                Some("a:BEFORE { color: pink; }"),
                expected(":before", ":BEFORE"),
                (1, 2, 1, 3),
            ),
            reject(
                "a:After { color: pink; }",
                Some("a:AFTER { color: pink; }"),
                expected(":After", ":AFTER"),
                (1, 2, 1, 3),
            ),
            reject(
                "a:First-letter { color: pink; }",
                Some("a:FIRST-LETTER { color: pink; }"),
                expected(":First-letter", ":FIRST-LETTER"),
                (1, 2, 1, 3),
            ),
            reject(
                "a:First-line { color: pink; }",
                Some("a:FIRST-LINE { color: pink; }"),
                expected(":First-line", ":FIRST-LINE"),
                (1, 2, 1, 3),
            ),
            reject(
                "a::Before { color: pink; }",
                Some("a::BEFORE { color: pink; }"),
                expected("::Before", "::BEFORE"),
                (1, 2, 1, 3),
            ),
            reject(
                "a::bEfOrE { color: pink; }",
                Some("a::BEFORE { color: pink; }"),
                expected("::bEfOrE", "::BEFORE"),
                (1, 2, 1, 3),
            ),
            reject(
                "a::before { color: pink; }",
                Some("a::BEFORE { color: pink; }"),
                expected("::before", "::BEFORE"),
                (1, 2, 1, 3),
            ),
            reject(
                "a::After { color: pink; }",
                Some("a::AFTER { color: pink; }"),
                expected("::After", "::AFTER"),
                (1, 2, 1, 3),
            ),
            reject(
                "a::First-letter { color: pink; }",
                Some("a::FIRST-LETTER { color: pink; }"),
                expected("::First-letter", "::FIRST-LETTER"),
                (1, 2, 1, 3),
            ),
            reject(
                "a::First-line { color: pink; }",
                Some("a::FIRST-LINE { color: pink; }"),
                expected("::First-line", "::FIRST-LINE"),
                (1, 2, 1, 3),
            ),
            reject(
                "::Selection { }",
                Some("::SELECTION { }"),
                expected("::Selection", "::SELECTION"),
                (1, 1, 1, 2),
            ),
            reject(
                "::sElEcTiOn { }",
                Some("::SELECTION { }"),
                expected("::sElEcTiOn", "::SELECTION"),
                (1, 1, 1, 2),
            ),
            reject(
                "::selection { }",
                Some("::SELECTION { }"),
                expected("::selection", "::SELECTION"),
                (1, 1, 1, 2),
            ),
            reject(
                "a::Spelling-error { color: pink; }",
                Some("a::SPELLING-ERROR { color: pink; }"),
                expected("::Spelling-error", "::SPELLING-ERROR"),
                (1, 2, 1, 3),
            ),
            reject(
                "a::Grammar-error { color: pink; }",
                Some("a::GRAMMAR-ERROR { color: pink; }"),
                expected("::Grammar-error", "::GRAMMAR-ERROR"),
                (1, 2, 1, 3),
            ),
            reject(
                "li::Marker { font-variant-numeric: tabular-nums; }",
                Some("li::MARKER { font-variant-numeric: tabular-nums; }"),
                expected("::Marker", "::MARKER"),
                (1, 3, 1, 4),
            ),
            reject(
                "a::Some-pseudo-element { }",
                Some("a::SOME-PSEUDO-ELEMENT { }"),
                expected("::Some-pseudo-element", "::SOME-PSEUDO-ELEMENT"),
                (1, 2, 1, 3),
            ),
            reject(
                "a::sOmE-pSeUdO-eLeMenT { }",
                Some("a::SOME-PSEUDO-ELEMENT { }"),
                expected("::sOmE-pSeUdO-eLeMenT", "::SOME-PSEUDO-ELEMENT"),
                (1, 2, 1, 3),
            ),
            reject(
                "a::some-pseudo-element { }",
                Some("a::SOME-PSEUDO-ELEMENT { }"),
                expected("::some-pseudo-element", "::SOME-PSEUDO-ELEMENT"),
                (1, 2, 1, 3),
            ),
            reject(
                "p:first-child:Before { }",
                Some("p:first-child:BEFORE { }"),
                expected(":Before", ":BEFORE"),
                (1, 14, 1, 15),
            ),
            reject(
                "p:First-child:Before { }",
                Some("p:First-child:BEFORE { }"),
                expected(":Before", ":BEFORE"),
                (1, 14, 1, 15),
            ),
            reject(
                "p:first-child::Before { }",
                Some("p:first-child::BEFORE { }"),
                expected("::Before", "::BEFORE"),
                (1, 14, 1, 15),
            ),
            reject(
                "p:First-child::Before { }",
                Some("p:First-child::BEFORE { }"),
                expected("::Before", "::BEFORE"),
                (1, 14, 1, 15),
            ),
            reject(
                "input::-moz-placeholder { color: pink; }",
                Some("input::-MOZ-PLACEHOLDER { color: pink; }"),
                expected("::-moz-placeholder", "::-MOZ-PLACEHOLDER"),
                (1, 6, 1, 7),
            ),
            reject(
                "::Selection/*comment*/ { }",
                Some("::SELECTION/*comment*/ { }"),
                expected("::Selection", "::SELECTION"),
                (1, 1, 1, 2),
            ),
            // Only the ASCII letter has a one-code-point counterpart, so only it changes.
            reject(
                "a::f\u{00DF} { color: pink; }",
                Some("a::F\u{00DF} { color: pink; }"),
                expected("::f\u{00DF}", "::F\u{00DF}"),
                (1, 2, 1, 3),
            ),
        ];
        Tester::new(NAME, json!(["upper"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_scss_lower_accepts_interpolated_pseudo_elements() {
        let pass = &[
            "::#{$variable} {}",
            "::#{$VARIABLE} {}",
            "a::#{$variable} {}",
            "a::#{$variable}/*comment*/ {}",
        ];
        Tester::new(
            "@stylistic/scss/selector-pseudo-element-case",
            json!(["lower"]),
            pass,
            [],
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }

    #[test]
    fn stylelint_scss_upper_accepts_interpolated_pseudo_elements() {
        let pass = &[
            "::#{$variable} {}",
            "::#{$VARIABLE} {}",
            "a::#{$variable} {}",
        ];
        Tester::new(
            "@stylistic/scss/selector-pseudo-element-case",
            json!(["upper"]),
            pass,
            [],
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }

    #[test]
    fn only_lower_and_upper_enable_the_rule() {
        for primary in [json!("sometimes"), json!(true), json!(1)] {
            assert!(
                StylisticSelectorPseudoElementCase::from_configuration(Some(&primary), None)
                    .is_none()
            );
        }
        assert!(StylisticSelectorPseudoElementCase::from_configuration(None, None).is_none());
        assert!(
            StylisticSelectorPseudoElementCase::from_configuration(Some(&json!("lower")), None)
                .is_some()
        );
        assert!(
            StylisticSelectorPseudoElementCase::from_configuration(Some(&json!("upper")), None)
                .is_some()
        );
    }
}
