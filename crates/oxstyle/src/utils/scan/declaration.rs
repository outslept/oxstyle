//! Declaration-level scanners: direct declarations, statement heads, custom properties, hex colours.

use super::skip::{
    FORM_FEED, NON_ASCII_BYTE, is_css_ident_char, skip_braces, skip_escape, skip_parens,
    trim_trailing_ws_and_comments,
};
use crate::utils::text::{skip_comment, skip_quoted};
#[cfg(test)]
use crate::utils::{has_important, text::trim_subslice};
use oxc_css_parser::{
    Span,
    ast::{Declaration, Statement},
};

/// A declaration-like statement found by [`scan_direct_declarations`].
#[derive(Debug, Clone)]
#[cfg(test)]
pub struct ScannedDecl<'a> {
    /// Trimmed property text before the first colon, as written in the source.
    pub prop: &'a str,
    /// Whether the trimmed value ends with `!important` (ASCII case-insensitive).
    /// Whitespace around `!` and before `important` is allowed.
    pub important: bool,
    /// Byte range of the trimmed declaration, including its semicolon if present
    /// but excluding leading block comments.
    pub span: Span,
}

#[cfg(test)]
#[inline]
fn skip_comment_or_string(bytes: &[u8], i: usize, end: usize) -> Option<usize> {
    let slice = &bytes[..end];
    match slice[i] {
        b'/' if slice.get(i + 1) == Some(&b'*') => Some(skip_comment(slice, i)),
        b'"' | b'\'' => Some(skip_quoted(slice, i)),
        _ => None,
    }
}

/// Finds declaration-like statements directly inside a brace-delimited block.
///
/// `block_span` includes both braces; its interior must lie on UTF-8 character
/// boundaries. Returns matches in source order, skipping nested blocks and
/// statements beginning with `@`. The final declaration can omit its semicolon.
#[cfg(test)]
pub fn scan_direct_declarations<'a>(source: &'a str, block_span: Span) -> Vec<ScannedDecl<'a>> {
    let start = (block_span.start as usize + 1).min(source.len());
    let end = (block_span.end as usize)
        .saturating_sub(1)
        .min(source.len());
    if start >= end {
        return Vec::new();
    }
    let bytes = source.as_bytes();
    let mut i = start;
    let mut stmt_start = start;
    let mut brace_depth = 0usize;
    let mut paren_depth = 0usize;
    let mut decls = Vec::new();

    while i < end {
        if let Some(next) = skip_comment_or_string(bytes, i, end) {
            i = next;
            continue;
        }
        match bytes[i] {
            b'(' => {
                paren_depth += 1;
                i += 1;
            }
            b')' => {
                paren_depth = paren_depth.saturating_sub(1);
                i += 1;
            }
            b'{' if paren_depth == 0 => {
                brace_depth += 1;
                i += 1;
            }
            b'}' if paren_depth == 0 => {
                brace_depth = brace_depth.saturating_sub(1);
                i += 1;
                if brace_depth == 0 {
                    stmt_start = i;
                }
            }
            b';' if brace_depth == 0 && paren_depth == 0 => {
                if let Some(d) = parse_scanned_decl(source, stmt_start, i + 1) {
                    decls.push(d);
                }
                i += 1;
                stmt_start = i;
            }
            _ => i += 1,
        }
    }
    if brace_depth == 0
        && paren_depth == 0
        && stmt_start < end
        && let Some(d) = parse_scanned_decl(source, stmt_start, end)
    {
        decls.push(d);
    }
    decls
}

#[cfg(test)]
pub(super) fn parse_scanned_decl<'a>(
    source: &'a str,
    start: usize,
    end: usize,
) -> Option<ScannedDecl<'a>> {
    let (mut decl_start, mut decl_end, mut trimmed) = trim_subslice(source, start, end);
    loop {
        if trimmed.is_empty() {
            return None;
        }
        if !trimmed.starts_with("/*") {
            break;
        }
        let after_comment = skip_comment(&source.as_bytes()[..decl_end], decl_start);
        (decl_start, decl_end, trimmed) = trim_subslice(source, after_comment, decl_end);
    }
    if trimmed.starts_with('@') {
        return None;
    }
    let colon_pos = trimmed.find(':')?;
    let prop = trimmed[..colon_pos].trim();
    if prop.is_empty()
        || prop.contains(char::is_whitespace)
        || prop.contains('{')
        || prop.contains('}')
    {
        return None;
    }
    let val_part = trimmed[colon_pos + 1..].trim_end_matches(';').trim();
    let important = has_important(val_part);
    Some(ScannedDecl {
        prop,
        important,
        span: Span {
            start: decl_start as u32,
            end: decl_end as u32,
        },
    })
}

/// Statement item yielded by [`for_each_declaration_and_at_property`].
#[derive(Debug, Clone, Copy)]
pub enum CustomPropertyStmt<'a> {
    /// An `@property <params> { ... }` rule header.
    AtProperty {
        /// Trimmed prelude parameters slice after `@property`.
        params: &'a str,
        /// Byte offset of `params` in `source`.
        params_start: usize,
    },
    /// A standard or custom property declaration (`prop: value`).
    Declaration {
        /// Trimmed property name slice.
        prop: &'a str,
        /// Byte offset of `prop` in `source`.
        prop_start: usize,
        /// Trimmed declaration value slice.
        value: &'a str,
        /// Byte offset of `value` in `source`.
        value_start: usize,
    },
}

const fn statement_head_special() -> [bool; 256] {
    let mut table = [false; 256];
    table[b'\\' as usize] = true;
    table[b'/' as usize] = true;
    table[b'\'' as usize] = true;
    table[b'"' as usize] = true;
    table[b'#' as usize] = true;
    table[b'@' as usize] = true;
    table[b'$' as usize] = true;
    table[b'(' as usize] = true;
    table[b':' as usize] = true;
    table[b'{' as usize] = true;
    table[b';' as usize] = true;
    table[b'}' as usize] = true;
    table
}

static STATEMENT_HEAD_SPECIAL: [bool; 256] = statement_head_special();

/// Scans from `start` up to the first top-level `{`, `;`, or `}`, returning
/// `(stop_index, first_top_level_colon_index)`.
#[must_use]
pub fn scan_statement_head(source: &str, start: usize) -> (usize, Option<usize>) {
    let bytes = source.as_bytes();
    let len = bytes.len();
    let mut j = start;
    let mut first_colon = None;
    while j < len {
        while j < len && !STATEMENT_HEAD_SPECIAL[bytes[j] as usize] {
            j += 1;
        }
        if j >= len {
            break;
        }
        match bytes[j] {
            b'\\' => j = skip_escape(source, j),
            b'/' if j + 1 < len && bytes[j + 1] == b'*' => j = skip_comment(bytes, j),
            b'\'' | b'"' => j = skip_quoted(bytes, j),
            b'#' | b'@' | b'$' if j + 1 < len && bytes[j + 1] == b'{' => {
                j = skip_braces(source, j + 1);
            }
            b'(' => j = skip_parens(source, j),
            b':' => {
                if first_colon.is_none() {
                    first_colon = Some(j);
                }
                j += 1;
            }
            b'{' | b';' | b'}' => break,
            _ => j += 1,
        }
    }
    (j, first_colon)
}

/// Scans `source` for `@property` rules and property declarations, invoking `f`
/// for each [`CustomPropertyStmt`] in source order.
pub fn for_each_declaration_and_at_property<'a, F>(source: &'a str, mut f: F)
where
    F: FnMut(CustomPropertyStmt<'a>),
{
    scan_declarations_and_at_property_in(source, 0, source.len(), &mut f);
}

pub(super) fn scan_declarations_and_at_property_in<'a, F>(
    source: &'a str,
    start: usize,
    end: usize,
    f: &mut F,
) where
    F: FnMut(CustomPropertyStmt<'a>),
{
    let bytes = source.as_bytes();
    let mut i = start;

    while i < end {
        if bytes[i].is_ascii_whitespace() || matches!(bytes[i], b';' | b'}') {
            i += 1;
            continue;
        }
        if i + 1 < end && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            i = skip_comment(&bytes[..end], i);
            continue;
        }
        if i + 1 < end && bytes[i] == b'/' && bytes[i + 1] == b'/' {
            i += 2;
            while i < end && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }

        let stmt_start = i;
        let (raw_j, first_colon) = scan_statement_head(source, stmt_start);
        let j = raw_j.min(end);

        if j < end && bytes[j] == b'{' {
            let head = &source[stmt_start..j];
            if let Some(after_at) = head.strip_prefix('@') {
                let name_end = after_at
                    .find(|c: char| c.is_ascii_whitespace() || c == '(' || c == '{')
                    .unwrap_or(after_at.len());
                let at_name = &after_at[..name_end];
                if at_name.eq_ignore_ascii_case("property") {
                    let raw_params_start = stmt_start + 1 + name_end;
                    let raw_params = &source[raw_params_start..j];
                    let lead_ws = raw_params.len() - raw_params.trim_start().len();
                    let params = raw_params.trim();
                    let params_start = raw_params_start + lead_ws;
                    f(CustomPropertyStmt::AtProperty {
                        params,
                        params_start,
                    });
                }
            }
            let close_brace = skip_braces(source, j).min(end);
            if j + 1 < close_brace {
                scan_declarations_and_at_property_in(
                    source,
                    j + 1,
                    close_brace.saturating_sub(1),
                    f,
                );
            }
            i = close_brace;
        } else {
            if let Some(colon_idx) = first_colon
                && colon_idx < j
            {
                let raw_prop = &source[stmt_start..colon_idx];
                let trimmed_start = raw_prop.trim_start();
                let prop_lead_ws = raw_prop.len() - trimmed_start.len();
                let prop = trim_trailing_ws_and_comments(trimmed_start);
                let prop_start = stmt_start + prop_lead_ws;

                if !prop.is_empty()
                    && !prop.starts_with('@')
                    && !prop.chars().any(char::is_whitespace)
                {
                    let raw_val = &source[colon_idx + 1..j];
                    let val_lead_ws = raw_val.len() - raw_val.trim_start().len();
                    let value = raw_val.trim();
                    let value_start = colon_idx + 1 + val_lead_ws;
                    f(CustomPropertyStmt::Declaration {
                        prop,
                        prop_start,
                        value,
                        value_start,
                    });
                }
            }
            i = if j < end { j + 1 } else { end };
        }
    }
}

/// Extracts the standard CSS property name and its span from a declaration,
/// excluding preprocessor variables (`$scss`, `namespace.$scss`, `@less`),
/// interpolations, and Less property merges (`transform+:`, `transform+_:`).
#[must_use]
pub fn standard_declaration_property<'a>(
    source: &'a str,
    decl: &'a Declaration<'a>,
) -> Option<(&'a str, Span)> {
    let prop = crate::utils::ident_name(&decl.name)?;
    if !crate::utils::syntax::is_standard_syntax_property(prop) || prop.contains(".$") {
        return None;
    }
    let name_span = decl.name.span();
    let after_name = source[name_span.end as usize..decl.span.end as usize].trim_start();
    if after_name.starts_with('+') {
        return None;
    }
    Some((prop, name_span))
}

/// Recursively collects all [`Declaration`] nodes in pre-order across `statements`.
#[must_use]
pub fn collect_stylesheet_declarations<'a>(
    statements: &'a [Statement<'a>],
) -> Vec<&'a Declaration<'a>> {
    fn walk<'a>(out: &mut Vec<&'a Declaration<'a>>, statements: &'a [Statement<'a>]) {
        for st in statements {
            match st {
                Statement::Declaration(decl) => out.push(decl),
                Statement::QualifiedRule(rule) => walk(out, rule.block.statements),
                Statement::AtRule(at_rule) => {
                    if let Some(block) = &at_rule.block {
                        walk(out, block.statements);
                    }
                }
                Statement::KeyframeBlock(kf) => walk(out, kf.block.statements),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    walk(&mut out, statements);
    out
}

const IMPORTANT: &[u8] = b"important";

/// Returns `true` for the five CSS whitespace bytes (`space`, tab, LF, CR, form feed).
#[inline]
fn is_css_ws_byte(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | b'\r' | FORM_FEED)
}

/// UTF-8 byte length of a character from its leading byte.
///
/// Lead bytes below `NON_ASCII_BYTE` are ASCII; below `0xE0` they open a two-byte
/// sequence, below `0xF0` a three-byte one, and the rest a four-byte sequence.
#[inline]
fn utf8_width(first: u8) -> usize {
    if first < NON_ASCII_BYTE {
        1
    } else if first < 0xE0 {
        2
    } else if first < 0xF0 {
        3
    } else {
        4
    }
}

fn trim_css_ws_end_len(text: &str) -> usize {
    let bytes = text.as_bytes();
    let mut end = bytes.len();
    while end > 0 && is_css_ws_byte(bytes[end - 1]) {
        end -= 1;
    }
    end
}

/// Returns the source range of a declaration value as the syntax prints it for rules.
///
/// Leading whitespace and comments belong to PostCSS's `raws.between` rather than the
/// value; trailing whitespace before a semicolon is kept, while whitespace before a
/// block closing brace is not. `!important` and the whitespace before it are excluded.
pub fn declaration_value_region(
    source: &str,
    prop_end: u32,
    between: &str,
    syntax: oxc_css_parser::Syntax,
) -> Option<(usize, usize)> {
    let colon_rel = between.find(':')?;
    let colon_end = prop_end as usize + colon_rel + 1;
    let (mut limit, terminated_by_semicolon) = scan_declaration_end(source, colon_end, syntax);
    if limit < colon_end {
        limit = colon_end;
    }
    let base_start = colon_end;
    let body = &source[base_start..limit];
    if let Some(important_start) = find_important_start(body) {
        limit = base_start + important_start;
        limit = base_start + trim_css_ws_end_len(&source[base_start..limit]);
    } else if !terminated_by_semicolon {
        limit = base_start + trim_css_ws_end_len(body);
    }
    let spells_inline = syntax != oxc_css_parser::Syntax::Css;
    let ends_on_form_feed = matches!(
        syntax,
        oxc_css_parser::Syntax::Scss | oxc_css_parser::Syntax::Sass
    );
    let mut start = base_start;
    let bytes = source.as_bytes();
    loop {
        while start < limit && is_css_ws_byte(bytes[start]) {
            start += 1;
        }
        if start + 1 < limit && bytes[start] == b'/' && bytes[start + 1] == b'*' {
            match source[start + 2..limit].find("*/") {
                Some(rel) => {
                    start = start + 2 + rel + 2;
                    continue;
                }
                None => {
                    start = limit;
                    break;
                }
            }
        }
        if spells_inline && start + 1 < limit && bytes[start] == b'/' && bytes[start + 1] == b'/' {
            start += 2;
            while start < limit
                && bytes[start] != b'\n'
                && bytes[start] != b'\r'
                && !(ends_on_form_feed && bytes[start] == FORM_FEED)
            {
                start += 1;
            }
            continue;
        }
        break;
    }
    if start > limit {
        start = limit;
    }
    Some((start, limit))
}

/// Finds the end of a declaration value from its byte after the colon.
///
/// Runs an independent CSS tokenizer scan instead of trusting parser declaration
/// spans: oxc can stop early at strings holding line breaks or quotes in a bare
/// `url()`. Strings, comments, escapes and bare url addresses are skipped as units,
/// and only a `;` or `}` outside parentheses/brackets/braces ends the value.
fn scan_declaration_end(
    source: &str,
    start: usize,
    syntax: oxc_css_parser::Syntax,
) -> (usize, bool) {
    let bytes = source.as_bytes();
    let len = bytes.len();
    let spells_inline = syntax != oxc_css_parser::Syntax::Css;
    let ends_on_form_feed = matches!(
        syntax,
        oxc_css_parser::Syntax::Scss | oxc_css_parser::Syntax::Sass
    );
    let mut i = start;
    let mut paren_depth = 0usize;
    let mut bracket_depth = 0usize;
    let mut brace_depth = 0usize;
    while i < len {
        let b = bytes[i];
        if b == b'"' || b == b'\'' {
            i = skip_quoted_bytes(source, i);
            continue;
        }
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            i = skip_block_comment_bytes(source, i);
            continue;
        }
        if spells_inline && b == b'/' && i + 1 < len && bytes[i + 1] == b'/' {
            i += 2;
            while i < len
                && bytes[i] != b'\n'
                && bytes[i] != b'\r'
                && !(ends_on_form_feed && bytes[i] == FORM_FEED)
            {
                i += 1;
            }
            continue;
        }
        if b == b'\\' {
            i += 1;
            if i < len {
                i += utf8_width(bytes[i]);
            }
            continue;
        }
        if (b == b'u' || b == b'U')
            && i + 3 < len
            && bytes[i + 1].eq_ignore_ascii_case(&b'r')
            && bytes[i + 2].eq_ignore_ascii_case(&b'l')
            && bytes[i + 3] == b'('
            && (i == 0 || !is_css_ident_char(bytes[i - 1]))
        {
            let mut p = i + 4;
            while p < len && is_css_ws_byte(bytes[p]) {
                p += 1;
            }
            if p < len && (bytes[p] == b'"' || bytes[p] == b'\'') {
                i = skip_quoted_bytes(source, p);
                continue;
            }
            let mut close = None;
            let mut scan = p;
            while scan < len {
                if bytes[scan] == b')' {
                    let mut before = scan;
                    let mut backslashes = 0usize;
                    while before > 0 && bytes[before - 1] == b'\\' {
                        before -= 1;
                        backslashes += 1;
                    }
                    if backslashes.is_multiple_of(2) {
                        close = Some(scan);
                        break;
                    }
                }
                scan += 1;
            }
            i = close.map_or(len, |c| c + 1);
            continue;
        }
        match b {
            b'(' => {
                paren_depth += 1;
                i += 1;
            }
            b')' => {
                paren_depth = paren_depth.saturating_sub(1);
                i += 1;
            }
            b'[' => {
                bracket_depth += 1;
                i += 1;
            }
            b']' => {
                bracket_depth = bracket_depth.saturating_sub(1);
                i += 1;
            }
            b'{' => {
                brace_depth += 1;
                i += 1;
            }
            b'}' if brace_depth == 0 && paren_depth == 0 && bracket_depth == 0 => {
                return (i, false);
            }
            b'}' => {
                brace_depth = brace_depth.saturating_sub(1);
                i += 1;
            }
            b';' if paren_depth == 0 && bracket_depth == 0 && brace_depth == 0 => {
                return (i, true);
            }
            _ => {
                i += utf8_width(b);
            }
        }
    }
    (len, false)
}

/// Skips a CSS string to behind its closing quote, or to the source end if unclosed.
fn skip_quoted_bytes(source: &str, open: usize) -> usize {
    let bytes = source.as_bytes();
    let quote = bytes[open];
    let mut i = open + 1;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\\' {
            i += 1;
            if i < bytes.len() {
                i += utf8_width(bytes[i]);
            }
            continue;
        }
        if b == quote {
            return i + 1;
        }
        i += utf8_width(b);
    }
    bytes.len()
}

/// Skips a block comment to behind its closing `*/`, or to the source end.
fn skip_block_comment_bytes(source: &str, open: usize) -> usize {
    source[open + 2..]
        .find("*/")
        .map_or(source.len(), |rel| open + 2 + rel + 2)
}

/// Returns the byte offset of the `!` opening a trailing `!important` annotation, if
/// any; only whitespace is skipped around the `!` and the keyword.
fn find_important_start(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let end = trim_css_ws_end_len(text);
    if end < IMPORTANT.len() || !bytes[end - IMPORTANT.len()..end].eq_ignore_ascii_case(IMPORTANT) {
        return None;
    }
    let mut cut = end - IMPORTANT.len();
    while cut > 0 && is_css_ws_byte(bytes[cut - 1]) {
        cut -= 1;
    }
    if cut == 0 || bytes[cut - 1] != b'!' {
        return None;
    }
    Some(cut - 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sp(start: u32, end: u32) -> Span {
        Span { start, end }
    }

    type DeclCase<'a> = (&'a str, &'a [(&'a str, bool, &'a str)]);

    fn decls(src: &str) -> Vec<(&str, bool, &str)> {
        let open = src.find('{').unwrap() as u32;
        scan_direct_declarations(src, sp(open, src.len() as u32))
            .into_iter()
            .map(|d| (d.prop, d.important, d.span.slice(src)))
            .collect()
    }

    #[test]
    fn scan_direct_declarations_cases() {
        let cases: &[DeclCase] = &[
            ("{}", &[]),
            ("{ }", &[]),
            (
                "a { color: red; top: 0 !important }",
                &[
                    ("color", false, "color: red;"),
                    ("top", true, "top: 0 !important"),
                ],
            ),
            (
                "a { color: red; b { top: 0; } left: 1px; }",
                &[
                    ("color", false, "color: red;"),
                    ("left", false, "left: 1px;"),
                ],
            ),
            (
                "a { @include x; color: red }",
                &[("color", false, "color: red")],
            ),
            (
                "a { @media x { top: 0 } color: red }",
                &[("color", false, "color: red")],
            ),
            (
                "a { content: 'a;b}'; top: 0 }",
                &[
                    ("content", false, "content: 'a;b}';"),
                    ("top", false, "top: 0"),
                ],
            ),
            (
                "a { content: \"a\\\";b\"; top: 0 }",
                &[
                    ("content", false, "content: \"a\\\";b\";"),
                    ("top", false, "top: 0"),
                ],
            ),
            (
                "a { background: url(data:a;b{}); top: 0 }",
                &[
                    ("background", false, "background: url(data:a;b{});"),
                    ("top", false, "top: 0"),
                ],
            ),
            (
                "a { color: /* ; */ red; }",
                &[("color", false, "color: /* ; */ red;")],
            ),
            ("a { foo; color: red }", &[("color", false, "color: red")]),
            ("a { b c: d }", &[]),
            ("a { : d }", &[]),
            (
                "a { top: 0 !IMPORTANT; }",
                &[("top", true, "top: 0 !IMPORTANT;")],
            ),
            (
                "a { top: 0!important;; }",
                &[("top", true, "top: 0!important;")],
            ),
            (
                "a { top: 0 ! important }",
                &[("top", true, "top: 0 ! important")],
            ),
            (
                "a {\r\n  color: red;\r\n  top: 0\r\n}",
                &[("color", false, "color: red;"), ("top", false, "top: 0")],
            ),
            ("a { --föo: 'ü'; }", &[("--föo", false, "--föo: 'ü';")]),
            ("a { $var: 1; @var: 2; }", &[("$var", false, "$var: 1;")]),
            (
                "a { #{$p}: 1px; color: red }",
                &[("color", false, "color: red")],
            ),
            ("a { a:hover { x: y } }", &[]),
        ];
        for (src, expected) in cases {
            assert_eq!(&decls(src), expected, "{src:?}");
        }
        let src = "a { color: red; top: 0 !important }";
        let got: Vec<_> = scan_direct_declarations(src, sp(2, 35))
            .iter()
            .map(|d| (d.span.start, d.span.end))
            .collect();
        assert_eq!(got, [(4, 15), (16, 33)]);
        assert!(scan_direct_declarations(src, sp(2, 3)).is_empty());
        assert!(scan_direct_declarations(src, sp(30, 10)).is_empty());
    }

    #[test]
    fn scan_direct_declarations_important() {
        let cases: &[(&str, bool)] = &[
            ("color: pink !important", true),
            ("color: pink !IMPORTANT", true),
            ("color: pink", false),
            ("color: important", false),
            ("color: !importanttt", false),
        ];
        for (decl, expected) in cases {
            let src = format!("{{{decl}}}");
            assert_eq!(decls(&src), [("color", *expected, *decl)], "{decl:?}");
        }
    }

    #[test]
    fn scan_direct_declarations_important_with_whitespace() {
        for decl in ["color: pink !   important", "color: pink !   IMPORTANT"] {
            let src = format!("{{{decl}}}");
            assert_eq!(decls(&src), [("color", true, decl)], "{decl:?}");
        }
    }

    #[test]
    fn scan_direct_declarations_after_comment() {
        assert_eq!(
            decls("a { /* c */ color: red; }"),
            [("color", false, "color: red;")]
        );
    }
}
