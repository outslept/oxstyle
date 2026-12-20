//! Specifies lowercase or uppercase for units (`@stylistic/unit-case`).
//!
//! # Checked constructs
//!
//! 1. Declaration values (including SCSS variable declarations and custom properties),
//!    Less variable values and `@media` preludes. Other at-rules are ignored.
//! 2. Comments, strings, bare URL addresses and interpolation spans are skipped. A
//!    dimension whose value-parser word touches an interpolation is passed over whole.
//! 3. Units follow each syntax's tokenizer: CSS/SCSS read exponents and identifier
//!    units (including escapes); Less reads no exponent and its unit is a run of ASCII
//!    letters, underscores and non-ASCII identifier characters, ending at a digit,
//!    hyphen or escape.
//! 4. CSS `\0`/`\9` hack units are excluded from the reported and fixed unit span.
//! 5. Only ASCII letters are recased: a non-ASCII letter may have no one-code-point
//!    case equivalent, and CSS compares units ASCII case-insensitively.

use serde_json::Value;

use super::common::{NodeKind, recase_ascii, report_charset_warning, span, tree};
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Specify lowercase or uppercase for units.
    ///
    /// Primary option: `"lower"` or `"upper"`.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/unit-case/README.md>
    ///
    /// ### What it does
    ///
    /// Enforces the configured case for units in declaration values, Less variable
    /// values and media-query parameters.
    ///
    /// ### Why is this bad?
    ///
    /// Mixed unit casing makes stylesheets inconsistent. This rule enforces one
    /// convention.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for `"lower"`:
    ///
    /// ```css
    /// a { width: 10PX; }
    /// ```
    ///
    /// Examples of **correct** code for `"lower"`:
    ///
    /// ```css
    /// a { width: 10px; }
    /// ```
    "@stylistic/unit-case", style, fix = fix;
    #[derive(Debug, Clone, Copy)]
    pub struct StylisticUnitCase {
        /// `true` for `"upper"`, `false` for `"lower"`.
        upper: bool,
    }
}

impl CssRule for StylisticUnitCase {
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
        let source = ctx.source;
        for node in tree.nodes.iter().skip(1) {
            match node.kind {
                NodeKind::Declaration { value_span, .. } => {
                    let start = value_span.start as usize;
                    // Include trailing whitespace before the semicolon: it can be the
                    // closing whitespace of a hexadecimal escape (`10PX\ `).
                    let raw_end = if node.has_semicolon {
                        (node.range.end as usize).saturating_sub(1).max(start)
                    } else {
                        (node.end as usize).max(start)
                    };
                    check_region(
                        ctx,
                        self,
                        syntax,
                        source,
                        span(start, raw_end.min(source.len())),
                        value_span,
                    );
                }
                NodeKind::AtRule { .. } => {
                    let Some(at_rule) = node.at_rule() else {
                        continue;
                    };
                    // Less parses a bodiless at-rule whose params start with `:` as
                    // a variable too (`@v::10PX`), matching postcss-less.
                    let is_less_variable = syntax == oxc_css_parser::Syntax::Less
                        && !at_rule.has_block
                        && at_rule.params.starts_with(':');
                    if at_rule.is_variable || is_less_variable {
                        // Less variable value: the parser may keep part of the value
                        // in the name, so read the whole variable node's text.
                        let start = node.start;
                        let end = node.end.max(at_rule.params_span.end);
                        check_region(
                            ctx,
                            self,
                            syntax,
                            source,
                            span(start as usize, end as usize),
                            at_rule.params_span,
                        );
                    } else if at_rule.name.eq_ignore_ascii_case("media") {
                        check_region(
                            ctx,
                            self,
                            syntax,
                            source,
                            at_rule.params_span,
                            at_rule.params_span,
                        );
                    }
                }
                _ => {}
            }
        }
    }
}

/// Scans a declaration/at-rule region for miscased units and reports each one with
/// its source span and a fix that recases only the unit text.
fn check_region(
    ctx: &mut LintContext<'_>,
    rule: &StylisticUnitCase,
    syntax: oxc_css_parser::Syntax,
    source: &str,
    region: oxc_css_parser::Span,
    report_base_span: oxc_css_parser::Span,
) {
    let start = region.start as usize;
    let end = (region.end as usize).min(source.len()).max(start);
    if start >= end {
        return;
    }
    let text = &source[start..end];
    let report_base = report_base_span.start as usize;
    let mut found = Vec::new();
    scan_unit_region(text, rule, syntax, 0, &mut found);
    for unit in found {
        let actual = &text[unit.start..unit.end];
        let expected = recase_ascii(actual, rule.upper);
        if actual == expected {
            continue;
        }
        let absolute_start = start + unit.start;
        let absolute_end = start + unit.end;
        let _ = report_base;
        let edit_span = span(absolute_start, absolute_end);
        ctx.report_with_fix(
            StylisticUnitCase::NAME,
            edit_span,
            format!("Expected \"{actual}\" to be \"{expected}\""),
            Fix::single(edit_span, expected),
        );
    }
}

struct Unit {
    start: usize,
    end: usize,
}

/// Lexically walks a value or parameter text without the value-parser. Comments,
/// strings, addresses and interpolations are skipped as units; numbers, units and
/// Less operators are read according to the active syntax.
fn scan_unit_region(
    text: &str,
    rule: &StylisticUnitCase,
    syntax: oxc_css_parser::Syntax,
    offset: usize,
    out: &mut Vec<Unit>,
) {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let reads_exponent = !matches!(syntax, oxc_css_parser::Syntax::Less);
    let reads_identifier = !matches!(syntax, oxc_css_parser::Syntax::Less);
    let spells_inline = !matches!(syntax, oxc_css_parser::Syntax::Css);
    let ends_on_form_feed = matches!(
        syntax,
        oxc_css_parser::Syntax::Scss | oxc_css_parser::Syntax::Sass
    );

    let interpolations = collect_interpolations(text, syntax);
    let mut i = 0usize;
    while i < len {
        // Skip interpolation spans entirely.
        if let Some(span) = interpolations.iter().find(|s| i >= s.start && i < s.end) {
            i = span.end.max(i + 1);
            continue;
        }
        if let Some(span) = interpolations.iter().find(|s| s.start == i) {
            i = span.end;
            continue;
        }
        let b = bytes[i];
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            i = skip_block_comment(bytes, i, len);
            continue;
        }
        if spells_inline && b == b'/' && i + 1 < len && bytes[i + 1] == b'/' {
            let comment_end = skip_line_comment(bytes, i, len, ends_on_form_feed);
            // An address opened inside the comment text reaches past the break
            // that closes the comment and is passed over whole.
            let mut skipped = None;
            if let Some(open) = find_url_in_comment(bytes, i + 2, comment_end)
                && let Some(close) = find_matching_paren(bytes, open, len)
            {
                skipped = Some(close + 1);
            }
            if let Some(next) = skipped {
                i = next;
                continue;
            }
            i = comment_end;
            continue;
        }
        if b == b'"' || b == b'\'' {
            if let Some(close) = find_string_end(bytes, i, len) {
                i = close + 1;
            } else {
                break;
            }
            continue;
        }
        // Try a function name (url() or otherwise); `-` may start a negative number.
        if b != b'-'
            && is_ident_start(b)
            && !preceded_by_name(bytes, i)
            && !ends_interpolation(&interpolations, i)
            && let Some((name_end, resolved)) = read_css_ident(bytes, i, len)
        {
            if resolved.eq_ignore_ascii_case("url") && name_end < len && bytes[name_end] == b'(' {
                let quoted = is_quoted_address(bytes, name_end, len);
                if quoted {
                    i = name_end;
                    continue;
                }
                if let Some(close) = find_matching_paren(bytes, name_end, len) {
                    i = (close + 1).min(len);
                    continue;
                }
                break;
            }
            i = name_end;
            continue;
        }
        // A number may start here.
        if let Some(number_end) = parse_number(bytes, i, len, reads_exponent) {
            let (unit_start, unit_end, next, empty_unit) =
                parse_unit(bytes, number_end, len, reads_identifier);
            if unit_start < unit_end {
                // A dimension token whose word touches an interpolation is passed over.
                if !word_intersects_interpolation(bytes, i, unit_end, &interpolations) {
                    let token_start = offset + unit_start;
                    let token_end = offset + unit_end;
                    let actual = &text[unit_start..unit_end];
                    let expected = recase_ascii(actual, rule.upper);
                    if actual != expected {
                        out.push(Unit {
                            start: token_start,
                            end: token_end,
                        });
                    }
                }
            }
            let _ = empty_unit;
            i = next;
            if !reads_identifier && i < len && bytes[i] == b'-' {
                i += 1;
            }
            continue;
        }
        // Generic identifier / token skipping.
        if b == b'#' || b == b'$' || b == b'@' {
            let mut j = i + 1;
            while j < len {
                if bytes[j] == b'\\' {
                    if let Some((end, _)) = read_escape_bytes(bytes, j, len) {
                        j = end;
                        continue;
                    }
                    break;
                }
                if is_ident_char(bytes[j]) {
                    j += 1;
                    continue;
                }
                break;
            }
            i = j.max(i + 1);
            continue;
        }
        if is_ident_start(b) {
            if let Some((end, _)) = read_css_ident(bytes, i, len) {
                i = end.max(i + 1);
                continue;
            }
            i += 1;
            continue;
        }
        i += 1;
    }
}

/// Finds `#{...}`, `@{...}` and `$(...)` interpolation spans after blanking comments.
/// Sass interpolation may cross line breaks; Less and PSV interpolation never do.
fn collect_interpolations(text: &str, syntax: oxc_css_parser::Syntax) -> Vec<Range> {
    let bytes = text.as_bytes();
    let len = bytes.len();
    // Blank comments preserving offsets.
    let mut code = bytes.to_vec();
    let spells_inline = !matches!(syntax, oxc_css_parser::Syntax::Css);
    let ends_on_form_feed = matches!(
        syntax,
        oxc_css_parser::Syntax::Scss | oxc_css_parser::Syntax::Sass
    );
    let mut i = 0usize;
    while i < len {
        if bytes[i] == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            let end = skip_block_comment(bytes, i, len);
            for b in &mut code[i..end] {
                if !matches!(*b, b'\n' | b'\r') {
                    *b = b' ';
                }
            }
            i = end;
            continue;
        }
        if spells_inline && bytes[i] == b'/' && i + 1 < len && bytes[i + 1] == b'/' {
            let end = skip_line_comment(bytes, i, len, ends_on_form_feed);
            for b in &mut code[i..end] {
                if !matches!(*b, b'\n' | b'\r') {
                    *b = b' ';
                }
            }
            i = end;
            continue;
        }
        i += 1;
    }
    let mut spans = Vec::new();
    let mut at = 0usize;
    while at < len {
        if code[at] == b'#'
            && at + 1 < len
            && code[at + 1] == b'{'
            && let Some(close) = code[at + 2..].iter().position(|&b| b == b'}')
        {
            let end = at + 2 + close + 1;
            if end > at + 3 {
                spans.push(Range { start: at, end });
                at = end;
                continue;
            }
        }
        if code[at] == b'@'
            && at + 1 < len
            && code[at + 1] == b'{'
            && let Some(pos) = code[at + 2..]
                .iter()
                .position(|&b| b == b'}' || b == b'\n' || b == b'\r')
        {
            let close = at + 2 + pos;
            if close < len && code[close] == b'}' && close > at + 2 {
                spans.push(Range {
                    start: at,
                    end: close + 1,
                });
                at = close + 1;
                continue;
            }
        }
        if code[at] == b'$'
            && at + 1 < len
            && code[at + 1] == b'('
            && let Some(pos) = code[at + 2..]
                .iter()
                .position(|&b| b == b')' || b == b'\n' || b == b'\r')
        {
            let close = at + 2 + pos;
            if close < len && code[close] == b')' && close > at + 2 {
                spans.push(Range {
                    start: at,
                    end: close + 1,
                });
                at = close + 1;
                continue;
            }
        }
        at += 1;
    }
    spans
}

#[derive(Clone, Copy)]
struct Range {
    start: usize,
    end: usize,
}

fn ends_interpolation(spans: &[Range], i: usize) -> bool {
    spans.iter().any(|s| s.end == i)
}

fn word_intersects_interpolation(
    bytes: &[u8],
    token_start: usize,
    token_end: usize,
    spans: &[Range],
) -> bool {
    let len = bytes.len();
    let mut start = token_start;
    while start > 0 {
        let prev = start - 1;
        if is_word_separator(bytes, prev) {
            break;
        }
        start = prev;
    }
    let mut end = token_end;
    while end < len {
        if bytes[end] == b'\\'
            && let Some((next, _)) = read_escape_bytes(bytes, end, len)
        {
            end = next;
            continue;
        }
        if is_word_separator(bytes, end) {
            break;
        }
        end += 1;
    }
    spans
        .iter()
        .any(|s| token_start < s.end && token_end > s.start)
        || spans.iter().any(|s| start < s.end && end > s.start)
}

fn is_word_separator(bytes: &[u8], i: usize) -> bool {
    let b = bytes[i];
    if matches!(
        b,
        b' ' | b'\t' | b'\n' | b'\r' | 0x0c | b',' | b'/' | b'(' | b')' | b'"' | b'\''
    ) {
        return true;
    }
    if b == b'\\' {
        // A line break behind a backslash opens no escape; the backslash is a
        // delimiter and the break whitespace.
        return i + 1 < bytes.len() && matches!(bytes[i + 1], b'\n' | b'\r' | 0x0c);
    }
    if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
        return true;
    }
    false
}

fn find_url_in_comment(bytes: &[u8], from: usize, end: usize) -> Option<usize> {
    let mut i = from;
    while i + 4 <= end {
        if (bytes[i] == b'u' || bytes[i] == b'U')
            && bytes[i + 1].eq_ignore_ascii_case(&b'r')
            && bytes[i + 2].eq_ignore_ascii_case(&b'l')
            && bytes[i + 3] == b'('
            && !preceded_by_name(bytes, i)
            && !ends_with_escape(&bytes[..i])
        {
            let after = i + 4;
            let quoted = is_quoted_address(bytes, i + 3, bytes.len());
            let _ = quoted;
            let mut j = after;
            while j < bytes.len() && matches!(bytes[j], b' ' | b'\t' | b'\n' | b'\r' | 0x0c) {
                j += 1;
            }
            if j >= bytes.len() || (bytes[j] != b'"' && bytes[j] != b'\'') {
                return Some(i + 3);
            }
        }
        i += 1;
    }
    None
}

fn ends_with_escape(prefix: &[u8]) -> bool {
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
    if matches!(prefix[end - 1], b' ' | b'\t' | b'\n' | b'\r' | 0x0c) {
        if end >= 2 && prefix[end - 1] == b'\n' && prefix[end - 2] == b'\r' {
            end -= 1;
        }
        end -= 1;
        let mut j = end;
        let mut digits = 0usize;
        while j > 0 && digits < 6 && prefix[j - 1].is_ascii_hexdigit() {
            j -= 1;
            digits += 1;
        }
        if digits > 0 && j > 0 && prefix[j - 1] == b'\\' {
            let backslashes = (0..j).rev().take_while(|&k| prefix[k] == b'\\').count() - 1;
            return backslashes % 2 == 0;
        }
    }
    false
}

fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || matches!(b, b'_' | b'-' | b'\\') || b >= 0x80
}

fn is_ident_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-') || b >= 0x80
}

fn preceded_by_name(bytes: &[u8], i: usize) -> bool {
    if i == 0 {
        return false;
    }
    let prev = bytes[i - 1];
    prev.is_ascii_alphanumeric()
        || matches!(prev, b'_' | b'-' | b'#' | b'@' | b'\\')
        || prev >= 0x80
}

fn is_hex(b: u8) -> bool {
    b.is_ascii_hexdigit()
}

fn read_escape_bytes(bytes: &[u8], start: usize, len: usize) -> Option<(usize, bool)> {
    // Returns (end, has_terminator_whitespace). `None` when the backslash sits
    // in front of a line break or at the end of the text.
    if start >= len || bytes[start] != b'\\' {
        return None;
    }
    if start + 1 >= len {
        return None;
    }
    let next = bytes[start + 1];
    if matches!(next, b'\n' | b'\r' | 0x0c) {
        return None;
    }
    if is_hex(next) {
        let mut j = start + 1;
        let mut digits = 0usize;
        while j < len && digits < 6 && is_hex(bytes[j]) {
            j += 1;
            digits += 1;
        }
        let mut terminated = false;
        if j < len {
            if bytes[j] == b'\r' && j + 1 < len && bytes[j + 1] == b'\n' {
                j += 2;
                terminated = true;
            } else if matches!(bytes[j], b' ' | b'\t' | b'\n' | b'\r' | 0x0c) {
                j += 1;
                terminated = true;
            }
        }
        return Some((j, terminated));
    }
    let ch_len = std::str::from_utf8(&bytes[start + 1..len])
        .ok()
        .and_then(|s| s.chars().next())
        .map_or(1, char::len_utf8);
    Some(((start + 1 + ch_len).min(len), false))
}

fn read_css_ident(bytes: &[u8], start: usize, len: usize) -> Option<(usize, String)> {
    let mut out = String::new();
    let mut i = start;
    let mut consumed = false;
    while i < len {
        let b = bytes[i];
        if b == b'\\' {
            if i + 1 >= len {
                break;
            }
            let next = bytes[i + 1];
            if matches!(next, b'\n' | b'\r' | 0x0c) {
                break;
            }
            consumed = true;
            if is_hex(next) {
                let mut j = i + 1;
                let mut digits = 0usize;
                while j < len && digits < 6 && is_hex(bytes[j]) {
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
                if j < len {
                    if bytes[j] == b'\r' && j + 1 < len && bytes[j + 1] == b'\n' {
                        j += 2;
                    } else if matches!(bytes[j], b' ' | b'\t' | b'\n' | b'\r' | 0x0c) {
                        j += 1;
                    }
                }
                i = j;
                continue;
            }
            let ch = std::str::from_utf8(&bytes[i + 1..len])
                .ok()
                .and_then(|s| s.chars().next())?;
            out.push(ch);
            i += 1 + ch.len_utf8();
            continue;
        }
        if is_ident_char(b) {
            consumed = true;
            let ch = std::str::from_utf8(&bytes[i..len])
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

/// Parses a CSS/Less number token. Less reads no exponent, so `1E5` is the Less
/// dimension `1E` followed by `5`; CSS/SCSS read an exponent only when it has digits.
fn parse_number(bytes: &[u8], start: usize, len: usize, reads_exponent: bool) -> Option<usize> {
    let mut j = start;
    if j < len && matches!(bytes[j], b'+' | b'-') {
        j += 1;
    }
    let mut digits = 0usize;
    while j < len && bytes[j].is_ascii_digit() {
        j += 1;
        digits += 1;
    }
    if reads_exponent {
        if j < len && bytes[j] == b'.' {
            let mut k = j + 1;
            let mut frac = 0usize;
            while k < len && bytes[k].is_ascii_digit() {
                k += 1;
                frac += 1;
            }
            if frac > 0 || digits > 0 {
                // A trailing '.' with digits before is allowed by CSS? It is not
                // part of the number unless followed by a digit.
                if frac > 0 {
                    j = k;
                    digits += frac;
                }
            }
        }
        if digits == 0 {
            return None;
        }
        if j < len && (bytes[j] == b'e' || bytes[j] == b'E') {
            let e_pos = j;
            let mut k = j + 1;
            if k < len && matches!(bytes[k], b'+' | b'-') {
                k += 1;
            }
            let mut exp_digits = 0usize;
            while k < len && bytes[k].is_ascii_digit() {
                k += 1;
                exp_digits += 1;
            }
            if exp_digits > 0 {
                j = k;
            } else {
                j = e_pos;
            }
        }
        Some(j)
    } else {
        let had_int = digits > 0;
        let mut frac = 0usize;
        if j < len && bytes[j] == b'.' {
            let mut k = j + 1;
            while k < len && bytes[k].is_ascii_digit() {
                k += 1;
                frac += 1;
            }
            if frac > 0 {
                j = k;
                digits += frac;
            } else if !had_int {
                return None;
            }
        }
        if digits == 0 {
            return None;
        }
        Some(j)
    }
}

/// Parses a unit after a number. Returns
/// `(raw_start, raw_end, next_scan_index, empty_unit)`.
fn parse_unit(
    bytes: &[u8],
    start: usize,
    len: usize,
    reads_identifier: bool,
) -> (usize, usize, usize, bool) {
    if !reads_identifier {
        // Less reads a unit as a run of ASCII letters, underscores and
        // non-ASCII identifier code points, stopping at a digit, hyphen and escape.
        // The caller consumes one following hyphen as Less's subtraction operator.
        let mut j = start;
        while j < len {
            let b = bytes[j];
            if b < 0x80 {
                if b.is_ascii_alphabetic() || b == b'_' {
                    j += 1;
                } else {
                    break;
                }
            } else {
                j += 1;
            }
        }
        if j == start {
            return (start, start, start, true);
        }
        return (start, j, j, false);
    }

    // CSS identifier unit.
    let mut pos = start;
    let mut raw_end = start;
    let mut last_trim: Option<(usize, usize)> = None;
    while pos < len {
        let b = bytes[pos];
        if b == b'\\' {
            let next = bytes.get(pos + 1).copied();
            if next.is_none() || next.is_some_and(|c| matches!(c, b'\n' | b'\r' | 0x0c)) {
                break;
            }
            let next = next.unwrap_or(0);
            if (next == b'0' || next == b'9') && bytes.get(pos + 2).is_none_or(|&c| !is_hex(c)) {
                // Hack unit: not part of the unit, left in the source.
                break;
            }
            let Some((end, terminated)) = read_escape_bytes(bytes, pos, len) else {
                break;
            };
            if terminated {
                // Find where the whitespace terminator starts.
                let mut k = end - 1;
                if k > pos + 1 && bytes[k] == b'\n' && bytes[k - 1] == b'\r' {
                    k -= 1;
                }
                last_trim = Some((k, end));
            } else {
                last_trim = None;
            }
            raw_end = end;
            pos = end;
            continue;
        }
        if is_ident_char(b) {
            let ch_len = if b < 0x80 {
                1
            } else {
                std::str::from_utf8(&bytes[pos..len])
                    .ok()
                    .and_then(|s| s.chars().next())
                    .map_or(1, char::len_utf8)
            };
            pos += ch_len;
            raw_end = pos;
            last_trim = None;
            continue;
        }
        break;
    }
    if let Some((trim_start, _)) = last_trim {
        raw_end = trim_start;
    }
    if raw_end == start {
        return (start, start, pos.max(start), true);
    }
    (start, raw_end, pos, false)
}

fn is_quoted_address(bytes: &[u8], open: usize, len: usize) -> bool {
    let mut i = open + 1;
    while i < len && matches!(bytes[i], b' ' | b'\t' | b'\n' | b'\r' | 0x0c) {
        i += 1;
    }
    i < len && (bytes[i] == b'"' || bytes[i] == b'\'')
}

fn find_matching_paren(bytes: &[u8], open: usize, len: usize) -> Option<usize> {
    let mut depth = 0usize;
    let mut i = open;
    while i < len {
        match bytes[i] {
            b'\\' => {
                if let Some((end, _)) = read_escape_bytes(bytes, i, len) {
                    i = end;
                    continue;
                }
                i += 2;
                continue;
            }
            b'"' | b'\'' => {
                if let Some(end) = find_string_end(bytes, i, len) {
                    i = end + 1;
                    continue;
                }
                return Some(len - 1);
            }
            b'(' => depth += 1,
            b')' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

fn find_string_end(bytes: &[u8], open: usize, len: usize) -> Option<usize> {
    let quote = bytes[open];
    let mut i = open + 1;
    while i < len {
        if bytes[i] == b'\\' {
            if i + 1 >= len {
                return None;
            }
            if bytes[i + 1] == b'\r' && i + 2 < len && bytes[i + 2] == b'\n' {
                i += 3;
            } else {
                let ch_len = std::str::from_utf8(&bytes[i + 1..len])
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

fn skip_block_comment(bytes: &[u8], i: usize, len: usize) -> usize {
    let mut j = i + 2;
    while j + 1 < len {
        if bytes[j] == b'*' && bytes[j + 1] == b'/' {
            return j + 2;
        }
        j += 1;
    }
    len
}

fn skip_line_comment(bytes: &[u8], i: usize, len: usize, form_feed: bool) -> usize {
    let mut j = i + 2;
    while j < len {
        let b = bytes[j];
        if b == b'\n' || b == b'\r' || (form_feed && b == 0x0c) {
            break;
        }
        j += 1;
    }
    j
}

crate::impl_rule_runner!(StylisticUnitCase, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::tester::{ExpectedWarning, FailCase, Tester, reject, reject_start, reject_warnings};

    fn reject_starts<'a, M: Into<String>>(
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

    #[test]
    fn stylelint_css_lower() {
        let pass = vec![
            "a { line-height: 1; }",
            "a { color: #000; }",
            "a { font-size: 100%; }",
            "a { font-size: .5rem; }",
            "a { font-size: 0.5rem; }",
            "a { width: 10px; }",
            "a { margin: 0 10em 5rem 2in; }",
            "a { background-position: top right, 1em 5vh; }",
            "a { top: calc(10em - 3em); }",
            "a { top: calc(10px*2rem); }",
            "a { background-image: linear-gradient(to right, white calc(100% - 50em), silver); }",
            "a { transform: rotate(90deg); }",
            "a { color: green; }",
            "a { color: green10PX; }",
            "a { width: /* 100PX */ 1em; }",
            "a::before { content: \"10PX\"}",
            "a { font-size: $fs10PX; }",
            "a { font-size: @fs10PX; }",
            "a { font-size: var(--some-fs-10PX); }",
            "a { margin: url(13PX); }",
            "a { margin: uRl(13PX); }",
            "a { margin: URL(13PX); }",
            "a { b: x\\\\9 url(1PX); }",
            "a { background: #FFF\\\n\\75 rl(1PX); }",
            "a { b: [c]url(1PX); }",
            "a { b: 1%url(1PX); }",
            "a { b: f(1}url(1PX)); }",
            "a { marginPX: 10px; }",
            "a10PX { margin: 10px; }",
            "#a10PX { margin: 10px; }",
            ".a10PX { margin: 10px; }",
            "input[type=10PX] { margin: 10px; }",
            "a:hover10PX { margin: 10px; }",
            "a::before10PX { margin: 10px; }",
            "a { margin: 13xpx; }",
            "@media (min-width: 10px) {}",
            "@media (min-width: 10px)\n  and (max-width: 20px) {}",
            "@media not screen and (min-width: 100px) {}",
            "@import 'foo.css'",
            "@v: 10PX;",
            "@v : 10PX;",
            "a { b: 1px!IMPORTANT 2px!important; }",
            "a { b: 1px*A; }",
            "a { b: 10px*2E5; }",
            "a { b: \\*10PX; }",
            "a { width: 10px\\9 2PX; }",
            "a { width: 10px\\9\r\n2PX; }",
            "a { width: 10px\\9 2px\\9 3PX; }",
            "a { width: 10İ; }",
            "a { width: 10pK; }",
        ];
        let fail = vec![
            reject(
                "a { b: \\]url(1PX); }",
                Some("a { b: \\]url(1px); }"),
                "Expected \"PX\" to be \"px\" (@stylistic/unit-case)",
                (1, 15, 1, 17),
            ),
            reject(
                "a { b: 1-url(1PX); }",
                Some("a { b: 1-url(1px); }"),
                "Expected \"PX\" to be \"px\" (@stylistic/unit-case)",
                (1, 15, 1, 17),
            ),
            reject(
                "a { b: f(#{p}url(1PX)); }",
                Some("a { b: f(#{p}url(1px)); }"),
                "Expected \"PX\" to be \"px\" (@stylistic/unit-case)",
                (1, 19, 1, 21),
            ),
            reject_start(
                "a { b: url(\"x\", f(2PX)); }",
                Some("a { b: url(\"x\", f(2px)); }"),
                "Expected \"PX\" to be \"px\" (@stylistic/unit-case)",
                (1, 20),
            ),
            reject(
                "a { width: 10pX; }",
                Some("a { width: 10px; }"),
                "Expected \"pX\" to be \"px\" (@stylistic/unit-case)",
                (1, 14, 1, 16),
            ),
            reject(
                "a { b: \"{\" 10PX \"}\"; }",
                Some("a { b: \"{\" 10px \"}\"; }"),
                "Expected \"PX\" to be \"px\" (@stylistic/unit-case)",
                (1, 14, 1, 16),
            ),
            reject(
                "a { b: 1px /* { */ 10PX /* } */; }",
                Some("a { b: 1px /* { */ 10px /* } */; }"),
                "Expected \"PX\" to be \"px\" (@stylistic/unit-case)",
                (1, 22, 1, 24),
            ),
            reject(
                "@media (min-width: /* { */ 10PX /* } */) { a { b: c; } }",
                Some("@media (min-width: /* { */ 10px /* } */) { a { b: c; } }"),
                "Expected \"PX\" to be \"px\" (@stylistic/unit-case)",
                (1, 30, 1, 32),
            ),
            reject(
                "a { b: 1px /* #{ */ 10PX /* } */; }",
                Some("a { b: 1px /* #{ */ 10px /* } */; }"),
                "Expected \"PX\" to be \"px\" (@stylistic/unit-case)",
                (1, 23, 1, 25),
            ),
            reject(
                "a { b: 1px /* @{ */ 10PX /* } */; }",
                Some("a { b: 1px /* @{ */ 10px /* } */; }"),
                "Expected \"PX\" to be \"px\" (@stylistic/unit-case)",
                (1, 23, 1, 25),
            ),
            reject(
                "@media (min-width: /* #{ */ 10PX /* } */) { a { b: c; } }",
                Some("@media (min-width: /* #{ */ 10px /* } */) { a { b: c; } }"),
                "Expected \"PX\" to be \"px\" (@stylistic/unit-case)",
                (1, 31, 1, 33),
            ),
            reject(
                "a { b: 1PX $(a 2PX); }",
                Some("a { b: 1px $(a 2PX); }"),
                "Expected \"PX\" to be \"px\" (@stylistic/unit-case)",
                (1, 9, 1, 11),
            ),
            reject(
                "a { --x: 1px { 10PX } 2px; }",
                Some("a { --x: 1px { 10px } 2px; }"),
                "Expected \"PX\" to be \"px\" (@stylistic/unit-case)",
                (1, 18, 1, 20),
            ),
            reject(
                "a { width: 10Px; }",
                Some("a { width: 10px; }"),
                "Expected \"Px\" to be \"px\" (@stylistic/unit-case)",
                (1, 14, 1, 16),
            ),
            reject(
                "a { width: 10PX; }",
                Some("a { width: 10px; }"),
                "Expected \"PX\" to be \"px\" (@stylistic/unit-case)",
                (1, 14, 1, 16),
            ),
            reject(
                "a { margin: 10px 10PX; }",
                Some("a { margin: 10px 10px; }"),
                "Expected \"PX\" to be \"px\" (@stylistic/unit-case)",
                (1, 20, 1, 22),
            ),
            reject(
                "a { font-size: .5REM; }",
                Some("a { font-size: .5rem; }"),
                "Expected \"REM\" to be \"rem\" (@stylistic/unit-case)",
                (1, 18, 1, 21),
            ),
            reject(
                "a { font-size: 0.5REM; }",
                Some("a { font-size: 0.5rem; }"),
                "Expected \"REM\" to be \"rem\" (@stylistic/unit-case)",
                (1, 19, 1, 22),
            ),
            reject(
                "a { margin: calc(10px + 10PX); }",
                Some("a { margin: calc(10px + 10px); }"),
                "Expected \"PX\" to be \"px\" (@stylistic/unit-case)",
                (1, 27, 1, 29),
            ),
            reject(
                "a { top: calc(10px*2REM); }",
                Some("a { top: calc(10px*2rem); }"),
                "Expected \"REM\" to be \"rem\" (@stylistic/unit-case)",
                (1, 21, 1, 24),
            ),
            reject(
                "a { margin: -webkit-calc(13PX + 10px); }",
                Some("a { margin: -webkit-calc(13px + 10px); }"),
                "Expected \"PX\" to be \"px\" (@stylistic/unit-case)",
                (1, 28, 1, 30),
            ),
            reject(
                "a { margin: some-function(13PX + 10px); }",
                Some("a { margin: some-function(13px + 10px); }"),
                "Expected \"PX\" to be \"px\" (@stylistic/unit-case)",
                (1, 29, 1, 31),
            ),
            reject(
                "root { --margin: 10PX; }",
                Some("root { --margin: 10px; }"),
                "Expected \"PX\" to be \"px\" (@stylistic/unit-case)",
                (1, 20, 1, 22),
            ),
            reject(
                "root { --margin: 10px + 10PX; }",
                Some("root { --margin: 10px + 10px; }"),
                "Expected \"PX\" to be \"px\" (@stylistic/unit-case)",
                (1, 27, 1, 29),
            ),
            reject(
                "a { margin: 13XPX; }",
                Some("a { margin: 13xpx; }"),
                "Expected \"XPX\" to be \"xpx\" (@stylistic/unit-case)",
                (1, 15, 1, 18),
            ),
            reject(
                "@media (min-width: 13PX) {}",
                Some("@media (min-width: 13px) {}"),
                "Expected \"PX\" to be \"px\" (@stylistic/unit-case)",
                (1, 22, 1, 24),
            ),
            reject(
                "@MEDIA (min-width: 13PX) {}",
                Some("@MEDIA (min-width: 13px) {}"),
                "Expected \"PX\" to be \"px\" (@stylistic/unit-case)",
                (1, 22, 1, 24),
            ),
            reject(
                "@Media (min-width: 13PX) {}",
                Some("@Media (min-width: 13px) {}"),
                "Expected \"PX\" to be \"px\" (@stylistic/unit-case)",
                (1, 22, 1, 24),
            ),
            reject(
                "@media (min-width: 10px)\n  and (max-width: 20PX) {}",
                Some("@media (min-width: 10px)\n  and (max-width: 20px) {}"),
                "Expected \"PX\" to be \"px\" (@stylistic/unit-case)",
                (2, 21, 2, 23),
            ),
            reject(
                "@media (width < 10.01REM) {}",
                Some("@media (width < 10.01rem) {}"),
                "Expected \"REM\" to be \"rem\" (@stylistic/unit-case)",
                (1, 22, 1, 25),
            ),
            reject(
                "@media not screen and (min-width: 100PX) {}",
                Some("@media not screen and (min-width: 100px) {}"),
                "Expected \"PX\" to be \"px\" (@stylistic/unit-case)",
                (1, 38, 1, 40),
            ),
            reject_warnings(
                "@media not screen and (min-width: 100PX) { width: 100Px; }",
                Some("@media not screen and (min-width: 100px) { width: 100px; }"),
                vec![
                    (
                        "Expected \"PX\" to be \"px\" (@stylistic/unit-case)".to_string(),
                        (1, 38, 1, 40),
                    ),
                    (
                        "Expected \"Px\" to be \"px\" (@stylistic/unit-case)".to_string(),
                        (1, 54, 1, 56),
                    ),
                ],
            ),
            reject(
                "a { background: url(\"10PX.png\") 10PX 20px no-repeat; }",
                Some("a { background: url(\"10PX.png\") 10px 20px no-repeat; }"),
                "Expected \"PX\" to be \"px\" (@stylistic/unit-case)",
                (1, 35, 1, 37),
            ),
            reject_warnings(
                "a { b: 1PX!important 2PX!important; }",
                Some("a { b: 1px!important 2px!important; }"),
                vec![
                    (
                        "Expected \"PX\" to be \"px\" (@stylistic/unit-case)".to_string(),
                        (1, 9, 1, 11),
                    ),
                    (
                        "Expected \"PX\" to be \"px\" (@stylistic/unit-case)".to_string(),
                        (1, 23, 1, 25),
                    ),
                ],
            ),
            reject(
                "a { b: x/*/*a*/10PX; }",
                Some("a { b: x/*/*a*/10px; }"),
                "Expected \"PX\" to be \"px\" (@stylistic/unit-case)",
                (1, 18, 1, 20),
            ),
            reject(
                "a { b: 10px*2REM; }",
                Some("a { b: 10px*2rem; }"),
                "Expected \"REM\" to be \"rem\" (@stylistic/unit-case)",
                (1, 14, 1, 17),
            ),
            reject(
                "a { b: 2*10PX; }",
                Some("a { b: 2*10px; }"),
                "Expected \"PX\" to be \"px\" (@stylistic/unit-case)",
                (1, 12, 1, 14),
            ),
            reject_warnings(
                "a { b: 10PX*2REM*3EM; }",
                Some("a { b: 10px*2rem*3em; }"),
                vec![
                    (
                        "Expected \"PX\" to be \"px\" (@stylistic/unit-case)".to_string(),
                        (1, 10, 1, 12),
                    ),
                    (
                        "Expected \"REM\" to be \"rem\" (@stylistic/unit-case)".to_string(),
                        (1, 14, 1, 17),
                    ),
                    (
                        "Expected \"EM\" to be \"em\" (@stylistic/unit-case)".to_string(),
                        (1, 19, 1, 21),
                    ),
                ],
            ),
            reject_warnings(
                "a { b: 1PX*2PX*3PX*4PX; }",
                Some("a { b: 1px*2px*3px*4px; }"),
                vec![
                    (
                        "Expected \"PX\" to be \"px\" (@stylistic/unit-case)".to_string(),
                        (1, 9, 1, 11),
                    ),
                    (
                        "Expected \"PX\" to be \"px\" (@stylistic/unit-case)".to_string(),
                        (1, 13, 1, 15),
                    ),
                    (
                        "Expected \"PX\" to be \"px\" (@stylistic/unit-case)".to_string(),
                        (1, 17, 1, 19),
                    ),
                    (
                        "Expected \"PX\" to be \"px\" (@stylistic/unit-case)".to_string(),
                        (1, 21, 1, 23),
                    ),
                ],
            ),
            reject(
                "a { b: 1px*2px*3EM; }",
                Some("a { b: 1px*2px*3em; }"),
                "Expected \"EM\" to be \"em\" (@stylistic/unit-case)",
                (1, 17, 1, 19),
            ),
            reject_warnings(
                "a { b: 10PX**2REM; }",
                Some("a { b: 10px**2rem; }"),
                vec![
                    (
                        "Expected \"PX\" to be \"px\" (@stylistic/unit-case)".to_string(),
                        (1, 10, 1, 12),
                    ),
                    (
                        "Expected \"REM\" to be \"rem\" (@stylistic/unit-case)".to_string(),
                        (1, 15, 1, 18),
                    ),
                ],
            ),
            reject(
                "a { b: 10PX*; }",
                Some("a { b: 10px*; }"),
                "Expected \"PX\" to be \"px\" (@stylistic/unit-case)",
                (1, 10, 1, 12),
            ),
            reject(
                "a { b: 1px*A 2PX; }",
                Some("a { b: 1px*A 2px; }"),
                "Expected \"PX\" to be \"px\" (@stylistic/unit-case)",
                (1, 15, 1, 17),
            ),
            reject_warnings(
                "@media (min-width: 10PX*2REM) { a { b: c; } }",
                Some("@media (min-width: 10px*2rem) { a { b: c; } }"),
                vec![
                    (
                        "Expected \"PX\" to be \"px\" (@stylistic/unit-case)".to_string(),
                        (1, 22, 1, 24),
                    ),
                    (
                        "Expected \"REM\" to be \"rem\" (@stylistic/unit-case)".to_string(),
                        (1, 26, 1, 29),
                    ),
                ],
            ),
            reject(
                "a { b: 1PX\\9!important 2px; }",
                Some("a { b: 1px\\9!important 2px; }"),
                "Expected \"PX\" to be \"px\" (@stylistic/unit-case)",
                (1, 9, 1, 11),
            ),
            reject(
                "a { b: 1PX /*/ 2PX */ 3; }",
                Some("a { b: 1px /*/ 2PX */ 3; }"),
                "Expected \"PX\" to be \"px\" (@stylistic/unit-case)",
                (1, 9, 1, 11),
            ),
            reject_warnings(
                "a { background: url(http://x.y/*.png) 1PX /* fallback */ 3PX; }",
                Some("a { background: url(http://x.y/*.png) 1px /* fallback */ 3px; }"),
                vec![
                    (
                        "Expected \"PX\" to be \"px\" (@stylistic/unit-case)".to_string(),
                        (1, 40, 1, 42),
                    ),
                    (
                        "Expected \"PX\" to be \"px\" (@stylistic/unit-case)".to_string(),
                        (1, 59, 1, 61),
                    ),
                ],
            ),
            reject(
                "a { b: 10PX#FFF; }",
                Some("a { b: 10px#FFF; }"),
                "Expected \"PX\" to be \"px\" (@stylistic/unit-case)",
                (1, 10, 1, 12),
            ),
            reject_warnings(
                "a { b: 1PX#FFF*2REM; }",
                Some("a { b: 1px#FFF*2rem; }"),
                vec![
                    (
                        "Expected \"PX\" to be \"px\" (@stylistic/unit-case)".to_string(),
                        (1, 9, 1, 11),
                    ),
                    (
                        "Expected \"REM\" to be \"rem\" (@stylistic/unit-case)".to_string(),
                        (1, 17, 1, 20),
                    ),
                ],
            ),
            reject(
                "a { b: 1PX*A; }",
                Some("a { b: 1px*A; }"),
                "Expected \"PX\" to be \"px\" (@stylistic/unit-case)",
                (1, 9, 1, 11),
            ),
            reject(
                "a { b: 1E5PX; }",
                Some("a { b: 1E5px; }"),
                "Expected \"PX\" to be \"px\" (@stylistic/unit-case)",
                (1, 11, 1, 13),
            ),
            reject(
                "a { b: 10PX\\*2REM; }",
                Some("a { b: 10px\\*2rem; }"),
                "Expected \"PX\\*2REM\" to be \"px\\*2rem\" (@stylistic/unit-case)",
                (1, 10, 1, 18),
            ),
            reject(
                "a { b: 10PX$VAR; }",
                Some("a { b: 10px$VAR; }"),
                "Expected \"PX\" to be \"px\" (@stylistic/unit-case)",
                (1, 10, 1, 12),
            ),
            reject(
                "a { b: 10PX\\\\0#FFF; }",
                Some("a { b: 10px\\\\0#FFF; }"),
                "Expected \"PX\\\\0\" to be \"px\\\\0\" (@stylistic/unit-case)",
                (1, 10, 1, 15),
            ),
            reject(
                "a { b: 10PX\\0#FFF; }",
                Some("a { b: 10px\\0#FFF; }"),
                "Expected \"PX\" to be \"px\" (@stylistic/unit-case)",
                (1, 10, 1, 12),
            ),
            reject(
                "a { b: 10PX\\\n\\@VAR; }",
                Some("a { b: 10px\\\n\\@VAR; }"),
                "Expected \"PX\" to be \"px\" (@stylistic/unit-case)",
                (1, 10, 1, 12),
            ),
            reject(
                "a { b: 10PX\\\u{c}\\@VAR; }",
                Some("a { b: 10px\\\u{c}\\@VAR; }"),
                "Expected \"PX\" to be \"px\" (@stylistic/unit-case)",
                (1, 10, 1, 12),
            ),
            reject(
                "a { b: 10PX\\#FFF; }",
                Some("a { b: 10px\\#fff; }"),
                "Expected \"PX\\#FFF\" to be \"px\\#fff\" (@stylistic/unit-case)",
                (1, 10, 1, 17),
            ),
            reject(
                "a { b: 2PX /*/ \" */ \"2PX\"; }",
                Some("a { b: 2px /*/ \" */ \"2PX\"; }"),
                "Expected \"PX\" to be \"px\" (@stylistic/unit-case)",
                (1, 9, 1, 11),
            ),
            reject(
                "a { width: 10PX-A; }",
                Some("a { width: 10px-a; }"),
                "Expected \"PX-A\" to be \"px-a\" (@stylistic/unit-case)",
                (1, 14, 1, 18),
            ),
            reject(
                "a { width: 10PX-2REM; }",
                Some("a { width: 10px-2rem; }"),
                "Expected \"PX-2REM\" to be \"px-2rem\" (@stylistic/unit-case)",
                (1, 14, 1, 21),
            ),
            reject(
                "a { width: 10PX9; }",
                Some("a { width: 10px9; }"),
                "Expected \"PX9\" to be \"px9\" (@stylistic/unit-case)",
                (1, 14, 1, 17),
            ),
            reject(
                "a { width: 1E5 2PX; }",
                Some("a { width: 1E5 2px; }"),
                "Expected \"PX\" to be \"px\" (@stylistic/unit-case)",
                (1, 17, 1, 19),
            ),
            reject_warnings(
                "a { width: 10PX%2REM; }",
                Some("a { width: 10px%2rem; }"),
                vec![
                    (
                        "Expected \"PX\" to be \"px\" (@stylistic/unit-case)".to_string(),
                        (1, 14, 1, 16),
                    ),
                    (
                        "Expected \"REM\" to be \"rem\" (@stylistic/unit-case)".to_string(),
                        (1, 18, 1, 21),
                    ),
                ],
            ),
            reject_warnings(
                "a { width: 10PX.2REM; }",
                Some("a { width: 10px.2rem; }"),
                vec![
                    (
                        "Expected \"PX\" to be \"px\" (@stylistic/unit-case)".to_string(),
                        (1, 14, 1, 16),
                    ),
                    (
                        "Expected \"REM\" to be \"rem\" (@stylistic/unit-case)".to_string(),
                        (1, 18, 1, 21),
                    ),
                ],
            ),
            reject_warnings(
                "a { width: 10PX+2REM; }",
                Some("a { width: 10px+2rem; }"),
                vec![
                    (
                        "Expected \"PX\" to be \"px\" (@stylistic/unit-case)".to_string(),
                        (1, 14, 1, 16),
                    ),
                    (
                        "Expected \"REM\" to be \"rem\" (@stylistic/unit-case)".to_string(),
                        (1, 18, 1, 21),
                    ),
                ],
            ),
            reject_warnings(
                "a { width: 10PX\\\n2REM; }",
                Some("a { width: 10px\\\n2rem; }"),
                vec![
                    (
                        "Expected \"PX\" to be \"px\" (@stylistic/unit-case)".to_string(),
                        (1, 14, 1, 16),
                    ),
                    (
                        "Expected \"REM\" to be \"rem\" (@stylistic/unit-case)".to_string(),
                        (2, 2, 2, 5),
                    ),
                ],
            ),
            reject(
                "a { width: 10P\\61 X; }",
                Some("a { width: 10p\\61 x; }"),
                "Expected \"P\\61 X\" to be \"p\\61 x\" (@stylistic/unit-case)",
                (1, 14, 1, 20),
            ),
            reject_warnings(
                "a { width: 10PX\\9  2PX; }",
                Some("a { width: 10px\\9  2px; }"),
                vec![
                    (
                        "Expected \"PX\" to be \"px\" (@stylistic/unit-case)".to_string(),
                        (1, 14, 1, 16),
                    ),
                    (
                        "Expected \"PX\" to be \"px\" (@stylistic/unit-case)".to_string(),
                        (1, 21, 1, 23),
                    ),
                ],
            ),
            reject_warnings(
                "a { width: 10PX\\\\9 2REM; }",
                Some("a { width: 10px\\\\9 2rem; }"),
                vec![
                    (
                        "Expected \"PX\\\\9\" to be \"px\\\\9\" (@stylistic/unit-case)".to_string(),
                        (1, 14, 1, 19),
                    ),
                    (
                        "Expected \"REM\" to be \"rem\" (@stylistic/unit-case)".to_string(),
                        (1, 21, 1, 24),
                    ),
                ],
            ),
            reject_warnings(
                "a { width: 10PX\\0000611 2REM; }",
                Some("a { width: 10px\\0000611 2rem; }"),
                vec![
                    (
                        "Expected \"PX\\0000611\" to be \"px\\0000611\" (@stylistic/unit-case)"
                            .to_string(),
                        (1, 14, 1, 24),
                    ),
                    (
                        "Expected \"REM\" to be \"rem\" (@stylistic/unit-case)".to_string(),
                        (1, 26, 1, 29),
                    ),
                ],
            ),
            reject(
                "a { width: 10PX\\61 $VAR; }",
                Some("a { width: 10px\\61 $VAR; }"),
                "Expected \"PX\\61\" to be \"px\\61\" (@stylistic/unit-case)",
                (1, 14, 1, 19),
            ),
            reject(
                "a { width: 10PX\\ ; }",
                Some("a { width: 10px\\ ; }"),
                "Expected \"PX\\ \" to be \"px\\ \" (@stylistic/unit-case)",
                (1, 14, 1, 18),
            ),
            reject(
                "a { width: 10PX\\9\\9 2REM; }",
                Some("a { width: 10px\\9\\9 2REM; }"),
                "Expected \"PX\" to be \"px\" (@stylistic/unit-case)",
                (1, 14, 1, 16),
            ),
            reject_warnings(
                "a { margin: 1PX 10PX\\9 2PX; }",
                Some("a { margin: 1px 10px\\9 2PX; }"),
                vec![
                    (
                        "Expected \"PX\" to be \"px\" (@stylistic/unit-case)".to_string(),
                        (1, 14, 1, 16),
                    ),
                    (
                        "Expected \"PX\" to be \"px\" (@stylistic/unit-case)".to_string(),
                        (1, 19, 1, 21),
                    ),
                ],
            ),
            reject(
                "a { width: 10Pİ; }",
                Some("a { width: 10pİ; }"),
                "Expected \"Pİ\" to be \"pİ\" (@stylistic/unit-case)",
                (1, 14, 1, 16),
            ),
        ];
        Tester::new("@stylistic/unit-case", json!(["lower"]), pass, fail)
            .with_fix(true)
            .test();
    }
    #[test]
    fn stylelint_css_upper() {
        let pass = vec![
            "a { line-height: 1; }",
            "a { color: #000; }",
            "a { font-size: 100%; }",
            "a { font-size: .5REM; }",
            "a { font-size: 0.5REM; }",
            "a { width: 10PX; }",
            "a { margin: 0 10EM 5REM 2IN; }",
            "a { background-position: top right, 1EM 5VH; }",
            "a { top: calc(10EM - 3EM); }",
            "a { background-image: linear-gradient(to right, white calc(100% - 50EM), silver); }",
            "a { transform: rotate(90DEG); }",
            "a { color: green; }",
            "a { color: green10px; }",
            "a { width: /* 100px */ 1EM; }",
            "a::before { content: \"10px\"}",
            "a { font-size: $fs10px; }",
            "a { font-size: @fs10px; }",
            "a { font-size: var(--some-fs-10px); }",
            "a { margin: url(13px); }",
            "a { margin10px: 10PX; }",
            "a10px { margin: 10PX; }",
            "#a10px { margin: 10PX; }",
            ".a10px { margin: 10PX; }",
            "input[type=10px] { margin: 10PX; }",
            "a:hover10px { margin: 10PX; }",
            "a::before10px { margin: 10PX; }",
            "a { margin: 13XPX; }",
            "a { b: 1PX!important 2PX!important; }",
            "a::before { content: \"10px!important\"}",
            "a { b: 1PX*a; }",
            "a { b: 10PX*2e5; }",
            "a { b: 10PX#fff; }",
            "a { width: 10Aß; }",
            "a { width: 10Pſ; }",
        ];
        let fail = vec![
            reject_warnings(
                "a { b: 10px*2rem*3em; }",
                Some("a { b: 10PX*2REM*3EM; }"),
                vec![
                    (
                        "Expected \"px\" to be \"PX\" (@stylistic/unit-case)".to_string(),
                        (1, 10, 1, 12),
                    ),
                    (
                        "Expected \"rem\" to be \"REM\" (@stylistic/unit-case)".to_string(),
                        (1, 14, 1, 17),
                    ),
                    (
                        "Expected \"em\" to be \"EM\" (@stylistic/unit-case)".to_string(),
                        (1, 19, 1, 21),
                    ),
                ],
            ),
            reject(
                "a { width: 10pX; }",
                Some("a { width: 10PX; }"),
                "Expected \"pX\" to be \"PX\" (@stylistic/unit-case)",
                (1, 14, 1, 16),
            ),
            reject(
                "a { width: 10Px; }",
                Some("a { width: 10PX; }"),
                "Expected \"Px\" to be \"PX\" (@stylistic/unit-case)",
                (1, 14, 1, 16),
            ),
            reject(
                "a { width: 10px; }",
                Some("a { width: 10PX; }"),
                "Expected \"px\" to be \"PX\" (@stylistic/unit-case)",
                (1, 14, 1, 16),
            ),
            reject(
                "a { font-size: .5rem; }",
                Some("a { font-size: .5REM; }"),
                "Expected \"rem\" to be \"REM\" (@stylistic/unit-case)",
                (1, 18, 1, 21),
            ),
            reject(
                "a { font-size: 0.5rem; }",
                Some("a { font-size: 0.5REM; }"),
                "Expected \"rem\" to be \"REM\" (@stylistic/unit-case)",
                (1, 19, 1, 22),
            ),
            reject(
                "a { margin: 10PX 10px; }",
                Some("a { margin: 10PX 10PX; }"),
                "Expected \"px\" to be \"PX\" (@stylistic/unit-case)",
                (1, 20, 1, 22),
            ),
            reject(
                "a { margin: calc(10PX + 10px); }",
                Some("a { margin: calc(10PX + 10PX); }"),
                "Expected \"px\" to be \"PX\" (@stylistic/unit-case)",
                (1, 27, 1, 29),
            ),
            reject(
                "a { margin: -webkit-calc(13px + 10PX); }",
                Some("a { margin: -webkit-calc(13PX + 10PX); }"),
                "Expected \"px\" to be \"PX\" (@stylistic/unit-case)",
                (1, 28, 1, 30),
            ),
            reject(
                "a { margin: some-function(13px + 10PX); }",
                Some("a { margin: some-function(13PX + 10PX); }"),
                "Expected \"px\" to be \"PX\" (@stylistic/unit-case)",
                (1, 29, 1, 31),
            ),
            reject(
                "root { --margin: 10px; }",
                Some("root { --margin: 10PX; }"),
                "Expected \"px\" to be \"PX\" (@stylistic/unit-case)",
                (1, 20, 1, 22),
            ),
            reject(
                "root { --margin: 10PX + 10px; }",
                Some("root { --margin: 10PX + 10PX; }"),
                "Expected \"px\" to be \"PX\" (@stylistic/unit-case)",
                (1, 27, 1, 29),
            ),
            reject(
                "a { margin: 13xpx; }",
                Some("a { margin: 13XPX; }"),
                "Expected \"xpx\" to be \"XPX\" (@stylistic/unit-case)",
                (1, 15, 1, 18),
            ),
            reject_warnings(
                "a { b: 1px /* c */ 2px; }",
                Some("a { b: 1PX /* c */ 2PX; }"),
                vec![
                    (
                        "Expected \"px\" to be \"PX\" (@stylistic/unit-case)".to_string(),
                        (1, 9, 1, 11),
                    ),
                    (
                        "Expected \"px\" to be \"PX\" (@stylistic/unit-case)".to_string(),
                        (1, 21, 1, 23),
                    ),
                ],
            ),
            reject(
                "@media (min-width: 100px /* c */) { a { color: red; } }",
                Some("@media (min-width: 100PX /* c */) { a { color: red; } }"),
                "Expected \"px\" to be \"PX\" (@stylistic/unit-case)",
                (1, 23, 1, 25),
            ),
            reject_warnings(
                "a { b: 1px!important 2px!important; }",
                Some("a { b: 1PX!important 2PX!important; }"),
                vec![
                    (
                        "Expected \"px\" to be \"PX\" (@stylistic/unit-case)".to_string(),
                        (1, 9, 1, 11),
                    ),
                    (
                        "Expected \"px\" to be \"PX\" (@stylistic/unit-case)".to_string(),
                        (1, 23, 1, 25),
                    ),
                ],
            ),
            reject(
                "a { b: 1!important 1px!important; }",
                Some("a { b: 1!important 1PX!important; }"),
                "Expected \"px\" to be \"PX\" (@stylistic/unit-case)",
                (1, 21, 1, 23),
            ),
            reject(
                "a { b: 1px!important\\9 2px!important; }",
                Some("a { b: 1PX!important\\9 2px!important; }"),
                "Expected \"px\" to be \"PX\" (@stylistic/unit-case)",
                (1, 9, 1, 11),
            ),
            reject(
                "a { b: 10px\\0; }",
                Some("a { b: 10PX\\0; }"),
                "Expected \"px\" to be \"PX\" (@stylistic/unit-case)",
                (1, 10, 1, 12),
            ),
            reject(
                "a { b: 10px#fff; }",
                Some("a { b: 10PX#fff; }"),
                "Expected \"px\" to be \"PX\" (@stylistic/unit-case)",
                (1, 10, 1, 12),
            ),
            reject_warnings(
                "a { b: 1px#fff*2rem; }",
                Some("a { b: 1PX#fff*2REM; }"),
                vec![
                    (
                        "Expected \"px\" to be \"PX\" (@stylistic/unit-case)".to_string(),
                        (1, 9, 1, 11),
                    ),
                    (
                        "Expected \"rem\" to be \"REM\" (@stylistic/unit-case)".to_string(),
                        (1, 17, 1, 20),
                    ),
                ],
            ),
            reject(
                "a { b: 1px*a; }",
                Some("a { b: 1PX*a; }"),
                "Expected \"px\" to be \"PX\" (@stylistic/unit-case)",
                (1, 9, 1, 11),
            ),
            reject(
                "a { b: 1e5px; }",
                Some("a { b: 1e5PX; }"),
                "Expected \"px\" to be \"PX\" (@stylistic/unit-case)",
                (1, 11, 1, 13),
            ),
            reject(
                "a { b: 10px\\*2rem; }",
                Some("a { b: 10PX\\*2REM; }"),
                "Expected \"px\\*2rem\" to be \"PX\\*2REM\" (@stylistic/unit-case)",
                (1, 10, 1, 18),
            ),
            reject_warnings(
                "a { b: 10px\\\\*2rem; }",
                Some("a { b: 10PX\\\\*2REM; }"),
                vec![
                    (
                        "Expected \"px\\\\\" to be \"PX\\\\\" (@stylistic/unit-case)".to_string(),
                        (1, 10, 1, 14),
                    ),
                    (
                        "Expected \"rem\" to be \"REM\" (@stylistic/unit-case)".to_string(),
                        (1, 16, 1, 19),
                    ),
                ],
            ),
            reject(
                "a { b: 10px\\#fff; }",
                Some("a { b: 10PX\\#FFF; }"),
                "Expected \"px\\#fff\" to be \"PX\\#FFF\" (@stylistic/unit-case)",
                (1, 10, 1, 17),
            ),
            reject(
                "a { b: 10px%; }",
                Some("a { b: 10PX%; }"),
                "Expected \"px\" to be \"PX\" (@stylistic/unit-case)",
                (1, 10, 1, 12),
            ),
            reject(
                "a { b: 10px\\!important; }",
                Some("a { b: 10PX\\!IMPORTANT; }"),
                "Expected \"px\\!important\" to be \"PX\\!IMPORTANT\" (@stylistic/unit-case)",
                (1, 10, 1, 23),
            ),
            reject(
                "a { width: 10px\\9 2PX; }",
                Some("a { width: 10PX\\9 2PX; }"),
                "Expected \"px\" to be \"PX\" (@stylistic/unit-case)",
                (1, 14, 1, 16),
            ),
            reject_warnings(
                "a { width: 10px%2rem; }",
                Some("a { width: 10PX%2REM; }"),
                vec![
                    (
                        "Expected \"px\" to be \"PX\" (@stylistic/unit-case)".to_string(),
                        (1, 14, 1, 16),
                    ),
                    (
                        "Expected \"rem\" to be \"REM\" (@stylistic/unit-case)".to_string(),
                        (1, 18, 1, 21),
                    ),
                ],
            ),
            reject_warnings(
                "a { width: 10px\\\n2rem; }",
                Some("a { width: 10PX\\\n2REM; }"),
                vec![
                    (
                        "Expected \"px\" to be \"PX\" (@stylistic/unit-case)".to_string(),
                        (1, 14, 1, 16),
                    ),
                    (
                        "Expected \"rem\" to be \"REM\" (@stylistic/unit-case)".to_string(),
                        (2, 2, 2, 5),
                    ),
                ],
            ),
            reject(
                "a { width: 10pß; }",
                Some("a { width: 10Pß; }"),
                "Expected \"pß\" to be \"Pß\" (@stylistic/unit-case)",
                (1, 14, 1, 16),
            ),
        ];
        Tester::new("@stylistic/unit-case", json!(["upper"]), pass, fail)
            .with_fix(true)
            .test();
    }
    #[test]
    fn stylelint_scss_lower() {
        let pass = vec![
            "a { width: 1em; \n// width: 10PX\n }",
            "a { margin: calc(100% - #{$margin * 2}); }",
            "a { b: 1px#{$aB!=$b}; }",
            "a { b: 10PX#{$aB != $b}; }",
            "a { margin: calc(100% - #{$margin * 2PX}); }",
            "a { b: 10px\\9 2PX; }",
            "a { b: 10PX\\9 #{$a}; }",
        ];
        let fail = vec![
            reject(
                "a { b: 1PX 10px*$VAR; }",
                Some("a { b: 1px 10px*$VAR; }"),
                "Expected \"PX\" to be \"px\" (@stylistic/scss/unit-case)",
                (1, 9, 1, 11),
            ),
            reject(
                "a { margin: 10PX; }",
                Some("a { margin: 10px; }"),
                "Expected \"PX\" to be \"px\" (@stylistic/scss/unit-case)",
                (1, 15, 1, 17),
            ),
            reject(
                "a { margin: 10pX; }",
                Some("a { margin: 10px; }"),
                "Expected \"pX\" to be \"px\" (@stylistic/scss/unit-case)",
                (1, 15, 1, 17),
            ),
            reject(
                "a { margin: 10Px; }",
                Some("a { margin: 10px; }"),
                "Expected \"Px\" to be \"px\" (@stylistic/scss/unit-case)",
                (1, 15, 1, 17),
            ),
            reject(
                "a { margin: 10PX + 10px; }",
                Some("a { margin: 10px + 10px; }"),
                "Expected \"PX\" to be \"px\" (@stylistic/scss/unit-case)",
                (1, 15, 1, 17),
            ),
            reject(
                "a { $margin: 10PX; }",
                Some("a { $margin: 10px; }"),
                "Expected \"PX\" to be \"px\" (@stylistic/scss/unit-case)",
                (1, 16, 1, 18),
            ),
            reject(
                "a { $margin: 10px + 10PX; }",
                Some("a { $margin: 10px + 10px; }"),
                "Expected \"PX\" to be \"px\" (@stylistic/scss/unit-case)",
                (1, 23, 1, 25),
            ),
            reject(
                "a { margin: $margin + 10PX; }",
                Some("a { margin: $margin + 10px; }"),
                "Expected \"PX\" to be \"px\" (@stylistic/scss/unit-case)",
                (1, 25, 1, 27),
            ),
            reject(
                "$breakpoints: ( small: 767px, medium: 992PX, large: 1200px );",
                Some("$breakpoints: ( small: 767px, medium: 992px, large: 1200px );"),
                "Expected \"PX\" to be \"px\" (@stylistic/scss/unit-case)",
                (1, 42, 1, 44),
            ),
            reject(
                "a { font: (italic bold 10px/8PX) }",
                Some("a { font: (italic bold 10px/8px) }"),
                "Expected \"PX\" to be \"px\" (@stylistic/scss/unit-case)",
                (1, 30, 1, 32),
            ),
            reject(
                "font: 14PX/#{$line-height};",
                Some("font: 14px/#{$line-height};"),
                "Expected \"PX\" to be \"px\" (@stylistic/scss/unit-case)",
                (1, 9, 1, 11),
            ),
            reject(
                "a { b: 10PX#FFF; }",
                Some("a { b: 10px#FFF; }"),
                "Expected \"PX\" to be \"px\" (@stylistic/scss/unit-case)",
                (1, 10, 1, 12),
            ),
            reject(
                "a { b: 10PX*$VAR; }",
                Some("a { b: 10px*$VAR; }"),
                "Expected \"PX\" to be \"px\" (@stylistic/scss/unit-case)",
                (1, 10, 1, 12),
            ),
            reject(
                "a { b: $VAR*10PX; }",
                Some("a { b: $VAR*10px; }"),
                "Expected \"PX\" to be \"px\" (@stylistic/scss/unit-case)",
                (1, 15, 1, 17),
            ),
            reject(
                "a { b: $var*2REM; }",
                Some("a { b: $var*2rem; }"),
                "Expected \"REM\" to be \"rem\" (@stylistic/scss/unit-case)",
                (1, 14, 1, 17),
            ),
            reject(
                "a { b: ns.$v*10PX; }",
                Some("a { b: ns.$v*10px; }"),
                "Expected \"PX\" to be \"px\" (@stylistic/scss/unit-case)",
                (1, 16, 1, 18),
            ),
            reject(
                "a { b: 10PX$VAR; }",
                Some("a { b: 10px$VAR; }"),
                "Expected \"PX\" to be \"px\" (@stylistic/scss/unit-case)",
                (1, 10, 1, 12),
            ),
            reject(
                "a { width: 10PX\\\\9 #{$a}; }",
                Some("a { width: 10px\\\\9 #{$a}; }"),
                "Expected \"PX\\\\9\" to be \"px\\\\9\" (@stylistic/scss/unit-case)",
                (1, 14, 1, 19),
            ),
            reject(
                "a { width: 10PX\\9  #{$a}; }",
                Some("a { width: 10px\\9  #{$a}; }"),
                "Expected \"PX\" to be \"px\" (@stylistic/scss/unit-case)",
                (1, 14, 1, 16),
            ),
            reject_warnings(
                "a { b: 1PX // 10PX\\9\n2REM; }",
                Some("a { b: 1px // 10PX\\9\n2rem; }"),
                vec![
                    (
                        "Expected \"PX\" to be \"px\" (@stylistic/scss/unit-case)".to_string(),
                        (1, 9, 1, 11),
                    ),
                    (
                        "Expected \"REM\" to be \"rem\" (@stylistic/scss/unit-case)".to_string(),
                        (2, 2, 2, 5),
                    ),
                ],
            ),
            reject(
                "a { b: 10PX\\*ns.$V; }",
                Some("a { b: 10px\\*ns.$V; }"),
                "Expected \"PX\\*ns\" to be \"px\\*ns\" (@stylistic/scss/unit-case)",
                (1, 10, 1, 16),
            ),
            reject_warnings(
                "a { b: 10PX%2REM; }",
                Some("a { b: 10px%2rem; }"),
                vec![
                    (
                        "Expected \"PX\" to be \"px\" (@stylistic/scss/unit-case)".to_string(),
                        (1, 10, 1, 12),
                    ),
                    (
                        "Expected \"REM\" to be \"rem\" (@stylistic/scss/unit-case)".to_string(),
                        (1, 14, 1, 17),
                    ),
                ],
            ),
        ];
        Tester::new("@stylistic/scss/unit-case", json!(["lower"]), pass, fail)
            .with_custom_syntax("postcss-scss")
            .with_fix(true)
            .test();
    }
    #[test]
    fn stylelint_scss_upper() {
        let pass = vec![
            "a { width: 1EM; \n// width: 10px\n }",
            "a { margin: calc(100% - #{$margin * 2}); }",
            "a { b: 10px#{$a!=$b}; }",
            "a { b: 10px#{$aB != $b}; }",
            "@media (min-width: 10px#{$aB != $b}) { a { b: c; } }",
            "a { b: 1px*2rem#{$aB != $b}; }",
            "a { b: #{$n * 2}10px; }",
            "a { b: #{$a }10px; }",
            "a { margin: calc(100% - #{$margin * 2px}); }",
            "a { b: 1PX // 2px\n\t3PX; }",
            "@media (min-width: 100PX // 2px\n) { a { b: c } }",
            "a { b: 1PX // 2px*3rem\n\t; }",
            "a { --x: 10px#{$aB != $b}; }",
        ];
        let fail = vec![
            reject(
                "a { margin: 10px; }",
                Some("a { margin: 10PX; }"),
                "Expected \"px\" to be \"PX\" (@stylistic/scss/unit-case)",
                (1, 15, 1, 17),
            ),
            reject_warnings(
                "a { b: 1px // 2px\n\t3px; }",
                Some("a { b: 1PX // 2px\n\t3PX; }"),
                vec![
                    (
                        "Expected \"px\" to be \"PX\" (@stylistic/scss/unit-case)".to_string(),
                        (1, 9, 1, 11),
                    ),
                    (
                        "Expected \"px\" to be \"PX\" (@stylistic/scss/unit-case)".to_string(),
                        (2, 3, 2, 5),
                    ),
                ],
            ),
            reject(
                "a { margin: 10pX; }",
                Some("a { margin: 10PX; }"),
                "Expected \"pX\" to be \"PX\" (@stylistic/scss/unit-case)",
                (1, 15, 1, 17),
            ),
            reject(
                "a { margin: 10Px; }",
                Some("a { margin: 10PX; }"),
                "Expected \"Px\" to be \"PX\" (@stylistic/scss/unit-case)",
                (1, 15, 1, 17),
            ),
            reject(
                "a { margin: 10px + 10PX; }",
                Some("a { margin: 10PX + 10PX; }"),
                "Expected \"px\" to be \"PX\" (@stylistic/scss/unit-case)",
                (1, 15, 1, 17),
            ),
            reject(
                "a { $margin: 10px; }",
                Some("a { $margin: 10PX; }"),
                "Expected \"px\" to be \"PX\" (@stylistic/scss/unit-case)",
                (1, 16, 1, 18),
            ),
            reject(
                "a { $margin: 10PX + 10px; }",
                Some("a { $margin: 10PX + 10PX; }"),
                "Expected \"px\" to be \"PX\" (@stylistic/scss/unit-case)",
                (1, 23, 1, 25),
            ),
            reject(
                "a { margin: $margin + 10px; }",
                Some("a { margin: $margin + 10PX; }"),
                "Expected \"px\" to be \"PX\" (@stylistic/scss/unit-case)",
                (1, 25, 1, 27),
            ),
            reject(
                "$breakpoints: ( small: 767PX, medium: 992px, large: 1200PX );",
                Some("$breakpoints: ( small: 767PX, medium: 992PX, large: 1200PX );"),
                "Expected \"px\" to be \"PX\" (@stylistic/scss/unit-case)",
                (1, 42, 1, 44),
            ),
            reject(
                "a { font: (italic bold 10PX/8px) }",
                Some("a { font: (italic bold 10PX/8PX) }"),
                "Expected \"px\" to be \"PX\" (@stylistic/scss/unit-case)",
                (1, 30, 1, 32),
            ),
            reject(
                "font: 14px/#{$line-height};",
                Some("font: 14PX/#{$line-height};"),
                "Expected \"px\" to be \"PX\" (@stylistic/scss/unit-case)",
                (1, 9, 1, 11),
            ),
            reject_warnings(
                "a {\n\tb: 1px // c\n\t\t2px;\n}",
                Some("a {\n\tb: 1PX // c\n\t\t2PX;\n}"),
                vec![
                    (
                        "Expected \"px\" to be \"PX\" (@stylistic/scss/unit-case)".to_string(),
                        (2, 6, 2, 8),
                    ),
                    (
                        "Expected \"px\" to be \"PX\" (@stylistic/scss/unit-case)".to_string(),
                        (3, 4, 3, 6),
                    ),
                ],
            ),
            reject(
                "@media (min-width: 100px // c\n) {\n\ta { color: red; }\n}",
                Some("@media (min-width: 100PX // c\n) {\n\ta { color: red; }\n}"),
                "Expected \"px\" to be \"PX\" (@stylistic/scss/unit-case)",
                (1, 23, 1, 25),
            ),
            reject(
                "$a: 1px!default;",
                Some("$a: 1PX!default;"),
                "Expected \"px\" to be \"PX\" (@stylistic/scss/unit-case)",
                (1, 6, 1, 8),
            ),
            reject(
                "$a: 1px!global;",
                Some("$a: 1PX!global;"),
                "Expected \"px\" to be \"PX\" (@stylistic/scss/unit-case)",
                (1, 6, 1, 8),
            ),
            reject(
                "a { b: $var*2rem; }",
                Some("a { b: $var*2REM; }"),
                "Expected \"rem\" to be \"REM\" (@stylistic/scss/unit-case)",
                (1, 14, 1, 17),
            ),
            reject(
                "a { b: 10px\\*2rem; }",
                Some("a { b: 10PX\\*2REM; }"),
                "Expected \"px\\*2rem\" to be \"PX\\*2REM\" (@stylistic/scss/unit-case)",
                (1, 10, 1, 18),
            ),
            reject(
                "a { b: \\61 url( a\\// c ) 1px; }",
                Some("a { b: \\61 url( a\\// c ) 1PX; }"),
                "Expected \"px\" to be \"PX\" (@stylistic/scss/unit-case)",
                (1, 27, 1, 29),
            ),
            reject(
                "a { b: url( a( b ) \\//c ) 1px; }",
                Some("a { b: url( a( b ) \\//c ) 1PX; }"),
                "Expected \"px\" to be \"PX\" (@stylistic/scss/unit-case)",
                (1, 28, 1, 30),
            ),
            reject(
                "a { b: url( 'a' \\// c ) 1px; }",
                Some("a { b: url( 'a' \\// c ) 1PX; }"),
                "Expected \"px\" to be \"PX\" (@stylistic/scss/unit-case)",
                (1, 26, 1, 28),
            ),
            reject(
                "a { b: 'x'url( a( b ) \\//c ) 1px; }",
                Some("a { b: 'x'url( a( b ) \\//c ) 1PX; }"),
                "Expected \"px\" to be \"PX\" (@stylistic/scss/unit-case)",
                (1, 31, 1, 33),
            ),
            reject(
                "a { b: x /*c*/url( a( b ) \\//c ) 1px; }",
                Some("a { b: x /*c*/url( a( b ) \\//c ) 1PX; }"),
                "Expected \"px\" to be \"PX\" (@stylistic/scss/unit-case)",
                (1, 35, 1, 37),
            ),
        ];
        Tester::new("@stylistic/scss/unit-case", json!(["upper"]), pass, fail)
            .with_custom_syntax("postcss-scss")
            .with_fix(true)
            .test();
    }
    #[test]
    fn stylelint_less_lower() {
        let pass = vec![
            "a { b: u\\rl(13PX); }",
            "a { b: \\75 rl(13PX); }",
            "a { width: 1em; \n// width: 10PX\n }",
            "a { b: 10px\\9 2PX; }",
            "@v : 10px;",
            "@v : ~\"10PX\";",
            "@v : url(10PX);",
            "@supports (width: 10PX) { a { b: c } }",
            ".m(10PX);",
            "@v:url(10PX);",
            "@v:~\"10PX\";",
            "@page:10PX { margin: 0 }",
            "@v:e(\"10PX\");",
        ];
        let fail = vec![
            reject(
                "a { b: \\61 url(13PX); }",
                Some("a { b: \\61 url(13px); }"),
                "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)",
                (1, 18, 1, 20),
            ),
            reject(
                "a { b: image-url(13PX); }",
                Some("a { b: image-url(13px); }"),
                "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)",
                (1, 20, 1, 22),
            ),
            reject_warnings(
                "a { b: 10PX*2REM; }",
                Some("a { b: 10px*2rem; }"),
                vec![
                    (
                        "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)".to_string(),
                        (1, 10, 1, 12),
                    ),
                    (
                        "Expected \"REM\" to be \"rem\" (@stylistic/less/unit-case)".to_string(),
                        (1, 14, 1, 17),
                    ),
                ],
            ),
            reject(
                "a { b: a\\\"b // 1PX\n\t2PX; }",
                Some("a { b: a\\\"b // 1PX\n\t2px; }"),
                "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)",
                (2, 3, 2, 5),
            ),
            reject(
                "@variable: 10PX",
                Some("@variable: 10px"),
                "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)",
                (1, 14, 1, 16),
            ),
            reject(
                "@variable: 10pX",
                Some("@variable: 10px"),
                "Expected \"pX\" to be \"px\" (@stylistic/less/unit-case)",
                (1, 14, 1, 16),
            ),
            reject(
                "@variable: 10Px",
                Some("@variable: 10px"),
                "Expected \"Px\" to be \"px\" (@stylistic/less/unit-case)",
                (1, 14, 1, 16),
            ),
            reject(
                "@v : 10PX;",
                Some("@v : 10px;"),
                "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)",
                (1, 8, 1, 10),
            ),
            reject(
                "@v :10PX;",
                Some("@v :10px;"),
                "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)",
                (1, 7, 1, 9),
            ),
            reject(
                "@v  :  10PX;",
                Some("@v  :  10px;"),
                "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)",
                (1, 10, 1, 12),
            ),
            reject(
                "@v\t: 10PX;",
                Some("@v\t: 10px;"),
                "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)",
                (1, 8, 1, 10),
            ),
            reject(
                "@v\n: 10PX;",
                Some("@v\n: 10px;"),
                "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)",
                (2, 5, 2, 7),
            ),
            reject(
                "a { @v : 10PX; c: @v }",
                Some("a { @v : 10px; c: @v }"),
                "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)",
                (1, 12, 1, 14),
            ),
            reject(
                "@v : 10PX 1px;",
                Some("@v : 10px 1px;"),
                "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)",
                (1, 8, 1, 10),
            ),
            reject(
                "@v : 10PX !important;",
                Some("@v : 10px !important;"),
                "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)",
                (1, 8, 1, 10),
            ),
            reject(
                "@v : /* c */ 10PX;",
                Some("@v : /* c */ 10px;"),
                "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)",
                (1, 16, 1, 18),
            ),
            reject(
                "@v:10PX 1px;",
                Some("@v:10px 1px;"),
                "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)",
                (1, 6, 1, 8),
            ),
            reject(
                "@v:10PX;",
                Some("@v:10px;"),
                "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)",
                (1, 6, 1, 8),
            ),
            reject_warnings(
                "@v:10PX 1px 2EM;",
                Some("@v:10px 1px 2em;"),
                vec![
                    (
                        "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)".to_string(),
                        (1, 6, 1, 8),
                    ),
                    (
                        "Expected \"EM\" to be \"em\" (@stylistic/less/unit-case)".to_string(),
                        (1, 14, 1, 16),
                    ),
                ],
            ),
            reject(
                "@v:10PX /* c */ 1px;",
                Some("@v:10px /* c */ 1px;"),
                "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)",
                (1, 6, 1, 8),
            ),
            reject_warnings(
                "@v:10PX 1px /* c */ 2EM;",
                Some("@v:10px 1px /* c */ 2em;"),
                vec![
                    (
                        "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)".to_string(),
                        (1, 6, 1, 8),
                    ),
                    (
                        "Expected \"EM\" to be \"em\" (@stylistic/less/unit-case)".to_string(),
                        (1, 22, 1, 24),
                    ),
                ],
            ),
            reject(
                "@v:10PX// c\n;",
                Some("@v:10px// c\n;"),
                "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)",
                (1, 6, 1, 8),
            ),
            reject(
                "@v:10PX!important;",
                Some("@v:10px!important;"),
                "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)",
                (1, 6, 1, 8),
            ),
            reject(
                "@v::10PX;",
                Some("@v::10px;"),
                "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)",
                (1, 7, 1, 9),
            ),
            reject_warnings(
                "@v:10PX-2REM 1px;",
                Some("@v:10px-2rem 1px;"),
                vec![
                    (
                        "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)".to_string(),
                        (1, 6, 1, 8),
                    ),
                    (
                        "Expected \"REM\" to be \"rem\" (@stylistic/less/unit-case)".to_string(),
                        (1, 10, 1, 13),
                    ),
                ],
            ),
            reject_warnings(
                "@v:1E5PX;",
                Some("@v:1e5px;"),
                vec![
                    (
                        "Expected \"E\" to be \"e\" (@stylistic/less/unit-case)".to_string(),
                        (1, 5, 1, 6),
                    ),
                    (
                        "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)".to_string(),
                        (1, 7, 1, 9),
                    ),
                ],
            ),
            reject(
                "a { @v:10PX 1px; c: @v }",
                Some("a { @v:10px 1px; c: @v }"),
                "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)",
                (1, 10, 1, 12),
            ),
            reject(
                "@V:10PX;",
                Some("@V:10px;"),
                "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)",
                (1, 6, 1, 8),
            ),
            reject(
                "@page:10PX;",
                Some("@page:10px;"),
                "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)",
                (1, 9, 1, 11),
            ),
            reject(
                "@v:10PX\t1px;",
                Some("@v:10px\t1px;"),
                "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)",
                (1, 6, 1, 8),
            ),
            reject(
                "@v:10PX\n1px;",
                Some("@v:10px\n1px;"),
                "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)",
                (1, 6, 1, 8),
            ),
            reject(
                "@v:@a 10PX;",
                Some("@v:@a 10px;"),
                "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)",
                (1, 9, 1, 11),
            ),
            reject(
                "@page:first { a: 10PX }",
                Some("@page:first { a: 10px }"),
                "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)",
                (1, 20, 1, 22),
            ),
            reject(
                "@v : ~\"a\" 10PX;",
                Some("@v : ~\"a\" 10px;"),
                "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)",
                (1, 13, 1, 15),
            ),
            reject(
                "@v : 10PX // c\n;",
                Some("@v : 10px // c\n;"),
                "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)",
                (1, 8, 1, 10),
            ),
            reject(
                "@custom-media :x (min-width: 10PX);",
                Some("@custom-media :x (min-width: 10px);"),
                "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)",
                (1, 32, 1, 34),
            ),
            reject(
                "a { b: 10PX#FFF; }",
                Some("a { b: 10px#FFF; }"),
                "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)",
                (1, 10, 1, 12),
            ),
            reject(
                "a { b: @VAR*10PX; }",
                Some("a { b: @VAR*10px; }"),
                "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)",
                (1, 15, 1, 17),
            ),
            reject(
                "a { b: 10PX\\*2REM; }",
                Some("a { b: 10px\\*2REM; }"),
                "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)",
                (1, 10, 1, 12),
            ),
            reject(
                "a { b: 10PX\\@VAR; }",
                Some("a { b: 10px\\@VAR; }"),
                "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)",
                (1, 10, 1, 12),
            ),
            reject(
                "a { b: 10PX\\!important; }",
                Some("a { b: 10px\\!important; }"),
                "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)",
                (1, 10, 1, 12),
            ),
            reject(
                "a { b: 10P\\61 X; }",
                Some("a { b: 10p\\61 X; }"),
                "Expected \"P\" to be \"p\" (@stylistic/less/unit-case)",
                (1, 10, 1, 11),
            ),
            reject(
                "a { b: 10P\\9X; }",
                Some("a { b: 10p\\9X; }"),
                "Expected \"P\" to be \"p\" (@stylistic/less/unit-case)",
                (1, 10, 1, 11),
            ),
            reject(
                "a { b: 10PX\\\\9; }",
                Some("a { b: 10px\\\\9; }"),
                "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)",
                (1, 10, 1, 12),
            ),
            reject(
                "a { b: 10PX\\ 2REM; }",
                Some("a { b: 10px\\ 2REM; }"),
                "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)",
                (1, 10, 1, 12),
            ),
            reject(
                "a { b: 10PX\\9 2PX; }",
                Some("a { b: 10px\\9 2PX; }"),
                "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)",
                (1, 10, 1, 12),
            ),
            reject(
                "@v: 10PX\\#fff;",
                Some("@v: 10px\\#fff;"),
                "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)",
                (1, 7, 1, 9),
            ),
            reject(
                "@media (min-width: 10PX\\#fff) { a { b: c } }",
                Some("@media (min-width: 10px\\#fff) { a { b: c } }"),
                "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)",
                (1, 22, 1, 24),
            ),
            reject_warnings(
                "a { b: 1PX // 10PX\\9\n2REM; }",
                Some("a { b: 1px // 10PX\\9\n2rem; }"),
                vec![
                    (
                        "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)".to_string(),
                        (1, 9, 1, 11),
                    ),
                    (
                        "Expected \"REM\" to be \"rem\" (@stylistic/less/unit-case)".to_string(),
                        (2, 2, 2, 5),
                    ),
                ],
            ),
            reject(
                "a { b: 10PX\\*ns.$V; }",
                Some("a { b: 10px\\*ns.$V; }"),
                "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)",
                (1, 10, 1, 12),
            ),
            reject_warnings(
                "a { b: 10PX%2REM; }",
                Some("a { b: 10px%2rem; }"),
                vec![
                    (
                        "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)".to_string(),
                        (1, 10, 1, 12),
                    ),
                    (
                        "Expected \"REM\" to be \"rem\" (@stylistic/less/unit-case)".to_string(),
                        (1, 14, 1, 17),
                    ),
                ],
            ),
            reject(
                "a { b: 10PX-A; }",
                Some("a { b: 10px-A; }"),
                "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)",
                (1, 10, 1, 12),
            ),
            reject_warnings(
                "a { b: 10PX-2REM; }",
                Some("a { b: 10px-2rem; }"),
                vec![
                    (
                        "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)".to_string(),
                        (1, 10, 1, 12),
                    ),
                    (
                        "Expected \"REM\" to be \"rem\" (@stylistic/less/unit-case)".to_string(),
                        (1, 14, 1, 17),
                    ),
                ],
            ),
            reject_warnings(
                "a { b: 10PX-2REM-3EM; }",
                Some("a { b: 10px-2rem-3em; }"),
                vec![
                    (
                        "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)".to_string(),
                        (1, 10, 1, 12),
                    ),
                    (
                        "Expected \"REM\" to be \"rem\" (@stylistic/less/unit-case)".to_string(),
                        (1, 14, 1, 17),
                    ),
                    (
                        "Expected \"EM\" to be \"em\" (@stylistic/less/unit-case)".to_string(),
                        (1, 19, 1, 21),
                    ),
                ],
            ),
            reject(
                "a { b: 10PX-A-2REM; }",
                Some("a { b: 10px-A-2REM; }"),
                "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)",
                (1, 10, 1, 12),
            ),
            reject(
                "a { b: 10PX-A-B; }",
                Some("a { b: 10px-A-B; }"),
                "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)",
                (1, 10, 1, 12),
            ),
            reject(
                "a { b: 10PX--A; }",
                Some("a { b: 10px--A; }"),
                "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)",
                (1, 10, 1, 12),
            ),
            reject_warnings(
                "a { b: 10PX--2REM; }",
                Some("a { b: 10px--2rem; }"),
                vec![
                    (
                        "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)".to_string(),
                        (1, 10, 1, 12),
                    ),
                    (
                        "Expected \"REM\" to be \"rem\" (@stylistic/less/unit-case)".to_string(),
                        (1, 15, 1, 18),
                    ),
                ],
            ),
            reject(
                "a { b: 10PX---2REM; }",
                Some("a { b: 10px---2REM; }"),
                "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)",
                (1, 10, 1, 12),
            ),
            reject(
                "a { b: 10--2REM; }",
                Some("a { b: 10--2rem; }"),
                "Expected \"REM\" to be \"rem\" (@stylistic/less/unit-case)",
                (1, 13, 1, 16),
            ),
            reject_warnings(
                "a { b: 10PX-2REM*3EM; }",
                Some("a { b: 10px-2rem*3em; }"),
                vec![
                    (
                        "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)".to_string(),
                        (1, 10, 1, 12),
                    ),
                    (
                        "Expected \"REM\" to be \"rem\" (@stylistic/less/unit-case)".to_string(),
                        (1, 14, 1, 17),
                    ),
                    (
                        "Expected \"EM\" to be \"em\" (@stylistic/less/unit-case)".to_string(),
                        (1, 19, 1, 21),
                    ),
                ],
            ),
            reject(
                "a { b: 10px-2REM; }",
                Some("a { b: 10px-2rem; }"),
                "Expected \"REM\" to be \"rem\" (@stylistic/less/unit-case)",
                (1, 14, 1, 17),
            ),
            reject(
                "a { b: 10PX-; }",
                Some("a { b: 10px-; }"),
                "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)",
                (1, 10, 1, 12),
            ),
            reject(
                "a { b: 10-PX 2REM; }",
                Some("a { b: 10-PX 2rem; }"),
                "Expected \"REM\" to be \"rem\" (@stylistic/less/unit-case)",
                (1, 15, 1, 18),
            ),
            reject(
                "@v: 10PX-A;",
                Some("@v: 10px-A;"),
                "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)",
                (1, 7, 1, 9),
            ),
            reject(
                "@media (min-width: 10PX-A) { a { b: c } }",
                Some("@media (min-width: 10px-A) { a { b: c } }"),
                "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)",
                (1, 22, 1, 24),
            ),
            reject(
                "a { --x: 10PX-A; }",
                Some("a { --x: 10px-A; }"),
                "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)",
                (1, 12, 1, 14),
            ),
            reject_warnings(
                "a { b: calc(10PX-2REM); }",
                Some("a { b: calc(10px-2rem); }"),
                vec![
                    (
                        "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)".to_string(),
                        (1, 15, 1, 17),
                    ),
                    (
                        "Expected \"REM\" to be \"rem\" (@stylistic/less/unit-case)".to_string(),
                        (1, 19, 1, 22),
                    ),
                ],
            ),
            reject(
                "a { b: 10PX\\-A; }",
                Some("a { b: 10px\\-A; }"),
                "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)",
                (1, 10, 1, 12),
            ),
            reject_warnings(
                "@v: 1E5PX;",
                Some("@v: 1e5px;"),
                vec![
                    (
                        "Expected \"E\" to be \"e\" (@stylistic/less/unit-case)".to_string(),
                        (1, 6, 1, 7),
                    ),
                    (
                        "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)".to_string(),
                        (1, 8, 1, 10),
                    ),
                ],
            ),
            reject_warnings(
                "@media (min-width: 1E5PX) { a { b: c } }",
                Some("@media (min-width: 1e5px) { a { b: c } }"),
                vec![
                    (
                        "Expected \"E\" to be \"e\" (@stylistic/less/unit-case)".to_string(),
                        (1, 21, 1, 22),
                    ),
                    (
                        "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)".to_string(),
                        (1, 23, 1, 25),
                    ),
                ],
            ),
            reject_warnings(
                "a { --x: 1E5PX; }",
                Some("a { --x: 1e5px; }"),
                vec![
                    (
                        "Expected \"E\" to be \"e\" (@stylistic/less/unit-case)".to_string(),
                        (1, 11, 1, 12),
                    ),
                    (
                        "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)".to_string(),
                        (1, 13, 1, 15),
                    ),
                ],
            ),
            reject_warnings(
                "a { b: calc(1E5PX); }",
                Some("a { b: calc(1e5px); }"),
                vec![
                    (
                        "Expected \"E\" to be \"e\" (@stylistic/less/unit-case)".to_string(),
                        (1, 14, 1, 15),
                    ),
                    (
                        "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)".to_string(),
                        (1, 16, 1, 18),
                    ),
                ],
            ),
            reject_warnings(
                "a { b: max(1E5PX, 1px); }",
                Some("a { b: max(1e5px, 1px); }"),
                vec![
                    (
                        "Expected \"E\" to be \"e\" (@stylistic/less/unit-case)".to_string(),
                        (1, 13, 1, 14),
                    ),
                    (
                        "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)".to_string(),
                        (1, 15, 1, 17),
                    ),
                ],
            ),
            reject_warnings(
                "a { width: 1E5PX }",
                Some("a { width: 1e5px }"),
                vec![
                    (
                        "Expected \"E\" to be \"e\" (@stylistic/less/unit-case)".to_string(),
                        (1, 13, 1, 14),
                    ),
                    (
                        "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)".to_string(),
                        (1, 15, 1, 17),
                    ),
                ],
            ),
            reject_warnings(
                "a { width: 1E5PX; }",
                Some("a { width: 1e5px; }"),
                vec![
                    (
                        "Expected \"E\" to be \"e\" (@stylistic/less/unit-case)".to_string(),
                        (1, 13, 1, 14),
                    ),
                    (
                        "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)".to_string(),
                        (1, 15, 1, 17),
                    ),
                ],
            ),
            reject(
                "@v: 1E5;",
                Some("@v: 1e5;"),
                "Expected \"E\" to be \"e\" (@stylistic/less/unit-case)",
                (1, 6, 1, 7),
            ),
            reject(
                "@v: 1E5%;",
                Some("@v: 1e5%;"),
                "Expected \"E\" to be \"e\" (@stylistic/less/unit-case)",
                (1, 6, 1, 7),
            ),
            reject_warnings(
                "@v: 1E5PX9;",
                Some("@v: 1e5px9;"),
                vec![
                    (
                        "Expected \"E\" to be \"e\" (@stylistic/less/unit-case)".to_string(),
                        (1, 6, 1, 7),
                    ),
                    (
                        "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)".to_string(),
                        (1, 8, 1, 10),
                    ),
                ],
            ),
            reject_warnings(
                "@v: 1E5E5PX;",
                Some("@v: 1e5e5px;"),
                vec![
                    (
                        "Expected \"E\" to be \"e\" (@stylistic/less/unit-case)".to_string(),
                        (1, 6, 1, 7),
                    ),
                    (
                        "Expected \"E\" to be \"e\" (@stylistic/less/unit-case)".to_string(),
                        (1, 8, 1, 9),
                    ),
                    (
                        "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)".to_string(),
                        (1, 10, 1, 12),
                    ),
                ],
            ),
            reject_warnings(
                "@v: 1.5E3PX;",
                Some("@v: 1.5e3px;"),
                vec![
                    (
                        "Expected \"E\" to be \"e\" (@stylistic/less/unit-case)".to_string(),
                        (1, 8, 1, 9),
                    ),
                    (
                        "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)".to_string(),
                        (1, 10, 1, 12),
                    ),
                ],
            ),
            reject_warnings(
                "@v: .5E3PX;",
                Some("@v: .5e3px;"),
                vec![
                    (
                        "Expected \"E\" to be \"e\" (@stylistic/less/unit-case)".to_string(),
                        (1, 7, 1, 8),
                    ),
                    (
                        "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)".to_string(),
                        (1, 9, 1, 11),
                    ),
                ],
            ),
            reject_warnings(
                "@v: 1E-5PX;",
                Some("@v: 1e-5px;"),
                vec![
                    (
                        "Expected \"E\" to be \"e\" (@stylistic/less/unit-case)".to_string(),
                        (1, 6, 1, 7),
                    ),
                    (
                        "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)".to_string(),
                        (1, 9, 1, 11),
                    ),
                ],
            ),
            reject_warnings(
                "@v: 1E+5PX;",
                Some("@v: 1e+5px;"),
                vec![
                    (
                        "Expected \"E\" to be \"e\" (@stylistic/less/unit-case)".to_string(),
                        (1, 6, 1, 7),
                    ),
                    (
                        "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)".to_string(),
                        (1, 9, 1, 11),
                    ),
                ],
            ),
            reject(
                "@v: 10PX9;",
                Some("@v: 10px9;"),
                "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)",
                (1, 7, 1, 9),
            ),
            reject_warnings(
                "@v: 10PX9PX;",
                Some("@v: 10px9px;"),
                vec![
                    (
                        "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)".to_string(),
                        (1, 7, 1, 9),
                    ),
                    (
                        "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)".to_string(),
                        (1, 10, 1, 12),
                    ),
                ],
            ),
            reject(
                "@v: 1_5PX;",
                Some("@v: 1_5px;"),
                "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)",
                (1, 8, 1, 10),
            ),
            reject_warnings(
                "@v: 1E5PX-2REM;",
                Some("@v: 1e5px-2rem;"),
                vec![
                    (
                        "Expected \"E\" to be \"e\" (@stylistic/less/unit-case)".to_string(),
                        (1, 6, 1, 7),
                    ),
                    (
                        "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)".to_string(),
                        (1, 8, 1, 10),
                    ),
                    (
                        "Expected \"REM\" to be \"rem\" (@stylistic/less/unit-case)".to_string(),
                        (1, 12, 1, 15),
                    ),
                ],
            ),
            reject(
                "@v: 10PXÄ;",
                Some("@v: 10pxÄ;"),
                "Expected \"PXÄ\" to be \"pxÄ\" (@stylistic/less/unit-case)",
                (1, 7, 1, 10),
            ),
            reject(
                "@v: 1EPX;",
                Some("@v: 1epx;"),
                "Expected \"EPX\" to be \"epx\" (@stylistic/less/unit-case)",
                (1, 6, 1, 9),
            ),
        ];
        Tester::new("@stylistic/less/unit-case", json!(["lower"]), pass, fail)
            .with_custom_syntax("postcss-less")
            .with_fix(true)
            .test();
    }
    #[test]
    fn stylelint_less_upper() {
        let pass = vec![
            "a { width: 10PX\\#fff; }",
            "a { width: 10\\#fff; }",
            "a { width: 1EM; \n// width: 10px\n }",
            "a { b: 10px@{aB!x}; }",
            "@media (min-width: 10px@{aB b}) { a { b: c } }",
            "a { --x: 10px@{aB b}; }",
            "a { b: 1PX // 2px*3rem\n\t; }",
            "@media (min-width: 100PX // 2px\n) { a { b: c } }",
            "a { b: 1PX // url(\n\t2px); }",
            "a { b: 10PX-a; }",
            "@v: 1E5PX;",
            "@v : 10PX;",
        ];
        let fail = vec![
            reject_warnings(
                "a { b: 1px // 2px\n\t3px; }",
                Some("a { b: 1PX // 2px\n\t3PX; }"),
                vec![
                    (
                        "Expected \"px\" to be \"PX\" (@stylistic/less/unit-case)".to_string(),
                        (1, 9, 1, 11),
                    ),
                    (
                        "Expected \"px\" to be \"PX\" (@stylistic/less/unit-case)".to_string(),
                        (2, 3, 2, 5),
                    ),
                ],
            ),
            reject_warnings(
                "a { b: f(1px // c) calc(\n\t2px); }",
                Some("a { b: f(1PX // c) calc(\n\t2PX); }"),
                vec![
                    (
                        "Expected \"px\" to be \"PX\" (@stylistic/less/unit-case)".to_string(),
                        (1, 11, 1, 13),
                    ),
                    (
                        "Expected \"px\" to be \"PX\" (@stylistic/less/unit-case)".to_string(),
                        (2, 3, 2, 5),
                    ),
                ],
            ),
            reject(
                "@variable: 10px",
                Some("@variable: 10PX"),
                "Expected \"px\" to be \"PX\" (@stylistic/less/unit-case)",
                (1, 14, 1, 16),
            ),
            reject(
                "@variable: 10pX",
                Some("@variable: 10PX"),
                "Expected \"pX\" to be \"PX\" (@stylistic/less/unit-case)",
                (1, 14, 1, 16),
            ),
            reject(
                "@variable: 10Px",
                Some("@variable: 10PX"),
                "Expected \"Px\" to be \"PX\" (@stylistic/less/unit-case)",
                (1, 14, 1, 16),
            ),
            reject_warnings(
                "@variable: 10px /* c */ 20px",
                Some("@variable: 10PX /* c */ 20PX"),
                vec![
                    (
                        "Expected \"px\" to be \"PX\" (@stylistic/less/unit-case)".to_string(),
                        (1, 14, 1, 16),
                    ),
                    (
                        "Expected \"px\" to be \"PX\" (@stylistic/less/unit-case)".to_string(),
                        (1, 27, 1, 29),
                    ),
                ],
            ),
            reject(
                "a { b: @var*2rem; }",
                Some("a { b: @var*2REM; }"),
                "Expected \"rem\" to be \"REM\" (@stylistic/less/unit-case)",
                (1, 14, 1, 17),
            ),
            reject(
                "a { b: 10px\\#fff; }",
                Some("a { b: 10PX\\#fff; }"),
                "Expected \"px\" to be \"PX\" (@stylistic/less/unit-case)",
                (1, 10, 1, 12),
            ),
            reject_warnings(
                "@v: 1e5px;",
                Some("@v: 1E5PX;"),
                vec![
                    (
                        "Expected \"e\" to be \"E\" (@stylistic/less/unit-case)".to_string(),
                        (1, 6, 1, 7),
                    ),
                    (
                        "Expected \"px\" to be \"PX\" (@stylistic/less/unit-case)".to_string(),
                        (1, 8, 1, 10),
                    ),
                ],
            ),
            reject(
                "@v : 10px;",
                Some("@v : 10PX;"),
                "Expected \"px\" to be \"PX\" (@stylistic/less/unit-case)",
                (1, 8, 1, 10),
            ),
            reject(
                "@v:10Aß 1px;",
                Some("@v:10Aß 1PX;"),
                "Expected \"px\" to be \"PX\" (@stylistic/less/unit-case)",
                (1, 10, 1, 12),
            ),
            reject(
                "@v:10PX 1px;",
                Some("@v:10PX 1PX;"),
                "Expected \"px\" to be \"PX\" (@stylistic/less/unit-case)",
                (1, 10, 1, 12),
            ),
            reject_warnings(
                "@v:10px 1px;",
                Some("@v:10PX 1PX;"),
                vec![
                    (
                        "Expected \"px\" to be \"PX\" (@stylistic/less/unit-case)".to_string(),
                        (1, 6, 1, 8),
                    ),
                    (
                        "Expected \"px\" to be \"PX\" (@stylistic/less/unit-case)".to_string(),
                        (1, 10, 1, 12),
                    ),
                ],
            ),
            reject(
                "@v:url(10px) 1px;",
                Some("@v:url(10px) 1PX;"),
                "Expected \"px\" to be \"PX\" (@stylistic/less/unit-case)",
                (1, 15, 1, 17),
            ),
            reject(
                "@v: 1e5;",
                Some("@v: 1E5;"),
                "Expected \"e\" to be \"E\" (@stylistic/less/unit-case)",
                (1, 6, 1, 7),
            ),
            reject_warnings(
                "a { b: 10px-a 2rem; }",
                Some("a { b: 10PX-a 2REM; }"),
                vec![
                    (
                        "Expected \"px\" to be \"PX\" (@stylistic/less/unit-case)".to_string(),
                        (1, 10, 1, 12),
                    ),
                    (
                        "Expected \"rem\" to be \"REM\" (@stylistic/less/unit-case)".to_string(),
                        (1, 16, 1, 19),
                    ),
                ],
            ),
        ];
        Tester::new("@stylistic/less/unit-case", json!(["upper"]), pass, fail)
            .with_custom_syntax("postcss-less")
            .with_fix(true)
            .test();
    }
    #[test]
    fn stylelint_less_lower_leading_colon_value() {
        let fail = vec![
            reject_start(
                "@v: : 10PX;",
                Some("@v: : 10px;"),
                "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)",
                (1, 9),
            ),
            reject_starts(
                "@v: : 10PX /* c */ 2PX;",
                Some("@v: : 10px /* c */ 2px;"),
                vec![
                    (
                        "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)",
                        (1, 9),
                    ),
                    (
                        "Expected \"PX\" to be \"px\" (@stylistic/less/unit-case)",
                        (1, 21),
                    ),
                ],
            ),
        ];
        Tester::new("@stylistic/less/unit-case", json!(["lower"]), [], fail)
            .with_custom_syntax("postcss-less")
            .with_fix(true)
            .test();
    }
}
