//! `@stylistic/value-list-comma-newline-after` - require or reject whitespace after value list commas.
//!
//! This module also holds the shared value-list comma and value-slash engines used by the
//! stylistic comma/slash rule modules. The scanner mirrors the Stylelint helpers closely
//! enough for declaration strings: it tracks comments (including SCSS/Less `//` comments and
//! their form-feed behavior), strings, escapes and bare `url()` address tokens, so scans and
//! fix guards see the same delimiters and whitespace runs that Stylelint does.
//!
//! The comma engine skips function arguments, reports commas in the property prefix without
//! fixing them, and guards edits against moving code into inline comments, changing the
//! tokenizer's reading of `url()` parentheses, escaping a character behind a backslash, or
//! leaving a square bracket/brace group open in parentheses the tokenizer reads as one token.
//! The slash engine skips math functions, bare `url()` address tokens, strings, comments,
//! nameless parenthesized groups and Sass division operands (quoted `url()` arguments are
//! still walked), and applies the same fix guards.

use cow_utils::CowUtils;

use oxc_css_parser::Syntax;
use serde_json::Value;

use super::common::{
    Expectation, NodeKind, Tree, Whitespace, line_break, report_charset_warning, span, tree,
};
use crate::{
    context::LintContext,
    diagnostic::Fix,
    rules::CssRule,
    utils::{OptionMatcher, is_scss_variable},
};

type TextReport = (usize, String, Option<(usize, usize, String)>);

/// Byte span of one comment; `inline` distinguishes `//` from `/* ... */`.
#[derive(Debug, Clone, Copy)]
pub(super) struct CommentSpan {
    pub start: usize,
    pub end: usize,
    pub inline: bool,
}

/// Byte span of one CSS escape, plus the terminating whitespace of a hex escape.
#[derive(Debug, Clone, Copy)]
pub(super) struct EscapeSpan {
    pub start: usize,
    pub end: usize,
    pub terminator_len: usize,
    pub terminator_is_newline: bool,
}

/// Spans found by a single pass over a declaration string or value.
pub(super) struct ScanResult {
    pub comments: Vec<CommentSpan>,
    pub strings: Vec<(usize, usize)>,
    pub escapes: Vec<EscapeSpan>,
    pub addresses: Vec<(usize, usize)>,
}

/// CSS tokenizer whitespace (a vertical tab and no-break space are words).
#[must_use]
pub(super) fn is_css_ws(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0c)
}

fn char_len_at(text: &str, i: usize) -> usize {
    text[i..].chars().next().map_or(1, char::len_utf8)
}

/// Whether the character before a name joins it into a longer word (`$url`, `myurl`).
fn joined_name_before(bytes: &[u8], name_start: usize) -> bool {
    let Some(&prev) = name_start.checked_sub(1).and_then(|i| bytes.get(i)) else {
        return false;
    };
    prev.is_ascii_alphanumeric() || matches!(prev, b'_' | b'-' | b'$' | b'#' | b'@' | b'}' | b'\\')
}

/// Whether `url(` starts at `i`, in any ASCII case.
fn names_url(text: &str, i: usize) -> bool {
    let bytes = text.as_bytes();
    i + 3 < bytes.len()
        && bytes[i].eq_ignore_ascii_case(&b'u')
        && bytes[i + 1].eq_ignore_ascii_case(&b'r')
        && bytes[i + 2].eq_ignore_ascii_case(&b'l')
        && bytes[i + 3] == b'('
}

/// Advances past a quoted string, including escaped characters and line continuations.
fn skip_css_string(text: &str, open: usize) -> usize {
    let bytes = text.as_bytes();
    let quote = bytes[open];
    let len = bytes.len();
    let mut i = open + 1;
    while i < len {
        if bytes[i] == b'\\' {
            if i + 1 < len {
                if bytes[i + 1] == b'\r' && i + 2 < len && bytes[i + 2] == b'\n' {
                    i += 3;
                } else {
                    i += 1 + char_len_at(text, i + 1);
                }
            } else {
                i += 1;
            }
            continue;
        }
        if bytes[i] == quote {
            return i + 1;
        }
        i += char_len_at(text, i);
    }
    len
}

/// PostCSS closes a bare `url()` token on the first unescaped `)`, ignoring nested parens.
fn find_first_unescaped_close(text: &str, open: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut i = open + 1;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            if i + 1 < bytes.len() {
                i += 1 + char_len_at(text, i + 1);
            } else {
                i += 1;
            }
            continue;
        }
        if bytes[i] == b')' {
            return Some(i);
        }
        i += char_len_at(text, i);
    }
    None
}

/// Bytes Sass allows in an unquoted `url()` address (escapes/interpolations are skipped).
fn is_sass_url_code_byte(b: u8) -> bool {
    matches!(b, b'!' | b'#' | b'%' | b'&' | b'*'..=b'~') || b >= 0x80
}

fn skip_sass_interpolation(text: &str, open: usize) -> usize {
    let bytes = text.as_bytes();
    let mut depth = 0usize;
    let mut i = open + 1;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => {
                i += 1;
                if i < bytes.len() {
                    i += char_len_at(text, i);
                }
            }
            b'"' | b'\'' => i = skip_css_string(text, i),
            b'{' => {
                depth += 1;
                i += 1;
            }
            b'}' => {
                depth = depth.saturating_sub(1);
                i += 1;
                if depth == 0 {
                    return i;
                }
            }
            _ => i += char_len_at(text, i),
        }
    }
    bytes.len()
}

/// Whether Sass reads the contents of `url()` as an unquoted address rather than code.
fn reads_as_sass_address(text: &str) -> bool {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    while i < len && is_css_ws(bytes[i]) {
        i += 1;
    }
    while i < len {
        let b = bytes[i];
        if b == b')' {
            return true;
        }
        if b == b'\\' {
            i += 1;
            if i < len {
                let mut digits = 0usize;
                while i < len && digits < 6 && bytes[i].is_ascii_hexdigit() {
                    i += 1;
                    digits += 1;
                }
                if digits == 0 {
                    i += char_len_at(text, i);
                } else if i < len && is_css_ws(bytes[i]) {
                    if bytes[i] == b'\r' && i + 1 < len && bytes[i + 1] == b'\n' {
                        i += 2;
                    } else {
                        i += 1;
                    }
                }
            }
            continue;
        }
        if b == b'#' && i + 1 < len && bytes[i + 1] == b'{' {
            i = skip_sass_interpolation(text, i);
            continue;
        }
        if is_css_ws(b) {
            while i < len && is_css_ws(bytes[i]) {
                i += 1;
            }
            return i == len || bytes[i] == b')';
        }
        if is_sass_url_code_byte(b) {
            i += 1;
            continue;
        }
        return false;
    }
    true
}

/// Finds the closing `)` of a Sass bare address, skipping interpolations and escapes.
fn find_sass_bare_address_end(text: &str, open: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut i = open + 1;
    while i < len {
        match bytes[i] {
            b'\\' => {
                i += 1;
                if i < len {
                    i += char_len_at(text, i);
                }
            }
            b'#' if i + 1 < len && bytes[i + 1] == b'{' => i = skip_sass_interpolation(text, i),
            b')' => return Some(i),
            _ => i += char_len_at(text, i),
        }
    }
    None
}

/// Reads one escape at `i`. A backslash before a line break or a comment opener is no escape.
fn read_escape_span(text: &str, i: usize, syntax: Syntax) -> Option<EscapeSpan> {
    let bytes = text.as_bytes();
    let len = bytes.len();
    if i + 1 >= len {
        return None;
    }
    let next = bytes[i + 1];
    if matches!(next, b'\n' | b'\r' | 0x0c) {
        return None;
    }
    if next == b'/' && i + 2 < len && bytes[i + 2] == b'*' {
        return None;
    }
    if syntax == Syntax::Scss && next == b'/' && i + 2 < len && bytes[i + 2] == b'/' {
        return None;
    }
    if next.is_ascii_hexdigit() {
        let mut j = i + 1;
        let mut digits = 0usize;
        while j < len && digits < 6 && bytes[j].is_ascii_hexdigit() {
            j += 1;
            digits += 1;
        }
        let mut terminator_len = 0usize;
        let mut terminator_is_newline = false;
        if j < len && is_css_ws(bytes[j]) {
            if bytes[j] == b'\r' && j + 1 < len && bytes[j + 1] == b'\n' {
                terminator_len = 2;
                terminator_is_newline = true;
                j += 2;
            } else {
                terminator_len = 1;
                terminator_is_newline = bytes[j] == b'\n';
                j += 1;
            }
        }
        return Some(EscapeSpan {
            start: i,
            end: j,
            terminator_len,
            terminator_is_newline,
        });
    }
    Some(EscapeSpan {
        start: i,
        end: i + 1 + char_len_at(text, i + 1),
        terminator_len: 0,
        terminator_is_newline: false,
    })
}

/// Scans code for comments, strings, escapes and bare `url()` address spans.
///
/// SCSS tokenizes bare addresses and closes inline comments on form feeds; Less keeps inline
/// comments and ends them on line breaks. A custom property under SCSS holds raw text, so
/// `//` there is not treated as an inline comment. A CSS/Less `url(` whose name is glued to
/// a preceding word (or written in another case) is read as code for comment scanning, as
/// PostCSS's tokenizer would.
pub(super) fn scan_text(text: &str, syntax: Syntax, custom_prop: bool) -> ScanResult {
    let bytes = text.as_bytes();
    let len = bytes.len();
    // Only SCSS's tokenizer reads bare url tokens and counts their parentheses; Less and Sass
    // keep `//` comments in the value, while plain CSS spells no inline comment at all.
    let tokenizes = syntax == Syntax::Scss;
    let spells_inline = match syntax {
        Syntax::Css => false,
        Syntax::Scss => !custom_prop,
        Syntax::Less | Syntax::Sass => true,
    };
    let ends_on_form_feed = matches!(syntax, Syntax::Scss | Syntax::Sass);
    let mut result = ScanResult {
        comments: Vec::new(),
        strings: Vec::new(),
        escapes: Vec::new(),
        addresses: Vec::new(),
    };
    let mut i = 0usize;
    while i < len {
        let b = bytes[i];
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            let end = text[i + 2..].find("*/").map_or(len, |rel| i + 2 + rel + 2);
            result.comments.push(CommentSpan {
                start: i,
                end,
                inline: false,
            });
            i = end;
            continue;
        }
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'/' && spells_inline {
            let mut j = i + 2;
            while j < len {
                let c = bytes[j];
                if c == b'\n' || c == b'\r' || (ends_on_form_feed && c == 0x0c) {
                    break;
                }
                j += 1;
            }
            result.comments.push(CommentSpan {
                start: i,
                end: j,
                inline: true,
            });
            i = j;
            continue;
        }
        if b == b'"' || b == b'\'' {
            let end = skip_css_string(text, i);
            result.strings.push((i, end));
            i = end;
            continue;
        }
        if b == b'\\' {
            if let Some(esc) = read_escape_span(text, i, syntax) {
                result.escapes.push(esc);
                i = esc.end;
            } else {
                i += 1;
            }
            continue;
        }
        // A bare `url(` token is skipped as a unit so `//` or a quote inside an address is not
        // mistaken for a comment or string. SCSS distinguishes a valid Sass address (skipped)
        // from Sass code inside `url()` (scanned normally); CSS/Less skip only the lower-case
        // standalone url token PostCSS treats as an opaque address.
        if names_url(text, i) && !joined_name_before(bytes, i) {
            let open = i + 3;
            let after = open + 1;
            let first = bytes.get(after).copied();
            let first_ws = first.is_some_and(is_css_ws);
            let first_quote = matches!(first, Some(b'"' | b'\''));
            if !first_quote {
                if tokenizes {
                    if reads_as_sass_address(&text[after..])
                        && let Some(close) = find_sass_bare_address_end(text, open)
                    {
                        result.addresses.push((open, close + 1));
                        i = close + 1;
                        continue;
                    }
                } else {
                    let exact_lower = &text[i..i + 3] == "url";
                    let prev_joins = i > 0
                        && !matches!(
                            bytes[i - 1],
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
                                | b'@'
                                | b'['
                                | b']'
                                | b'{'
                                | b'}'
                                | b'\\'
                        );
                    // PostCSS reads comments inside `url(` as code when whitespace follows
                    // the `(`, the name is not exactly `url`, or a preceding word character
                    // is glued to the name (e.g. `1/url(`).
                    let code_reading = first_ws || !exact_lower || prev_joins;
                    if !code_reading && let Some(close) = find_first_unescaped_close(text, open) {
                        result.addresses.push((open, close + 1));
                        i = close + 1;
                        continue;
                    }
                }
            }
        }
        i += char_len_at(text, i);
    }
    result
}

/// Replaces every span with `fill` bytes, preserving byte offsets and total length.
pub(super) fn blank_spans(text: &str, spans: &[(usize, usize)], fill: u8) -> String {
    if spans.is_empty() {
        return text.to_owned();
    }
    let mut bytes = text.as_bytes().to_vec();
    let len = bytes.len();
    let mut spans_sorted: Vec<(usize, usize)> = spans.to_vec();
    spans_sorted.sort_by_key(|&(start, _)| start);
    for (start, end) in spans_sorted {
        let s = start.min(len);
        let e = end.min(len);
        if s < e {
            bytes[s..e].fill(fill);
        }
    }
    String::from_utf8(bytes).unwrap_or_else(|_| text.to_owned())
}

// ---- declaration metadata and shared rule helpers ----

/// Declaration text and offsets needed by the comma and slash checks.
pub(super) struct DeclMeta<'a> {
    pub start: usize,
    pub text: &'a str,
    pub value_start_rel: usize,
    pub prop: &'a str,
    pub is_custom: bool,
}

/// Stylelint's standard-declaration/property filter (no variables, interpolation or Less merges).
fn is_standard_property(prop: &str, syntax: Syntax) -> bool {
    if is_scss_variable(prop) || crate::utils::has_interpolation(prop) {
        return false;
    }
    if syntax == Syntax::Less
        && (prop.starts_with('@') || prop.ends_with('+') || prop.ends_with("+_") || prop == "&")
    {
        return false;
    }
    true
}

/// Builds the declaration string Stylelint checks: property through value and important flag,
/// with trailing whitespace before a semicolon included as PostCSS prints it.
pub(super) fn decl_meta<'a>(tree: &Tree<'a>, id: usize, syntax: Syntax) -> Option<DeclMeta<'a>> {
    let node = tree.nodes.get(id)?;
    let NodeKind::Declaration {
        prop, value_span, ..
    } = node.kind
    else {
        return None;
    };
    if !is_standard_property(prop, syntax) {
        return None;
    }
    if syntax == Syntax::Scss
        && let Some(parent) = tree.parent(id)
        && let NodeKind::Rule { selector, .. } = tree.nodes[parent].kind
        && selector.ends_with(':')
        && !selector.starts_with("--")
    {
        return None;
    }
    let source = tree.source;
    let start = node.start as usize;
    let end_abs = if node.has_semicolon {
        (node.range.end as usize).saturating_sub(1)
    } else {
        node.end as usize
    }
    .min(source.len());
    if start > end_abs {
        return None;
    }
    let text = &source[start..end_abs];
    let value_start_abs = (value_span.start as usize).clamp(start, end_abs);
    // Offset of the value inside the declaration string is declarationValueIndex in
    // Stylelint; commas before it belong to the property name and stay unfixed.
    let value_start_rel = value_start_abs - start;
    let is_custom = crate::utils::is_custom_property(prop);
    Some(DeclMeta {
        start,
        text,
        value_start_rel,
        prop,
        is_custom,
    })
}

/// Stylelint's standard-value filter plus Less `@` variables and SCSS module reads.
pub(super) fn is_standard_value(value: &str, syntax: Syntax) -> bool {
    let mut normalized = value;
    if let Some(first) = normalized.chars().next()
        && matches!(first, '-' | '+' | '*' | '/')
    {
        normalized = &normalized[1..];
    }
    if normalized.starts_with('$') || crate::utils::has_interpolation(normalized) {
        return false;
    }
    if value.contains("__MSG_") && value.ends_with("__") {
        return false;
    }
    if syntax == Syntax::Less && normalized.starts_with('@') {
        return false;
    }
    if syntax == Syntax::Scss {
        if normalized.contains(".$") {
            return false;
        }
        let bytes = normalized.as_bytes();
        for (i, &b) in bytes.iter().enumerate() {
            if b == b'.' {
                let mut j = i + 1;
                while j < bytes.len()
                    && (bytes[j].is_ascii_alphanumeric() || matches!(bytes[j], b'_' | b'-'))
                {
                    j += 1;
                }
                if j > i + 1 && bytes.get(j) == Some(&b'(') {
                    return false;
                }
            }
        }
    }
    true
}

/// Parses the primary whitespace option, accepting only the choices the rule allows.
pub(super) fn expectation_from_primary(
    primary: &str,
    allow_never: bool,
    newline: bool,
) -> Option<Expectation> {
    match primary {
        "always" => Some(Expectation::Always),
        "always-multi-line" if newline => Some(Expectation::AlwaysMultiLine),
        "never-multi-line" if newline => Some(Expectation::NeverMultiLine),
        "never" if allow_never => Some(Expectation::Never),
        "always-single-line" if allow_never => Some(Expectation::AlwaysSingleLine),
        "never-single-line" if allow_never => Some(Expectation::NeverSingleLine),
        _ => None,
    }
}

/// Parses `ignoreFunctions` and `ignoreProperties` secondary options.
pub(super) fn parse_ignore_secondary(
    secondary: Option<&Value>,
) -> Option<(Vec<OptionMatcher>, Vec<OptionMatcher>)> {
    let mut ignore_functions = Vec::new();
    let mut ignore_properties = Vec::new();
    if let Some(sec) = secondary {
        let obj = sec.as_object()?;
        if !obj.is_empty() {
            for key in obj.keys() {
                if key != "ignoreFunctions" && key != "ignoreProperties" {
                    return None;
                }
            }
            ignore_functions = crate::utils::parse_option_matchers(Some(obj), "ignoreFunctions");
            ignore_properties = crate::utils::parse_option_matchers(Some(obj), "ignoreProperties");
        }
    }
    Some((ignore_functions, ignore_properties))
}

fn matches_any(matchers: &[OptionMatcher], text: &str) -> bool {
    matchers.iter().any(|m| m.is_match(text))
}

/// Masks escapes with `x` bytes. Search copies mask hex terminators too; run copies keep
/// them because the terminating whitespace closes the escape when runs are rewritten.
fn mask_escapes(text: &str, spans: &[EscapeSpan], keep_terminators: bool) -> String {
    if spans.is_empty() {
        return text.to_owned();
    }
    let mut bytes = text.as_bytes().to_vec();
    let len = bytes.len();
    for span in spans {
        let end = span.end.min(len);
        let start = span.start.min(end);
        let kept = if keep_terminators || span.terminator_is_newline {
            span.terminator_len
        } else {
            0
        };
        let mask_end = end.saturating_sub(kept);
        if start < mask_end {
            bytes[start..mask_end].fill(b'x');
        }
    }
    String::from_utf8(bytes).unwrap_or_else(|_| text.to_owned())
}

fn css_ws_run_before(bytes: &[u8], index: usize) -> usize {
    let mut i = index.min(bytes.len());
    let end = i;
    while i > 0 && is_css_ws(bytes[i - 1]) {
        i -= 1;
    }
    end.saturating_sub(i)
}

/// Whether the trimmed text ends inside a `//` comment, as Stylelint's guard checks.
fn ends_inside_inline_comment(text: &str, syntax: Syntax, custom_prop: bool) -> bool {
    if syntax == Syntax::Css || (syntax == Syntax::Scss && custom_prop) {
        return false;
    }
    let trimmed = text.trim_end_matches([' ', '\t', '\n', '\r', '\x0c']);
    if trimmed.is_empty() {
        return false;
    }
    let scan = scan_text(trimmed, syntax, custom_prop);
    scan.comments
        .iter()
        .any(|c| c.inline && c.end == trimmed.len())
}

/// A fix is refused if it moves the following character from code into an inline comment.
fn moves_end_into_inline_comment(
    text: &str,
    start: usize,
    end: usize,
    written: &str,
    syntax: Syntax,
    custom_prop: bool,
) -> bool {
    if syntax == Syntax::Css || (syntax == Syntax::Scss && custom_prop) {
        return false;
    }
    let len = text.len();
    let start = start.min(len);
    let end = end.min(len);
    let char_at_end = text
        .get(end..)
        .and_then(|s| s.chars().next())
        .map_or_else(String::new, |c| c.to_string());
    let standing = format!("{}{}", &text[..end], char_at_end);
    let fixed = format!("{}{}{}", &text[..start], written, char_at_end);
    !ends_inside_inline_comment(&standing, syntax, custom_prop)
        && ends_inside_inline_comment(&fixed, syntax, custom_prop)
}

/// A write behind an odd run of backslashes must not change the escaped character.
fn edit_keeps_escaped_character(text: &str, start: usize, end: usize, written: &str) -> bool {
    let bytes = text.as_bytes();
    let start = start.min(bytes.len());
    let end = end.min(bytes.len()).max(start);
    let mut backslashes = 0usize;
    let mut i = start;
    while i > 0 && bytes[i - 1] == b'\\' {
        backslashes += 1;
        i -= 1;
    }
    if backslashes.is_multiple_of(2) {
        return true;
    }
    let before_char = text[start..].chars().next();
    let mut after = String::with_capacity(written.len() + text.len().saturating_sub(end));
    after.push_str(written);
    after.push_str(&text[end..]);
    before_char == after.chars().next()
}

// ---- slash rule engine ----

/// Math functions divide inside their arguments and are not separator-solidus sites.
fn is_math_function_name(name: &str) -> bool {
    let lower = name.cow_to_ascii_lowercase();
    let stripped = if let Some(rest) = lower.strip_prefix('-') {
        if let Some(pos) = rest.find('-') {
            &rest[pos + 1..]
        } else {
            lower.as_ref()
        }
    } else {
        lower.as_ref()
    };
    matches!(
        stripped,
        "abs"
            | "acos"
            | "asin"
            | "atan"
            | "atan2"
            | "calc"
            | "clamp"
            | "cos"
            | "exp"
            | "hypot"
            | "log"
            | "max"
            | "min"
            | "mod"
            | "pow"
            | "rem"
            | "round"
            | "sign"
            | "sin"
            | "sqrt"
            | "tan"
    )
}

fn string_span_at(scan: &ScanResult, index: usize) -> Option<usize> {
    scan.strings
        .iter()
        .find(|&&(start, _)| start == index)
        .map(|&(_, end)| end)
}

fn escape_span_at(scan: &ScanResult, index: usize) -> Option<usize> {
    scan.escapes
        .iter()
        .find(|span| span.start == index)
        .map(|span| span.end)
}

/// Finds the balancing `)`, skipping strings and escapes.
fn find_matching_close_paren(
    text: &str,
    scan: &ScanResult,
    open: usize,
    level_end: usize,
) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut depth = 0usize;
    let mut i = open;
    while i < level_end {
        if let Some(end) = string_span_at(scan, i) {
            i = end.min(level_end);
            continue;
        }
        if let Some(end) = escape_span_at(scan, i) {
            i = end.min(level_end);
            continue;
        }
        match bytes[i] {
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

fn name_before_parenthesis(
    text: &str,
    bytes: &[u8],
    open: usize,
    level_start: usize,
) -> (usize, String) {
    let mut j = open;
    while j > level_start {
        let b = bytes[j - 1];
        if b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b'$' | b'#' | b'@' | b'%')
        {
            j -= 1;
        } else {
            break;
        }
    }
    (j, text[j..open].to_owned())
}

/// Whether the token before a slash is a Sass operand (variable, group, or non-plain call).
fn scss_left_is_operand(text: &str, parse_bytes: &[u8], slash: usize, level_start: usize) -> bool {
    let mut i = slash;
    while i > level_start && parse_bytes[i - 1].is_ascii_whitespace() {
        i -= 1;
    }
    if i == level_start {
        return false;
    }
    if parse_bytes[i - 1] == b')' {
        let mut depth = 0usize;
        let mut j = i;
        while j > level_start {
            j -= 1;
            if parse_bytes[j] == b')' {
                depth += 1;
            } else if parse_bytes[j] == b'(' {
                depth -= 1;
                if depth == 0 {
                    let (_, name) = name_before_parenthesis(text, parse_bytes, j, level_start);
                    if name.is_empty() {
                        return true;
                    }
                    let lower = name.cow_to_ascii_lowercase();
                    return lower != "var" && lower != "env" && lower != "url";
                }
            }
        }
        return false;
    }
    let mut start = i;
    while start > level_start {
        let b = parse_bytes[start - 1];
        if b.is_ascii_whitespace()
            || matches!(
                b,
                b',' | b';' | b'(' | b')' | b'[' | b']' | b'{' | b'}' | b':' | b'"' | b'\''
            )
        {
            break;
        }
        start -= 1;
    }
    let token = text[start..i].trim_start_matches(['+', '-']);
    is_scss_variable(token)
}

/// Whether the token after a slash is a Sass operand; `var()`/`env()` are plain CSS.
fn scss_right_is_operand(text: &str, parse_bytes: &[u8], slash: usize, level_end: usize) -> bool {
    let mut i = slash + 1;
    while i < level_end && parse_bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    if i >= level_end {
        return false;
    }
    let b = parse_bytes[i];
    if b == b'(' || b == b'$' {
        return true;
    }
    if (b == b'-' || b == b'+') && i + 1 < level_end && parse_bytes[i + 1] == b'$' {
        return true;
    }
    let is_name = b.is_ascii_alphabetic() || matches!(b, b'_' | b'-' | b'.' | b'#') || b >= 0x80;
    if is_name {
        let mut j = i;
        while j < level_end {
            let c = parse_bytes[j];
            if c.is_ascii_alphanumeric()
                || matches!(c, b'_' | b'-' | b'.' | b'#' | b'@' | b'%')
                || c >= 0x80
            {
                j += 1;
            } else {
                break;
            }
        }
        if j < level_end && parse_bytes[j] == b'(' {
            let name = text[i..j].cow_to_ascii_lowercase();
            return name != "var" && name != "env";
        }
    }
    false
}

/// Sass decides division by operands, not whitespace, so a slash beside one is skipped.
fn scss_slash_is_operator(
    text: &str,
    parse_bytes: &[u8],
    slash: usize,
    level_start: usize,
    level_end: usize,
) -> bool {
    scss_left_is_operand(text, parse_bytes, slash, level_start)
        || scss_right_is_operand(text, parse_bytes, slash, level_end)
}

/// Walks value nodes, collecting separator slashes while skipping math/ignored/url calls,
/// string arguments of quoted `url()` calls, and nameless parenthesized groups.
#[allow(clippy::too_many_arguments)]
fn collect_slashes(
    text: &str,
    parse_text: &str,
    scan: &ScanResult,
    syntax: Syntax,
    ignore_functions: &[OptionMatcher],
    level_start: usize,
    level_end: usize,
    out: &mut Vec<usize>,
) {
    let bytes = parse_text.as_bytes();
    let mut i = level_start;
    while i < level_end {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if let Some(end) = string_span_at(scan, i) {
            i = end.min(level_end);
            continue;
        }
        if let Some(end) = escape_span_at(scan, i) {
            i = end.min(level_end);
            continue;
        }
        if b == b'/' {
            // postcss-value-parser returns two dividers for `//`; neither is a separator solidus.
            let paired = (i > level_start && bytes[i - 1] == b'/')
                || (i + 1 < level_end && bytes[i + 1] == b'/');
            if !paired
                && !(syntax == Syntax::Scss
                    && scss_slash_is_operator(text, bytes, i, level_start, level_end))
            {
                out.push(i);
            }
            i += 1;
            continue;
        }
        if b == b'(' {
            if let Some(close) = find_matching_close_paren(parse_text, scan, i, level_end) {
                i = close + 1;
            } else {
                break;
            }
            continue;
        }
        if matches!(b, b')' | b',' | b':' | b';' | b'[' | b']' | b'{' | b'}') {
            i += 1;
            continue;
        }
        let word_start = i;
        let mut j = i;
        while j < level_end {
            let c = bytes[j];
            if c.is_ascii_whitespace()
                || matches!(
                    c,
                    b',' | b'/'
                        | b':'
                        | b'('
                        | b')'
                        | b';'
                        | b'['
                        | b']'
                        | b'{'
                        | b'}'
                        | b'"'
                        | b'\''
                )
            {
                break;
            }
            if string_span_at(scan, j).is_some() {
                break;
            }
            if let Some(end) = escape_span_at(scan, j) {
                j = end.min(level_end);
                continue;
            }
            j += 1;
        }
        let word = &parse_text[word_start..j];
        if j < level_end && bytes[j] == b'(' {
            let open = j;
            let close = find_matching_close_paren(parse_text, scan, open, level_end);
            let name_lower = word.cow_to_ascii_lowercase();
            let is_ignored =
                matches_any(ignore_functions, word) || matches_any(ignore_functions, &name_lower);
            // Math functions divide inside their arguments; ignored and interpolated calls are
            // skipped whole, without descending into nested calls.
            if is_math_function_name(word)
                || is_ignored
                || word.starts_with("#{")
                || word.starts_with("${")
                || word.starts_with('`')
            {
                i = close.map_or(level_end, |c| c + 1);
                continue;
            }
            // A quoted address is a call whose following arguments are still walked; a bare
            // address is one opaque token, so skip its whole parentheses.
            if name_lower == "url" {
                let after = open + 1;
                let first = bytes.get(after).copied();
                let quoted = matches!(first, Some(b'"' | b'\''));
                if quoted {
                    let inner_end = close.unwrap_or(level_end);
                    collect_slashes(
                        text,
                        parse_text,
                        scan,
                        syntax,
                        ignore_functions,
                        after,
                        inner_end,
                        out,
                    );
                    i = close.map_or(level_end, |c| c + 1);
                    continue;
                }
                i = close.map_or(level_end, |c| c + 1);
                continue;
            }
            if let Some(close) = close {
                collect_slashes(
                    text,
                    parse_text,
                    scan,
                    syntax,
                    ignore_functions,
                    open + 1,
                    close,
                    out,
                );
                i = close + 1;
                continue;
            }
            i = open + 1;
            continue;
        }
        i = if j > word_start { j } else { i + 1 };
    }
}

/// Finds separator slashes in a declaration value using the syntax's comment reading.
fn find_separator_slashes(
    value_text: &str,
    syntax: Syntax,
    custom_prop: bool,
    ignore_functions: &[OptionMatcher],
) -> Vec<usize> {
    let scan = scan_text(value_text, syntax, custom_prop);
    let comment_spans: Vec<(usize, usize)> =
        scan.comments.iter().map(|c| (c.start, c.end)).collect();
    let parse_text = blank_spans(value_text, &comment_spans, b' ');
    let mut out = Vec::new();
    collect_slashes(
        value_text,
        &parse_text,
        &scan,
        syntax,
        ignore_functions,
        0,
        value_text.len(),
        &mut out,
    );
    out
}

/// Refuses a write before `url` that switches whether the tokenizer reads its parentheses as
/// an address token and the remaining text holds a quote/comment with a closing paren.
fn rereads_url_address_guard(
    text: &str,
    start: usize,
    end: usize,
    written: &str,
    tokenizes: bool,
) -> bool {
    let len = text.len();
    let start = start.min(len);
    let end = end.min(len);
    let suffix = &text[end..];
    if !suffix.starts_with("url") {
        return false;
    }
    let joining = |prefix: &str| -> bool {
        let Some(last) = prefix.chars().next_back() else {
            return false;
        };
        let mut ends = matches!(
            last,
            ' ' | '\t'
                | '\n'
                | '\r'
                | '\x0c'
                | '"'
                | '\''
                | '('
                | ')'
                | ':'
                | ';'
                | '['
                | ']'
                | '{'
                | '}'
                | '@'
                | '\\'
        );
        if tokenizes && last == ',' {
            ends = true;
        }
        !ends
    };
    let standing_joins = joining(&text[..end]);
    let edited_prefix = format!("{}{}", &text[..start], written);
    let edited_joins = joining(&edited_prefix);
    if standing_joins == edited_joins {
        return false;
    }
    let risky = suffix.contains('"') || suffix.contains('\'') || suffix.contains("/*");
    risky && suffix.contains(')')
}

/// Which side of the solidus a slash rule measures.
#[derive(Debug, Clone, Copy)]
pub(super) enum SlashSide {
    Before,
    After,
}

/// Stylelint-stylistic warning text for a slash expectation and side.
pub(super) fn slash_message(
    side: SlashSide,
    whitespace: Whitespace,
    expectation: Expectation,
) -> String {
    let where_ = match side {
        SlashSide::Before => "before",
        SlashSide::After => "after",
    };
    match whitespace {
        Whitespace::Space => {
            let (verb, suffix) = match expectation {
                Expectation::Always => ("Expected", ""),
                Expectation::Never => ("Unexpected", ""),
                Expectation::AlwaysSingleLine => ("Expected", " in a single-line declaration"),
                Expectation::NeverSingleLine => ("Unexpected", " in a single-line declaration"),
                _ => ("Expected", ""),
            };
            let what = if matches!(
                expectation,
                Expectation::Always | Expectation::AlwaysSingleLine
            ) {
                "single space"
            } else {
                "whitespace"
            };
            format!("{verb} {what} {where_} \"/\"{suffix}")
        }
        Whitespace::Newline => {
            let (verb, suffix) = match expectation {
                Expectation::Always => ("Expected", ""),
                Expectation::AlwaysMultiLine => ("Expected", " in a multi-line declaration"),
                Expectation::NeverMultiLine => ("Unexpected", " in a multi-line declaration"),
                _ => ("Expected", ""),
            };
            let what = if matches!(
                expectation,
                Expectation::Always | Expectation::AlwaysMultiLine
            ) {
                "newline"
            } else {
                "whitespace"
            };
            format!("{verb} {what} {where_} \"/\"{suffix}")
        }
    }
}

/// Runs one of the four value-slash spacing rules over standard declarations.
#[allow(clippy::too_many_arguments)]
pub(super) fn run_slash_rule(
    ctx: &mut LintContext<'_>,
    rule_name: &'static str,
    expectation: Expectation,
    side: SlashSide,
    whitespace: Whitespace,
    ignore_functions: &[OptionMatcher],
    ignore_properties: &[OptionMatcher],
) {
    let tree = tree(ctx);
    let source = tree.source;
    let line_break = line_break(ctx, source);
    for id in 1..tree.nodes.len() {
        let Some(meta) = decl_meta(&tree, id, ctx.syntax) else {
            continue;
        };
        if matches_any(ignore_properties, meta.prop) {
            continue;
        }
        let text = meta.text;
        let value_start = meta.value_start_rel;
        if value_start >= text.len() {
            continue;
        }
        let value_text = &text[value_start..];
        let value_trimmed = value_text.trim_end_matches([' ', '\t', '\n', '\r', '\x0c']);
        if !is_standard_value(value_trimmed, ctx.syntax) {
            continue;
        }
        let slashes =
            find_separator_slashes(value_text, ctx.syntax, meta.is_custom, ignore_functions);
        if slashes.is_empty() {
            continue;
        }
        let scan = scan_text(value_text, ctx.syntax, meta.is_custom);
        let shifted_escapes: Vec<EscapeSpan> = scan
            .escapes
            .iter()
            .map(|e| EscapeSpan {
                start: e.start + value_start,
                end: e.end + value_start,
                terminator_len: e.terminator_len,
                terminator_is_newline: e.terminator_is_newline,
            })
            .collect();
        let run_text = mask_escapes(text, &shifted_escapes, true);
        let written: &str = match (expectation.is_always(), whitespace) {
            (false, _) => "",
            (true, Whitespace::Space) => " ",
            (true, Whitespace::Newline) => line_break,
        };
        let mut reports: Vec<TextReport> = Vec::new();
        let run_bytes = run_text.as_bytes();
        for slash_idx in slashes {
            // For newline-after, a // comment behind the slash already ends in a line break,
            // and a block comment behind the slash is checked after its closing `*/`.
            let check_idx_rel =
                if matches!(side, SlashSide::After) && matches!(whitespace, Whitespace::Newline) {
                    let behind = &value_text[slash_idx + 1..];
                    let b = behind.as_bytes();
                    let mut k = 0usize;
                    while k < b.len() && matches!(b[k], b' ' | b'\t') {
                        k += 1;
                    }
                    if behind[k..].starts_with("//") {
                        None
                    } else if behind[k..].starts_with("/*") {
                        value_text[slash_idx + 1 + k + 2..]
                            .find("*/")
                            .map(|rel| slash_idx + 1 + k + 2 + rel + 1)
                    } else {
                        Some(slash_idx)
                    }
                } else {
                    Some(slash_idx)
                };
            let Some(check_idx_rel) = check_idx_rel else {
                continue;
            };
            let check_index = value_start + check_idx_rel;
            let violates = match side {
                SlashSide::Before => {
                    let allow_indent = matches!(whitespace, Whitespace::Newline);
                    super::common::whitespace_before_violates(
                        whitespace,
                        expectation,
                        &run_text,
                        check_index,
                        Some(text),
                        false,
                        allow_indent,
                        None,
                    )
                }
                SlashSide::After => super::common::whitespace_after_violates(
                    whitespace,
                    expectation,
                    &run_text,
                    check_index,
                    Some(text),
                    matches!(whitespace, Whitespace::Newline),
                ),
            };
            if !violates {
                continue;
            }
            let message = slash_message(side, whitespace, expectation);
            let slash_abs = value_start + slash_idx;
            let edit: Option<(usize, usize, String)> = match side {
                SlashSide::Before => {
                    let run_len = css_ws_run_before(run_bytes, check_index);
                    let start = check_index.saturating_sub(run_len);
                    if expectation.is_always() {
                        Some((start, check_index, written.to_owned()))
                    } else {
                        Some((start, check_index, String::new()))
                    }
                }
                SlashSide::After => {
                    // A newline write is inserted before the existing run so that run becomes
                    // the next line's indentation; space writes replace the run as Stylelint does.
                    if matches!(whitespace, Whitespace::Newline) && expectation.is_always() {
                        Some((check_index + 1, check_index + 1, written.to_owned()))
                    } else {
                        let start = (check_index + 1).min(run_bytes.len());
                        let mut j = start;
                        while j < run_bytes.len() && is_css_ws(run_bytes[j]) {
                            j += 1;
                        }
                        if expectation.is_always() {
                            Some((start, j, " ".to_owned()))
                        } else {
                            Some((start, j, String::new()))
                        }
                    }
                }
            };
            // Fix guards mirror stylelint-stylistic: never change the character behind a
            // backslash, never move text into a `//` comment, and never switch how PostCSS
            // reads `url()` parentheses into a quoted/comment-bearing token.
            let fix = edit.and_then(|(start, end, replacement)| {
                let allowed = edit_keeps_escaped_character(text, start, end, &replacement)
                    && !moves_end_into_inline_comment(
                        text,
                        start,
                        end,
                        &replacement,
                        ctx.syntax,
                        meta.is_custom,
                    )
                    && !rereads_url_address_guard(
                        text,
                        start,
                        end,
                        &replacement,
                        ctx.syntax == Syntax::Scss,
                    );
                allowed.then_some((start, end, replacement))
            });
            reports.push((slash_abs, message, fix));
        }
        for (slash_abs, message, fix) in reports {
            let report_start = meta.start + slash_abs;
            let report_span = span(
                report_start,
                (report_start + 1).min(source.len().max(report_start)),
            );
            match fix {
                Some((start, end, replacement)) => ctx.report_with_fix(
                    rule_name,
                    report_span,
                    message,
                    Fix::single(span(meta.start + start, meta.start + end), replacement),
                ),
                None => ctx.report(rule_name, report_span, message),
            }
        }
    }
}

// ---- value-list comma rules engine ----

/// Which of the four value-list comma rules is running.
#[derive(Debug, Clone, Copy)]
pub(super) enum CommaMode {
    SpaceAfter,
    SpaceBefore,
    NewlineAfter,
    NewlineBefore,
}

/// Stylelint-stylistic warning text for a comma expectation and side.
fn comma_message(mode: CommaMode, expectation: Expectation) -> String {
    let side = match mode {
        CommaMode::SpaceAfter | CommaMode::NewlineAfter => "after",
        CommaMode::SpaceBefore | CommaMode::NewlineBefore => "before",
    };
    match mode {
        CommaMode::SpaceAfter | CommaMode::SpaceBefore => {
            let (verb, suffix) = match expectation {
                Expectation::Always => ("Expected", ""),
                Expectation::Never => ("Unexpected", ""),
                Expectation::AlwaysSingleLine => ("Expected", " in a single-line list"),
                Expectation::NeverSingleLine => ("Unexpected", " in a single-line list"),
                _ => ("Expected", ""),
            };
            let what = if matches!(
                expectation,
                Expectation::Always | Expectation::AlwaysSingleLine
            ) {
                "single space"
            } else {
                "whitespace"
            };
            format!("{verb} {what} {side} \",\"{suffix}")
        }
        CommaMode::NewlineAfter | CommaMode::NewlineBefore => {
            let (verb, suffix) = match expectation {
                Expectation::Always => ("Expected", ""),
                Expectation::AlwaysMultiLine => ("Expected", " in a multi-line list"),
                Expectation::NeverMultiLine => ("Unexpected", " in a multi-line list"),
                _ => ("Expected", ""),
            };
            let what = if matches!(
                expectation,
                Expectation::Always | Expectation::AlwaysMultiLine
            ) {
                "newline"
            } else {
                "whitespace"
            };
            format!("{verb} {what} {side} \",\"{suffix}")
        }
    }
}

/// Builds a same-length copy for finding commas: comments blanked, strings/escapes masked,
/// and bare address token contents masked so `url(x(y),c` exposes the comma after the token.
fn build_search_copy(text: &str, scan: &ScanResult) -> String {
    let mut bytes = text.as_bytes().to_vec();
    let len = bytes.len();
    for c in &scan.comments {
        let s = c.start.min(len);
        let e = c.end.min(len);
        if s < e {
            bytes[s..e].fill(b' ');
        }
    }
    for &(start, end) in &scan.strings {
        let s = start.min(len);
        let e = end.min(len);
        if s < e {
            bytes[s..e].fill(b'?');
        }
    }
    for esc in &scan.escapes {
        let end = esc.end.min(len);
        let start = esc.start.min(end);
        let kept = if esc.terminator_is_newline {
            esc.terminator_len
        } else {
            0
        };
        let mask_end = end.saturating_sub(kept);
        if start < mask_end {
            bytes[start..mask_end].fill(b'x');
        }
    }
    // Bare address contents are masked while keeping the outer parentheses so an unbalanced
    // token such as `url(x(y),c` does not hide the comma after its token.
    for &(start, end) in &scan.addresses {
        let s = start.saturating_add(1).min(len);
        let e = end.saturating_sub(1).min(len);
        if s < e {
            for b in &mut bytes[s..e] {
                if !matches!(*b, b'\n' | b'\r') {
                    *b = b'?';
                }
            }
        }
    }
    String::from_utf8(bytes).unwrap_or_else(|_| text.to_owned())
}

/// Finds the balancing `)` in the masked search copy (strings/comments no longer matter).
fn matching_paren_in_copy(bytes: &[u8], open: usize, end: usize) -> Option<usize> {
    let mut depth = 0usize;
    let mut i = open;
    while i < end {
        match bytes[i] {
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

/// Collects commas outside function arguments. Stylelint skips arguments only behind an ASCII
/// letter before `(`; bare parenthesis groups still expose their commas.
fn collect_commas(bytes: &[u8], start: usize, end: usize, out: &mut Vec<usize>) {
    let mut i = start;
    while i < end {
        match bytes[i] {
            b',' => {
                out.push(i);
                i += 1;
            }
            b'(' => {
                let is_call = i > 0 && bytes[i - 1].is_ascii_alphabetic();
                if let Some(close) = matching_paren_in_copy(bytes, i, end) {
                    if is_call {
                        i = close + 1;
                    } else {
                        collect_commas(bytes, i + 1, close, out);
                        i = close + 1;
                    }
                } else if is_call {
                    break;
                } else {
                    collect_commas(bytes, i + 1, end, out);
                    break;
                }
            }
            _ => i += 1,
        }
    }
}

/// Finds the comma positions of a declaration string.
fn find_value_commas(text: &str, scan: &ScanResult) -> Vec<usize> {
    let copy = build_search_copy(text, scan);
    let bytes = copy.as_bytes();
    let mut out = Vec::new();
    collect_commas(bytes, 0, bytes.len(), &mut out);
    out
}

fn js_whitespace(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c)
}

/// Applies Stylelint's newline-after position rule: skip before `//`, or check after a
/// block comment opening behind optional whitespace.
fn find_newline_after_check_index(text: &str, comma: usize) -> Option<usize> {
    let after = &text[comma + 1..];
    let bytes = after.as_bytes();
    let mut k = 0usize;
    while k < bytes.len() && matches!(bytes[k], b' ' | b'\t') {
        k += 1;
    }
    if after[k..].starts_with("//") {
        return None;
    }
    let mut k = 0usize;
    while k < bytes.len() && js_whitespace(bytes[k]) {
        k += 1;
    }
    if after[k..].starts_with("/*") {
        let rest_start = comma + 1 + k + 2;
        return text[rest_start..]
            .find("*/")
            .map(|rel| rest_start + rel + 1);
    }
    Some(comma)
}

/// Length of horizontal tokenizer whitespace before a break (or bare CR).
fn leading_without_break_len(text: &str) -> usize {
    let bytes = text.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b' ' | b'\t' | 0x0c => i += 1,
            b'\r' if i + 1 >= bytes.len() || bytes[i + 1] != b'\n' => i += 1,
            _ => break,
        }
    }
    i
}

/// Whether text starts with tokenizer whitespace followed by a line break.
fn opens_with_line_break_past_css_whitespace(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b' ' | b'\t' | 0x0c => i += 1,
            b'\r' if i + 1 >= bytes.len() || bytes[i + 1] != b'\n' => i += 1,
            b'\r' if i + 1 < bytes.len() && bytes[i + 1] == b'\n' => return true,
            b'\n' => return true,
            _ => return false,
        }
    }
    false
}

/// Whether PostCSS would read these parentheses as code rather than one opaque token.
fn parses_as_parentheses_code(parentheses: &str) -> bool {
    let bytes = parentheses.as_bytes();
    for j in 1..bytes.len() {
        if matches!(bytes[j], b'\r' | b'\n' | b'"' | b'\'' | b'(' | b'/' | b'\\')
            && bytes[j - 1] != b'\n'
        {
            return true;
        }
    }
    false
}

/// Whether `content` leaves a `[` (or `{` in a custom property) unclosed.
fn leaves_group_open(content: &str, in_custom_property: bool) -> bool {
    let mut closers: Vec<char> = Vec::new();
    for ch in content.chars() {
        if ch == '[' {
            closers.push(']');
        } else if ch == '{' && in_custom_property {
            closers.push('}');
        } else if closers.last().copied() == Some(ch) {
            closers.pop();
        }
    }
    !closers.is_empty()
}

/// Refuses a break that would make opaque parentheses code and leave an inner group open.
fn break_at_rereads_parentheses(text: &str, index: usize, in_custom_property: bool) -> bool {
    let len = text.len();
    if len == 0 {
        return false;
    }
    let upto = index.min(len - 1);
    let Some(open) = text[..=upto].rfind('(') else {
        return false;
    };
    let Some(rel_close) = text[open + 1..].find(')') else {
        return false;
    };
    let close = open + 1 + rel_close;
    if close <= index {
        return false;
    }
    let parentheses = &text[open..=close];
    if parses_as_parentheses_code(parentheses) {
        return false;
    }
    leaves_group_open(&parentheses[1..parentheses.len() - 1], in_custom_property)
}

/// Runs one of the four value-list comma spacing rules over standard declarations.
pub(super) fn run_comma_rule(
    ctx: &mut LintContext<'_>,
    rule_name: &'static str,
    expectation: Expectation,
    mode: CommaMode,
) {
    let tree = tree(ctx);
    let source = tree.source;
    let line_break = line_break(ctx, source);
    let newline_rule = matches!(mode, CommaMode::NewlineAfter | CommaMode::NewlineBefore);
    for id in 1..tree.nodes.len() {
        let Some(meta) = decl_meta(&tree, id, ctx.syntax) else {
            continue;
        };
        let text = meta.text;
        let value_index = meta.value_start_rel;
        let scan = scan_text(text, ctx.syntax, meta.is_custom);
        let commas = find_value_commas(text, &scan);
        if commas.is_empty() {
            continue;
        }
        let run_string = mask_escapes(text, &scan.escapes, true);
        let run_bytes = run_string.as_bytes();
        let mut reports: Vec<TextReport> = Vec::new();
        for comma in commas {
            // newline-after checks behind a leading block comment (or skips before `//`);
            // the other comma modes check at the comma itself.
            let check_index = if matches!(mode, CommaMode::NewlineAfter) {
                match find_newline_after_check_index(text, comma) {
                    Some(idx) => idx,
                    None => continue,
                }
            } else {
                comma
            };
            let violates = match mode {
                CommaMode::SpaceAfter => super::common::whitespace_after_violates(
                    Whitespace::Space,
                    expectation,
                    &run_string,
                    check_index,
                    None,
                    false,
                ),
                CommaMode::SpaceBefore => super::common::whitespace_before_violates(
                    Whitespace::Space,
                    expectation,
                    &run_string,
                    check_index,
                    None,
                    false,
                    false,
                    None,
                ),
                CommaMode::NewlineAfter => super::common::whitespace_after_violates(
                    Whitespace::Newline,
                    expectation,
                    &run_string,
                    check_index,
                    None,
                    true,
                ),
                CommaMode::NewlineBefore => super::common::whitespace_before_violates(
                    Whitespace::Newline,
                    expectation,
                    &run_string,
                    check_index,
                    None,
                    false,
                    true,
                    None,
                ),
            };
            if !violates {
                continue;
            }
            let message = comma_message(mode, expectation);
            let edit: Option<(usize, usize, String)>;
            let mut is_inserted_break = false;
            match mode {
                CommaMode::SpaceAfter => {
                    let start = (comma + 1).min(run_bytes.len());
                    let mut end = start;
                    while end < run_bytes.len() && is_css_ws(run_bytes[end]) {
                        end += 1;
                    }
                    edit = Some((
                        start,
                        end,
                        if expectation.is_always() {
                            " ".to_owned()
                        } else {
                            String::new()
                        },
                    ));
                }
                CommaMode::SpaceBefore => {
                    let run_len = css_ws_run_before(run_bytes, comma);
                    let start = comma.saturating_sub(run_len);
                    edit = Some((
                        start,
                        comma,
                        if expectation.is_always() {
                            " ".to_owned()
                        } else {
                            String::new()
                        },
                    ));
                }
                CommaMode::NewlineAfter => {
                    if expectation.is_always() {
                        // Trim whitespace before an existing break instead of adding a second
                        // break; otherwise insert the file's line break before the run.
                        let after = &text[check_index + 1..];
                        if opens_with_line_break_past_css_whitespace(after) {
                            let len = leading_without_break_len(after);
                            edit = Some((check_index + 1, check_index + 1 + len, String::new()));
                        } else {
                            edit = Some((check_index + 1, check_index + 1, line_break.to_owned()));
                            is_inserted_break = true;
                        }
                    } else {
                        let start = (check_index + 1).min(text.len());
                        let bytes = text.as_bytes();
                        let mut end = start;
                        while end < bytes.len() && is_css_ws(bytes[end]) {
                            end += 1;
                        }
                        edit = Some((start, end, String::new()));
                    }
                }
                CommaMode::NewlineBefore => {
                    if expectation.is_always() {
                        // Put the break before trailing spaces/tabs so they become the comma's
                        // indentation, matching breakInFront in Stylelint.
                        let run_len = css_ws_run_before(run_bytes, comma);
                        let run = &run_string[comma - run_len..comma];
                        let mut indentation = 0usize;
                        for b in run.bytes().rev() {
                            if matches!(b, b' ' | b'\t') {
                                indentation += 1;
                            } else {
                                break;
                            }
                        }
                        let pos = comma.saturating_sub(indentation);
                        edit = Some((pos, pos, line_break.to_owned()));
                        is_inserted_break = true;
                    } else {
                        let run_len = css_ws_run_before(run_bytes, comma);
                        edit = Some((comma.saturating_sub(run_len), comma, String::new()));
                    }
                }
            }
            // A comma in the property prefix is reported but never fixed. The remaining guards
            // mirror the guard batch in valueListCommaWhitespaceChecker: escaped characters,
            // inline comments, url tokenizer rereads, and breaks that would turn opaque
            // parentheses into code with an unclosed bracket/brace group.
            let fix = edit.and_then(|(start, end, replacement)| {
                if comma < value_index {
                    return None;
                }
                if !edit_keeps_escaped_character(text, start, end, &replacement) {
                    return None;
                }
                if moves_end_into_inline_comment(
                    text,
                    start,
                    end,
                    &replacement,
                    ctx.syntax,
                    meta.is_custom,
                ) {
                    return None;
                }
                if rereads_url_address_guard(
                    text,
                    start,
                    end,
                    &replacement,
                    ctx.syntax == Syntax::Scss,
                ) {
                    return None;
                }
                if newline_rule
                    && expectation.is_always()
                    && is_inserted_break
                    && ctx.syntax != Syntax::Scss
                    && break_at_rereads_parentheses(text, comma, meta.is_custom)
                {
                    return None;
                }
                // Removing whitespace/breaks inside parentheses of a url-related value can make
                // the tokenizer reread the parentheses and expose quoted/comment text.
                if !expectation.is_always() {
                    let edited = format!(
                        "{}{}{}",
                        &text[..start.min(text.len())],
                        replacement,
                        &text[end.min(text.len())..]
                    );
                    let prefix = &text[..start.min(text.len())];
                    if prefix.contains("url")
                        && prefix
                            .rfind('(')
                            .is_some_and(|open| prefix[open + 1..].find(')').is_none())
                        && (edited.contains('"') || edited.contains('\'') || edited.contains("/*"))
                        && edited.contains(')')
                    {
                        return None;
                    }
                }
                Some((start, end, replacement))
            });
            reports.push((check_index, message, fix));
        }
        for (check_index, message, fix) in reports {
            let report_start = meta.start + check_index;
            let report_span = span(
                report_start,
                (report_start + 1).min(source.len().max(report_start)),
            );
            match fix {
                Some((start, end, replacement)) => ctx.report_with_fix(
                    rule_name,
                    report_span,
                    message,
                    Fix::single(span(meta.start + start, meta.start + end), replacement),
                ),
                None => ctx.report(rule_name, report_span, message),
            }
        }
    }
}

crate::define_oxstyle_rule! {
    /// Require or disallow whitespace after the commas of value lists.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/value-list-comma-newline-after/README.md>
    ///
    /// ### What it does
    ///
    /// Enforces `"always"` (a newline after every value list comma), `"always-multi-line"`
    /// (newlines after commas of multi-line declarations only), or `"never-multi-line"` (no
    /// whitespace after commas of multi-line declarations). When a block comment follows the
    /// comma, the newline rule checks behind the comment as Stylelint does.
    ///
    /// ### Why is this bad?
    ///
    /// Choose one comma placement convention for value lists so multi-line values read
    /// consistently.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for `"always"`:
    /// ```css
    /// a { background-size: 0, 0; }
    /// ```
    ///
    /// Examples of **correct** code for `"always"`:
    /// ```css
    /// a { background-size: 0,
    /// 0; }
    /// ```
    "@stylistic/value-list-comma-newline-after", style, fix = fix;
    #[derive(Debug, Clone, Copy)]
    pub struct StylisticValueListCommaNewlineAfter {
        /// Configured behavior: `"always"`, `"always-multi-line"`, or `"never-multi-line"`.
        expectation: Expectation,
    }
}

impl CssRule for StylisticValueListCommaNewlineAfter {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let expectation = expectation_from_primary(primary?.as_str()?, false, true)?;
        Some(Self { expectation })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        report_charset_warning(ctx, Self::NAME);
        run_comma_rule(ctx, Self::NAME, self.expectation, CommaMode::NewlineAfter);
    }
}

crate::impl_rule_runner!(StylisticValueListCommaNewlineAfter, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::StylisticValueListCommaNewlineAfter;

    use crate::tester::{ExpectedWarning, FailCase, Tester, reject_start, reject_warnings};

    const NAME: &str = StylisticValueListCommaNewlineAfter::NAME;

    fn warning(
        message: &str,
        start: Option<(usize, usize)>,
        end: Option<(usize, usize)>,
    ) -> ExpectedWarning {
        ExpectedWarning {
            message: message.to_owned(),
            span: start.map(|s| (s, end)),
            edit_info: None,
        }
    }

    fn reject_partial<'a>(
        code: &'a str,
        fixed: Option<&'a str>,
        warnings: Vec<ExpectedWarning>,
    ) -> FailCase<'a> {
        FailCase {
            code,
            fixed,
            unfixable: fixed.is_none(),
            warnings,
        }
    }

    #[test]
    fn stylelint_css_always() {
        let pass = vec![
            "a { background-size: 0,\n0; }",
            "a { background-size: 0,\n\n0; }",
            "a { background-size: 0 ,\n  0; }",
            "a { background-size: 0 ,\r\n  0; }",
            "a { background-size: 0 ,\r\n\r\n  0; }",
            "a::before { content: \"foo,bar,baz\"; }",
            "a { transform: translate(1,1); }",
            "$grid-breakpoints: (\n(xs),\n(sm, 768px)\n) !default;",
            "a { background-size: 0, //\n0; }",
            "a { background-size: 0, /**/\n0; }",
            "a { background: url(http://x/y.png),\nurl(http://x/z.png); }",
        ];
        let fail = vec![
            reject_start(
                "a { b: c,\n/* d */e }",
                Some("a { b: c,\n/* d */\ne }"),
                "Expected newline after \",\" (@stylistic/value-list-comma-newline-after)",
                (2, 7),
            ),
            reject_start(
                "a { background-size: 0, \t\n0; }",
                Some("a { background-size: 0,\n0; }"),
                "Expected newline after \",\" (@stylistic/value-list-comma-newline-after)",
                (1, 23),
            ),
            reject_start(
                "a { background-size: 0, 0; }",
                Some("a { background-size: 0,\n 0; }"),
                "Expected newline after \",\" (@stylistic/value-list-comma-newline-after)",
                (1, 23),
            ),
            reject_start(
                "a { background-size: 0,  0; }",
                Some("a { background-size: 0,\n  0; }"),
                "Expected newline after \",\" (@stylistic/value-list-comma-newline-after)",
                (1, 23),
            ),
            reject_start(
                "a { background-size: 0,\t0; }",
                Some("a { background-size: 0,\n\t0; }"),
                "Expected newline after \",\" (@stylistic/value-list-comma-newline-after)",
                (1, 23),
            ),
            reject_start(
                "a { background-size: 0, /**/0; }",
                Some("a { background-size: 0, /**/\n0; }"),
                "Expected newline after \",\" (@stylistic/value-list-comma-newline-after)",
                (1, 28),
            ),
            reject_start(
                "a { prop: ,0; }",
                Some("a { prop: ,\n0; }"),
                "Expected newline after \",\" (@stylistic/value-list-comma-newline-after)",
                (1, 11),
            ),
            reject_partial(
                "a { pr,op: 0,0; }",
                Some("a { pr,op: 0,\n0; }"),
                vec![
                    warning(
                        "Expected newline after \",\" (@stylistic/value-list-comma-newline-after)",
                        Some((1, 7)),
                        None,
                    ),
                    warning(
                        "Expected newline after \",\" (@stylistic/value-list-comma-newline-after)",
                        Some((1, 13)),
                        None,
                    ),
                ],
            ),
            reject_start(
                "a { background: url(http://x/y.png),url(http://x/z.png); }",
                Some("a { background: url(http://x/y.png),\nurl(http://x/z.png); }"),
                "Expected newline after \",\" (@stylistic/value-list-comma-newline-after)",
                (1, 36),
            ),
            reject_start(
                "a { b: 1 (a,[b) 2px; }",
                None,
                "Expected newline after \",\" (@stylistic/value-list-comma-newline-after)",
                (1, 12),
            ),
            reject_start(
                "a { b: URL (b[c,d) 2px; }",
                None,
                "Expected newline after \",\" (@stylistic/value-list-comma-newline-after)",
                (1, 16),
            ),
            reject_start(
                "a { --b: (a,{b); }",
                None,
                "Expected newline after \",\" (@stylistic/value-list-comma-newline-after)",
                (1, 12),
            ),
            reject_start(
                "a { b: (a[b],c); }",
                Some("a { b: (a[b],\nc); }"),
                "Expected newline after \",\" (@stylistic/value-list-comma-newline-after)",
                (1, 13),
            ),
            reject_start(
                "a { b: (a{b,c); }",
                Some("a { b: (a{b,\nc); }"),
                "Expected newline after \",\" (@stylistic/value-list-comma-newline-after)",
                (1, 12),
            ),
        ];
        Tester::new(NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_css_always_multi_line() {
        let pass = vec![
            "a { background-size: 0,\n0,\n0; }",
            "a { background-size: 0, //\n0, /**/\n0; }",
            "a { background-size: 0 ,\n  0,\n0; }",
            "a { background-size: 0 ,\r\n  0,\r\n0; }",
            "a { background-size: 0, 0; }",
            "a { background-size: 0, 0;\n}",
            "a { background-size: 0, 0;\r\n}",
            "a { background-size: 0, /**/ 0; }",
        ];
        let fail = vec![
            reject_start(
                "a { prop: ,0,\n1; }",
                Some("a { prop: ,\n0,\n1; }"),
                "Expected newline after \",\" in a multi-line list (@stylistic/value-list-comma-newline-after)",
                (1, 11),
            ),
            reject_start(
                "a { background-size: 0,\n0, 0; }",
                Some("a { background-size: 0,\n0,\n 0; }"),
                "Expected newline after \",\" in a multi-line list (@stylistic/value-list-comma-newline-after)",
                (2, 2),
            ),
            reject_start(
                "a { background-size: 0, //\n0, /**/0; }",
                Some("a { background-size: 0, //\n0, /**/\n0; }"),
                "Expected newline after \",\" in a multi-line list (@stylistic/value-list-comma-newline-after)",
                (2, 7),
            ),
            reject_start(
                "a { background-size: 0,\n0,  0; }",
                Some("a { background-size: 0,\n0,\n  0; }"),
                "Expected newline after \",\" in a multi-line list (@stylistic/value-list-comma-newline-after)",
                (2, 2),
            ),
            reject_start(
                "a { background-size: 0,\n0,\t0; }",
                Some("a { background-size: 0,\n0,\n\t0; }"),
                "Expected newline after \",\" in a multi-line list (@stylistic/value-list-comma-newline-after)",
                (2, 2),
            ),
            reject_start(
                "a { background-size: 0,\r\n0,\t0; }",
                Some("a { background-size: 0,\r\n0,\r\n\t0; }"),
                "Expected newline after \",\" in a multi-line list (@stylistic/value-list-comma-newline-after)",
                (2, 2),
            ),
            reject_start(
                "a { b: 1 (a,[b) 2px,\n3px; }",
                None,
                "Expected newline after \",\" in a multi-line list (@stylistic/value-list-comma-newline-after)",
                (1, 12),
            ),
        ];
        Tester::new(NAME, json!(["always-multi-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_css_never_multi_line() {
        let pass = vec![
            "a { background-size: 0\n,0\n,0; }",
            "a { background-size: 0 //\n,0 /**/\n,0; }",
            "a { background-size: 0\r\n,0\r\n,0; }",
            "a { background-size: 0, 0; }",
            "a { background-size: 0, 0;\n}",
            "a { background-size: 0, 0;\r\n}",
        ];
        let fail = vec![
            reject_start(
                "a { b: c,\n/* d */\ne,f }",
                Some("a { b: c,\n/* d */e,f }"),
                "Unexpected whitespace after \",\" in a multi-line list (@stylistic/value-list-comma-newline-after)",
                (2, 7),
            ),
            reject_partial(
                "a { b: c,\n/* d\n*/ e,\nf }",
                Some("a { b: c,\n/* d\n*/e,f }"),
                vec![
                    warning(
                        "Unexpected whitespace after \",\" in a multi-line list (@stylistic/value-list-comma-newline-after)",
                        Some((3, 2)),
                        None,
                    ),
                    warning(
                        "Unexpected whitespace after \",\" in a multi-line list (@stylistic/value-list-comma-newline-after)",
                        Some((3, 5)),
                        None,
                    ),
                ],
            ),
            reject_start(
                "a { b: url a (y,\nz)(b\"c)d\") 1; }",
                None,
                "Unexpected whitespace after \",\" in a multi-line list (@stylistic/value-list-comma-newline-after)",
                (1, 16),
            ),
            reject_start(
                "a { prop: ,\n0; }",
                Some("a { prop: ,0; }"),
                "Unexpected whitespace after \",\" in a multi-line list (@stylistic/value-list-comma-newline-after)",
                (1, 11),
            ),
            reject_start(
                "a { background-size: 0\n,0\n, 0; }",
                Some("a { background-size: 0\n,0\n,0; }"),
                "Unexpected whitespace after \",\" in a multi-line list (@stylistic/value-list-comma-newline-after)",
                (3, 1),
            ),
            reject_start(
                "a { background-size: 0\n,0\n,  0; }",
                Some("a { background-size: 0\n,0\n,0; }"),
                "Unexpected whitespace after \",\" in a multi-line list (@stylistic/value-list-comma-newline-after)",
                (3, 1),
            ),
            reject_start(
                "a { background-size: 0\r\n,0\r\n,  0; }",
                Some("a { background-size: 0\r\n,0\r\n,0; }"),
                "Unexpected whitespace after \",\" in a multi-line list (@stylistic/value-list-comma-newline-after)",
                (3, 1),
            ),
            reject_start(
                "a { background-size: 0\n,0\n,\t0; }",
                Some("a { background-size: 0\n,0\n,0; }"),
                "Unexpected whitespace after \",\" in a multi-line list (@stylistic/value-list-comma-newline-after)",
                (3, 1),
            ),
            reject_start(
                "a { b: 1,\nurl(a\"b); }",
                None,
                "Unexpected whitespace after \",\" in a multi-line list (@stylistic/value-list-comma-newline-after)",
                (1, 9),
            ),
        ];
        Tester::new(NAME, json!(["never-multi-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_css_never_multi_line_vertical_tabs() {
        let pass: Vec<&str> = Vec::new();
        let fail = vec![reject_warnings(
            "a { b: x, \u{b}y,\nz; }",
            Some("a { b: x,\u{b}y,z; }"),
            vec![
                (
                    "Unexpected whitespace after \",\" in a multi-line list (@stylistic/value-list-comma-newline-after)"
                        .to_owned(),
                    (1, 9, 1, 10),
                ),
                (
                    "Unexpected whitespace after \",\" in a multi-line list (@stylistic/value-list-comma-newline-after)"
                        .to_owned(),
                    (1, 13, 1, 14),
                ),
            ],
        )];
        Tester::new(NAME, json!(["never-multi-line"]), pass, fail)
            .with_fix(true)
            .test();
    }
}
