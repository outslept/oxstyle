//! Byte-level skipping primitives shared by every scanner in this module.
//!
//! All offsets are byte indices into UTF-8 text. A `limit` is an exclusive upper
//! bound: nothing at or after it is read. A `//` line comment is recognized unless
//! it directly follows `:` or `(`, which keeps unquoted `url(http://...)` and
//! `url(//cdn/x.png)` intact.

use crate::utils::text::{skip_comment, skip_quoted};
use oxc_css_parser::Span;

/// Maximum nesting depth followed by recursive scanners. Deeper content is
/// skipped instead of recursed into, so hostile input cannot overflow the stack.
pub(super) const MAX_NESTING: usize = 256;

/// CSS form feed (`\f`) byte.
pub(super) const FORM_FEED: u8 = 0x0c;

/// First byte of a non-ASCII UTF-8 sequence.
pub(super) const NON_ASCII_BYTE: u8 = 0x80;

/// Maximum number of hexadecimal digits in a CSS escape.
pub(super) const MAX_HEX_ESCAPE_DIGITS: usize = 6;

/// Builds a [`Span`], saturating offsets that do not fit in `u32`.
#[inline]
#[must_use]
pub(super) fn byte_span(start: usize, end: usize) -> Span {
    Span {
        start: u32::try_from(start).unwrap_or(u32::MAX),
        end: u32::try_from(end).unwrap_or(u32::MAX),
    }
}

/// If a `//` line comment starts at `pos`, returns the index of the line break
/// that ends it (or `limit`).
///
/// `start` is the first index of the scanned window: a comment exactly at `start`
/// is always recognized because the byte before it is outside the window.
#[inline]
pub(super) fn line_comment_end(
    bytes: &[u8],
    pos: usize,
    start: usize,
    limit: usize,
) -> Option<usize> {
    if pos + 1 >= limit || bytes[pos] != b'/' || bytes[pos + 1] != b'/' {
        return None;
    }
    if pos > start && matches!(bytes[pos - 1], b':' | b'(') {
        return None;
    }
    let from = pos + 2;
    Some(memchr::memchr(b'\n', &bytes[from..limit]).map_or(limit, |offset| from + offset))
}

/// If a block or line comment starts at `pos`, returns the index after it
/// (for a line comment: the index of its line break).
#[inline]
pub(super) fn skip_any_comment(
    bytes: &[u8],
    pos: usize,
    start: usize,
    limit: usize,
) -> Option<usize> {
    if pos + 1 >= limit || bytes[pos] != b'/' {
        return None;
    }
    match bytes[pos + 1] {
        b'*' => Some(skip_block_comment_bounded(bytes, pos, limit)),
        b'/' => line_comment_end(bytes, pos, start, limit),
        _ => None,
    }
}

/// Skips a `/* ... */` block comment starting at `pos` within `..limit`.
#[inline]
#[must_use]
pub fn skip_block_comment_bounded(bytes: &[u8], pos: usize, limit: usize) -> usize {
    skip_comment(&bytes[..limit.min(bytes.len())], pos)
}

/// Skips a `// ...` single-line comment starting at `pos` within `..limit`.
/// Returns the index of the terminating line break, or `limit`.
#[inline]
#[must_use]
pub fn skip_line_comment_bounded(bytes: &[u8], mut pos: usize, limit: usize) -> usize {
    pos = (pos + 2).min(limit);
    while pos < limit && bytes[pos] != b'\n' {
        pos += 1;
    }
    pos
}

/// Skips a quoted string literal starting at `pos` within `..limit`.
#[inline]
#[must_use]
pub fn skip_string_bounded(bytes: &[u8], pos: usize, limit: usize) -> usize {
    skip_quoted(&bytes[..limit.min(bytes.len())], pos)
}

/// If `pos` starts a block comment (`/*`), a line comment (`//`, unless it follows
/// `:` or `(` inside the window starting at `start`), or a quoted string, returns
/// the byte index immediately after it.
#[inline]
#[must_use]
pub fn skip_comment_or_string_bounded(
    bytes: &[u8],
    pos: usize,
    start: usize,
    limit: usize,
) -> Option<usize> {
    match bytes[pos] {
        b'/' => skip_any_comment(bytes, pos, start, limit),
        b'"' | b'\'' => Some(skip_string_bounded(bytes, pos, limit)),
        _ => None,
    }
}

/// Advances past ASCII whitespace, `/* ... */` block comments, and `// ...`
/// line comments within `from..limit`.
#[must_use]
pub fn skip_ws_and_comments_bounded(bytes: &[u8], from: usize, limit: usize) -> usize {
    let mut pos = from;
    while pos < limit {
        let b = bytes[pos];
        if b.is_ascii_whitespace() {
            pos += 1;
        } else if b == b'/'
            && let Some(next) = skip_any_comment(bytes, pos, from, limit)
        {
            pos = next;
        } else {
            break;
        }
    }
    pos
}

/// Finds the matching `)` for an opening `(` at `open_paren_pos` within `..limit`,
/// skipping escapes, comments, and strings.
#[must_use]
pub fn find_matching_paren_bounded(
    bytes: &[u8],
    open_paren_pos: usize,
    limit: usize,
) -> Option<usize> {
    let mut depth = 0usize;
    let mut pos = open_paren_pos;
    while pos < limit {
        let b = bytes[pos];
        if b == b'\\' {
            pos = (pos + 2).min(limit);
            continue;
        }
        if let Some(next) = skip_comment_or_string_bounded(bytes, pos, open_paren_pos, limit) {
            pos = next;
            continue;
        }
        if b == b'(' {
            depth += 1;
        } else if b == b')' {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                return Some(pos);
            }
        }
        pos += 1;
    }
    None
}

/// Finds the matching `}` for an opening `{` at `open_brace_pos` within `..limit`,
/// skipping escapes, comments, and strings.
#[must_use]
pub fn find_matching_brace_bounded(
    bytes: &[u8],
    open_brace_pos: usize,
    limit: usize,
) -> Option<usize> {
    let mut depth = 0usize;
    let mut pos = open_brace_pos;
    while pos < limit {
        match bytes[pos] {
            b'\\' => {
                pos = (pos + 2).min(limit);
                continue;
            }
            b'/' | b'"' | b'\'' => {
                if let Some(next) = skip_comment_or_string_bounded(bytes, pos, 0, limit) {
                    pos = next;
                    continue;
                }
            }
            b'{' => depth += 1,
            b'}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(pos);
                }
            }
            _ => {}
        }
        pos += 1;
    }
    None
}

/// If `bytes[open]` is `{`, finds its matching `}` within `..end` and returns the
/// index immediately after it.
#[inline]
pub(super) fn skip_interpolation_brace(bytes: &[u8], open: usize, end: usize) -> Option<usize> {
    if open >= end || bytes[open] != b'{' {
        return None;
    }
    find_matching_brace_bounded(bytes, open, end).map(|close| close + 1)
}

/// Advances past a backslash escape sequence starting at `i` in `s`.
#[inline]
#[must_use]
pub fn skip_escape(s: &str, i: usize) -> usize {
    let len = s.len();
    if i + 1 >= len {
        return len;
    }
    i + 1 + s[i + 1..].chars().next().map_or(1, char::len_utf8)
}

/// Like [`skip_escape`], but never returns more than `limit`.
#[inline]
#[must_use]
pub(super) fn skip_escape_bounded(s: &str, i: usize, limit: usize) -> usize {
    if i + 1 >= limit {
        return limit;
    }
    let next_char_len = s[i + 1..limit].chars().next().map_or(1, char::len_utf8);
    (i + 1 + next_char_len).min(limit)
}

/// Advances past a balanced parenthesized group starting at `(` at index `i`.
/// Returns `s.len()` if the group is unclosed.
#[must_use]
pub fn skip_parens(s: &str, i: usize) -> usize {
    skip_balanced(s, i, b'(', b')')
}

/// Advances past a balanced brace block starting at `{` at index `i`.
/// Returns `s.len()` if the block is unclosed.
#[must_use]
pub fn skip_braces(s: &str, i: usize) -> usize {
    skip_balanced(s, i, b'{', b'}')
}

fn skip_balanced(s: &str, mut i: usize, open: u8, close: u8) -> usize {
    let bytes = s.as_bytes();
    let len = bytes.len();
    let mut depth = 0usize;
    while i < len {
        let b = bytes[i];
        if b == b'\\' {
            i = skip_escape(s, i);
            continue;
        }
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            i = skip_comment(bytes, i);
            continue;
        }
        if b == b'\'' || b == b'"' {
            i = skip_quoted(bytes, i);
            continue;
        }
        if b == open {
            depth += 1;
        } else if b == close {
            // A misaligned start index (not at `open`) must not underflow.
            depth = depth.saturating_sub(1);
            if depth == 0 {
                return i + 1;
            }
        }
        i += 1;
    }
    len
}

/// Strips trailing ASCII whitespace and `/* ... */` comments, for the text
/// between a declaration's property name and its `:`.
#[must_use]
pub(super) fn trim_trailing_ws_and_comments(mut s: &str) -> &str {
    loop {
        let bytes = s.as_bytes();
        let mut end = bytes.len();
        while end > 0 && bytes[end - 1].is_ascii_whitespace() {
            end -= 1;
        }
        s = &s[..end];
        if let Some(before_close) = s.strip_suffix("*/")
            && let Some(open_idx) = before_close.rfind("/*")
        {
            s = &before_close[..open_idx];
            continue;
        }
        return s;
    }
}

/// Returns `true` if `b` can start a CSS identifier.
#[inline]
#[must_use]
pub const fn is_css_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_' || b == b'-' || b >= 0x80
}

/// Returns `true` if `b` can continue a CSS identifier.
#[inline]
#[must_use]
pub const fn is_css_ident_char(b: u8) -> bool {
    is_css_ident_start(b) || b.is_ascii_digit()
}

/// Returns `true` if `b` immediately before an identifier means the identifier
/// is part of a larger `postcss-value-parser` word (such as `module.rgba(...)`,
/// `$rgba(...)`, `#rgba(...)`, or `10rgb(...)`).
#[inline]
#[must_use]
pub const fn is_word_prefix_char(b: u8) -> bool {
    is_css_ident_char(b) || matches!(b, b'.' | b'#' | b'$' | b'@' | b'\\')
}

/// ASCII-only identifier byte (`[A-Za-z0-9_-]`), used for at-rule and property names.
#[inline]
#[must_use]
pub(super) const fn is_ascii_ident_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'-' || b == b'_'
}

/// Finds the closing quote of a CSS string opening at `open` within `..limit`.
///
/// Returns the byte offset of the closing quote, or `None` when the string is unclosed
/// within the limit. Backslash escapes skip one character (a CRLF pair counts as one).
#[must_use]
pub fn find_string_end(bytes: &[u8], open: usize, limit: usize) -> Option<usize> {
    let quote = *bytes.get(open)?;
    let limit = limit.min(bytes.len());
    let mut i = open + 1;
    while i < limit {
        if bytes[i] == b'\\' {
            if i + 1 >= limit {
                return None;
            }
            if bytes[i + 1] == b'\r' && i + 2 < limit && bytes[i + 2] == b'\n' {
                i += 3;
            } else {
                let ch_len = std::str::from_utf8(&bytes[i + 1..limit])
                    .ok()
                    .and_then(|s| s.chars().next())
                    .map_or(1, char::len_utf8);
                i += 1 + ch_len;
            }
            continue;
        }
        if bytes[i] == quote {
            return Some(i);
        }
        i += 1;
    }
    None
}

/// Reads a CSS escape sequence starting at `start` within `..limit`.
///
/// Returns `(end, terminated)` where `terminated` is true when the escape ended with a
/// whitespace terminator (consumed as part of a hexadecimal escape). Returns `None` for a
/// backslash before a line break or at the end of the limit.
#[must_use]
pub fn read_escape_bytes(bytes: &[u8], start: usize, limit: usize) -> Option<(usize, bool)> {
    let limit = limit.min(bytes.len());
    if start >= limit || bytes[start] != b'\\' || start + 1 >= limit {
        return None;
    }
    let next = bytes[start + 1];
    if matches!(next, b'\n' | b'\r' | FORM_FEED) {
        return None;
    }
    if next.is_ascii_hexdigit() {
        let mut j = start + 1;
        let mut digits = 0usize;
        while j < limit && digits < MAX_HEX_ESCAPE_DIGITS && bytes[j].is_ascii_hexdigit() {
            j += 1;
            digits += 1;
        }
        let mut terminated = false;
        if j < limit {
            if bytes[j] == b'\r' && j + 1 < limit && bytes[j + 1] == b'\n' {
                j += 2;
                terminated = true;
            } else if matches!(bytes[j], b' ' | b'\t' | b'\n' | b'\r' | FORM_FEED) {
                j += 1;
                terminated = true;
            }
        }
        return Some((j, terminated));
    }
    let ch_len = std::str::from_utf8(&bytes[start + 1..limit])
        .ok()
        .and_then(|s| s.chars().next())
        .map_or(1, char::len_utf8);
    Some(((start + 1 + ch_len).min(limit), false))
}

/// Reads a CSS identifier starting at `start` within `..limit`, resolving escape sequences.
///
/// Returns the resolved identifier and the offset immediately after it. Returns `None` when
/// no identifier character is consumed.
#[must_use]
pub fn read_css_ident(bytes: &[u8], start: usize, limit: usize) -> Option<(usize, String)> {
    let limit = limit.min(bytes.len());
    let mut out = String::new();
    let mut i = start;
    let mut consumed = false;
    while i < limit {
        let b = bytes[i];
        if b == b'\\' {
            if i + 1 >= limit {
                break;
            }
            let next = bytes[i + 1];
            if matches!(next, b'\n' | b'\r' | FORM_FEED) {
                break;
            }
            consumed = true;
            if next.is_ascii_hexdigit() {
                let mut j = i + 1;
                let mut digits = 0usize;
                while j < limit && digits < MAX_HEX_ESCAPE_DIGITS && bytes[j].is_ascii_hexdigit() {
                    j += 1;
                    digits += 1;
                }
                let point = u32::from_str_radix(
                    std::str::from_utf8(&bytes[i + 1..j]).ok().unwrap_or("0"),
                    16,
                )
                .unwrap_or(0);
                if let Some(ch) = char::from_u32(point) {
                    out.push(ch);
                }
                if j < limit {
                    if bytes[j] == b'\r' && j + 1 < limit && bytes[j + 1] == b'\n' {
                        j += 2;
                    } else if matches!(bytes[j], b' ' | b'\t' | b'\n' | b'\r' | FORM_FEED) {
                        j += 1;
                    }
                }
                i = j;
                continue;
            }
            let ch = std::str::from_utf8(&bytes[i + 1..limit])
                .ok()
                .and_then(|s| s.chars().next())?;
            out.push(ch);
            i += 1 + ch.len_utf8();
            continue;
        }
        if b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-') || b >= NON_ASCII_BYTE {
            consumed = true;
            let ch = std::str::from_utf8(&bytes[i..limit])
                .ok()
                .and_then(|s| s.chars().next())?;
            out.push(ch);
            i += ch.len_utf8();
            continue;
        }
        break;
    }
    consumed.then_some((i, out))
}

/// Whether the bytes end with a backslash escape or a hexadecimal escape whose closing
/// whitespace is the final byte.
#[must_use]
pub fn ends_with_escape(prefix: &[u8]) -> bool {
    if prefix.is_empty() {
        return false;
    }
    let mut run = 0usize;
    let mut i = prefix.len();
    while i > 0 && prefix[i - 1] == b'\\' {
        run += 1;
        i -= 1;
    }
    if run % 2 == 1 {
        return true;
    }
    let mut end = prefix.len();
    if matches!(prefix[end - 1], b' ' | b'\t' | b'\n' | b'\r' | FORM_FEED) {
        if end >= 2 && prefix[end - 1] == b'\n' && prefix[end - 2] == b'\r' {
            end -= 1;
        }
        end -= 1;
        let mut j = end;
        let mut digits = 0usize;
        while j > 0 && digits < MAX_HEX_ESCAPE_DIGITS && prefix[j - 1].is_ascii_hexdigit() {
            j -= 1;
            digits += 1;
        }
        if digits > 0 && j > 0 && prefix[j - 1] == b'\\' {
            let backslashes = (0..j).rev().take_while(|&k| prefix[k] == b'\\').count() - 1;
            return backslashes.is_multiple_of(2);
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_comments_follow_the_colon_and_paren_rule() {
        let cases: &[(&str, usize, Option<usize>)] = &[
            ("// c\nx", 0, Some(4)),
            ("x // c", 2, Some(6)),
            ("a://x", 2, None),
            ("url(//x)", 4, None),
            ("/x", 0, None),
            ("//", 0, Some(2)),
        ];
        for (src, pos, expected) in cases {
            let got = line_comment_end(src.as_bytes(), *pos, 0, src.len());
            assert_eq!(got, *expected, "{src:?} at {pos}");
        }
        // The first byte of a window has no predecessor inside it.
        assert_eq!(line_comment_end(b"a://x", 2, 2, 5), Some(5));
        // A block comment is skipped by `skip_any_comment`, so a `//` inside it is never a line comment.
        assert_eq!(skip_any_comment(b"a /* // */", 2, 0, 10), Some(10));
    }

    #[test]
    fn comments_and_strings_are_skipped_as_a_unit() {
        let cases: &[(&str, Option<usize>)] = &[
            ("/* a */b", Some(7)),
            ("/* open", Some(7)),
            ("\"ab\"c", Some(4)),
            ("// x\ny", Some(4)),
            ("x", None),
            ("/ x", None),
        ];
        for (src, expected) in cases {
            let got = skip_comment_or_string_bounded(src.as_bytes(), 0, 0, src.len());
            assert_eq!(got, *expected, "{src:?}");
        }
    }

    #[test]
    fn whitespace_and_comments_are_skipped_up_to_the_limit() {
        let src = "  /* a */ // b\n  x";
        assert_eq!(
            skip_ws_and_comments_bounded(src.as_bytes(), 0, src.len()),
            17
        );
        assert_eq!(skip_ws_and_comments_bounded(b"a", 0, 1), 0);
        assert_eq!(skip_ws_and_comments_bounded(b"// c", 0, 4), 4);
        assert_eq!(skip_ws_and_comments_bounded(b"  x", 0, 1), 1);
    }

    #[test]
    fn matching_paren_skips_nested_groups_comments_strings_and_escapes() {
        let cases: &[(&str, usize, Option<usize>)] = &[
            ("f(a, (b))", 1, Some(8)),
            ("url(//x/y.png) z", 3, Some(13)),
            ("f(/* ) */ a)", 1, Some(11)),
            ("f(\")\")", 1, Some(5)),
            ("f(\\))", 1, Some(4)),
            ("f(a", 1, None),
        ];
        for (src, open, expected) in cases {
            let got = find_matching_paren_bounded(src.as_bytes(), *open, src.len());
            assert_eq!(got, *expected, "{src:?}");
        }
        assert_eq!(find_matching_paren_bounded(b"f(a)", 1, 3), None);
    }

    #[test]
    fn matching_brace_skips_nested_blocks_comments_strings_and_escapes() {
        let cases: &[(&str, usize, Option<usize>)] = &[
            ("a{b{}c}", 1, Some(6)),
            ("a{'}'}", 1, Some(5)),
            ("a{\\}}", 1, Some(4)),
            ("a{/*}*/}", 1, Some(7)),
            ("a{ // }\n}", 1, Some(8)),
            ("a{b:url(//x)}", 1, Some(12)),
            ("a{b", 1, None),
        ];
        for (src, open, expected) in cases {
            let got = find_matching_brace_bounded(src.as_bytes(), *open, src.len());
            assert_eq!(got, *expected, "{src:?}");
        }
    }

    #[test]
    fn interpolation_braces_are_skipped_whole() {
        assert_eq!(skip_interpolation_brace(b"#{a}b", 1, 5), Some(4));
        assert_eq!(skip_interpolation_brace(b"#{a", 1, 3), None);
        assert_eq!(skip_interpolation_brace(b"x", 0, 1), None);
        assert_eq!(skip_interpolation_brace(b"#", 1, 1), None);
    }

    #[test]
    fn balanced_skips_handle_nesting_and_unclosed_input() {
        assert_eq!(skip_parens("(a(b))c", 0), 6);
        assert_eq!(skip_parens("(a", 0), 2);
        assert_eq!(skip_parens("(')')x", 0), 5);
        assert_eq!(skip_braces("{/*}*/}", 0), 7);
        assert_eq!(skip_braces("{'}'}x", 0), 5);
        assert_eq!(skip_braces("{\\}}x", 0), 4);
    }

    #[test]
    fn balanced_skips_do_not_underflow_on_a_misaligned_start() {
        assert_eq!(skip_parens("a)", 1), 2);
        assert_eq!(skip_braces("a}b", 1), 2);
    }

    #[test]
    fn escapes_cover_whole_characters() {
        assert_eq!(skip_escape("\\é", 0), 3);
        assert_eq!(skip_escape("\\a", 0), 2);
        assert_eq!(skip_escape("\\", 0), 1);
        assert_eq!(skip_escape_bounded("\\abc", 0, 2), 2);
        assert_eq!(skip_escape_bounded("\\", 0, 1), 1);
    }

    #[test]
    fn trailing_whitespace_and_comments_are_trimmed() {
        assert_eq!(trim_trailing_ws_and_comments("a /* x */ "), "a");
        assert_eq!(trim_trailing_ws_and_comments("a/*1*//*2*/"), "a");
        assert_eq!(trim_trailing_ws_and_comments("a"), "a");
        assert_eq!(trim_trailing_ws_and_comments("/* x */"), "");
    }

    #[test]
    fn identifier_predicates() {
        for b in [b'a', b'Z', b'_', b'-', 0xC3] {
            assert!(is_css_ident_start(b), "{b}");
        }
        for b in [b'0', b'9'] {
            assert!(!is_css_ident_start(b));
            assert!(is_css_ident_char(b));
        }
        for b in [b'.', b'#', b'$', b'@', b'\\', b'x', b'5'] {
            assert!(is_word_prefix_char(b), "{b}");
        }
        assert!(!is_word_prefix_char(b' '));
        assert!(is_ascii_ident_char(b'-'));
        assert!(!is_ascii_ident_char(0xC3));
    }

    #[test]
    fn byte_span_saturates() {
        let span = byte_span(1, usize::MAX);
        assert_eq!((span.start, span.end), (1, u32::MAX));
    }

    #[test]
    fn string_ends_skip_escaped_characters_and_respect_the_limit() {
        assert_eq!(find_string_end(b"\"a\\\"b\"", 0, 6), Some(5));
        assert_eq!(find_string_end(b"'a\r\nb'", 0, 6), Some(5));
        assert_eq!(find_string_end(b"\"a", 0, 2), None);
        assert_eq!(find_string_end(b"", 0, 0), None);
        assert_eq!(find_string_end(b"\"a\"", 0, usize::MAX), Some(2));
    }

    #[test]
    fn escapes_read_hex_terms_and_escape_bytes() {
        type EscapeCase<'a> = (&'a [u8], usize, Option<(usize, bool)>);
        let cases: &[EscapeCase<'_>] = &[
            (b"\\41 x", 0, Some((4, true))),
            (b"\\41\r\nx", 0, Some((5, true))),
            (b"\\41x", 0, Some((3, false))),
            (b"\\z", 0, Some((2, false))),
            (b"\\\n", 0, None),
            (b"\\", 0, None),
            (b"x\\a", 1, Some((3, false))),
            (b"\\41", 0, Some((3, false))),
        ];
        for (src, start, expected) in cases {
            assert_eq!(
                read_escape_bytes(src, *start, usize::MAX),
                *expected,
                "{src:?}"
            );
        }
    }

    #[test]
    fn identifiers_resolve_escapes_and_stop_at_other_bytes() {
        assert_eq!(
            read_css_ident(b"a\\2d b!", 0, usize::MAX),
            Some((6, "a-b".to_owned()))
        );
        assert_eq!(read_css_ident(b"a!", 0, 1), Some((1, "a".to_owned())));
        assert_eq!(read_css_ident(b"!", 0, 1), None);
        assert_eq!(read_css_ident(b"", 0, 0), None);
        assert_eq!(read_css_ident(b"\\\n", 0, 2), None);
    }

    #[test]
    fn escaped_whitespace_counts_hex_terminators() {
        assert!(ends_with_escape(b"a\\"));
        assert!(!ends_with_escape(b"a\\\\"));
        assert!(ends_with_escape(b"a\\41 "));
        assert!(!ends_with_escape(b"a\\\\41 "));
        assert!(ends_with_escape(b"a\\41\r\n"));
    }
}
