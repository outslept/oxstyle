//! `@stylistic/media-feature-colon-space-after` — require a single space after the
//! colon in media features.
//!
//! Colons inside function arguments such as `url(http://x)` are ignored. Whitespace is
//! read from the syntax-aware copy Stylelint uses: escapes are masked, comments are
//! blanked while scanning, and false `//` sequences are hidden. Fixes rewrite the CSS
//! whitespace run after the colon, leaving vertical tabs and no-break spaces in place.
//!
//! This module also hosts the local media-feature parsing helpers shared by the other
//! media-feature rules: search copies, comment/escape scans, function-argument spans,
//! PostCSS-compatible at-rule params, and a small `postcss-value-parser` port.

use cow_utils::CowUtils;

use oxc_css_parser::Syntax;
use serde_json::Value;

use super::common::{
    Tree, Whitespace, point, report_charset_warning, tree, whitespace_after_violates,
};
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Require a single space or disallow whitespace after the colon in media features.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/media-feature-colon-space-after/README.md>
    ///
    /// ### What it does
    ///
    /// Enforces `"always"` (a single space after `:`) or `"never"` (no whitespace after `:`)
    /// in `@media` feature params. Colons inside function arguments such as
    /// `url(http://x)` are ignored. An escaped space is a character of a word, not a run,
    /// and comments around the colon are preserved.
    ///
    /// ### Why is this bad?
    ///
    /// Media queries read cleaner with one consistent spacing convention. Auto-fix rewrites
    /// the leading CSS whitespace run after the colon; vertical tabs and no-break spaces are
    /// words to the tokenizer and stay beside the written space.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for `"always"`:
    /// ```css
    /// @media (max-width:600px) {}
    /// ```
    ///
    /// Examples of **correct** code for `"always"`:
    /// ```css
    /// @media (max-width: 600px) {}
    /// ```
    ///
    /// Examples of **incorrect** code for `"never"`:
    /// ```css
    /// @media (max-width: 600px) {}
    /// ```
    ///
    /// Examples of **correct** code for `"never"`:
    /// ```css
    /// @media (max-width:600px) {}
    /// ```
    "@stylistic/media-feature-colon-space-after", style, fix = fix;
    #[derive(Debug, Clone)]
    pub struct StylisticMediaFeatureColonSpaceAfter {
        /// `true` for `"always"`, `false` for `"never"`.
        always: bool,
    }
}

impl CssRule for StylisticMediaFeatureColonSpaceAfter {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let always = match primary?.as_str()? {
            "always" => true,
            "never" => false,
            // Other primaries are invalid options for this rule.
            _ => return None,
        };
        Some(Self { always })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        report_charset_warning(ctx, Self::NAME);
        let tree = tree(ctx);
        let rules = media_rules(&tree, ctx.syntax);
        for rule in rules {
            // `search` hides comments, strings and escapes for delimiter scanning; `run`
            // masks escapes only, for the whitespace check.
            let (search, run) = search_copy(rule.params, ctx.syntax);
            // A colon inside a non-combinator call's arguments belongs to the call, not a
            // media feature.
            let excluded = excluded_function_spans(&search);
            let mut colons = Vec::new();
            for (idx, byte) in search.bytes().enumerate() {
                if byte != b':' {
                    continue;
                }
                if excluded
                    .iter()
                    .any(|&(start, end)| idx >= start && idx < end)
                {
                    continue;
                }
                colons.push(idx);
            }
            for idx in colons {
                let expectation = if self.always {
                    super::common::Expectation::Always
                } else {
                    super::common::Expectation::Never
                };
                if !whitespace_after_violates(
                    Whitespace::Space,
                    expectation,
                    &run,
                    idx,
                    None,
                    false,
                ) {
                    continue;
                }
                let message = if self.always {
                    "Expected single space after \":\""
                } else {
                    "Unexpected whitespace after \":\""
                };
                let abs = rule.offset + idx;
                // Replace only the CSS whitespace run after the colon; a vertical tab is a
                // word and stays where the written space is inserted in front of it.
                let run_end = whitespace_run_end(rule.params, idx + 1);
                let fix = Fix::single(
                    super::common::span(abs + 1, abs + 1 + (run_end - (idx + 1))),
                    if self.always { " " } else { "" },
                );
                ctx.report_with_fix(Self::NAME, point(abs), message, fix);
            }
        }
    }
}

crate::impl_rule_runner!(StylisticMediaFeatureColonSpaceAfter, run_once);

// ---------------------------------------------------------------------------
// Local shared helpers for the media-feature rules.
// ---------------------------------------------------------------------------

/// One `@media` at-rule's parameters and their source offsets.
pub(super) struct MediaRule<'a> {
    /// Trimmed parameters as PostCSS reports them (without `afterName` or `between`).
    pub params: &'a str,
    /// Byte offset of `params` in the source, used for warning spans and fixes.
    pub offset: usize,
    /// Byte offset just after the `@media` name, where `afterName` begins.
    pub name_end: usize,
}

/// Collects `@media` at-rules with PostCSS-compatible parameter ranges.
///
/// oxc's parser can swallow a block after an unmatched quote inside a bare `url(...)`, so
/// the parameter range is recomputed from raw source using PostCSS's tokenizer reading
/// rather than copied from the AST's `params` span.
pub(super) fn media_rules<'a>(tree: &'a Tree<'a>, syntax: Syntax) -> Vec<MediaRule<'a>> {
    let mut out = Vec::new();
    for node in tree.nodes.iter().skip(1) {
        let Some(at_rule) = node.at_rule() else {
            continue;
        };
        if !at_rule.name.eq_ignore_ascii_case("media") || at_rule.is_variable || at_rule.is_mixin {
            continue;
        }
        let name_end = at_rule.name_span.end as usize;
        let (params, offset) = compute_media_params(tree.source, name_end, syntax);
        out.push(MediaRule {
            params,
            offset,
            name_end,
        });
    }
    out
}

fn is_url_bracket_name_byte(b: u8) -> bool {
    matches!(
        b,
        b'\t'
            | b'\n'
            | 0x0c
            | b'\r'
            | b' '
            | b'"'
            | b'\''
            | b'('
            | b')'
            | b','
            | b'/'
            | b':'
            | b';'
            | b'['
            | b']'
            | b'{'
            | b'}'
    )
}

fn starts_url_bracket(source: &str, open: usize) -> bool {
    let bytes = source.as_bytes();
    if open < 3 {
        return false;
    }
    if !bytes[open - 3..open].eq_ignore_ascii_case(b"url") {
        return false;
    }
    if open >= 4 && !is_url_bracket_name_byte(bytes[open - 4]) {
        return false;
    }
    let mut i = open + 1;
    while i < bytes.len() && matches!(bytes[i], b'\t' | b'\n' | 0x0c | b'\r' | b' ') {
        i += 1;
    }
    !matches!(bytes.get(i), Some(b'"' | b'\''))
}

/// Reads the PostCSS-style parameters of an at-rule starting after its name.
///
/// Leading/trailing spaces and comments are trimmed into `raws.afterName`/`raws.between`.
/// The scanner mirrors PostCSS's bracket handling, including its bare `url(...)` bracket
/// token, so quotes or braces inside a bare address do not end the prelude early.
fn compute_media_params(source: &str, name_end: usize, syntax: Syntax) -> (&str, usize) {
    let bytes = source.as_bytes();
    let len = bytes.len();
    let spells_inline = spells_inline_comments(syntax);
    let mut pos = name_end.min(len);
    let mut stack: Vec<u8> = Vec::new();
    let mut first_other: Option<usize> = None;
    let mut last_other_end: Option<usize> = None;
    let mut mark_other = |start: usize, end: usize| {
        if first_other.is_none() {
            first_other = Some(start);
        }
        last_other_end = Some(end);
    };

    while pos < len {
        let b = bytes[pos];
        if is_css_whitespace_byte(b) {
            pos += 1;
            continue;
        }
        if b == b'/' && bytes.get(pos + 1) == Some(&b'*') {
            let end = source[pos + 2..]
                .find("*/")
                .map_or(len, |off| pos + 2 + off + 2);
            pos = end;
            continue;
        }
        if spells_inline && b == b'/' && bytes.get(pos + 1) == Some(&b'/') {
            let mut end = pos + 2;
            while end < len && !matches!(bytes[end], b'\n' | b'\r') {
                end += 1;
            }
            pos = end;
            continue;
        }
        if b == b'"' || b == b'\'' {
            let end = skip_string_end(source, pos);
            mark_other(pos, end);
            pos = end;
            continue;
        }
        if b == b'\\' {
            let end = skip_escape_token(source, pos);
            mark_other(pos, end);
            pos = end;
            continue;
        }
        if (b == b'#' || b == b'@' || b == b'$') && bytes.get(pos + 1) == Some(&b'{')
            || (b == b'$' && bytes.get(pos + 1) == Some(&b'('))
        {
            let end = skip_balanced_interpolation(source, pos);
            mark_other(pos, end);
            pos = end;
            continue;
        }
        if b == b'(' {
            if starts_url_bracket(source, pos) {
                let mut i = pos + 1;
                while i < len {
                    if bytes[i] == b')' {
                        let mut back = 0usize;
                        let mut j = i;
                        while j > pos + 1 && bytes[j - 1] == b'\\' {
                            back += 1;
                            j -= 1;
                        }
                        if back.is_multiple_of(2) {
                            i += 1;
                            break;
                        }
                    }
                    i += 1;
                }
                mark_other(pos, i);
                pos = i;
                continue;
            }
            stack.push(b')');
            mark_other(pos, pos + 1);
            pos += 1;
            continue;
        }
        if b == b'[' {
            stack.push(b']');
            mark_other(pos, pos + 1);
            pos += 1;
            continue;
        }
        if matches!(b, b')' | b']') {
            if stack.last() == Some(&b) {
                stack.pop();
            }
            mark_other(pos, pos + 1);
            pos += 1;
            continue;
        }
        if b == b'{' {
            if stack.is_empty() {
                break;
            }
            stack.push(b'}');
            mark_other(pos, pos + 1);
            pos += 1;
            continue;
        }
        if matches!(b, b';' | b'}') && stack.is_empty() {
            break;
        }
        mark_other(pos, pos + 1);
        pos += 1;
    }
    match (first_other, last_other_end) {
        (Some(start), Some(end)) => (&source[start..end], start),
        _ => ("", name_end.min(len)),
    }
}

/// Skips a Sass/Less/simple-vars interpolation so its braces do not terminate params.
fn skip_balanced_interpolation(source: &str, pos: usize) -> usize {
    let bytes = source.as_bytes();
    let open = pos + 1;
    let close = if bytes.get(open) == Some(&b'{') {
        b'}'
    } else {
        b')'
    };
    let mut depth = 0usize;
    let mut i = open;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'"' || b == b'\'' {
            i = skip_string_end(source, i);
            continue;
        }
        if b == b'\\' {
            i = skip_escape_token(source, i);
            continue;
        }
        if b == bytes[open] {
            depth += 1;
        } else if b == close {
            depth -= 1;
            if depth == 0 {
                return i + 1;
            }
        }
        i += 1;
    }
    bytes.len()
}

/// Skips one PostCSS word escape at `pos` (backslash plus character or hex escape).
fn skip_escape_token(source: &str, pos: usize) -> usize {
    let bytes = source.as_bytes();
    let mut i = pos + 1;
    if i >= bytes.len() {
        return bytes.len();
    }
    if bytes[i].is_ascii_hexdigit() {
        let mut count = 0;
        while i < bytes.len() && count < 6 && bytes[i].is_ascii_hexdigit() {
            i += 1;
            count += 1;
        }
        if matches!(bytes.get(i), Some(b' ' | b'\t' | b'\n' | b'\r' | 0x0c)) {
            i += 1;
        }
        i
    } else {
        let ch = source[i..].chars().next().unwrap_or('\u{FFFD}');
        i + ch.len_utf8()
    }
}

pub(super) fn is_css_whitespace_byte(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0c)
}

pub(super) fn whitespace_run_end(source: &str, mut i: usize) -> usize {
    let bytes = source.as_bytes();
    i = i.min(bytes.len());
    while i < bytes.len() && is_css_whitespace_byte(bytes[i]) {
        i += 1;
    }
    i
}

pub(super) fn whitespace_run_start(source: &str, mut i: usize) -> usize {
    let bytes = source.as_bytes();
    i = i.min(bytes.len());
    while i > 0 && is_css_whitespace_byte(bytes[i - 1]) {
        i -= 1;
    }
    i
}

#[derive(Debug, Clone, Copy)]
pub(super) struct CommentSpan {
    pub start: usize,
    pub end: usize,
    pub is_inline: bool,
}

pub(super) fn spells_inline_comments(syntax: Syntax) -> bool {
    matches!(syntax, Syntax::Scss | Syntax::Sass | Syntax::Less)
}

pub(super) fn inline_ends_on_form_feed(syntax: Syntax) -> bool {
    matches!(syntax, Syntax::Scss | Syntax::Sass)
}

fn is_ident_code_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '-' || c == '_' || (c as u32) >= 0x80
}

fn skip_string_end(text: &str, quote_idx: usize) -> usize {
    let bytes = text.as_bytes();
    let quote = bytes.get(quote_idx).copied();
    let mut i = quote_idx + 1;
    while i < bytes.len() {
        if Some(bytes[i]) == quote {
            return i + 1;
        }
        if bytes[i] == b'\\' {
            i = (i + 2).min(bytes.len());
        } else {
            i += 1;
        }
    }
    bytes.len()
}

#[derive(Debug, Clone, Copy)]
pub(super) struct EscapeSpan {
    pub start: usize,
    pub end: usize,
}

/// Decodes one CSS identifier character at `idx`, returning the character (if any)
/// and the end byte offset.
pub(super) fn read_ident_char(text: &str, idx: usize) -> (Option<char>, usize) {
    let bytes = text.as_bytes();
    if bytes.get(idx) != Some(&b'\\') {
        let Some(ch) = text.get(idx..).and_then(|s| s.chars().next()) else {
            return (None, idx + 1);
        };
        return (Some(ch), idx + ch.len_utf8());
    }
    let next_idx = idx + 1;
    let Some(&next) = bytes.get(next_idx) else {
        return (None, idx + 1);
    };
    if matches!(next, b'\n' | b'\r' | 0x0c) {
        return (None, idx + 1);
    }
    // Hexadecimal escape.
    let mut hex_end = next_idx;
    let mut value: u32 = 0;
    let mut count = 0;
    while hex_end < bytes.len() && count < 6 {
        let b = bytes[hex_end];
        let d = match b {
            b'0'..=b'9' => (b - b'0') as u32,
            b'a'..=b'f' => (b - b'a' + 10) as u32,
            b'A'..=b'F' => (b - b'A' + 10) as u32,
            _ => break,
        };
        value = value * 16 + d;
        hex_end += 1;
        count += 1;
    }
    if count > 0 {
        // One whitespace character closes a hex escape (a CRLF pair counts as one).
        let mut end = hex_end;
        if let Some(&b) = bytes.get(end) {
            if b == b'\r' && bytes.get(end + 1) == Some(&b'\n') {
                end += 2;
            } else if is_css_whitespace_byte(b) {
                end += 1;
            }
        }
        let ch = char::from_u32(value)
            .filter(|_| value != 0 && !(0xD800..=0xDFFF).contains(&value))
            .unwrap_or('\u{FFFD}');
        return (Some(ch), end);
    }
    let Some(ch) = text.get(next_idx..).and_then(|s| s.chars().next()) else {
        return (None, idx + 1);
    };
    (Some(ch), next_idx + ch.len_utf8())
}

fn names_an_address(name: &str) -> bool {
    let mut idx = 0;
    for letter in "url".chars() {
        let (ch, end) = read_ident_char(name, idx);
        if ch.is_none_or(|c| c.to_ascii_lowercase() != letter) {
            return false;
        }
        idx = end;
    }
    idx == name.len()
}

pub(super) struct IdentToken {
    pub raw_start: usize,
    pub raw_end: usize,
    pub decoded: String,
}

pub(super) fn read_ident_token(text: &str, start: usize, end: usize) -> IdentToken {
    let bytes = text.as_bytes();
    let mut i = start;
    let mut decoded = String::new();
    while i < end {
        let b = bytes[i];
        if b == b'\\' {
            let (ch, next) = read_ident_char(text, i);
            let Some(ch) = ch else { break };
            decoded.push(ch);
            i = next.min(end);
        } else if b < 0x80 {
            let ch = b as char;
            if is_ident_code_char(ch) {
                decoded.push(ch);
                i += 1;
            } else {
                break;
            }
        } else {
            let ch = text[i..end].chars().next().unwrap_or('\u{FFFD}');
            decoded.push(ch);
            i += ch.len_utf8();
        }
    }
    IdentToken {
        raw_start: start,
        raw_end: i,
        decoded,
    }
}

/// Finds block comments, plus `//` comments when the syntax spells them.
///
/// Bare standalone `url(...)` addresses are stepped over so a protocol's `//` does not
/// open a comment. Block comments inside a URL token are returned when the PostCSS
/// tokenizer reads them as code behind whitespace or a non-`url` name.
pub(super) fn comment_spans(text: &str, syntax: Syntax) -> Vec<CommentSpan> {
    let bytes = text.as_bytes();
    let spells_inline = spells_inline_comments(syntax);
    let ends_on_ff = inline_ends_on_form_feed(syntax);
    let mut spans = Vec::new();
    let mut i = 0usize;
    let mut behind_identifier = false;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\\' {
            let (ch, end) = read_ident_char(text, i);
            if ch.is_some() {
                i = end.max(i + 1);
                behind_identifier = true;
            } else {
                i += 1;
                behind_identifier = false;
            }
            continue;
        }
        if b == b'"' || b == b'\'' {
            i = skip_string_end(text, i);
            behind_identifier = false;
            continue;
        }
        if b == b'/' && bytes.get(i + 1) == Some(&b'*') {
            let end = text[i + 2..]
                .find("*/")
                .map_or(bytes.len(), |off| i + 2 + off + 2);
            spans.push(CommentSpan {
                start: i,
                end,
                is_inline: false,
            });
            i = end;
            behind_identifier = false;
            continue;
        }
        if spells_inline && b == b'/' && bytes.get(i + 1) == Some(&b'/') {
            let mut end = i + 2;
            while end < bytes.len() {
                let c = bytes[end];
                if c == b'\n' || c == b'\r' || (ends_on_ff && c == 0x0c) {
                    break;
                }
                end += 1;
            }
            spans.push(CommentSpan {
                start: i,
                end,
                is_inline: true,
            });
            i = end;
            behind_identifier = false;
            continue;
        }
        // A standalone `url(` address swallows its content, including comments.
        if b == b'(' && !behind_identifier {
            // Find the name ending at this parenthesis.
            let mut name_start = i;
            while name_start > 0 {
                let prev = bytes[name_start - 1];
                if prev >= 0x80 {
                    // Step back to the start of the UTF-8 character.
                    let mut s = name_start - 1;
                    while s > 0 && (bytes[s] & 0xC0) == 0x80 {
                        s -= 1;
                    }
                    name_start = s;
                } else if is_ident_code_char(prev as char) || prev == b'\\' {
                    name_start -= 1;
                } else {
                    break;
                }
            }
            let name = &text[name_start..i];
            if names_an_address(name) {
                let before_ok = name_start == 0
                    || match text[..name_start].chars().next_back() {
                        Some(c) => !is_ident_code_char(c) && c != '}' && c != '\\',
                        None => true,
                    };
                if before_ok {
                    let open = i + 1;
                    let mut j = open;
                    while j < bytes.len() && is_css_whitespace_byte(bytes[j]) {
                        j += 1;
                    }
                    let quoted = bytes.get(j).is_some_and(|&c| c == b'"' || c == b'\'');
                    if quoted {
                        i = skip_string_end(text, j);
                    } else {
                        // Determine whether comments inside count as comments.
                        let name_literal = &text[name_start..i];
                        let space_after =
                            bytes.get(open).is_some_and(|&c| is_css_whitespace_byte(c));
                        let reads_comments = space_after
                            || name_literal != "url"
                            || syntax == Syntax::Scss
                            || syntax == Syntax::Sass;
                        let mut k = open;
                        while k < bytes.len() {
                            let c = bytes[k];
                            if c == b')' {
                                k += 1;
                                break;
                            }
                            if c == b'\\' {
                                k = (k + 2).min(bytes.len());
                                continue;
                            }
                            if reads_comments
                                && c == b'*'
                                && bytes.get(k.wrapping_sub(1)) == Some(&b'/')
                            {
                                // handled at slash branch below
                            }
                            if reads_comments && c == b'/' && bytes.get(k + 1) == Some(&b'*') {
                                let end = text[k + 2..]
                                    .find("*/")
                                    .map_or(bytes.len(), |off| k + 2 + off + 2);
                                spans.push(CommentSpan {
                                    start: k,
                                    end,
                                    is_inline: false,
                                });
                                k = end;
                                continue;
                            }
                            if reads_comments
                                && spells_inline
                                && c == b'/'
                                && bytes.get(k + 1) == Some(&b'/')
                            {
                                let mut end = k + 2;
                                while end < bytes.len() {
                                    let d = bytes[end];
                                    if d == b'\n' || d == b'\r' || (ends_on_ff && d == 0x0c) {
                                        break;
                                    }
                                    end += 1;
                                }
                                spans.push(CommentSpan {
                                    start: k,
                                    end,
                                    is_inline: true,
                                });
                                k = end;
                                continue;
                            }
                            if reads_comments && (c == b'"' || c == b'\'') {
                                k = skip_string_end(text, k);
                                continue;
                            }
                            k += 1;
                        }
                        i = k;
                    }
                    behind_identifier = false;
                    continue;
                }
            }
        }
        let ch = text[i..].chars().next().unwrap_or('\u{FFFD}');
        behind_identifier = ch == '}' || is_ident_code_char(ch);
        i += ch.len_utf8();
    }
    spans.sort_by_key(|s| s.start);
    spans
}

fn escape_spans(text: &str, syntax: Syntax, comments: &[CommentSpan]) -> Vec<EscapeSpan> {
    let bytes = text.as_bytes();
    let spells_inline = spells_inline_comments(syntax);
    let mut spans = Vec::new();
    let mut i = 0usize;
    let mut ci = 0usize;
    while i < bytes.len() {
        while ci < comments.len() && comments[ci].end <= i {
            ci += 1;
        }
        if ci < comments.len() && comments[ci].start == i {
            i = comments[ci].end;
            continue;
        }
        let b = bytes[i];
        if b == b'"' || b == b'\'' {
            i = skip_string_end(text, i);
            continue;
        }
        if b == b'\\' {
            let next = bytes.get(i + 1).copied();
            let Some(n) = next else {
                i += 1;
                continue;
            };
            if matches!(n, b'\n' | b'\r' | 0x0c) {
                i += 1;
                continue;
            }
            if n == b'/' {
                let after = bytes.get(i + 2).copied();
                if after == Some(b'*') || (spells_inline && after == Some(b'/')) {
                    i += 1;
                    continue;
                }
            }
            let is_hex = n.is_ascii_hexdigit();
            if is_hex {
                let mut end = i + 1;
                let mut count = 0;
                while end < bytes.len() && count < 6 && bytes[end].is_ascii_hexdigit() {
                    end += 1;
                    count += 1;
                }
                if let Some(&t) = bytes.get(end) {
                    if t == b'\r' && bytes.get(end + 1) == Some(&b'\n') {
                        end += 2;
                    } else if is_css_whitespace_byte(t) {
                        end += 1;
                    }
                }
                spans.push(EscapeSpan { start: i, end });
                i = end;
                continue;
            }
            let end = i + 1 + text[i + 1..].chars().next().map_or(1, char::len_utf8);
            spans.push(EscapeSpan { start: i, end });
            i = end;
            continue;
        }
        i += 1;
    }
    spans
}

fn mask_escapes(bytes: &mut [u8], text: &str, spans: &[EscapeSpan], terminator_stays: bool) {
    for span in spans {
        let slice = &text[span.start..span.end];
        let mut keep = 0usize;
        if slice.len() > 2 {
            let trailing_start = slice
                .bytes()
                .rposition(|b| !is_css_whitespace_byte(b))
                .map_or(0, |p| p + 1);
            let terminator = &slice[trailing_start..];
            if !terminator.is_empty() {
                let is_line_break =
                    terminator == "\n" || terminator == "\r\n" || terminator.contains('\r');
                if terminator_stays || is_line_break {
                    keep = terminator.len();
                }
            }
        }
        let mask_end = span.end - keep;
        for b in &mut bytes[span.start..mask_end] {
            *b = b'x';
        }
        // kept terminator stays as is
    }
}

fn mask_strings_in_search(bytes: &mut [u8], text: &str, comments: &[CommentSpan]) {
    let orig = text.as_bytes();
    let mut i = 0usize;
    let mut ci = 0usize;
    while i < orig.len() {
        while ci < comments.len() && comments[ci].end <= i {
            ci += 1;
        }
        if ci < comments.len() && comments[ci].start == i {
            i = comments[ci].end;
            continue;
        }
        let b = bytes[i];
        if b == b'"' || b == b'\'' {
            let end = skip_string_end(text, i);
            let end = end.min(bytes.len());
            for x in &mut bytes[i..end] {
                *x = b'?';
            }
            i = end;
            continue;
        }
        if b == b'\\' {
            i += 1;
            if i < orig.len() {
                let len = text[i..].chars().next().map_or(1, char::len_utf8);
                i += len;
            }
            continue;
        }
        i += 1;
    }
}

/// Returns `text` with escapes masked, keeping whitespace that closes a hex escape.
pub(super) fn run_copy(text: &str, syntax: Syntax) -> String {
    let comments = comment_spans(text, syntax);
    let escapes = escape_spans(text, syntax, &comments);
    let mut run = text.as_bytes().to_vec();
    mask_escapes(&mut run, text, &escapes, true);
    String::from_utf8(run).unwrap_or_default()
}

/// Builds the two copies Stylelint's `searchCopy` produces: one for scanning
/// delimiters (comments blanked, strings/escapes masked, false `//` hidden) and
/// one used for measuring adjacent whitespace (escapes masked only).
///
/// Masks preserve byte length so every index and warning offset stays in source
/// coordinates.
pub(super) fn search_copy(text: &str, syntax: Syntax) -> (String, String) {
    let comments = comment_spans(text, syntax);
    let escapes = escape_spans(text, syntax, &comments);
    let mut search = text.as_bytes().to_vec();
    for comment in &comments {
        for b in &mut search[comment.start..comment.end] {
            *b = b' ';
        }
    }
    mask_escapes(&mut search, text, &escapes, false);
    mask_strings_in_search(&mut search, text, &comments);
    // Hide the second slash of every remaining `//`.
    let mut i = 0usize;
    while i + 1 < search.len() {
        if search[i] == b'/' && search[i + 1] == b'/' {
            search[i + 1] = b'?';
        }
        i += 1;
    }
    let mut run = text.as_bytes().to_vec();
    mask_escapes(&mut run, text, &escapes, true);
    (
        String::from_utf8(search).unwrap_or_default(),
        String::from_utf8(run).unwrap_or_default(),
    )
}

fn opens_no_identifier(run: &str) -> bool {
    let mut chars = run.chars();
    match chars.next() {
        Some('-') => match chars.next() {
            Some(c) => c.is_ascii_digit(),
            None => true,
        },
        Some(c) => c.is_ascii_digit(),
        None => false,
    }
}

/// Port of `findFunctionArgumentSpans` over an already-masked search copy.
pub(super) fn function_argument_spans(text: &str) -> Vec<(usize, usize, String)> {
    let bytes = text.as_bytes();
    let mut spans = Vec::new();
    let mut openings: Vec<Option<(usize, String)>> = Vec::new();
    let mut index = 0usize;
    let mut run_start: Option<usize> = None;
    let mut run_end: isize = -1;
    while index < bytes.len() {
        let b = bytes[index];
        if b == b'"' || b == b'\'' {
            if run_start.is_some() {
                run_end = index as isize;
            }
            index = skip_string_end(text, index);
            run_start = None;
            continue;
        }
        if b == b'/' && bytes.get(index + 1) == Some(&b'*') {
            if run_start.is_some() {
                run_end = index as isize;
            }
            index = text[index + 2..]
                .find("*/")
                .map_or(bytes.len(), |off| index + 2 + off + 2);
            run_start = None;
            continue;
        }
        if b == b'/' && bytes.get(index + 1) == Some(&b'/') {
            if run_start.is_some() {
                run_end = index as isize;
            }
            let mut end = index + 2;
            while end < bytes.len() && bytes[end] != b'\n' && bytes[end] != b'\r' {
                end += 1;
            }
            index = end;
            run_start = None;
            continue;
        }
        if b == b'\\' {
            let (ch, end) = read_ident_char(text, index);
            if ch.is_some() {
                if run_start.is_none() {
                    run_start = Some(index);
                }
                index = end.max(index + 1);
            } else {
                if run_start.is_some() {
                    run_end = index as isize;
                }
                index += 1;
                run_start = None;
            }
            continue;
        }
        if b == b'(' {
            let name = match run_start {
                None => {
                    let prev = index.checked_sub(1).and_then(|p| bytes.get(p)).copied();
                    if prev == Some(b'%') && run_end != index as isize - 1 {
                        "%".to_string()
                    } else {
                        String::new()
                    }
                }
                Some(start) => {
                    let run = &text[start..index];
                    if opens_no_identifier(run) {
                        String::new()
                    } else {
                        run.cow_to_lowercase().into_owned()
                    }
                }
            };
            openings.push(if name.is_empty() {
                None
            } else {
                Some((index + 1, name))
            });
            if run_start.is_some() {
                run_end = index as isize;
            }
            run_start = None;
            index += 1;
            continue;
        }
        if b == b')' {
            if let Some(opening) = openings.pop()
                && let Some((start, name)) = opening
            {
                spans.push((start, index, name));
            }
            if run_start.is_some() {
                run_end = index as isize;
            }
            run_start = None;
            index += 1;
            continue;
        }
        let ch = text[index..].chars().next().unwrap_or('\u{FFFD}');
        if is_ident_code_char(ch) {
            if run_start.is_none() {
                run_start = Some(index);
            }
            index += ch.len_utf8();
        } else {
            if run_start.is_some() {
                run_end = index as isize;
            }
            run_start = None;
            index += ch.len_utf8();
        }
    }
    for (start, name) in openings.into_iter().flatten() {
        spans.push((start, bytes.len(), name));
    }
    spans
}

pub(super) fn excluded_function_spans(search: &str) -> Vec<(usize, usize)> {
    function_argument_spans(search)
        .into_iter()
        .filter(|(_, _, name)| !matches!(name.as_str(), "and" | "not" | "only" | "or"))
        .map(|(start, end, _)| (start, end))
        .collect()
}

/// Finds media range operators (`>=`, `<=`, `>`, `<`, `=`) in `search`, dropping
/// those whose start stands inside one of the excluded function-argument spans.
pub(super) fn media_operators(search: &str, excluded: &[(usize, usize)]) -> Vec<(usize, usize)> {
    let bytes = search.as_bytes();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        let len = if matches!(bytes[i], b'>' | b'<') && bytes.get(i + 1) == Some(&b'=') {
            2
        } else if matches!(bytes[i], b'>' | b'<' | b'=') {
            1
        } else {
            i += 1;
            continue;
        };
        if !excluded.iter().any(|&(start, end)| i >= start && i < end) {
            out.push((i, len));
        }
        i += len;
    }
    out
}

pub(super) fn edit_keeps_escaped_character(
    text: &str,
    start: usize,
    end: usize,
    written: &str,
) -> bool {
    let prefix = &text[..start.min(text.len())];
    let backslashes = prefix.bytes().rev().take_while(|&b| b == b'\\').count();
    if backslashes % 2 == 0 {
        return true;
    }
    let original = text.get(start..).and_then(|s| s.chars().next());
    let mut replacement = String::from(written);
    replacement.push_str(text.get(end..).unwrap_or(""));
    let new_first = replacement.chars().next();
    original == new_first
}

/// Heuristic port of the address-reading guard used by fixes that write whitespace
/// around a value starting with a bare `url(...)`.
pub(super) fn url_rereads_guard(text: &str, edit_end: usize) -> bool {
    let rest = &text[edit_end.min(text.len())..];
    if !rest.starts_with("url") {
        return false;
    }
    let mut i = 3usize;
    let bytes = rest.as_bytes();
    while i < bytes.len() && is_css_whitespace_byte(bytes[i]) {
        i += 1;
    }
    if bytes.get(i) != Some(&b'(') {
        return false;
    }
    let mut depth = 0usize;
    let mut j = i;
    while j < bytes.len() {
        match bytes[j] {
            b'\\' => j += 1,
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            _ => {}
        }
        j += 1;
    }
    let end = j.min(bytes.len());
    let inside = &rest[i + 1..end.min(rest.len())];
    inside.contains('"') || inside.contains('\'') || inside.contains(':')
}

// ---------------------------------------------------------------------------
// Local copy of postcss-value-parser's parse tree for the slash and parentheses
// rules.
//
// The port mirrors `postcss-value-parser`'s `parse.js` closely (including its
// whitespace attachment, comment quirks, bare `url(...)` branch, and unmatched
// node end indexes) because those details decide where Stylelint reports
// warnings and which fixes it refuses. Positions are byte offsets in the input.
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub(super) struct VpNode {
    pub source_index: usize,
    pub source_end_index: usize,
    pub kind: VpKind,
}

#[derive(Debug, Clone)]
pub(super) enum VpKind {
    Word {
        value: String,
    },
    String,
    Div {
        value: char,
        before: String,
        after: String,
    },
    Space {
        value: String,
    },
    Comment,
    Function(VpFunction),
}

#[derive(Debug, Clone)]
pub(super) struct VpFunction {
    pub name: String,
    pub before: String,
    pub after: String,
    pub nodes: Vec<VpNode>,
    pub unclosed: bool,
}

fn code_at(bytes: &[u8], idx: usize) -> u32 {
    bytes.get(idx).map_or(0x11_0000, |&b| b as u32)
}

pub(super) fn parse_value(input: &str) -> Vec<VpNode> {
    let bytes = input.as_bytes();
    let max = bytes.len();
    struct Frame {
        children: Vec<VpNode>,
        source_index: usize,
        name: String,
        before: String,
        is_root: bool,
    }
    let mut stack = vec![Frame {
        children: Vec::new(),
        source_index: 0,
        name: String::new(),
        before: String::new(),
        is_root: true,
    }];
    let mut pos = 0usize;
    let mut code = code_at(bytes, pos);
    let mut name = String::new();
    let mut before = String::new();
    let mut after = String::new();

    let parent_is_calc = |stack: &Vec<Frame>| -> bool {
        stack.last().is_some_and(|f| !f.is_root && f.name == "calc")
    };
    let balanced = |stack: &Vec<Frame>| -> usize { stack.len() - 1 };

    while pos < max {
        if code <= 32 {
            let mut next = pos;
            loop {
                next += 1;
                code = code_at(bytes, next);
                if code > 32 {
                    break;
                }
            }
            let token = input[pos..next.min(max)].to_string();
            let prev_is_div = stack
                .last()
                .and_then(|f| f.children.last())
                .is_some_and(|n| matches!(n.kind, VpKind::Div { .. }));
            if code == b')' as u32 && balanced(&stack) > 0 {
                after = token;
            } else if prev_is_div {
                if let Some(frame) = stack.last_mut()
                    && let Some(prev) = frame.children.last_mut()
                    && let VpKind::Div {
                        after: ref mut div_after,
                        ..
                    } = prev.kind
                {
                    *div_after = token;
                    prev.source_end_index += div_after.len();
                }
            } else if code == b',' as u32
                || code == b':' as u32
                || (code == b'/' as u32
                    && bytes.get(next + 1) != Some(&b'*')
                    && (!stack.last().is_some_and(|f| !f.is_root) || !parent_is_calc(&stack)))
            {
                before = token;
            } else {
                stack
                    .last_mut()
                    .expect("value parser stack has a root frame")
                    .children
                    .push(VpNode {
                        source_index: pos,
                        source_end_index: next.min(max),
                        kind: VpKind::Space { value: token },
                    });
            }
            pos = next;
            code = code_at(bytes, pos);
            continue;
        }
        if code == b'\'' as u32 || code == b'"' as u32 {
            let quote = if code == b'\'' as u32 { '\'' } else { '"' };
            let mut search_from = pos + 1;
            let (close_idx, unclosed) = loop {
                if let Some(found) = input[search_from.min(max)..].find(quote) {
                    let idx = search_from + found;
                    let mut ep = idx;
                    let mut escape = false;
                    while ep > 0 && bytes.get(ep - 1) == Some(&b'\\') {
                        ep -= 1;
                        escape = !escape;
                    }
                    if !escape {
                        break (idx, false);
                    }
                    search_from = idx + 1;
                } else {
                    break (max, true);
                }
            };
            let end_pos = if unclosed { max } else { close_idx + 1 };
            stack
                .last_mut()
                .expect("value parser stack has a root frame")
                .children
                .push(VpNode {
                    source_index: pos,
                    source_end_index: end_pos,
                    kind: VpKind::String,
                });
            pos = close_idx + 1;
            code = code_at(bytes, pos);
            continue;
        }
        if code == b'/' as u32 && bytes.get(pos + 1) == Some(&b'*') {
            let close = input[pos..].find("*/").map(|off| pos + off + 2);
            let (end_pos, unclosed) = match close {
                Some(end) => (end, false),
                None => (max, true),
            };
            stack
                .last_mut()
                .expect("value parser stack has a root frame")
                .children
                .push(VpNode {
                    source_index: pos,
                    source_end_index: end_pos,
                    kind: VpKind::Comment,
                });
            pos = if unclosed { max + 2 } else { end_pos };
            code = code_at(bytes, pos);
            continue;
        }
        if (code == b'/' as u32 || code == b'*' as u32) && parent_is_calc(&stack) {
            let ch = input[pos..].chars().next().unwrap_or('/');
            let node = VpNode {
                source_index: pos.saturating_sub(before.len()),
                source_end_index: pos + 1,
                kind: VpKind::Word {
                    value: ch.to_string(),
                },
            };
            stack
                .last_mut()
                .expect("value parser stack has a root frame")
                .children
                .push(node);
            pos += 1;
            code = code_at(bytes, pos);
            continue;
        }
        if code == b'/' as u32 || code == b',' as u32 || code == b':' as u32 {
            let ch = input[pos..].chars().next().unwrap_or('/');
            let node = VpNode {
                source_index: pos.saturating_sub(before.len()),
                source_end_index: pos + 1,
                kind: VpKind::Div {
                    value: ch,
                    before: std::mem::take(&mut before),
                    after: String::new(),
                },
            };
            stack
                .last_mut()
                .expect("value parser stack has a root frame")
                .children
                .push(node);
            pos += 1;
            code = code_at(bytes, pos);
            continue;
        }
        if code == b'(' as u32 {
            let open = pos;
            let mut next = pos;
            loop {
                next += 1;
                code = code_at(bytes, next);
                if code > 32 {
                    break;
                }
            }
            let after_open_pos = next;
            let before_str = input[(open + 1).min(max)..after_open_pos.min(max)].to_string();
            let fn_name = std::mem::take(&mut name);
            let source_index = pos.saturating_sub(fn_name.len());
            pos = after_open_pos;
            if fn_name == "url" && code != b'\'' as u32 && code != b'"' as u32 {
                // Bare address scanning.
                let mut next_i = after_open_pos as isize - 1;
                let mut unclosed = false;
                let close_i;
                loop {
                    let search_from = (next_i + 1).max(0) as usize;
                    if let Some(found) = input[search_from.min(max)..].find(')') {
                        let idx = search_from + found;
                        let mut ep = idx as isize;
                        let mut escape = false;
                        while ep > 0 && bytes.get((ep - 1) as usize) == Some(&b'\\') {
                            ep -= 1;
                            escape = !escape;
                        }
                        next_i = idx as isize;
                        if escape {
                            continue;
                        }
                        close_i = idx as isize;
                        break;
                    }
                    unclosed = true;
                    close_i = max as isize;
                    break;
                }
                let mut whitespace_pos = close_i;
                loop {
                    whitespace_pos -= 1;
                    let wcode = if whitespace_pos < 0 {
                        0x11_0000
                    } else if unclosed && whitespace_pos == max as isize {
                        b')' as u32
                    } else {
                        code_at(bytes, whitespace_pos as usize)
                    };
                    if wcode > 32 {
                        break;
                    }
                    if whitespace_pos <= -2 {
                        break;
                    }
                }
                let mut nodes: Vec<VpNode> = Vec::new();
                let mut token_after = String::new();
                if (open as isize) < whitespace_pos {
                    if pos as isize != whitespace_pos + 1 {
                        let start = pos;
                        let end = ((whitespace_pos + 1).max(0) as usize).min(max);
                        if start < end {
                            nodes.push(VpNode {
                                source_index: start,
                                source_end_index: end,
                                kind: VpKind::Word {
                                    value: input[start..end].to_string(),
                                },
                            });
                        }
                    }
                    if unclosed && whitespace_pos + 1 != close_i {
                        let start = ((whitespace_pos + 1).max(0) as usize).min(max);
                        let end = (close_i.max(0) as usize).min(max);
                        nodes.push(VpNode {
                            source_index: start,
                            source_end_index: end,
                            kind: VpKind::Space {
                                value: input[start..end].to_string(),
                            },
                        });
                    } else {
                        let start = ((whitespace_pos + 1).max(0) as usize).min(max);
                        let end = (close_i.max(0) as usize).min(max);
                        token_after = input[start..end].to_string();
                    }
                }
                let end_pos = if unclosed {
                    max
                } else {
                    (close_i.max(-1) + 1).max(0) as usize
                };
                stack
                    .last_mut()
                    .expect("value parser stack has a root frame")
                    .children
                    .push(VpNode {
                        source_index,
                        source_end_index: end_pos,
                        kind: VpKind::Function(VpFunction {
                            name: "url".to_string(),
                            before: before_str,
                            after: token_after,
                            nodes,
                            unclosed,
                        }),
                    });
                pos = if unclosed {
                    max + 1
                } else {
                    (close_i + 1) as usize
                };
                code = code_at(bytes, pos);
                continue;
            }
            stack.push(Frame {
                children: Vec::new(),
                source_index,
                name: fn_name,
                before: before_str,
                is_root: false,
            });
            code = code_at(bytes, pos);
            continue;
        }
        if code == b')' as u32 && balanced(&stack) > 0 {
            pos += 1;
            let frame = stack.pop().expect("value parser stack is non-empty");
            let after_str = std::mem::take(&mut after);
            let end_pos = pos;
            let node = VpNode {
                source_index: frame.source_index,
                source_end_index: end_pos,
                kind: VpKind::Function(VpFunction {
                    name: frame.name,
                    before: frame.before,
                    after: after_str,
                    nodes: frame.children,
                    unclosed: false,
                }),
            };
            stack
                .last_mut()
                .expect("value parser stack has a root frame")
                .children
                .push(node);
            code = code_at(bytes, pos);
            continue;
        }
        // Word.
        let start = pos;
        let mut next = pos;
        let mut cur = code;
        loop {
            if cur == b'\\' as u32 {
                next += 1;
            }
            next += 1;
            cur = code_at(bytes, next);
            if next >= max {
                break;
            }
            let parent_calc = parent_is_calc(&stack);
            let boundary = cur <= 32
                || cur == b'\'' as u32
                || cur == b'"' as u32
                || cur == b',' as u32
                || cur == b':' as u32
                || cur == b'/' as u32
                || cur == b'(' as u32
                || (cur == b'*' as u32 && parent_calc)
                || (cur == b')' as u32 && balanced(&stack) > 0);
            if boundary {
                break;
            }
        }
        let end = next.min(max);
        let token = input[start..end].to_string();
        if cur == b'(' as u32 {
            name = token;
        } else {
            stack
                .last_mut()
                .expect("value parser stack has a root frame")
                .children
                .push(VpNode {
                    source_index: start,
                    source_end_index: end,
                    kind: VpKind::Word { value: token },
                });
        }
        pos = next;
        code = code_at(bytes, pos);
    }
    while stack.len() > 1 {
        let frame = stack.pop().expect("value parser stack is non-empty");
        let node = VpNode {
            source_index: frame.source_index,
            source_end_index: max,
            kind: VpKind::Function(VpFunction {
                name: frame.name,
                before: frame.before,
                after: String::new(),
                nodes: frame.children,
                unclosed: true,
            }),
        };
        stack
            .last_mut()
            .expect("value parser stack has a root frame")
            .children
            .push(node);
    }
    stack
        .pop()
        .expect("value parser stack is non-empty")
        .children
}

// Ported from the upstream stylelint-stylistic testRule suites.
#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::StylisticMediaFeatureColonSpaceAfter;
    use crate::tester::{ExpectedWarning, FailCase, Tester, reject, reject_start};

    const NAME: &str = StylisticMediaFeatureColonSpaceAfter::NAME;

    fn reject_starts<'a, M: Into<String>>(
        code: &'a str,
        fixed: impl Into<Option<&'a str>>,
        warnings: Vec<(M, (usize, usize))>,
    ) -> FailCase<'a> {
        let fixed = fixed.into();
        let unfixable = fixed.is_none() || fixed == Some(code);
        let fixed = if fixed == Some(code) { None } else { fixed };
        FailCase {
            code,
            fixed,
            unfixable,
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

    #[test]
    fn stylelint_always() {
        let pass = [
            "@media (max-width: 600px) {}",
            "@mEdIa (max-width: 600px) {}",
            "@MEDIA (max-width: 600px) {}",
            "@media (max-width : 600px) {}",
            "@media (max-width: 600px) and (min-width: 3em) {}",
            "@custom-selector :--enter :hover;",
            "@media (min-width: url(a :b)) { a { b: c; } }",
            "@media (min-width: url(http://x)) and (max-width: 1px) { a { b: c; } }",
            "@media a-(max-width:600px) {}",
        ];
        let fail = [
            reject_start(
                "@media (max-width:600px) {}",
                Some("@media (max-width: 600px) {}"),
                "Expected single space after \":\"",
                (1, 18),
            ),
            reject_start(
                "@media -(max-width:600px) {}",
                Some("@media -(max-width: 600px) {}"),
                "Expected single space after \":\"",
                (1, 19),
            ),
            reject_start(
                "@media 2日e(max-width:600px) {}",
                Some("@media 2日e(max-width: 600px) {}"),
                "Expected single space after \":\"",
                (1, 21),
            ),
            reject_start(
                "@media 2\\65 f(max-width:600px) {}",
                Some("@media 2\\65 f(max-width: 600px) {}"),
                "Expected single space after \":\"",
                (1, 24),
            ),
            reject_start(
                "@mEdIa (max-width:600px) {}",
                Some("@mEdIa (max-width: 600px) {}"),
                "Expected single space after \":\"",
                (1, 18),
            ),
            reject_start(
                "@MEDIA (max-width:600px) {}",
                Some("@MEDIA (max-width: 600px) {}"),
                "Expected single space after \":\"",
                (1, 18),
            ),
            reject_start(
                "@media (max-width:  600px) {}",
                Some("@media (max-width: 600px) {}"),
                "Expected single space after \":\"",
                (1, 18),
            ),
            reject_start(
                "@media (max-width:\t600px) {}",
                Some("@media (max-width: 600px) {}"),
                "Expected single space after \":\"",
                (1, 18),
            ),
            reject_start(
                "@media (max-width:\n600px) {}",
                Some("@media (max-width: 600px) {}"),
                "Expected single space after \":\"",
                (1, 18),
            ),
            reject_start(
                "@media (max-width:\r\n600px) {}",
                Some("@media (max-width: 600px) {}"),
                "Expected single space after \":\"",
                (1, 18),
            ),
            reject_start(
                "@media (max-width:600px) and (min-width: 3em) {}",
                Some("@media (max-width: 600px) and (min-width: 3em) {}"),
                "Expected single space after \":\"",
                (1, 18),
            ),
            reject_start(
                "@media (max-width: 600px) and (min-width:3em) {}",
                Some("@media (max-width: 600px) and (min-width: 3em) {}"),
                "Expected single space after \":\"",
                (1, 41),
            ),
            reject_starts(
                "@media (max-width:600px) and (min-width:3em) {}",
                Some("@media (max-width: 600px) and (min-width: 3em) {}"),
                vec![
                    ("Expected single space after \":\"", (1, 18)),
                    ("Expected single space after \":\"", (1, 40)),
                ],
            ),
            reject_starts(
                "@media(p:600px) and (prop:600px) {}",
                Some("@media(p: 600px) and (prop: 600px) {}"),
                vec![
                    ("Expected single space after \":\"", (1, 9)),
                    ("Expected single space after \":\"", (1, 26)),
                ],
            ),
            reject_start(
                "@media (max-width:/*comment*/600px) {}",
                Some("@media (max-width: /*comment*/600px) {}"),
                "Expected single space after \":\"",
                (1, 18),
            ),
            reject_start(
                "@media screen and(min-width:1px) { a { b: c; } }",
                Some("@media screen and(min-width: 1px) { a { b: c; } }"),
                "Expected single space after \":\"",
                (1, 28),
            ),
            reject_start(
                "@media \\\u{c}and(min-width:1px) { a { b: c; } }",
                Some("@media \\\u{c}and(min-width: 1px) { a { b: c; } }"),
                "Expected single space after \":\"",
                (1, 23),
            ),
            reject_start(
                "@media (min-width: url(http://x)) and (max-width:1px) { a { b: c; } }",
                Some("@media (min-width: url(http://x)) and (max-width: 1px) { a { b: c; } }"),
                "Expected single space after \":\"",
                (1, 49),
            ),
            reject_starts(
                "@media (min-width:myurl(//a)) and (max-width:2px) { a { b: c; } }",
                Some("@media (min-width: myurl(//a)) and (max-width: 2px) { a { b: c; } }"),
                vec![
                    ("Expected single space after \":\"", (1, 18)),
                    ("Expected single space after \":\"", (1, 45)),
                ],
            ),
            reject_start(
                "@media (a: \"b\\\\\") and (c:d) { a { b: c; } }",
                Some("@media (a: \"b\\\\\") and (c: d) { a { b: c; } }"),
                "Expected single space after \":\"",
                (1, 25),
            ),
        ];
        let mut tester = Tester::new(NAME, json!(["always"]), pass, &fail);
        tester = tester.with_fix(true);
        tester.test();
    }

    #[test]
    fn stylelint_never() {
        let pass = [
            "@media (max-width:600px) {}",
            "@mEdIa (max-width:600px) {}",
            "@MEDIA (max-width:600px) {}",
            "@media (max-width:600px) and (min-width:3em) {}",
            "@custom-selector : --enter :hover;",
        ];
        let fail = [
            reject_start(
                "@media (max-width: 600px) {}",
                Some("@media (max-width:600px) {}"),
                "Unexpected whitespace after \":\"",
                (1, 18),
            ),
            reject_start(
                "@mEdIa (max-width: 600px) {}",
                Some("@mEdIa (max-width:600px) {}"),
                "Unexpected whitespace after \":\"",
                (1, 18),
            ),
            reject_start(
                "@MEDIA (max-width: 600px) {}",
                Some("@MEDIA (max-width:600px) {}"),
                "Unexpected whitespace after \":\"",
                (1, 18),
            ),
            reject_start(
                "@media (max-width:  600px) {}",
                Some("@media (max-width:600px) {}"),
                "Unexpected whitespace after \":\"",
                (1, 18),
            ),
            reject_start(
                "@media (max-width:\t600px) {}",
                Some("@media (max-width:600px) {}"),
                "Unexpected whitespace after \":\"",
                (1, 18),
            ),
            reject_start(
                "@media (max-width:\n600px) {}",
                Some("@media (max-width:600px) {}"),
                "Unexpected whitespace after \":\"",
                (1, 18),
            ),
            reject_start(
                "@media (max-width:\r\n600px) {}",
                Some("@media (max-width:600px) {}"),
                "Unexpected whitespace after \":\"",
                (1, 18),
            ),
            reject_start(
                "@media (max-width:600px) and (min-width: 3em) {}",
                Some("@media (max-width:600px) and (min-width:3em) {}"),
                "Unexpected whitespace after \":\"",
                (1, 40),
            ),
            reject_start(
                "@media (max-width: 600px) and (min-width:3em) {}",
                Some("@media (max-width:600px) and (min-width:3em) {}"),
                "Unexpected whitespace after \":\"",
                (1, 18),
            ),
            reject_starts(
                "@media (max-width: 600px) and (min-width: 3em) {}",
                Some("@media (max-width:600px) and (min-width:3em) {}"),
                vec![
                    ("Unexpected whitespace after \":\"", (1, 18)),
                    ("Unexpected whitespace after \":\"", (1, 41)),
                ],
            ),
            reject_start(
                "@media (max-width: /*comment*/ 600px) {}",
                Some("@media (max-width:/*comment*/ 600px) {}"),
                "Unexpected whitespace after \":\"",
                (1, 18),
            ),
        ];
        let mut tester = Tester::new(NAME, json!(["never"]), pass, &fail);
        tester = tester.with_fix(true);
        tester.test();
    }

    #[test]
    fn stylelint_always_vertical_tab() {
        let pass: [&str; 0] = [];
        let fail = [reject(
            "@media (a:\u{b}10px) {}",
            Some("@media (a: \u{b}10px) {}"),
            "Expected single space after \":\"",
            (1, 10, 1, 11),
        )];
        let mut tester = Tester::new(NAME, json!(["always"]), pass, &fail);
        tester = tester.with_fix(true);
        tester.test();
    }

    #[test]
    fn stylelint_never_vertical_tab() {
        let pass: [&str; 0] = [];
        let fail = [reject(
            "@media (a: \u{b}10px) {}",
            Some("@media (a:\u{b}10px) {}"),
            "Unexpected whitespace after \":\"",
            (1, 10, 1, 11),
        )];
        let mut tester = Tester::new(NAME, json!(["never"]), pass, &fail);
        tester = tester.with_fix(true);
        tester.test();
    }

    #[test]
    fn stylelint_scss_always() {
        let pass: [&str; 0] = [];
        let fail = [
            reject_start(
                "@media #{$q}(min-width:1px) { a { b: c; } }",
                Some("@media #{$q}(min-width: 1px) { a { b: c; } }"),
                "Expected single space after \":\"",
                (1, 23),
            ),
            reject_starts(
                "@media (min-width:1px) and // c\n(max-width:2px) { a { color: red; } }",
                Some("@media (min-width: 1px) and // c\n(max-width: 2px) { a { color: red; } }"),
                vec![
                    ("Expected single space after \":\"", (1, 18)),
                    ("Expected single space after \":\"", (2, 11)),
                ],
            ),
        ];
        let mut tester = Tester::new(
            "@stylistic/scss/media-feature-colon-space-after",
            json!(["always"]),
            pass,
            &fail,
        );
        tester = tester.with_custom_syntax("postcss-scss");
        tester = tester.with_fix(true);
        tester.test();
    }
}
