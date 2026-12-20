//! Specifies lowercase or uppercase for hex colors (`@stylistic/color-hex-case`).
//!
//! # Checked Constructs
//!
//! 1. Declaration values are scanned lexically rather than through the value parser, so raw
//!    source offsets stay exact. A `#` followed by an ASCII alphanumeric starts a word that
//!    runs over ASCII alphanumerics, `-`, `_`, non-ASCII bytes and escapes. Stylelint recases
//!    any such word that has a letter to recase, even when it is not a valid hex length or
//!    holds a non-hex letter (`#Ababa`, `#12345AA`, `#FFFFAZ`).
//! 2. Ignored: block comments, syntax line comments (`//` outside CSS), quoted strings,
//!    escapes outside identifier words, and `url(...)` addresses. A bare address is skipped
//!    to its matching `)`, while a quoted address walks the arguments after the string so a
//!    call there is still checked.
//! 3. Hash interpolation (`#$x`), strings and comments open no color. Comments are skipped
//!    with ordinary balanced `/* ... */` scanning, so a quote or star-like text inside a
//!    comment never opens a string or a nested comment, matching the upstream comment mask.
//! 4. Only ASCII letters are recased: CSS compares identifiers ASCII case-insensitively, and
//!    a non-ASCII code point such as `İ` or `ß` has no one-code-point case pair.
//! 5. The warning span and fix cover the whole `#word`; the message names the original and
//!    recased spelling.

use cow_utils::CowUtils;

use serde_json::Value;

use super::common::{NodeKind, report_charset_warning, span, tree};
use crate::{
    context::LintContext,
    diagnostic::Fix,
    rules::CssRule,
    utils::{skip_block_comment_bounded, skip_string_bounded},
};

crate::define_oxstyle_rule! {
    /// Specify lowercase or uppercase for hex colors.
    ///
    /// Primary option: `"lower"` or `"upper"`.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/color-hex-case/README.md>
    ///
    /// ### What it does
    ///
    /// Enforces the configured case for hash words in declaration values. Comments, strings,
    /// interpolation hashes and `url(...)` addresses are ignored; quoted URL arguments are
    /// still scanned after the quoted address.
    ///
    /// ### Why is this bad?
    ///
    /// Mixed hex color casing makes stylesheets inconsistent. This rule enforces one
    /// convention.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for `"lower"`:
    /// ```css
    /// a { color: #FFF; }
    /// ```
    ///
    /// Examples of **correct** code for `"lower"`:
    /// ```css
    /// a { color: #fff; }
    /// ```
    "@stylistic/color-hex-case", style, fix = fix;
    #[derive(Debug, Clone, Copy)]
    pub struct StylisticColorHexCase {
        /// `true` for `"upper"`, `false` for `"lower"`.
        upper: bool,
    }
}

impl CssRule for StylisticColorHexCase {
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
        // PostCSS treats `//` as a comment in SCSS/Less but not in plain CSS, where it can
        // be part of a URL or selector-like value.
        let line_comments = ctx.syntax != oxc_css_parser::Syntax::Css;
        let source = tree.source;
        for node in tree.nodes.iter().skip(1) {
            let NodeKind::Declaration { value_span, .. } = node.kind else {
                continue;
            };
            if value_span.start >= value_span.end {
                continue;
            }
            let base = value_span.start as usize;
            let end = (value_span.end as usize).min(source.len());
            let mut i = base;
            while i < end {
                let b = source.as_bytes()[i];
                if b == b'/' && i + 1 < end && source.as_bytes()[i + 1] == b'*' {
                    i = skip_block_comment_bounded(source.as_bytes(), i, end);
                    continue;
                }
                if line_comments && b == b'/' && i + 1 < end && source.as_bytes()[i + 1] == b'/' {
                    // A syntax line comment runs to the line break; an address opened inside
                    // it is still ignored by the upstream address scan.
                    i += 2;
                    while i < end && source.as_bytes()[i] != b'\n' {
                        i += 1;
                    }
                    continue;
                }
                if b == b'"' || b == b'\'' {
                    i = skip_string_bounded(source.as_bytes(), i, end);
                    continue;
                }
                if b == b'\\' && !looks_like_ident_escape(source, i, end) {
                    // A line continuation or standalone escape ends any word here.
                    i = skip_escape_byte(source, i, end);
                    continue;
                }
                if b == b'#' {
                    if i + 1 < end && source.as_bytes()[i + 1].is_ascii_alphanumeric() {
                        let start = i;
                        let mut j = i + 1;
                        while j < end {
                            let c = source.as_bytes()[j];
                            if c == b'\\' {
                                // A backslash followed by a line break ends the word; any other
                                // escape is part of the identifier-style word.
                                if is_line_continuation(source, j, end) {
                                    break;
                                }
                                j = skip_escape_byte(source, j, end);
                                continue;
                            }
                            if c.is_ascii_alphanumeric() || c == b'-' || c == b'_' || c >= 0x80 {
                                j += 1;
                            } else {
                                break;
                            }
                        }
                        let word = &source[start..j];
                        let expected = if self.upper {
                            word.cow_to_ascii_uppercase()
                        } else {
                            word.cow_to_ascii_lowercase()
                        };
                        if word != expected {
                            let sp = span(start, j);
                            ctx.report_with_fix(
                                Self::NAME,
                                sp,
                                format!("Expected \"{word}\" to be \"{expected}\""),
                                Fix::single(sp, expected),
                            );
                        }
                        i = j;
                        continue;
                    }
                    i += 1;
                    continue;
                }
                if is_ident_start(b) {
                    let start = i;
                    let j = scan_ident(source, i, end);
                    if j < end && source.as_bytes()[j] == b'(' {
                        let raw_name = &source[start..j];
                        if css_ident_equals(raw_name, "url")
                            && let Some(close) = find_close_paren(source, j, end)
                        {
                            let mut arg = j + 1;
                            while arg < close && source.as_bytes()[arg].is_ascii_whitespace() {
                                arg += 1;
                            }
                            let quoted =
                                arg < close && matches!(source.as_bytes()[arg], b'"' | b'\'');
                            if quoted {
                                // Quoted address: arguments after the string are walked as code.
                                i = j + 1;
                                continue;
                            }
                            i = close + 1;
                            continue;
                        }
                    }
                    i = j;
                    continue;
                }
                i += 1;
            }
        }
    }
}

/// Whether `b` can start a CSS identifier or an escaped name (`\75 rl`).
fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || matches!(b, b'_' | b'-' | b'\\') || b >= 0x80
}

/// Whether an escape at `i` belongs to an identifier word rather than ending a color word.
fn looks_like_ident_escape(source: &str, i: usize, end: usize) -> bool {
    let j = skip_escape_byte(source, i, end);
    // A hex escape followed by whitespace then a name char (e.g. `\75 rl`) or
    // any escape is part of a CSS identifier.
    if j <= i + 1 {
        return false;
    }
    let rest = &source[i + 1..j];
    if !rest.is_empty() && rest.as_bytes()[0].is_ascii_hexdigit() {
        return true;
    }
    j < end && (is_ident_char(source.as_bytes()[j]) || source.as_bytes()[j] == b'(')
}

/// Whether the backslash at `i` is followed by a line break (`\n` or `\r\n`).
fn is_line_continuation(source: &str, i: usize, end: usize) -> bool {
    if i + 1 >= end {
        return false;
    }
    let b = source.as_bytes()[i + 1];
    b == b'\n' || (b == b'\r' && i + 2 < end && source.as_bytes()[i + 2] == b'\n')
}

/// Whether `b` continues a CSS identifier word (ASCII alphanumeric, `_`, `-`, non-ASCII).
fn is_ident_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b >= 0x80
}

/// Scans a CSS identifier starting at `start`, consuming escapes and stopping before `end`.
fn scan_ident(source: &str, start: usize, end: usize) -> usize {
    let bytes = source.as_bytes();
    let mut j = start;
    while j < end {
        let c = bytes[j];
        if c == b'\\' {
            j = skip_escape_byte(source, j, end);
            continue;
        }
        if is_ident_char(c) {
            j += 1;
        } else {
            break;
        }
    }
    j
}

/// Returns the byte offset after the CSS escape starting at the backslash `i`.
fn skip_escape_byte(source: &str, i: usize, end: usize) -> usize {
    let bytes = source.as_bytes();
    let mut j = i + 1;
    if j >= end {
        return end;
    }
    if bytes[j].is_ascii_hexdigit() {
        let mut count = 0;
        while j < end && count < 6 && bytes[j].is_ascii_hexdigit() {
            j += 1;
            count += 1;
        }
        if j < end && bytes[j].is_ascii_whitespace() {
            j += 1;
        }
    } else if bytes[j] == b'\r' && j + 1 < end && bytes[j + 1] == b'\n' {
        j += 2;
    } else {
        j += 1;
    }
    j
}

/// Resolves CSS escapes in `raw` and compares the name to `expected` ASCII case-insensitively.
fn css_ident_equals(raw: &str, expected: &str) -> bool {
    let bytes = raw.as_bytes();
    let mut out = String::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            let j = skip_escape_byte(raw, i, raw.len());
            let escaped = &raw[i + 1..j];
            if !escaped.is_empty() && escaped.as_bytes()[0].is_ascii_hexdigit() {
                let hex: String = escaped
                    .chars()
                    .take_while(|c| c.is_ascii_hexdigit())
                    .collect();
                if let Ok(code) = u32::from_str_radix(&hex, 16)
                    && let Some(ch) = char::from_u32(code)
                {
                    out.push(ch);
                }
            } else if let Some(ch) = escaped.chars().next() {
                out.push(ch);
            }
            i = j;
        } else {
            out.push(char::from(bytes[i]));
            i += 1;
        }
    }
    out.eq_ignore_ascii_case(expected)
}

/// Finds the `)` matching the `(` at `open`, skipping escapes, strings and block comments.
fn find_close_paren(source: &str, open: usize, end: usize) -> Option<usize> {
    let bytes = source.as_bytes();
    let mut depth = 0usize;
    let mut i = open;
    while i < end {
        match bytes[i] {
            b'\\' => i = skip_escape_byte(source, i, end),
            b'"' | b'\'' => i = skip_string_bounded(bytes, i, end),
            b'/' if i + 1 < end && bytes[i + 1] == b'*' => {
                i = skip_block_comment_bounded(bytes, i, end);
            }
            b'(' => {
                depth += 1;
                i += 1;
            }
            b')' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(i);
                }
                i += 1;
            }
            _ => i += 1,
        }
    }
    None
}

crate::impl_rule_runner!(StylisticColorHexCase, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::StylisticColorHexCase;
    use crate::{
        rules::CssRule,
        tester::{Tester, reject, reject_warnings},
    };

    const NAME: &str = StylisticColorHexCase::NAME;

    fn expected(actual: &str, expected: &str) -> String {
        format!("Expected \"{actual}\" to be \"{expected}\"")
    }

    #[test]
    fn stylelint_lower_css() {
        let pass = &[
            "a { border-#$side: 0; }",
            "a { box-sizing: #$type-box; }",
            "a { stroke: url(#gradientA) }",
            "a { b: \\\\9 url(#FFF); }",
            "a { color: pink; }",
            "a { color: #000; }",
            "a { something: #000, #fff, #ababab; }",
            "a { color: #0000ffcc; }",
            "a { color: #00fc; }",
            "a { padding: 000; }",
            "a::before { content: \"#ABABA\"; }",
            "a { color: white /* #FFF */; }",
            "a { color: #f\u{0130}; }",
        ];
        let fail = &[
            reject(
                "a { b: url(\"x\", f(#ABC)); }",
                Some("a { b: url(\"x\", f(#abc)); }"),
                expected("#ABC", "#abc"),
                (1, 19, 1, 23),
            ),
            reject(
                "a { background: #FFF\\\nurl(a.png); }",
                Some("a { background: #fff\\\nurl(a.png); }"),
                expected("#FFF", "#fff"),
                (1, 17, 1, 21),
            ),
            reject(
                "a { color: #Ababa; }",
                Some("a { color: #ababa; }"),
                expected("#Ababa", "#ababa"),
                (1, 12, 1, 18),
            ),
            reject(
                "a { something: #000F, #fff, #ababab; }",
                Some("a { something: #000f, #fff, #ababab; }"),
                expected("#000F", "#000f"),
                (1, 16, 1, 21),
            ),
            reject(
                "a { something: #000, #FFFFAZ, #ababab; }",
                Some("a { something: #000, #ffffaz, #ababab; }"),
                expected("#FFFFAZ", "#ffffaz"),
                (1, 22, 1, 29),
            ),
            reject(
                "a { something: #000, #fff, #12345AA; }",
                Some("a { something: #000, #fff, #12345aa; }"),
                expected("#12345AA", "#12345aa"),
                (1, 28, 1, 36),
            ),
            reject(
                "a { b: #ABC /*/ #FFF */ 3; }",
                Some("a { b: #abc /*/ #FFF */ 3; }"),
                expected("#ABC", "#abc"),
                (1, 8, 1, 12),
            ),
            reject(
                "a { b: #FFF /*/ \" */ \"#FFF\"; }",
                Some("a { b: #fff /*/ \" */ \"#FFF\"; }"),
                expected("#FFF", "#fff"),
                (1, 8, 1, 12),
            ),
            // Only the ASCII letter has a one-code-point counterpart, so only it changes.
            reject(
                "a { color: #F\u{0130}; }",
                Some("a { color: #f\u{0130}; }"),
                expected("#F\u{0130}", "#f\u{0130}"),
                (1, 12, 1, 15),
            ),
        ];
        Tester::new(NAME, json!(["lower"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_upper_css() {
        let pass = &[
            "a { border-#$side: 0; }",
            "a { box-sizing: #$type-box; }",
            "a { stroke: url(#gradientA) }",
            "a { color: pink; }",
            "a { color: #000; }",
            "a { something: #000, #FFF, #ABABAB; }",
            "a { color: #0000FFCC; }",
            "a { color: #00FC; }",
            "a { padding: 000; }",
            "a::before { content: \"#ababa\"; }",
            "a { color: white /* #fff */; }",
            "a { color: #F\u{00DF}; }",
        ];
        let fail = &[
            reject(
                "a { color: #aBABA; }",
                Some("a { color: #ABABA; }"),
                expected("#aBABA", "#ABABA"),
                (1, 12, 1, 18),
            ),
            reject(
                "a { something: #000f, #FFF, #ABABAB; }",
                Some("a { something: #000F, #FFF, #ABABAB; }"),
                expected("#000f", "#000F"),
                (1, 16, 1, 21),
            ),
            reject(
                "a { something: #000, #ffffaz, #ABABAB; }",
                Some("a { something: #000, #FFFFAZ, #ABABAB; }"),
                expected("#ffffaz", "#FFFFAZ"),
                (1, 22, 1, 29),
            ),
            reject(
                "a { something: #000, #FFF, #12345aa; }",
                Some("a { something: #000, #FFF, #12345AA; }"),
                expected("#12345aa", "#12345AA"),
                (1, 28, 1, 36),
            ),
            reject(
                "a { b: x/*/*a*/#aabbcc; }",
                Some("a { b: x/*/*a*/#AABBCC; }"),
                expected("#aabbcc", "#AABBCC"),
                (1, 16, 1, 23),
            ),
            // Only the ASCII letter has a one-code-point counterpart, so only it changes.
            reject(
                "a { color: #f\u{00DF}; }",
                Some("a { color: #F\u{00DF}; }"),
                expected("#f\u{00DF}", "#F\u{00DF}"),
                (1, 12, 1, 15),
            ),
        ];
        Tester::new(NAME, json!(["upper"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_scss_lower() {
        let pass = &["a { b: #aabbcc // #DDEEFF\n\t#00112a; }"];
        let fail = &[
            reject_warnings(
                "a { b: #AABBCC // #DDEEFF\n\t#00112A; }",
                Some("a { b: #aabbcc // #DDEEFF\n\t#00112a; }"),
                vec![
                    (expected("#AABBCC", "#aabbcc"), (1, 8, 1, 15)),
                    (expected("#00112A", "#00112a"), (2, 2, 2, 9)),
                ],
            ),
            reject(
                "$m: (\n\t// c\n\t'a': 1,\n\t'b': #FFF\n);",
                Some("$m: (\n\t// c\n\t'a': 1,\n\t'b': #fff\n);"),
                expected("#FFF", "#fff"),
                (4, 7, 4, 11),
            ),
        ];
        Tester::new(
            "@stylistic/scss/color-hex-case",
            json!(["lower"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }

    #[test]
    fn stylelint_less_lower() {
        let pass = &[
            "a { b: u\\rl(#AABBCC); }",
            "a { b: \\75 rl(#AABBCC); }",
            "a { b: #aabbcc // #DDEEFF\n\t#00112a; }",
            "a { b: 1px // url(\n\t#aabbcc); }",
        ];
        let fail = &[
            reject_warnings(
                "a { b: #AABBCC // #DDEEFF\n\t#00112A; }",
                Some("a { b: #aabbcc // #DDEEFF\n\t#00112a; }"),
                vec![
                    (expected("#AABBCC", "#aabbcc"), (1, 8, 1, 15)),
                    (expected("#00112A", "#00112a"), (2, 2, 2, 9)),
                ],
            ),
            reject_warnings(
                "a { b: f(#AABBCC // c) calc(\n\t#DDEEFF); }",
                Some("a { b: f(#aabbcc // c) calc(\n\t#ddeeff); }"),
                vec![
                    (expected("#AABBCC", "#aabbcc"), (1, 10, 1, 17)),
                    (expected("#DDEEFF", "#ddeeff"), (2, 2, 2, 9)),
                ],
            ),
        ];
        Tester::new(
            "@stylistic/less/color-hex-case",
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
            assert!(StylisticColorHexCase::from_configuration(Some(&primary), None).is_none());
        }
        assert!(StylisticColorHexCase::from_configuration(None, None).is_none());
        assert!(StylisticColorHexCase::from_configuration(Some(&json!("lower")), None).is_some());
        assert!(StylisticColorHexCase::from_configuration(Some(&json!("upper")), None).is_some());
    }
}
