//! Specifies lowercase or uppercase for pseudo-class selectors (`@stylistic/selector-pseudo-class-case`).
//!
//! # Checked Constructs
//!
//! 1. Pseudo-classes (`:hover`, `:not(...)`, vendor-prefixed and unknown names) in standard
//!    rule selectors. The scanner descends into pseudo arguments, skips strings, comments,
//!    escapes and attribute blocks, and records each `:` or `::` with its identifier extent.
//! 2. Left to the pseudo-element rule: double-colon pseudos (`::before`) and legacy
//!    single-colon pseudo-elements (`:before`, `:after`, `:first-line`, `:first-letter`).
//! 3. Non-standard selectors are skipped: interpolation (`:#{$var}`), template markers
//!    (`<%`/`%>`), unblanked `//`, and Sass placeholder or trailing-colon forms
//!    (`%placeholder`, `a:`), via `is_standard_rule_selector`. A pseudo containing
//!    interpolation or a `//` in a non-CSS syntax is skipped by `is_standard_pseudo`.
//! 4. Only ASCII letters are recased (`to_ascii_uppercase`/`to_ascii_lowercase`), because CSS
//!    compares pseudo-class names ASCII case-insensitively and a non-ASCII code point such as
//!    `İ` or `ß` has no one-code-point case pair.
//! 5. The warning is zero-width at the leading colon; the fix replaces the whole pseudo name
//!    span so comments and arguments around it stay untouched.

use cow_utils::CowUtils;

use serde_json::Value;

use super::common::{report_charset_warning, span, tree};
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Specify lowercase or uppercase for pseudo-class selectors.
    ///
    /// Primary option: `"lower"` or `"upper"`.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/selector-pseudo-class-case/README.md>
    ///
    /// ### What it does
    ///
    /// Enforces the configured case for pseudo-class names in rule selectors. Legacy
    /// single-colon pseudo-elements and double-colon pseudo-elements are left to
    /// `selector-pseudo-element-case`, and interpolated or non-standard selectors are skipped.
    ///
    /// ### Why is this bad?
    ///
    /// Mixed pseudo-class casing makes selectors inconsistent. This rule enforces one
    /// convention.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for `"lower"`:
    /// ```css
    /// a:Hover { color: pink; }
    /// ```
    ///
    /// Examples of **correct** code for `"lower"`:
    /// ```css
    /// a:hover { color: pink; }
    /// ```
    "@stylistic/selector-pseudo-class-case", style, fix = fix;
    #[derive(Debug, Clone, Copy)]
    pub struct StylisticSelectorPseudoClassCase {
        /// `true` for `"upper"`, `false` for `"lower"`.
        upper: bool,
    }
}

impl CssRule for StylisticSelectorPseudoClassCase {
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
            let Some((selector, selector_span)) = node.rule_selector() else {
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
            for (pseudo_start, pseudo_end, name_start, name_end, is_element) in
                scan_pseudos(trimmed)
            {
                let pseudo = &trimmed[pseudo_start..pseudo_end];
                let _ = selector;
                // Double-colon pseudos and legacy single-colon pseudo-elements belong to
                // `selector-pseudo-element-case`, even when this rule is configured alone.
                if is_element || pseudo.contains("::") {
                    continue;
                }
                let _ = name_start;
                let _ = name_end;
                if is_legacy_pseudo_element(pseudo) {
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
                // The diagnostic is zero-width at the colon; the fix covers only the pseudo
                // text (including its colons), leaving comments and a following `(` alone.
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

/// Whether `pseudo` is a level-one/two pseudo-element spelled with one colon.
pub(crate) fn is_legacy_pseudo_element(pseudo: &str) -> bool {
    let lower = pseudo.cow_to_ascii_lowercase();
    matches!(
        lower.strip_prefix(':'),
        Some("before" | "after" | "first-line" | "first-letter")
    )
}

/// Scans selector pseudos, descending into pseudo arguments but skipping
/// strings, comments, and attribute blocks.
///
/// Returns `(start, end, name_start, name_end, is_element)` for each pseudo, where `start`
/// is the leading colon and `end` is the end of the identifier name.
pub(crate) fn scan_pseudos(selector: &str) -> Vec<(usize, usize, usize, usize, bool)> {
    let bytes = selector.as_bytes();
    let len = bytes.len();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < len {
        match bytes[i] {
            b'\\' => i = crate::utils::skip_escape(selector, i),
            b'/' if i + 1 < len && bytes[i + 1] == b'*' => {
                i = crate::utils::skip_block_comment_bounded(bytes, i, len);
            }
            b'/' if i + 1 < len && bytes[i + 1] == b'/' => {
                i = crate::utils::skip_line_comment_bounded(bytes, i, len);
            }
            b'"' | b'\'' => i = crate::utils::skip_string_bounded(bytes, i, len),
            b'[' => i = crate::utils::skip_selector_attribute_brackets(selector, i),
            b':' => {
                let is_element = bytes.get(i + 1) == Some(&b':');
                let name_start = i + 1 + usize::from(is_element);
                let name_end = crate::utils::skip_ident_with_escapes(selector, name_start);
                if name_end > name_start {
                    out.push((i, name_end, name_start, name_end, is_element));
                    i = name_end;
                } else {
                    i = name_start;
                }
            }
            _ => i += 1,
        }
    }
    out
}

/// Whether a pseudo name is standard syntax for the active preprocessor: interpolation
/// always disqualifies it, and a `//` inside a pseudo is only standard outside plain CSS.
pub(crate) fn is_standard_pseudo(syntax: oxc_css_parser::Syntax, pseudo: &str) -> bool {
    if pseudo.contains("//") {
        return syntax != oxc_css_parser::Syntax::Css;
    }
    !crate::utils::has_interpolation(pseudo)
}

/// Whether a trimmed selector is a standard rule selector the pseudo rules should inspect.
pub(crate) fn is_standard_rule_selector(syntax: oxc_css_parser::Syntax, selector: &str) -> bool {
    let code = blank_comments_and_quotes(syntax, selector);
    if crate::utils::has_interpolation(&code) {
        return false;
    }
    if code.ends_with(')') && !code.contains(':') {
        return false;
    }
    if code.contains("<%") || code.contains("%>") {
        return false;
    }
    // `//` survived blanking, so it is a non-CSS comment-like sequence in a syntax that does
    // not read line comments (or inside an unhandled construct).
    if code.contains("//") {
        return false;
    }
    if matches!(
        syntax,
        oxc_css_parser::Syntax::Scss | oxc_css_parser::Syntax::Sass
    ) {
        let trimmed = code.trim();
        // Sass placeholders (`%foo`) and trailing-colon selectors are not standard CSS rules.
        if trimmed.starts_with('%') || trimmed.ends_with(':') {
            return false;
        }
    }
    true
}

/// Replaces quoted runs and comments with spaces, preserving byte length.
///
/// Keeping byte length lets offset-based checks (`has_interpolation`, `//` detection, template
/// markers) inspect the masked text without shifting positions.
pub(crate) fn blank_comments_and_quotes(syntax: oxc_css_parser::Syntax, text: &str) -> String {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut out = bytes.to_vec();
    let mut i = 0usize;
    while i < len {
        match bytes[i] {
            b'\\' => {
                let next = crate::utils::skip_escape(text, i);
                i = next;
            }
            b'"' | b'\'' => {
                let quote = bytes[i];
                let mut j = i + 1;
                while j < len {
                    if bytes[j] == b'\\' {
                        j = (j + 2).min(len);
                    } else if bytes[j] == quote {
                        j += 1;
                        break;
                    } else {
                        j += 1;
                    }
                }
                for b in &mut out[i..j] {
                    *b = b' ';
                }
                out[i] = quote;
                if j > i + 1 {
                    out[j - 1] = quote;
                }
                i = j;
            }
            b'/' if i + 1 < len && bytes[i + 1] == b'*' => {
                let end = crate::utils::skip_block_comment_bounded(bytes, i, len);
                for b in &mut out[i..end] {
                    *b = b' ';
                }
                i = end;
            }
            b'/' if i + 1 < len
                && bytes[i + 1] == b'/'
                && matches!(
                    syntax,
                    oxc_css_parser::Syntax::Scss | oxc_css_parser::Syntax::Sass
                ) =>
            {
                let end = crate::utils::skip_line_comment_bounded(bytes, i, len);
                for b in &mut out[i..end] {
                    *b = b' ';
                }
                i = end;
            }
            _ => i += 1,
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| text.to_owned())
}

crate::impl_rule_runner!(StylisticSelectorPseudoClassCase, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::StylisticSelectorPseudoClassCase;
    use crate::{
        rules::CssRule,
        tester::{Tester, reject, reject_warnings},
    };

    const NAME: &str = StylisticSelectorPseudoClassCase::NAME;

    fn expected(actual: &str, expected: &str) -> String {
        format!("Expected \"{actual}\" to be \"{expected}\"")
    }

    #[test]
    fn stylelint_lower_css() {
        let pass = &[
            "a { color: pink; }",
            "a:hover { color: pink; }",
            "a:focus { color: pink; }",
            "a:before { color: pink; }",
            "a:BEFORE { color: pink; }",
            "a:after { color: pink; }",
            "a:AFTER { color: pink; }",
            "a:first-letter { color: pink; }",
            "a:FIRST-LETTER { color: pink; }",
            "a:first-line { color: pink; }",
            "a:FIRST-LINE { color: pink; }",
            "a::before { color: pink; }",
            "a::BEFORE { color: pink; }",
            "a::some-pseudo-element { }",
            "a::SOME-PSEUDO-ELEMENT { }",
            "p:first-child:before { }",
            "p:first-child:BEFORE { }",
            "h1:not(h2, h3) { }",
            "p:nth-child(3n+0) { }",
            "p:nth-child(odd) { }",
            "input::-moz-placeholder { color: pink; }",
            "input::-MOZ-PLACEHOLDER { color: pink; }",
            ":root { background: #ff0000; }",
            "a:some-pseudo-class { }",
            ":some-pseudo-class { }",
            "input[type=file]:active::-webkit-file-upload-button { }",
            "input[type=file]:active::-WEBKIT-FILE-UPLOAD-BUTTON { }",
            ":-ms-input-placeholder { }",
            ":root { --foo: 1px; }",
            "html { --foo: 1px; }",
            ":root { --custom-property-set: {} }",
            "html { --custom-property-set: {} }",
            "a:f\u{0130} { color: pink; }",
        ];
        let fail = &[
            reject(
                "a:Hover { color: pink; }",
                Some("a:hover { color: pink; }"),
                expected(":Hover", ":hover"),
                (1, 2, 1, 3),
            ),
            reject(
                "/* comment */ a:Hover { color: pink; }",
                Some("/* comment */ a:hover { color: pink; }"),
                expected(":Hover", ":hover"),
                (1, 16, 1, 17),
            ),
            reject(
                "a:Hover,/*comment*/ .b {color: pink;}",
                Some("a:hover,/*comment*/ .b {color: pink;}"),
                expected(":Hover", ":hover"),
                (1, 2, 1, 3),
            ),
            reject(
                "a:Hover /* comment */ { color: pink; }",
                Some("a:hover /* comment */ { color: pink; }"),
                expected(":Hover", ":hover"),
                (1, 2, 1, 3),
            ),
            reject(
                ".foo > /* comment */ a:Hover { color: pink; }",
                Some(".foo > /* comment */ a:hover { color: pink; }"),
                expected(":Hover", ":hover"),
                (1, 23, 1, 24),
            ),
            reject_warnings(
                "a:First-child:Hover { color: pink; }",
                Some("a:first-child:hover { color: pink; }"),
                vec![
                    (expected(":First-child", ":first-child"), (1, 2, 1, 3)),
                    (expected(":Hover", ":hover"), (1, 14, 1, 15)),
                ],
            ),
            reject(
                "a:hOvEr { color: pink; }",
                Some("a:hover { color: pink; }"),
                expected(":hOvEr", ":hover"),
                (1, 2, 1, 3),
            ),
            reject(
                "a:HOVER { color: pink; }",
                Some("a:hover { color: pink; }"),
                expected(":HOVER", ":hover"),
                (1, 2, 1, 3),
            ),
            reject(
                "p:First-child:before { }",
                Some("p:first-child:before { }"),
                expected(":First-child", ":first-child"),
                (1, 2, 1, 3),
            ),
            reject(
                "p:First-child:BEFORE { }",
                Some("p:first-child:BEFORE { }"),
                expected(":First-child", ":first-child"),
                (1, 2, 1, 3),
            ),
            reject(
                "h1:Not(h2, h3) { }",
                Some("h1:not(h2, h3) { }"),
                expected(":Not", ":not"),
                (1, 3, 1, 4),
            ),
            reject(
                "h1:nOt(h2, h3) { }",
                Some("h1:not(h2, h3) { }"),
                expected(":nOt", ":not"),
                (1, 3, 1, 4),
            ),
            reject(
                "h1:NOT(h2, h3) { }",
                Some("h1:not(h2, h3) { }"),
                expected(":NOT", ":not"),
                (1, 3, 1, 4),
            ),
            reject(
                ":matcheS(a, .foo) { }",
                Some(":matches(a, .foo) { }"),
                expected(":matcheS", ":matches"),
                (1, 1, 1, 2),
            ),
            reject(
                ":Matches(a, .foo) { }",
                Some(":matches(a, .foo) { }"),
                expected(":Matches", ":matches"),
                (1, 1, 1, 2),
            ),
            reject(
                "a:hAs(> img) { }",
                Some("a:has(> img) { }"),
                expected(":hAs", ":has"),
                (1, 2, 1, 3),
            ),
            reject(
                "a:HAS(> img) {\n}",
                Some("a:has(> img) {\n}"),
                expected(":HAS", ":has"),
                (1, 2, 1, 3),
            ),
            reject(
                ":Root { background: #ff0000; }",
                Some(":root { background: #ff0000; }"),
                expected(":Root", ":root"),
                (1, 1, 1, 2),
            ),
            reject(
                ":rOoT { background: #ff0000; }",
                Some(":root { background: #ff0000; }"),
                expected(":rOoT", ":root"),
                (1, 1, 1, 2),
            ),
            reject(
                ":ROOT { background: #ff0000; }",
                Some(":root { background: #ff0000; }"),
                expected(":ROOT", ":root"),
                (1, 1, 1, 2),
            ),
            reject(
                "a:Some-pseudo-class { }",
                Some("a:some-pseudo-class { }"),
                expected(":Some-pseudo-class", ":some-pseudo-class"),
                (1, 2, 1, 3),
            ),
            reject(
                "a:sOmE-pSeUdO-cLaSs { }",
                Some("a:some-pseudo-class { }"),
                expected(":sOmE-pSeUdO-cLaSs", ":some-pseudo-class"),
                (1, 2, 1, 3),
            ),
            reject(
                "a:SOME-PSEUDO-CLASS { }",
                Some("a:some-pseudo-class { }"),
                expected(":SOME-PSEUDO-CLASS", ":some-pseudo-class"),
                (1, 2, 1, 3),
            ),
            reject(
                ":Some-pseudo-class { }",
                Some(":some-pseudo-class { }"),
                expected(":Some-pseudo-class", ":some-pseudo-class"),
                (1, 1, 1, 2),
            ),
            reject(
                ":sOmE-pSeUdO-cLaSs { }",
                Some(":some-pseudo-class { }"),
                expected(":sOmE-pSeUdO-cLaSs", ":some-pseudo-class"),
                (1, 1, 1, 2),
            ),
            reject(
                ":SOME-PSEUDO-CLASS { }",
                Some(":some-pseudo-class { }"),
                expected(":SOME-PSEUDO-CLASS", ":some-pseudo-class"),
                (1, 1, 1, 2),
            ),
            reject(
                "input[type=file]:Active::-webkit-file-upload-button { }",
                Some("input[type=file]:active::-webkit-file-upload-button { }"),
                expected(":Active", ":active"),
                (1, 17, 1, 18),
            ),
            reject(
                "input[type=file]:Active::-WEBKIT-FILE-UPLOAD-BUTTON { }",
                Some("input[type=file]:active::-WEBKIT-FILE-UPLOAD-BUTTON { }"),
                expected(":Active", ":active"),
                (1, 17, 1, 18),
            ),
            reject(
                ":-Ms-input-placeholder { }",
                Some(":-ms-input-placeholder { }"),
                expected(":-Ms-input-placeholder", ":-ms-input-placeholder"),
                (1, 1, 1, 2),
            ),
            reject(
                ":-mS-iNpUt-PlAcEhOlDer { }",
                Some(":-ms-input-placeholder { }"),
                expected(":-mS-iNpUt-PlAcEhOlDer", ":-ms-input-placeholder"),
                (1, 1, 1, 2),
            ),
            reject(
                ":-MS-INPUT-PLACEHOLDER { }",
                Some(":-ms-input-placeholder { }"),
                expected(":-MS-INPUT-PLACEHOLDER", ":-ms-input-placeholder"),
                (1, 1, 1, 2),
            ),
            reject(
                "a::FIRST-LETTER, a:FIRST {color: pink;}",
                Some("a::FIRST-LETTER, a:first {color: pink;}"),
                expected(":FIRST", ":first"),
                (1, 19, 1, 20),
            ),
            reject_warnings(
                "a::FIRST-LETTER:Hover, a:FIRST {color: pink;}",
                Some("a::FIRST-LETTER:hover, a:first {color: pink;}"),
                vec![
                    (expected(":Hover", ":hover"), (1, 16, 1, 17)),
                    (expected(":FIRST", ":first"), (1, 25, 1, 26)),
                ],
            ),
            reject_warnings(
                "a::FIRST-LETTER:Hover,/*comment*/ a:FIRST {color: pink;}",
                Some("a::FIRST-LETTER:hover,/*comment*/ a:first {color: pink;}"),
                vec![
                    (expected(":Hover", ":hover"), (1, 16, 1, 17)),
                    (expected(":FIRST", ":first"), (1, 36, 1, 37)),
                ],
            ),
            // Only the ASCII letter has a one-code-point counterpart, so only it changes.
            reject(
                "a:F\u{0130} { color: pink; }",
                Some("a:f\u{0130} { color: pink; }"),
                expected(":F\u{0130}", ":f\u{0130}"),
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
            "a:HOVER { color: pink; }",
            "a:FOCUS { color: pink; }",
            "a:before { color: pink; }",
            "a:BEFORE { color: pink; }",
            "a:after { color: pink; }",
            "a:AFTER { color: pink; }",
            "a:first-letter { color: pink; }",
            "a:FIRST-LETTER { color: pink; }",
            "a:first-line { color: pink; }",
            "a:FIRST-LINE { color: pink; }",
            "a::before { color: pink; }",
            "a::BEFORE { color: pink; }",
            "a::some-pseudo-element { }",
            "a::SOME-PSEUDO-ELEMENT { }",
            "p:FIRST-CHILD:before { }",
            "p:FIRST-CHILD:BEFORE { }",
            "h1:NOT(h2, h3) { }",
            "p:NTH-CHILD(3n+0) { }",
            "p:NTH-CHILD(odd) { }",
            "input::-moz-placeholder { color: pink; }",
            "input::-MOZ-PLACEHOLDER { color: pink; }",
            ":ROOT { background: #ff0000; }",
            "a:SOME-PSEUDO-CLASS { }",
            ":SOME-PSEUDO-CLASS { }",
            "input[type=file]:ACTIVE::-webkit-file-upload-button { }",
            "input[type=file]:ACTIVE::-WEBKIT-FILE-UPLOAD-BUTTON { }",
            ":-MS-INPUT-PLACEHOLDER { }",
            "a:F\u{00DF} { color: pink; }",
        ];
        let fail = &[
            reject(
                "a:Hover { color: pink; }",
                Some("a:HOVER { color: pink; }"),
                expected(":Hover", ":HOVER"),
                (1, 2, 1, 3),
            ),
            reject(
                "a:hOvEr { color: pink; }",
                Some("a:HOVER { color: pink; }"),
                expected(":hOvEr", ":HOVER"),
                (1, 2, 1, 3),
            ),
            reject(
                "a:hover { color: pink; }",
                Some("a:HOVER { color: pink; }"),
                expected(":hover", ":HOVER"),
                (1, 2, 1, 3),
            ),
            reject(
                "p:First-child:before { }",
                Some("p:FIRST-CHILD:before { }"),
                expected(":First-child", ":FIRST-CHILD"),
                (1, 2, 1, 3),
            ),
            reject(
                "p:First-child:BEFORE { }",
                Some("p:FIRST-CHILD:BEFORE { }"),
                expected(":First-child", ":FIRST-CHILD"),
                (1, 2, 1, 3),
            ),
            reject(
                "h1:Not(h2, h3) { }",
                Some("h1:NOT(h2, h3) { }"),
                expected(":Not", ":NOT"),
                (1, 3, 1, 4),
            ),
            reject(
                "h1:nOt(h2, h3) { }",
                Some("h1:NOT(h2, h3) { }"),
                expected(":nOt", ":NOT"),
                (1, 3, 1, 4),
            ),
            reject(
                "h1:not(h2, h3) { }",
                Some("h1:NOT(h2, h3) { }"),
                expected(":not", ":NOT"),
                (1, 3, 1, 4),
            ),
            reject(
                ":Root { background: #ff0000; }",
                Some(":ROOT { background: #ff0000; }"),
                expected(":Root", ":ROOT"),
                (1, 1, 1, 2),
            ),
            reject(
                ":rOoT { background: #ff0000; }",
                Some(":ROOT { background: #ff0000; }"),
                expected(":rOoT", ":ROOT"),
                (1, 1, 1, 2),
            ),
            reject(
                ":root { background: #ff0000; }",
                Some(":ROOT { background: #ff0000; }"),
                expected(":root", ":ROOT"),
                (1, 1, 1, 2),
            ),
            reject(
                "a:Some-pseudo-class { }",
                Some("a:SOME-PSEUDO-CLASS { }"),
                expected(":Some-pseudo-class", ":SOME-PSEUDO-CLASS"),
                (1, 2, 1, 3),
            ),
            reject(
                "a:sOmE-pSeUdO-cLaSs { }",
                Some("a:SOME-PSEUDO-CLASS { }"),
                expected(":sOmE-pSeUdO-cLaSs", ":SOME-PSEUDO-CLASS"),
                (1, 2, 1, 3),
            ),
            reject(
                "a:some-pseudo-class { }",
                Some("a:SOME-PSEUDO-CLASS { }"),
                expected(":some-pseudo-class", ":SOME-PSEUDO-CLASS"),
                (1, 2, 1, 3),
            ),
            reject(
                ":Some-pseudo-class { }",
                Some(":SOME-PSEUDO-CLASS { }"),
                expected(":Some-pseudo-class", ":SOME-PSEUDO-CLASS"),
                (1, 1, 1, 2),
            ),
            reject(
                ":sOmE-pSeUdO-cLaSs { }",
                Some(":SOME-PSEUDO-CLASS { }"),
                expected(":sOmE-pSeUdO-cLaSs", ":SOME-PSEUDO-CLASS"),
                (1, 1, 1, 2),
            ),
            reject(
                ":some-pseudo-class { }",
                Some(":SOME-PSEUDO-CLASS { }"),
                expected(":some-pseudo-class", ":SOME-PSEUDO-CLASS"),
                (1, 1, 1, 2),
            ),
            reject(
                "input[type=file]:Active::-webkit-file-upload-button { }",
                Some("input[type=file]:ACTIVE::-webkit-file-upload-button { }"),
                expected(":Active", ":ACTIVE"),
                (1, 17, 1, 18),
            ),
            reject(
                "input[type=file]:Active::-WEBKIT-FILE-UPLOAD-BUTTON { }",
                Some("input[type=file]:ACTIVE::-WEBKIT-FILE-UPLOAD-BUTTON { }"),
                expected(":Active", ":ACTIVE"),
                (1, 17, 1, 18),
            ),
            reject(
                ":-Ms-input-placeholder { }",
                Some(":-MS-INPUT-PLACEHOLDER { }"),
                expected(":-Ms-input-placeholder", ":-MS-INPUT-PLACEHOLDER"),
                (1, 1, 1, 2),
            ),
            reject(
                ":-mS-iNpUt-PlAcEhOlDer { }",
                Some(":-MS-INPUT-PLACEHOLDER { }"),
                expected(":-mS-iNpUt-PlAcEhOlDer", ":-MS-INPUT-PLACEHOLDER"),
                (1, 1, 1, 2),
            ),
            reject(
                ":-ms-input-placeholder { }",
                Some(":-MS-INPUT-PLACEHOLDER { }"),
                expected(":-ms-input-placeholder", ":-MS-INPUT-PLACEHOLDER"),
                (1, 1, 1, 2),
            ),
            // Only the ASCII letter has a one-code-point counterpart, so only it changes.
            reject(
                "a:f\u{00DF} { color: pink; }",
                Some("a:F\u{00DF} { color: pink; }"),
                expected(":f\u{00DF}", ":F\u{00DF}"),
                (1, 2, 1, 3),
            ),
        ];
        Tester::new(NAME, json!(["upper"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_scss_lower_accepts_interpolated_pseudo_classes() {
        let pass = &[":#{$variable} {}", ":#{$VARIABLE} {}", "a:#{$variable} {}"];
        Tester::new(
            "@stylistic/scss/selector-pseudo-class-case",
            json!(["lower"]),
            pass,
            [],
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }

    #[test]
    fn stylelint_scss_upper_accepts_interpolated_pseudo_classes() {
        let pass = &[":#{$variable} {}", ":#{$VARIABLE} {}", "a:#{$variable} {}"];
        Tester::new(
            "@stylistic/scss/selector-pseudo-class-case",
            json!(["upper"]),
            pass,
            [],
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }

    #[test]
    fn stylelint_scss_lower_fixes_pseudo_class_after_inline_comment() {
        let fail = &[reject(
            ".a // c\nb:HOVER {}",
            Some(".a // c\nb:hover {}"),
            expected(":HOVER", ":hover"),
            (2, 2, 2, 3),
        )];
        Tester::new(
            "@stylistic/scss/selector-pseudo-class-case",
            json!(["lower"]),
            [],
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }

    #[test]
    fn only_lower_and_upper_enable_the_rule() {
        for primary in [json!("sometimes"), json!(true), json!(1)] {
            assert!(
                StylisticSelectorPseudoClassCase::from_configuration(Some(&primary), None)
                    .is_none()
            );
        }
        assert!(StylisticSelectorPseudoClassCase::from_configuration(None, None).is_none());
        assert!(
            StylisticSelectorPseudoClassCase::from_configuration(Some(&json!("lower")), None)
                .is_some()
        );
        assert!(
            StylisticSelectorPseudoClassCase::from_configuration(Some(&json!("upper")), None)
                .is_some()
        );
    }
}
