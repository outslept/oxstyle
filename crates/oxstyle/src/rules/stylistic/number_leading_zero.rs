//! `@stylistic/number-leading-zero` - require or disallow a leading zero for fractions less than 1.
//!
//! Walks declaration values and at-rule parameters (skipping `@import` paths; Less variables
//! are at-rule params here) with a scanner that mirrors `postcss-value-parser`: comments,
//! strings and bare `url()` addresses are skipped, while arguments behind a quoted address
//! are still code. Each word's first fraction match is reported; SCSS/Less `//` comments end
//! at their language's line break.

use oxc_css_parser::{Span, Syntax};
use serde_json::Value;

use super::common::{NodeKind, point, report_charset_warning, span, tree};
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Require or disallow a leading zero for fractional numbers less than 1.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/number-leading-zero/README.md>
    ///
    /// ### What it does
    ///
    /// Enforces `"always"` or `"never"` for the zero before a fraction's decimal point in
    /// declaration values and at-rule parameters. Values inside comments, strings and bare
    /// `url()` addresses are ignored; the first matching fraction in each value-parser word
    /// is reported. Autofix inserts one zero or removes the run of leading zeros.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for `"always"`:
    /// ```css
    /// a { line-height: .5; }
    /// ```
    ///
    /// Examples of **correct** code for `"always"`:
    /// ```css
    /// a { line-height: 0.5; }
    /// ```
    "@stylistic/number-leading-zero", style, fix = fix;
    #[derive(Debug, Clone, Copy)]
    pub struct StylisticNumberLeadingZero {
        /// `true` for `"always"`, `false` for `"never"`.
        always: bool,
    }
}

impl CssRule for StylisticNumberLeadingZero {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let always = match primary?.as_str()? {
            "always" => true,
            "never" => false,
            _ => return None,
        };
        Some(Self { always })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        report_charset_warning(ctx, Self::NAME);
        let tree = tree(ctx);
        let syntax = ctx.syntax;
        let mut jobs: Vec<(Span, String)> = Vec::new();
        for node in tree.nodes.iter().skip(1) {
            match node.kind {
                NodeKind::AtRule {
                    name, params_span, ..
                } => {
                    // `@import` paths hold dots/fractions that are file names, not numbers.
                    if name.eq_ignore_ascii_case("import") {
                        continue;
                    }
                    if params_span.end > params_span.start {
                        let text = tree
                            .source
                            .get(params_span.start as usize..params_span.end as usize)
                            .unwrap_or("");
                        jobs.push((params_span, text.to_owned()));
                    }
                }
                NodeKind::Declaration { value_span, .. } if value_span.end > value_span.start => {
                    let text = tree
                        .source
                        .get(value_span.start as usize..value_span.end as usize)
                        .unwrap_or("");
                    jobs.push((value_span, text.to_owned()));
                }
                _ => {}
            }
        }
        for (node_span, text) in jobs {
            let base = node_span.start as usize;
            let words = number_words(&text, syntax);
            for (wstart, wend) in words {
                let word = &text[wstart..wend];
                // The upstream regexes only match a fraction with a decimal point.
                if !word.contains('.') {
                    continue;
                }
                if self.always {
                    let Some((dot_rel, _)) = find_fraction_without_leading_zero(word) else {
                        continue;
                    };
                    let index = base + wstart + dot_rel;
                    ctx.report_with_fix(
                        Self::NAME,
                        point(index),
                        "Expected a leading zero",
                        Fix::single(span(index, index), "0"),
                    );
                } else {
                    let Some((zeros_rel, zeros_len)) = find_fraction_with_leading_zeros(word)
                    else {
                        continue;
                    };
                    let index = base + wstart + zeros_rel;
                    ctx.report_with_fix(
                        Self::NAME,
                        point(index),
                        "Unexpected leading zero",
                        Fix::delete(span(index, index + zeros_len)),
                    );
                }
            }
        }
    }
}

crate::impl_rule_runner!(StylisticNumberLeadingZero, run_once);

pub(super) fn is_css_whitespace(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0c)
}

/// Characters that end a `postcss-value-parser` word outside `calc()`.
fn is_value_word_delimiter(b: u8) -> bool {
    is_css_whitespace(b) || matches!(b, b'"' | b'\'' | b'(' | b')' | b',' | b'/' | b':')
}

/// Finds the first `(?:\D|^)(\.\d+)` match in a word, returning the dot and fraction lengths.
pub(super) fn find_fraction_without_leading_zero(word: &str) -> Option<(usize, usize)> {
    let bytes = word.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'.' && i + 1 < bytes.len() && bytes[i + 1].is_ascii_digit() {
            let valid_start = i == 0 || !bytes[i - 1].is_ascii_digit();
            if valid_start {
                let mut j = i + 1;
                while j < bytes.len() && bytes[j].is_ascii_digit() {
                    j += 1;
                }
                return Some((i, j - i));
            }
        }
        i += 1;
    }
    None
}

/// Finds the first `(?:\D|^)(0+)(\.\d+)` match, returning the start and length of the zeros.
pub(super) fn find_fraction_with_leading_zeros(word: &str) -> Option<(usize, usize)> {
    let bytes = word.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'0' {
            let start = i;
            let mut zeros_end = i;
            while zeros_end < bytes.len() && bytes[zeros_end] == b'0' {
                zeros_end += 1;
            }
            if zeros_end < bytes.len()
                && bytes[zeros_end] == b'.'
                && zeros_end + 1 < bytes.len()
                && bytes[zeros_end + 1].is_ascii_digit()
            {
                let valid_start = start == 0 || !bytes[start - 1].is_ascii_digit();
                if valid_start {
                    return Some((start, zeros_end - start));
                }
            }
        }
        i += 1;
    }
    None
}

/// Finds the first `\.(\d{0,100}?)(0+)(?:\D|$)` match, mirroring the upstream lazy group:
/// returns the digits start, the kept digit count and the trailing-zero count.
pub(super) fn find_fraction_with_trailing_zeros(word: &str) -> Option<(usize, usize, usize)> {
    let bytes = word.as_bytes();
    let mut dot = 0usize;
    while dot < bytes.len() {
        if bytes[dot] != b'.' {
            dot += 1;
            continue;
        }
        let digits_start = dot + 1;
        let mut group1_len = 0usize;
        loop {
            let zeros_start = digits_start + group1_len;
            if zeros_start < bytes.len() && bytes[zeros_start] == b'0' {
                let mut zeros_end = zeros_start;
                while zeros_end < bytes.len() && bytes[zeros_end] == b'0' {
                    zeros_end += 1;
                }
                let terminated = zeros_end == bytes.len() || !bytes[zeros_end].is_ascii_digit();
                if terminated {
                    return Some((digits_start, group1_len, zeros_end - zeros_start));
                }
            }
            if zeros_start >= bytes.len() || !bytes[zeros_start].is_ascii_digit() {
                break;
            }
            if group1_len >= 100 {
                break;
            }
            group1_len += 1;
        }
        dot += 1;
    }
    None
}

/// A `url(` call found in the value, before deciding whether its address is quoted.
pub(super) struct UrlCall {
    open: usize,
    quoted: bool,
}

/// Reads one CSS identifier character, resolving hex/single-character escapes.
fn read_identifier_char(text: &str, index: usize, end: usize) -> Option<(char, usize)> {
    let bytes = text.as_bytes();
    if index >= end {
        return None;
    }
    if bytes[index] != b'\\' {
        let ch = text.get(index..end)?.chars().next()?;
        return Some((ch, index + ch.len_utf8()));
    }
    let next = index + 1;
    if next >= end {
        return None;
    }
    if matches!(bytes[next], b'\n' | b'\r' | 0x0c) {
        return None;
    }
    if bytes[next].is_ascii_hexdigit() {
        let mut j = next;
        let mut count = 0;
        while j < end && count < 6 && bytes[j].is_ascii_hexdigit() {
            j += 1;
            count += 1;
        }
        let hex = &text[next..j];
        let code = u32::from_str_radix(hex, 16).ok().unwrap_or(0);
        let ch = char::from_u32(code)
            .filter(|c| *c != '\0')
            .unwrap_or('\u{fffd}');
        if j < end {
            if bytes[j] == b'\r' && j + 1 < end && bytes[j + 1] == b'\n' {
                j += 2;
            } else if is_css_whitespace(bytes[j]) {
                j += 1;
            }
        }
        return Some((ch, j));
    }
    let ch = text.get(next..end)?.chars().next()?;
    Some((ch, next + ch.len_utf8()))
}

/// Recognizes a `url(` call whose name may be spelled with CSS escapes (`u\rl(`, `\75 rl(`)
/// and whose name stands at a word boundary, matching `namesAnAddress`/`opensAnAddress`.
fn match_url_call(text: &str, start: usize, end: usize) -> Option<UrlCall> {
    let bytes = text.as_bytes();
    if start >= end {
        return None;
    }
    if start > 0 {
        let prev = bytes[start - 1];
        if prev.is_ascii_alphanumeric()
            || prev == b'_'
            || prev == b'-'
            || prev == b'\\'
            || prev >= 0x80
        {
            return None;
        }
    }
    let mut i = start;
    for letter in ['u', 'r', 'l'] {
        let (ch, next) = read_identifier_char(text, i, end)?;
        if !ch.eq_ignore_ascii_case(&letter) {
            return None;
        }
        i = next;
    }
    if i >= end || bytes[i] != b'(' {
        return None;
    }
    let open = i;
    let mut j = open + 1;
    while j < end && is_css_whitespace(bytes[j]) {
        j += 1;
    }
    let quoted = j < end && matches!(bytes[j], b'"' | b'\'');
    Some(UrlCall { open, quoted })
}

/// Finds the balancing `)` for a value-parser function, skipping strings, comments and
/// escapes; an unclosed call runs to the end of the value.
fn find_matching_close(text: &str, open: usize, end: usize) -> usize {
    let bytes = text.as_bytes();
    let mut depth = 0usize;
    let mut i = open;
    let mut quote: Option<u8> = None;
    while i < end {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == b'\\' {
                i = (i + 2).min(end);
                continue;
            }
            if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        match b {
            b'"' | b'\'' => quote = Some(b),
            b'/' if i + 1 < end && bytes[i + 1] == b'*' => {
                if let Some(rel) = text[i + 2..end].find("*/") {
                    i += 2 + rel + 2;
                    continue;
                }
                return end;
            }
            b'\\' => {
                i = (i + 2).min(end);
                continue;
            }
            b'(' => depth += 1,
            b')' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return i;
                }
            }
            _ => {}
        }
        i += 1;
    }
    end
}

/// Skips a quoted string, honoring backslash escapes, to its closing quote or the limit.
fn skip_string(text: &str, start: usize, end: usize) -> usize {
    let bytes = text.as_bytes();
    let quote = bytes[start];
    let mut i = start + 1;
    while i < end {
        if bytes[i] == b'\\' {
            i = (i + 2).min(end);
            continue;
        }
        if bytes[i] == quote {
            return i + 1;
        }
        i += 1;
    }
    end
}

fn is_ident_start_byte(b: u8) -> bool {
    b.is_ascii_alphabetic() || matches!(b, b'_' | b'-' | b'\\') || b >= 0x80
}

/// Skips a CSS escape as part of a word (hex digits plus one optional whitespace character,
/// or one escaped code point).
fn skip_css_escape(text: &str, index: usize, end: usize) -> usize {
    let bytes = text.as_bytes();
    let next = index + 1;
    if next >= end {
        return end;
    }
    if bytes[next] == b'\n' || bytes[next] == b'\r' || bytes[next] == 0x0c {
        return next;
    }
    if bytes[next].is_ascii_hexdigit() {
        let mut j = next;
        let mut count = 0;
        while j < end && count < 6 && bytes[j].is_ascii_hexdigit() {
            j += 1;
            count += 1;
        }
        if j < end {
            if bytes[j] == b'\r' && j + 1 < end && bytes[j + 1] == b'\n' {
                j += 2;
            } else if is_css_whitespace(bytes[j]) {
                j += 1;
            }
        }
        return j;
    }
    let ch_len = text
        .get(next..end)
        .and_then(|s| s.chars().next())
        .map_or(1, char::len_utf8);
    (next + ch_len).min(end)
}

/// End of a `//` comment: line feed or carriage return, plus form feed under SCSS.
fn inline_comment_end(syntax: Syntax, text: &str, start: usize, end: usize) -> usize {
    let bytes = text.as_bytes();
    let mut i = start + 2;
    while i < end {
        let b = bytes[i];
        if b == b'\n' || b == b'\r' || (syntax == Syntax::Scss && b == 0x0c) {
            return i;
        }
        i += 1;
    }
    end
}

/// Finds a bare `url(` inside an inline comment and returns the index behind its closing `)`.
///
/// `postcss-value-parser` does not understand comments, so a `url(` in a `//` comment still
/// opens a function node whose children reach past the comment's line break; the rule passes
/// over that address as it does any other bare address.
fn url_in_inline_comment(text: &str, start: usize, end: usize) -> Option<usize> {
    let mut i = start;
    while i < end {
        let b = text.as_bytes()[i];
        if is_ident_start_byte(b)
            && let Some(call) = match_url_call(text, i, end)
        {
            if !call.quoted {
                return Some(find_matching_close(text, call.open, text.len()) + 1);
            }
            i = call.open + 1;
            continue;
        }
        i += 1;
    }
    None
}

/// Splits a node value into `postcss-value-parser`-like words, skipping comments, strings
/// and bare `url()` addresses. Quoted addresses leave their string skipped and their trailing
/// arguments are still walked as ordinary code. Only byte ranges of words are returned.
pub(super) fn number_words(text: &str, syntax: Syntax) -> Vec<(usize, usize)> {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut words = Vec::new();
    let mut word_start: Option<usize> = None;
    let mut i = 0usize;
    let flush = |word_start: &mut Option<usize>, end: usize, words: &mut Vec<(usize, usize)>| {
        if let Some(start) = word_start.take()
            && start < end
        {
            words.push((start, end));
        }
    };
    while i < len {
        let b = bytes[i];
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            flush(&mut word_start, i, &mut words);
            if let Some(rel) = text[i + 2..].find("*/") {
                i = i + 2 + rel + 2;
            } else {
                i = len;
            }
            continue;
        }
        if syntax != Syntax::Css && b == b'/' && i + 1 < len && bytes[i + 1] == b'/' {
            flush(&mut word_start, i, &mut words);
            let comment_end = inline_comment_end(syntax, text, i, len);
            // A bare address opened in the comment text extends past the line break.
            if let Some(after_url) = url_in_inline_comment(text, i + 2, comment_end) {
                i = after_url.max(comment_end);
            } else {
                i = comment_end;
            }
            continue;
        }
        if b == b'"' || b == b'\'' {
            flush(&mut word_start, i, &mut words);
            i = skip_string(text, i, len);
            continue;
        }
        if is_ident_start_byte(b)
            && let Some(call) = match_url_call(text, i, len)
        {
            flush(&mut word_start, i, &mut words);
            if call.quoted {
                // A quoted address leaves what stands behind the string as arguments.
                i = call.open + 1;
            } else {
                let close = find_matching_close(text, call.open, len);
                i = if close < len { close + 1 } else { len };
            }
            continue;
        }
        // An escape inside a word keeps its escaped character in the same word.
        if b == b'\\' && word_start.is_some() {
            i = skip_css_escape(text, i, len);
            continue;
        }
        if is_value_word_delimiter(b) {
            flush(&mut word_start, i, &mut words);
            i += 1;
            continue;
        }
        if word_start.is_none() {
            word_start = Some(i);
        }
        i += 1;
    }
    flush(&mut word_start, len, &mut words);
    words
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::StylisticNumberLeadingZero;
    use crate::tester::{ExpectedWarning, FailCase, Tester, reject_start};

    const NAME: &str = StylisticNumberLeadingZero::NAME;
    const SCSS_NAME: &str = "@stylistic/scss/number-leading-zero";
    const LESS_NAME: &str = "@stylistic/less/number-leading-zero";
    const EXPECTED: &str = "Expected a leading zero";
    const REJECTED: &str = "Unexpected leading zero";

    /// Builds a reject case asserting only start line/column for each warning, like the upstream fixtures.
    fn reject_starts<'a>(
        code: &'a str,
        fixed: impl Into<Option<&'a str>>,
        warnings: &[(&str, (usize, usize))],
    ) -> FailCase<'a> {
        let fixed = fixed.into();
        FailCase {
            code,
            fixed,
            unfixable: fixed.is_none(),
            warnings: warnings
                .iter()
                .map(|&(message, (line, column))| ExpectedWarning {
                    message: message.to_owned(),
                    span: Some(((line, column), None)),
                    edit_info: None,
                })
                .collect(),
        }
    }

    #[test]
    fn stylelint_always() {
        let pass = [
            "a { margin: 0; }",
            "a { line-height: 2; }",
            "a { margin: 2px; }",
            "a { line-height: 0.5; }",
            "a { line-height: -0.5; }",
            "a { margin: 0.5px; }",
            "a { margin: 0.5em; }",
            "a { line-height: 1.5; }",
            "a { margin: 1.5px; }",
            "a { line-height: 10.5; }",
            "a { margin: 10.5px; }",
            "a { margin: 0.3em 0.123px 0.999999px; }",
            "a { transform: translate(0.4px, 0.8px); }",
            "@media (min-width: 0.01em)",
            "a { background: url(data:image/svg+xml;...0.5); }",
            "a { background: uRl(data:image/svg+xml;...0.5); }",
            "a { background: URL(data:image/svg+xml;...0.5); }",
            "a { b: x\\\\9 url(.5); }",
            "@import 'testfile.0.3.css'",
            "@iMpOrT 'testfile.0.3.css'",
            "@IMPORT 'testfile.0.3.css'",
            "a { margin: 0.5em /*.6em*/ 0.7em; }",
            "a::before { content: \".9em\"; }",
            "a { my-string: \".1\"; }",
        ];
        let fail = [
            reject_start(
                "a { b: url(\"x\", f(.5)); }",
                Some("a { b: url(\"x\", f(0.5)); }"),
                EXPECTED,
                (1, 19),
            ),
            reject_start(
                "a { line-height: .5; }",
                Some("a { line-height: 0.5; }"),
                EXPECTED,
                (1, 18),
            ),
            reject_start(
                "a { line-height: -.5; }",
                Some("a { line-height: -0.5; }"),
                EXPECTED,
                (1, 19),
            ),
            reject_start(
                "a { margin: .5px; }",
                Some("a { margin: 0.5px; }"),
                EXPECTED,
                (1, 13),
            ),
            reject_start(
                "a { margin: 1px .5px; }",
                Some("a { margin: 1px 0.5px; }"),
                EXPECTED,
                (1, 17),
            ),
            reject_start(
                "a { transform: translate(.4px, 2px); }",
                Some("a { transform: translate(0.4px, 2px); }"),
                EXPECTED,
                (1, 26),
            ),
            reject_start(
                "a { transform: translate(2px, .4px); }",
                Some("a { transform: translate(2px, 0.4px); }"),
                EXPECTED,
                (1, 31),
            ),
            reject_starts(
                "a { transform: translate(.4px, .8px); }",
                Some("a { transform: translate(0.4px, 0.8px); }"),
                &[(EXPECTED, (1, 26)), (EXPECTED, (1, 32))],
            ),
            reject_start(
                "@media (min-width: .01em)",
                Some("@media (min-width: 0.01em)"),
                EXPECTED,
                (1, 20),
            ),
            reject_start(
                "a { b: 1px /* c */ .50em; }",
                Some("a { b: 1px /* c */ 0.50em; }"),
                EXPECTED,
                (1, 20),
            ),
            reject_starts(
                "a { b: .50px /* c */ .50em .5rem; }",
                Some("a { b: 0.50px /* c */ 0.50em 0.5rem; }"),
                &[(EXPECTED, (1, 8)), (EXPECTED, (1, 22)), (EXPECTED, (1, 28))],
            ),
            reject_start(
                "a { b: .5 /*/ .5 */ 3; }",
                Some("a { b: 0.5 /*/ .5 */ 3; }"),
                EXPECTED,
                (1, 8),
            ),
            reject_start(
                "a { b: .5 /*/ \" */ \".5\"; }",
                Some("a { b: 0.5 /*/ \" */ \".5\"; }"),
                EXPECTED,
                (1, 8),
            ),
        ];
        Tester::new(NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_never() {
        let pass = [
            "a { margin: 0; }",
            "a { line-height: 2; }",
            "a { margin: 2px; }",
            "a { line-height: .5; }",
            "a { line-height: -.5; }",
            "a { margin: .5px; }",
            "a { margin: .5em; }",
            "a { line-height: 1.5; }",
            "a { margin: 1.5px; }",
            "a { line-height: 10.5; }",
            "a { margin: 10.5px; }",
            "a { margin: .3em .123px .999999px; }",
            "a { transform: translate(.4px, .8px); }",
            "a { background: url(data:image/svg+xml;...0.5); }",
            "a { background: uRl(data:image/svg+xml;...0.5); }",
            "a { background: URL(data:image/svg+xml;...0.5); }",
            "@import 'testfile.0.3.css'",
            "@iMpOrT 'testfile.0.3.css'",
            "@IMPORT 'testfile.0.3.css'",
        ];
        let fail = [
            reject_start(
                "a { line-height: 0.5; }",
                Some("a { line-height: .5; }"),
                REJECTED,
                (1, 18),
            ),
            reject_start(
                "a { line-height: -0.5; }",
                Some("a { line-height: -.5; }"),
                REJECTED,
                (1, 19),
            ),
            reject_start(
                "a { margin: 0.5px; }",
                Some("a { margin: .5px; }"),
                REJECTED,
                (1, 13),
            ),
            reject_start(
                "a { margin: 1px 0.5px; }",
                Some("a { margin: 1px .5px; }"),
                REJECTED,
                (1, 17),
            ),
            reject_start(
                "a { transform: translate(0.4px, 2px); }",
                Some("a { transform: translate(.4px, 2px); }"),
                REJECTED,
                (1, 26),
            ),
            reject_start(
                "a { transform: translate(2px, 0.8px); }",
                Some("a { transform: translate(2px, .8px); }"),
                REJECTED,
                (1, 31),
            ),
            reject_starts(
                "a { transform: translate(0.4px, 0.8px); }",
                Some("a { transform: translate(.4px, .8px); }"),
                &[(REJECTED, (1, 26)), (REJECTED, (1, 33))],
            ),
            reject_start(
                "a { line-height: 000.5; }",
                Some("a { line-height: .5; }"),
                REJECTED,
                (1, 18),
            ),
            reject_start(
                "@media (min-width: 0.01em)",
                Some("@media (min-width: .01em)"),
                REJECTED,
                (1, 20),
            ),
            reject_start(
                "a { b: 1px /* c */ 0.50em; }",
                Some("a { b: 1px /* c */ .50em; }"),
                REJECTED,
                (1, 20),
            ),
            reject_start(
                "@media (min-width: 0.5px /* c */) { a { b: c; } }",
                Some("@media (min-width: .5px /* c */) { a { b: c; } }"),
                REJECTED,
                (1, 20),
            ),
            reject_start(
                "a { b: 0.5 /*/ 0.5 */ 3; }",
                Some("a { b: .5 /*/ 0.5 */ 3; }"),
                REJECTED,
                (1, 8),
            ),
        ];
        Tester::new(NAME, json!(["never"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn scss_always_inline_comments() {
        let pass = [
            "a { b: 0.5px // .5px\n\t0.5em; }",
            "@media (min-width: 1px // .5px\n) { a { b: c } }",
        ];
        let fail = [reject_starts(
            "a { b: .50px // c\n\t.5em; }",
            Some("a { b: 0.50px // c\n\t0.5em; }"),
            &[(EXPECTED, (1, 8)), (EXPECTED, (2, 2))],
        )];
        Tester::new(SCSS_NAME, json!(["always"]), pass, fail)
            .with_custom_syntax("postcss-scss")
            .with_fix(true)
            .test();
    }

    #[test]
    fn scss_never_inline_comments() {
        let pass = [
            "a { b: .5px // 0.5px\n\t.5em; }",
            "@media (min-width: 1px // 0.5px\n) { a { b: c } }",
        ];
        let fail = [reject_start(
            "a { b: 1px // c\n\t0.5em; }",
            Some("a { b: 1px // c\n\t.5em; }"),
            REJECTED,
            (2, 2),
        )];
        Tester::new(SCSS_NAME, json!(["never"]), pass, fail)
            .with_custom_syntax("postcss-scss")
            .with_fix(true)
            .test();
    }

    #[test]
    fn less_always_inline_comments() {
        let pass = [
            "a { b: 0.5px // .5px\n\t0.5em; }",
            "@media (min-width: 1px // .5px\n) { a { b: c } }",
        ];
        let fail = [reject_start(
            "@foo: .5px;",
            Some("@foo: 0.5px;"),
            EXPECTED,
            (1, 7),
        )];
        Tester::new(LESS_NAME, json!(["always"]), pass, fail)
            .with_custom_syntax("postcss-less")
            .with_fix(true)
            .test();
    }

    #[test]
    fn less_never_address_and_comments() {
        let pass = [
            "a { b: u\\rl(0.5px); }",
            "a { b: \\75 rl(0.5px); }",
            "@media (min-width: 1px // 0.5px\n) { a { b: c } }",
            "a { b: 1px // url(\n\t0.50px); }",
        ];
        let fail = [
            reject_starts(
                "a { b: f(0.5px // c) calc(\n\t0.5em); }",
                Some("a { b: f(.5px // c) calc(\n\t.5em); }"),
                &[(REJECTED, (1, 10)), (REJECTED, (2, 2))],
            ),
            reject_starts(
                "a { b: 0.5px // 0.5px\n\t0.5em; }",
                Some("a { b: .5px // 0.5px\n\t.5em; }"),
                &[(REJECTED, (1, 8)), (REJECTED, (2, 2))],
            ),
            reject_start("@foo: 0.5px;", Some("@foo: .5px;"), REJECTED, (1, 7)),
            reject_start(
                "a { b: 0.5px // c\n\t; }",
                Some("a { b: .5px // c\n\t; }"),
                REJECTED,
                (1, 8),
            ),
            reject_starts(
                "@foo: 0.5px /* c */ 0.5em;",
                Some("@foo: .5px /* c */ .5em;"),
                &[(REJECTED, (1, 7)), (REJECTED, (1, 21))],
            ),
        ];
        Tester::new(LESS_NAME, json!(["never"]), pass, fail)
            .with_custom_syntax("postcss-less")
            .with_fix(true)
            .test();
    }

    #[test]
    fn less_always_colon_prefixed_value() {
        let pass: [&str; 0] = [];
        let fail = [reject_start(
            "@v: : .5px;",
            Some("@v: : 0.5px;"),
            EXPECTED,
            (1, 7),
        )];
        Tester::new(LESS_NAME, json!(["always"]), pass, fail)
            .with_custom_syntax("postcss-less")
            .with_fix(true)
            .test();
    }
}
