//! Requires or disallows whitespace after a bang in declarations (`@stylistic/declaration-bang-space-after`).
//!
//! # Checked Constructs
//!
//! 1. Every declaration bang after the colon, including `!important` and custom
//!    preprocessor flags (`!default`, `!global`), unless it stands inside a string,
//!    comment, bare `url()` address, or is escaped by an odd run of backslashes.
//! 2. `always` requires one single space after the bang; `never` forbids
//!    whitespace. Runs are measured over a copy with escapes masked, so escaped
//!    whitespace is a character rather than a run.
//! 3. Fixes preserve vertical tabs and other non-tokenizer whitespace and refuse
//!    writes that change the character escaped by a trailing backslash or switch
//!    the tokenizer's reading of a following `url(` word.

use serde_json::Value;

use super::{
    common::{
        Expectation, NodeKind, Whitespace, point, report_charset_warning, span, tree,
        whitespace_after_violates,
    },
    declaration_bang_space_before::bang_positions,
    declaration_colon_space_before::{
        edit_keeps_escaped_character, is_standard_declaration, mask_prefix_escapes,
    },
};
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Requires or disallows whitespace after the bang of declarations.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/declaration-bang-space-after/README.md>
    ///
    /// ### What it does
    ///
    /// Enforces a single space (`always`) or no whitespace (`never`) after a
    /// declaration's `!`.
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to keep spacing around declaration flags consistent.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a { color: pink!important; }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a { color: pink! important; }
    /// ```
    "@stylistic/declaration-bang-space-after", style, fix = fix;
    #[derive(Debug, Clone, Copy)]
    pub struct StylisticDeclarationBangSpaceAfter {
        /// `always` or `never`.
        expectation: Expectation,
    }
}

impl CssRule for StylisticDeclarationBangSpaceAfter {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let expectation = match primary?.as_str()? {
            "always" => Expectation::Always,
            "never" => Expectation::Never,
            _ => return None,
        };
        Some(Self { expectation })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        report_charset_warning(ctx, Self::NAME);
        let tree = tree(ctx);
        let source = tree.source;
        let mut reports = Vec::new();
        for id in 1..tree.nodes.len() {
            let node = &tree.nodes[id];
            let NodeKind::Declaration {
                prop,
                prop_span,
                value_span,
                ..
            } = node.kind
            else {
                continue;
            };
            if !is_standard_declaration(&tree, ctx.syntax, id, prop) {
                continue;
            }
            let between = source
                .get(prop_span.end as usize..value_span.start as usize)
                .unwrap_or("");
            let Some(colon_in_between) = between.find(':') else {
                continue;
            };
            if between.is_empty() {
                continue;
            }
            let colon = prop_span.end as usize + colon_in_between;
            let decl_start = node.start as usize;
            let decl_end = (node.end as usize).max(colon + 1);
            let decl_text = &source[decl_start..decl_end];
            let colon_rel = colon - decl_start;
            let masked = mask_prefix_escapes(decl_text);
            let bangs = bang_positions(decl_text, ctx.syntax, colon_rel);
            for bang_rel in bangs {
                // Stylelint checks whitespace in the masked search copy; the fix
                // then maps the same offsets back onto the original declaration.
                if !whitespace_after_violates(
                    Whitespace::Space,
                    self.expectation,
                    &masked,
                    bang_rel,
                    None,
                    false,
                ) {
                    continue;
                }
                let message = if self.expectation.is_always() {
                    "Expected single space after \"!\""
                } else {
                    "Unexpected whitespace after \"!\""
                };
                let report_span = point(decl_start + bang_rel);
                let after_mask = &masked[bang_rel + 1..];
                let run_len = leading_css_whitespace_len(after_mask);
                let replacement = if self.expectation.is_always() {
                    " "
                } else {
                    ""
                };
                let edit_start = bang_rel + 1;
                let edit_end = edit_start + run_len;
                // Two parity guards: a write may not change the character escaped
                // by a backslash in front of the edit, nor switch the tokenizer's
                // `url` word reading where that changes the parsed value.
                let fixable =
                    edit_keeps_escaped_character(decl_text, edit_start, edit_end, replacement)
                        && !rereads_an_address(
                            decl_text,
                            edit_start,
                            edit_end,
                            replacement,
                            ctx.syntax,
                        );
                let fix = fixable.then(|| {
                    Fix::single(
                        span(decl_start + edit_start, decl_start + edit_end),
                        replacement,
                    )
                });
                reports.push((report_span, message.to_string(), fix));
            }
        }
        for (report_span, message, fix) in reports {
            ctx.report_with_fix(Self::NAME, report_span, message, fix);
        }
    }
}

crate::impl_rule_runner!(StylisticDeclarationBangSpaceAfter, run_once);

/// Length of the leading CSS tokenizer whitespace (`[ \t\n\r\f]`); a vertical
/// tab or no-break space is a word and is left in place.
fn leading_css_whitespace_len(text: &str) -> usize {
    text.as_bytes()
        .iter()
        .take_while(|&&b| matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0c))
        .count()
}

/// Whether an edit right after a bang switches how the tokenizer reads a
/// following `url(` word, where the two readings build different nodes.
///
/// `1!url(...)` has `!url` as one word, while writing a space makes `url` its
/// own word; the parentheses then may become an address token with a different
/// parenthesis, quote, interpolation, comma or comment reading. Cases where the
/// extra address reading changes the parse are refused, while harmless address
/// reads keep posting their space.
fn rereads_an_address(
    text: &str,
    start: usize,
    end: usize,
    written: &str,
    _syntax: oxc_css_parser::Syntax,
) -> bool {
    if !text[end..].starts_with("url") {
        return false;
    }
    let edited = format!("{}{}{}", &text[..start], written, &text[end..]);
    let edited_end = start + written.len();
    let original_standalone = url_word_is_standalone(text, end);
    let edited_standalone = url_word_is_standalone(&edited, edited_end);
    if original_standalone == edited_standalone {
        return false;
    }
    let (source, url_start) = if edited_standalone {
        (edited.as_str(), edited_end)
    } else {
        (text, end)
    };
    let Some(open) = open_paren_after_url(source, url_start) else {
        return false;
    };
    let Some(close) = matching_paren_in(source, open) else {
        return true;
    };
    let inside = &source[open + 1..close];
    let before_url = &source[..url_start];
    // A quote changes how the tokenizer closes the address; an interpolation
    // changes the word read in front of `(`; a comma released into a surrounding
    // call is read by the comma rules; `\//` becomes a comment after the switch.
    if inside.contains('"') || inside.contains('\'') {
        return true;
    }
    if before_url.contains("#{") {
        return true;
    }
    if inside.contains(',') && inside.contains('(') {
        return true;
    }
    if inside.contains("//") && inside.contains('\\') {
        return true;
    }
    false
}

/// Whether `url` at `url_start` is its own tokenizer word: the preceding
/// character ends a token under both PostCSS and postcss-scss tokenizers.
fn url_word_is_standalone(text: &str, url_start: usize) -> bool {
    if url_start == 0 {
        return true;
    }
    let Some(prev) = text.as_bytes().get(url_start - 1) else {
        return true;
    };
    matches!(
        *prev,
        b' ' | b'\t'
            | b'\n'
            | b'\r'
            | 0x0c
            | b'"'
            | b'\''
            | b'('
            | b')'
            | b':'
            | b';'
            | b'['
            | b']'
            | b'{'
            | b'}'
    )
}

/// Finds the `(` behind a `url` word, stepping over whitespace and a Sass
/// interpolation between the name and the parenthesis.
fn open_paren_after_url(text: &str, url_start: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut j = url_start + 3;
    while j < bytes.len() {
        match bytes[j] {
            b' ' | b'\t' => j += 1,
            b'(' => return Some(j),
            b'#' if j + 1 < bytes.len() && bytes[j + 1] == b'{' => {
                let close = text[j + 2..].find('}')?;
                j = j + 2 + close + 1;
            }
            _ => return None,
        }
    }
    None
}

/// Returns the matching `)` for `open`, skipping escaped characters.
fn matching_paren_in(text: &str, open: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut depth = 0usize;
    let mut k = open;
    while k < bytes.len() {
        if bytes[k] == b'\\' {
            k += 2;
            continue;
        }
        if bytes[k] == b'(' {
            depth += 1;
        } else if bytes[k] == b')' {
            depth -= 1;
            if depth == 0 {
                return Some(k);
            }
        }
        k += 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::StylisticDeclarationBangSpaceAfter;
    use crate::rules::CssRule;
    use crate::tester::{ExpectedWarning, FailCase, Tester, reject, reject_start};

    const NAME: &str = StylisticDeclarationBangSpaceAfter::NAME;

    fn reject_start_warnings<'a, M: Into<String>>(
        code: &'a str,
        fixed: Option<&'a str>,
        warnings: Vec<(M, (usize, usize))>,
    ) -> FailCase<'a> {
        FailCase {
            code,
            fixed,
            unfixable: fixed.is_none(),
            warnings: warnings
                .into_iter()
                .map(|(message, (line, column))| ExpectedWarning {
                    message: message.into(),
                    span: Some(((line, column), None)),
                    edit_info: None,
                })
                .collect(),
        }
    }

    fn expected_after() -> String {
        "Expected single space after \"!\"".to_owned()
    }

    fn rejected_after() -> String {
        "Unexpected whitespace after \"!\"".to_owned()
    }

    #[test]
    fn from_configuration_accepts_valid_options_and_rejects_invalid_ones() {
        assert!(
            StylisticDeclarationBangSpaceAfter::from_configuration(Some(&json!("always")), None)
                .is_some()
        );
        assert!(
            StylisticDeclarationBangSpaceAfter::from_configuration(Some(&json!("never")), None)
                .is_some()
        );
        assert!(
            StylisticDeclarationBangSpaceAfter::from_configuration(Some(&json!("unknown")), None)
                .is_none()
        );
        assert!(StylisticDeclarationBangSpaceAfter::from_configuration(None, None).is_none());
    }

    #[test]
    fn stylelint_always() {
        let pass = &[
            "a { color: pink; }",
            "a { color: pink! important; }",
            "a { color: pink ! default; }",
            "a { color: pink\n! important; }",
            "a { color: pink\r\n! optional; }",
            "a::before { content: \"!!!\" ! important; }",
            "a { color: pink /* !important */;}",
            "a { b: url(http://x) ! important; }",
            "a { b: c\\!d; } a { b: c \\!important; }",
            "a { b: c\\\\\\!d; }",
        ];
        let fail = &[
            reject_start(
                "a { color: pink!important; }",
                Some("a { color: pink! important; }"),
                expected_after(),
                (1, 16),
            ),
            reject_start(
                "a { color: pink!  global; }",
                Some("a { color: pink! global; }"),
                expected_after(),
                (1, 16),
            ),
            reject_start(
                "a { color: pink!\nimportant; }",
                Some("a { color: pink! important; }"),
                expected_after(),
                (1, 16),
            ),
            reject_start(
                "a { color: pink!\r\nexciting; }",
                Some("a { color: pink! exciting; }"),
                expected_after(),
                (1, 16),
            ),
            reject_start(
                "a { color: pink !/*comment*/important; }",
                Some("a { color: pink ! /*comment*/important; }"),
                expected_after(),
                (1, 17),
            ),
            reject_start(
                "a { color: pink !/*comment*/global; }",
                Some("a { color: pink ! /*comment*/global; }"),
                expected_after(),
                (1, 17),
            ),
            reject_start(
                "a { b: url(http://x) !important; }",
                Some("a { b: url(http://x) ! important; }"),
                expected_after(),
                (1, 22),
            ),
            reject_start(
                "a { b: myurl(//a) !important; }",
                Some("a { b: myurl(//a) ! important; }"),
                expected_after(),
                (1, 19),
            ),
            reject_start_warnings(
                "a { b: x!  !important; }",
                Some("a { b: x! ! important; }"),
                vec![(expected_after(), (1, 9)), (expected_after(), (1, 12))],
            ),
            reject_start_warnings(
                "a { b: 1px!important 2px /*c*/!important; }",
                Some("a { b: 1px! important 2px /*c*/! important; }"),
                vec![(expected_after(), (1, 11)), (expected_after(), (1, 31))],
            ),
            reject_start_warnings(
                "a { b: 1px!important//!important; }",
                Some("a { b: 1px! important//! important; }"),
                vec![(expected_after(), (1, 11)), (expected_after(), (1, 23))],
            ),
            reject_start_warnings(
                "a { b: 1px!important 2px!important; }",
                Some("a { b: 1px! important 2px! important; }"),
                vec![(expected_after(), (1, 11)), (expected_after(), (1, 25))],
            ),
            reject_start(
                "a { b: url(x!y) !important; }",
                Some("a { b: url(x!y) ! important; }"),
                expected_after(),
                (1, 17),
            ),
            reject_start(
                "a { b: 1!url(a(b)c) 2px; c: \"d\" }",
                Some("a { b: 1! url(a(b)c) 2px; c: \"d\" }"),
                expected_after(),
                (1, 9),
            ),
            reject_start(
                "a { --b: 1!url(a(b)c{d}) 2px; c: \"d\" }",
                Some("a { --b: 1! url(a(b)c{d}) 2px; c: \"d\" }"),
                expected_after(),
                (1, 11),
            ),
            reject_start(
                "a { b: f(1!url(a(b)c,d)) 2px; c: \"d\" }",
                None,
                expected_after(),
                (1, 11),
            ),
            reject_start(
                "a { color: red\\\\!important; }",
                Some("a { color: red\\\\! important; }"),
                expected_after(),
                (1, 17),
            ),
        ];
        Tester::new(NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_never() {
        let pass = &[
            "a { color: pink; }",
            "a { color: pink!important; }",
            "a { color: pink !important; }",
            "a { color: pink\n!important; }",
            "a { color: pink\r\n!important; }",
            "a { b: url(x! y) !important; }",
            "a { b: c\\! d; }",
        ];
        let fail = &[
            reject_start(
                "a { color: pink! important; }",
                Some("a { color: pink!important; }"),
                rejected_after(),
                (1, 16),
            ),
            reject_start(
                "a { color: pink!\nimportant; }",
                Some("a { color: pink!important; }"),
                rejected_after(),
                (1, 16),
            ),
            reject_start(
                "a { color: pink!\r\nimportant; }",
                Some("a { color: pink!important; }"),
                rejected_after(),
                (1, 16),
            ),
            reject_start(
                "a { color: pink ! /*comment*/important; }",
                Some("a { color: pink !/*comment*/important; }"),
                rejected_after(),
                (1, 17),
            ),
            reject_start(
                "a { color: pink ! /*comment*/global; }",
                Some("a { color: pink !/*comment*/global; }"),
                rejected_after(),
                (1, 17),
            ),
            reject_start(
                "a { b: x!  !important; }",
                Some("a { b: x!!important; }"),
                rejected_after(),
                (1, 9),
            ),
            reject_start_warnings(
                "a { b: 1px! important 2px! important; }",
                Some("a { b: 1px!important 2px!important; }"),
                vec![(rejected_after(), (1, 11)), (rejected_after(), (1, 26))],
            ),
            reject_start("a { b: 1! url(a\"b) 2px; }", None, rejected_after(), (1, 9)),
        ];
        Tester::new(NAME, json!(["never"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_always_vertical_tab() {
        let pass: &[&str] = &[];
        let fail = &[reject(
            "a { b: c !\u{b}important; }",
            Some("a { b: c ! \u{b}important; }"),
            expected_after(),
            (1, 10, 1, 11),
        )];
        Tester::new(NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_never_vertical_tab() {
        let pass: &[&str] = &[];
        let fail = &[reject(
            "a { b: c ! \u{b}important; }",
            Some("a { b: c !\u{b}important; }"),
            rejected_after(),
            (1, 10, 1, 11),
        )];
        Tester::new(NAME, json!(["never"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_always_scss() {
        let pass: &[&str] = &[];
        let fail = &[
            reject_start(
                "a { b: 1!url ( a \")\" b) 2px; c: \"d\" }",
                None,
                expected_after(),
                (1, 9),
            ),
            reject_start(
                "a { b: 1!url( \"a)\" ) 2px; c: \"d\" }",
                None,
                expected_after(),
                (1, 9),
            ),
            reject_start(
                "a { b: 1!url(a(b\"c)d\"e) ; ) 2px; c: \"d\" }",
                None,
                expected_after(),
                (1, 9),
            ),
            reject_start(
                "a { b: 1!url(a(b)c) 2px; c: \"d\" }",
                Some("a { b: 1! url(a(b)c) 2px; c: \"d\" }"),
                expected_after(),
                (1, 9),
            ),
            reject_start(
                "a { b: f(1!url(a(b)c,d)) 2px; c: \"d\" }",
                None,
                expected_after(),
                (1, 11),
            ),
            reject_start(
                "a { b: 1!url(a\\)b) 2px; c: \"d\" }",
                Some("a { b: 1! url(a\\)b) 2px; c: \"d\" }"),
                expected_after(),
                (1, 9),
            ),
            reject_start(
                "a { b: 1!url#{a}(a \")\" b) 2px; c: \"d\" }",
                None,
                expected_after(),
                (1, 9),
            ),
        ];
        Tester::new(
            "@stylistic/scss/declaration-bang-space-after",
            json!(["always"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }

    #[test]
    fn stylelint_never_scss() {
        let pass: &[&str] = &[];
        let fail = &[
            reject_start(
                "a { b: 1! url ( a\"b) 2px; c: \"d\" }",
                None,
                rejected_after(),
                (1, 9),
            ),
            reject_start(
                "a { b: 1! url( a\\// c ) 1px; c: 2px }",
                None,
                rejected_after(),
                (1, 9),
            ),
        ];
        Tester::new(
            "@stylistic/scss/declaration-bang-space-after",
            json!(["never"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }
}
