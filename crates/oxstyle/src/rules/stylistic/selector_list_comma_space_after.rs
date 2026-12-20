//! `@stylistic/selector-list-comma-space-after` - require or disallow space after selector list commas.
//!
//! Also hosts local selector scanning helpers shared by the other selector
//! stylistic rules assigned together. The scanner mirrors style-search's comma
//! search (skipping function arguments, strings, comments and escapes), builds
//! escape/string-masked copies for whitespace checks, and models the PostCSS
//! tokenizer enough to refuse fixes that would change how `url()` parentheses
//! or quote delimiters are read. Raw selector fallback covers empty parser trees.

use std::borrow::Cow;

use oxc_css_parser::Syntax;
use serde_json::Value;

use super::common::{Tree, point, report_charset_warning, span, tree};
use crate::{
    context::LintContext,
    diagnostic::Fix,
    rules::CssRule,
    utils::{has_interpolation, is_whitespace},
};

crate::define_oxstyle_rule! {
    /// Require a single space or disallow whitespace after the commas of selector lists.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/selector-list-comma-space-after/README.md>
    ///
    /// ### Options
    ///
    /// `"always" | "never" | "always-single-line" | "never-single-line"`. `"always"` requires one space after every list comma and rejects tabs, newlines and multiple spaces; `"never"` removes all CSS whitespace after the comma. The `-single-line` forms apply only when the selector list is on one line. The list line check includes the rule-leading whitespace when the selector starts with a comma.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for `"always"`:
    ///
    /// ```css
    /// a,b { color: pink; }
    /// ```
    ///
    /// Examples of **correct** code for `"always"`:
    ///
    /// ```css
    /// a, b { color: pink; }
    /// ```
    "@stylistic/selector-list-comma-space-after", style, fix = fix;
    #[derive(Debug, Clone, Copy)]
    pub struct StylisticSelectorListCommaSpaceAfter {
        /// Configured whitespace expectation.
        expectation: Expectation,
    }
}

/// Options this rule accepts; `-single-line` forms apply only to one-line lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Expectation {
    Always,
    Never,
    AlwaysSingleLine,
    NeverSingleLine,
}

impl Expectation {
    fn parse(value: &str) -> Option<Self> {
        match value {
            "always" => Some(Self::Always),
            "never" => Some(Self::Never),
            "always-single-line" => Some(Self::AlwaysSingleLine),
            "never-single-line" => Some(Self::NeverSingleLine),
            _ => None,
        }
    }

    fn is_always(self) -> bool {
        matches!(self, Self::Always | Self::AlwaysSingleLine)
    }

    fn asks_of_single_line(self, single_line: bool) -> bool {
        match self {
            Self::Always | Self::Never => true,
            Self::AlwaysSingleLine | Self::NeverSingleLine => single_line,
        }
    }

    fn message(self) -> &'static str {
        match self {
            Self::Always => "Expected single space after \",\"",
            Self::Never => "Unexpected whitespace after \",\"",
            Self::AlwaysSingleLine => "Expected single space after \",\" in a single-line list",
            Self::NeverSingleLine => "Unexpected whitespace after \",\" in a single-line list",
        }
    }
}

impl CssRule for StylisticSelectorListCommaSpaceAfter {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let expectation = Expectation::parse(primary?.as_str()?)?;
        Some(Self { expectation })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        report_charset_warning(ctx, Self::NAME);
        let tree = tree(ctx);
        let source = tree.source;
        let syntax = ctx.syntax;
        let tokenizes = syntax != Syntax::Css;
        for (base, selector_cow, raw_before_cow) in rule_selectors(source, &tree, syntax) {
            let selector = selector_cow.as_ref();
            let raw_before = raw_before_cow.as_ref();
            if selector.is_empty() || !is_standard_rule_selector(syntax, selector) {
                continue;
            }
            let scan = scan_selector(selector, syntax);
            let copies = build_copies(selector, &scan, syntax);
            let commas = comma_indices(&copies.search);
            if commas.is_empty() {
                continue;
            }
            // A comma opening the selector belongs to a list whose leading run
            // lives in the raw whitespace before the rule.
            let mut line_check = selector.to_owned();
            if commas[0] == 0 {
                line_check = format!("{raw_before}{line_check}");
            }
            let single_line = is_single_line_lf(&line_check);
            if !self.expectation.asks_of_single_line(single_line) {
                continue;
            }
            for comma in commas {
                if !whitespace_after_comma_violates(&copies.run, comma, self.expectation) {
                    continue;
                }
                let run_len = run_behind_len(&copies.run, comma);
                let global_base = base + comma;
                let start = global_base + 1;
                let end = start + run_len;
                let replacement = if self.expectation.is_always() {
                    " "
                } else {
                    ""
                };
                let mut fix = Some(Fix::single(
                    span(start.min(source.len()), end.min(source.len())),
                    replacement,
                ));
                // Removing or adding space beside `url(` can switch its
                // parentheses between one token and code; report without a fix.
                if let Some(candidate) = fix {
                    if edits_reread_address_refuse(
                        selector,
                        &[(start - base, end - base, replacement.to_owned())],
                        tokenizes,
                    ) {
                        fix = None;
                    } else {
                        fix = Some(candidate);
                    }
                }
                ctx.report_with_fix(
                    Self::NAME,
                    point(global_base),
                    self.expectation.message(),
                    fix,
                );
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Shared selector scanning helpers (also used by the other assigned rules).
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
pub(super) struct CommentSpan {
    pub start: usize,
    pub end: usize,
    pub is_inline: bool,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct RangeSpan {
    pub start: usize,
    pub end: usize,
}

#[derive(Debug, Default)]
/// Spans of syntax that selectors must skip or mask while scanning.
pub(super) struct ScanResult {
    pub comments: Vec<CommentSpan>,
    pub strings: Vec<RangeSpan>,
    pub escapes: Vec<RangeSpan>,
    pub addresses: Vec<RangeSpan>,
}

/// Same-length selector copies used by stylelint-stylistic: `search` masks
/// comments, strings and escapes for delimiter search; `run` masks strings and
/// escapes but keeps comments so whitespace beside them stays visible.
pub(super) struct SelectorCopies {
    pub search: String,
    pub run: String,
}

pub(super) fn is_css_ws_char(c: char) -> bool {
    matches!(c, ' ' | '\n' | '\t' | '\r' | '\x0c')
}

fn is_css_ws_byte(b: u8) -> bool {
    matches!(b, b' ' | b'\n' | b'\t' | b'\r' | 0x0c)
}

pub(super) fn is_single_line_lf(text: &str) -> bool {
    !text.contains('\n')
}

/// Returns the trimmed selector and the whitespace run immediately before it.
pub(super) fn selector_slice(
    source: &str,
    selector_span: oxc_css_parser::Span,
) -> (usize, &str, &str) {
    let raw = source
        .get(selector_span.start as usize..selector_span.end as usize)
        .unwrap_or("");
    let trimmed = raw.trim_matches(is_css_ws_char);
    let lead = raw.len() - raw.trim_start_matches(is_css_ws_char).len();
    let base = (selector_span.start as usize)
        .saturating_add(lead)
        .min(source.len());
    let start = raw_css_ws_start(source, base);
    let raw_before = source.get(start..base).unwrap_or("");
    (base, trimmed, raw_before)
}

/// Start of the trailing CSS whitespace run before `pos`.
pub(super) fn raw_css_ws_start(source: &str, pos: usize) -> usize {
    let bytes = source.as_bytes();
    let mut i = pos.min(bytes.len());
    while i > 0 && is_css_ws_byte(bytes[i - 1]) {
        i -= 1;
    }
    i
}

/// The escape end at `i`, or `None` when the backslash is a delimiter (no escaped character).
pub(super) fn escape_span_end(text: &str, i: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    if bytes.get(i) != Some(&b'\\') {
        return None;
    }
    let mut j = i + 1;
    if j >= bytes.len() {
        return None;
    }
    let next = bytes[j];
    if matches!(next, b'\n' | b'\r' | 0x0c) {
        return None;
    }
    if next == b'/' && bytes.get(j + 1) == Some(&b'*') {
        return None;
    }
    if next.is_ascii_hexdigit() {
        let mut count = 0usize;
        while j < bytes.len() && count < 6 && bytes[j].is_ascii_hexdigit() {
            j += 1;
            count += 1;
        }
        if j < bytes.len() {
            if bytes[j] == b'\r' && bytes.get(j + 1) == Some(&b'\n') {
                j += 2;
            } else if is_css_ws_byte(bytes[j]) {
                j += 1;
            }
        }
        return Some(j);
    }
    let ch_len = text[j..].chars().next().map_or(1, char::len_utf8);
    j += ch_len;
    Some(j.min(bytes.len()))
}

/// Skips a quoted string; a backslash consumes the following byte.
fn skip_string_raw(text: &str, i: usize) -> usize {
    let bytes = text.as_bytes();
    let quote = bytes[i];
    let mut j = i + 1;
    while j < bytes.len() {
        if bytes[j] == b'\\' {
            j += 2;
            continue;
        }
        if bytes[j] == quote {
            return j + 1;
        }
        let ch_len = text[j..].chars().next().map_or(1, char::len_utf8);
        j += ch_len;
    }
    bytes.len() + 1
}

/// Finds the span of a bare `url(...)` address starting at `i`. A quotation
/// mark after optional whitespace leaves the parentheses as a normal string.
fn bare_url_at(text: &str, i: usize) -> Option<(usize, usize)> {
    let bytes = text.as_bytes();
    if i + 4 > bytes.len() || !bytes[i..i + 4].eq_ignore_ascii_case(b"url(") {
        return None;
    }
    if i > 0 {
        let prev = bytes[i - 1];
        if prev.is_ascii_alphanumeric()
            || prev >= 0x80
            || matches!(prev, b'_' | b'-' | b'#' | b'@' | b'\\' | b'}')
        {
            return None;
        }
    }
    // A quotation mark opening the address (whitespace aside) makes its string a
    // normal string rather than part of a bare address.
    let mut k = i + 4;
    while k < bytes.len() && char::from(bytes[k]).is_whitespace() {
        k += 1;
    }
    if matches!(bytes.get(k), Some(b'"' | b'\'')) {
        return None;
    }
    let open = i + 3;
    let mut end = k;
    while end < bytes.len() {
        if bytes[end] == b'\\' {
            if let Some(next) = escape_span_end(text, end) {
                end = next;
                continue;
            }
            end += 1;
            continue;
        }
        if bytes[end] == b')' {
            return Some((open, end + 1));
        }
        let ch_len = text[end..].chars().next().map_or(1, char::len_utf8);
        end += ch_len;
    }
    Some((open, bytes.len()))
}

/// `//` comments are selector syntax only for SCSS/Sass/Less copies.
pub(super) fn inline_comments_for(syntax: Syntax) -> bool {
    syntax != Syntax::Css
}

/// SCSS/Sass line comments end on a form feed; Less treats it as comment text.
pub(super) fn inline_comments_end_on_form_feed(syntax: Syntax) -> bool {
    matches!(syntax, Syntax::Scss | Syntax::Sass)
}

/// Scans comments, quoted strings, escapes and bare addresses in source order.
/// The order matters: quotes inside a bare address or comment open no string,
/// and escapes are consumed before comment delimiters.
pub(super) fn scan_selector(text: &str, syntax: Syntax) -> ScanResult {
    let inline_comments = inline_comments_for(syntax);
    let ends_on_ff = inline_comments_end_on_form_feed(syntax);
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut result = ScanResult::default();
    let mut i = 0usize;
    while i < len {
        let b = bytes[i];
        if b == b'\\' {
            if let Some(end) = escape_span_end(text, i) {
                result.escapes.push(RangeSpan { start: i, end });
                i = end;
            } else {
                i += 1;
            }
            continue;
        }
        if b == b'/' && bytes.get(i + 1) == Some(&b'*') {
            let end = text[i + 2..]
                .find("*/")
                .map_or(len, |offset| i + 2 + offset + 2);
            result.comments.push(CommentSpan {
                start: i,
                end,
                is_inline: false,
            });
            i = end;
            continue;
        }
        if b == b'/' && bytes.get(i + 1) == Some(&b'/') && inline_comments {
            let mut end = i + 2;
            while end < len {
                let c = bytes[end];
                if c == b'\n' || c == b'\r' || (c == 0x0c && ends_on_ff) {
                    break;
                }
                end += 1;
            }
            result.comments.push(CommentSpan {
                start: i,
                end,
                is_inline: true,
            });
            i = end;
            continue;
        }
        if b == b'"' || b == b'\'' {
            let end = skip_string_raw(text, i);
            let clamped = end.min(len);
            result.strings.push(RangeSpan {
                start: i,
                end: clamped,
            });
            i = if end > len { len } else { end };
            continue;
        }
        if (b == b'u' || b == b'U')
            && let Some((start, end)) = bare_url_at(text, i)
        {
            result.addresses.push(RangeSpan { start, end });
            i = end;
            continue;
        }
        let ch_len = text[i..].chars().next().map_or(1, char::len_utf8);
        i += ch_len;
    }
    result
}

/// Builds the masked search and whitespace-run copies for a selector.
pub(super) fn build_copies(selector: &str, scan: &ScanResult, _syntax: Syntax) -> SelectorCopies {
    let mut search_bytes = selector.as_bytes().to_vec();
    let len = search_bytes.len();
    for c in &scan.comments {
        let start = c.start.min(len);
        let end = c.end.min(len);
        for b in &mut search_bytes[start..end] {
            *b = b' ';
        }
    }
    const MASK: u8 = b'x';
    for c in &scan.strings {
        let start = c.start.min(len);
        let end = c.end.min(len);
        for b in &mut search_bytes[start..end] {
            *b = b'?';
        }
    }
    mask_escapes_in(&mut search_bytes, selector, &scan.escapes, false);
    let search = String::from_utf8(search_bytes).unwrap_or_else(|_| selector.to_owned());

    let mut run_bytes = selector.as_bytes().to_vec();
    let run_len = run_bytes.len();
    for c in &scan.strings {
        let start = c.start.min(run_len);
        let end = c.end.min(run_len);
        for b in &mut run_bytes[start..end] {
            *b = b'?';
        }
    }
    mask_escapes_in(&mut run_bytes, selector, &scan.escapes, true);
    let run = String::from_utf8(run_bytes).unwrap_or_else(|_| selector.to_owned());
    let _ = MASK;
    SelectorCopies { search, run }
}

fn trailing_css_ws_len(s: &str) -> usize {
    let bytes = s.as_bytes();
    let mut i = bytes.len();
    while i > 0 && is_css_ws_byte(bytes[i - 1]) {
        i -= 1;
    }
    bytes.len() - i
}

/// Replaces escape spans with `x`. Line-break terminators survive in `search`;
/// `run` keeps any terminator whitespace, matching the two upstream copies.
fn mask_escapes_in(bytes: &mut [u8], source: &str, escapes: &[RangeSpan], terminator_stays: bool) {
    let bytes_len = bytes.len();
    for e in escapes {
        if e.start >= bytes_len {
            continue;
        }
        let end = e.end.min(bytes_len).min(source.len());
        let start = e.start.min(source.len());
        let span_text = &source[start..end];
        let terminator_len = if span_text.len() > 2 {
            trailing_css_ws_len(span_text)
        } else {
            0
        };
        let terminator = if terminator_len > 0 {
            &span_text[span_text.len() - terminator_len..]
        } else {
            ""
        };
        let keep = if terminator_stays || terminator == "\n" || terminator == "\r\n" {
            terminator_len
        } else {
            0
        };
        let mask_end = end.saturating_sub(keep);
        let start = start.min(bytes_len);
        let mask_end = mask_end.min(bytes_len);
        for b in &mut bytes[start..mask_end] {
            *b = b'x';
        }
    }
}

/// Finds list commas outside function arguments. Like style-search, only a
/// `(` immediately preceded by an ASCII letter opens skipped arguments.
pub(super) fn comma_indices(search: &str) -> Vec<usize> {
    let bytes = search.as_bytes();
    let len = bytes.len();
    let mut out = Vec::new();
    let mut i = 0usize;
    let mut inside_parens = false;
    let mut inside_function_arguments = false;
    let mut opening_paren_count = 0usize;
    while i < len {
        let b = bytes[i];
        if b == b'(' {
            opening_paren_count += 1;
            inside_parens = true;
            if i > 0 && bytes[i - 1].is_ascii_alphabetic() {
                inside_function_arguments = true;
            }
            i += 1;
            continue;
        }
        if inside_parens && b == b')' {
            opening_paren_count = opening_paren_count.saturating_sub(1);
            if opening_paren_count == 0 {
                inside_parens = false;
                inside_function_arguments = false;
            }
            i += 1;
            continue;
        }
        if b == b',' && !inside_function_arguments {
            out.push(i);
        }
        i += 1;
    }
    out
}

/// Length of the leading CSS whitespace run after `index` (stylelint `runBehind`).
pub(super) fn run_behind_len(text: &str, index: usize) -> usize {
    let bytes = text.as_bytes();
    let mut i = index.saturating_add(1).min(bytes.len());
    let start = i;
    while i < bytes.len() && is_css_ws_byte(bytes[i]) {
        i += 1;
    }
    i - start
}

/// Length of the trailing CSS whitespace run before `index` (stylelint `runInFront`).
pub(super) fn run_in_front_len(text: &str, index: usize) -> usize {
    let bytes = text.as_bytes();
    let mut i = index.min(bytes.len());
    let end = i;
    while i > 0 && is_css_ws_byte(bytes[i - 1]) {
        i -= 1;
    }
    end - i
}

/// The trailing spaces and tabs of a run (`TRAILING_SPACES_AND_TABS`).
pub(super) fn trailing_spaces_tabs_len(run: &str) -> usize {
    let bytes = run.as_bytes();
    let mut i = bytes.len();
    while i > 0 && matches!(bytes[i - 1], b' ' | b'\t') {
        i -= 1;
    }
    bytes.len() - i
}

/// Refuses an edit that changes the character escaped by an odd trailing
/// backslash run immediately before `start` (stylelint `editKeepsEscapedCharacter`).
pub(super) fn edit_keeps_escaped_character(
    text: &str,
    start: usize,
    end: usize,
    written: &str,
) -> bool {
    let bytes = text.as_bytes();
    let start = start.min(bytes.len());
    let mut j = start;
    let mut backslashes = 0usize;
    while j > 0 && bytes[j - 1] == b'\\' {
        backslashes += 1;
        j -= 1;
    }
    if backslashes.is_multiple_of(2) {
        return true;
    }
    let old = text.get(start..).and_then(|s| s.chars().next());
    let after = text.get(end.min(bytes.len())..).unwrap_or("");
    let new_first = written.chars().next().or_else(|| after.chars().next());
    old == new_first
}

/// Whether `[start, end)` contains the break that closes an inline comment.
/// Writing over that break would fold the following text into the comment.
pub(super) fn has_inline_comment_break(
    scan: &ScanResult,
    syntax: Syntax,
    start: usize,
    end: usize,
) -> bool {
    if !inline_comments_for(syntax) {
        return false;
    }
    scan.comments
        .iter()
        .any(|c| c.is_inline && start <= c.end && c.end < end)
}

/// Stylelint's standard-selector filter over the comment/quoted-text-blanked
/// copy, plus the Less guard, mixin and extend exclusions.
pub(super) fn is_standard_rule_selector(syntax: Syntax, selector: &str) -> bool {
    let code = blank_quoted_and_block_comments(selector);
    let mut code = code;
    if matches!(syntax, Syntax::Scss | Syntax::Sass) {
        let scan = scan_selector(selector, syntax);
        let bytes = code.as_bytes().to_vec();
        let mut masked = bytes;
        let masked_len = masked.len();
        for c in &scan.comments {
            if c.is_inline {
                let start = c.start.min(masked_len);
                let end = c.end.min(masked_len);
                for b in &mut masked[start..end] {
                    *b = b' ';
                }
            }
        }
        code = String::from_utf8(masked).unwrap_or(code);
    }
    if has_interpolation(&code) {
        return false;
    }
    if code.ends_with(')') && !code.contains(':') {
        return false;
    }
    if code.contains("<%") || code.contains("%>") {
        return false;
    }
    if code.contains("//") {
        return false;
    }
    if matches!(syntax, Syntax::Scss | Syntax::Sass | Syntax::Less) {
        let trimmed = code.trim();
        if trimmed.starts_with('%') || trimmed.ends_with(':') {
            return false;
        }
    }
    if syntax == Syntax::Less {
        if code.contains(":extend") {
            return false;
        }
        if less_resolved_mixin(&code) || less_parametric_mixin(&code) || less_guard(&code) {
            return false;
        }
    }
    true
}

/// Blanks quoted interiors and block comments while keeping byte offsets.
fn blank_quoted_and_block_comments(text: &str) -> String {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut out = bytes.to_vec();
    let mut i = 0usize;
    while i < len {
        match bytes[i] {
            b'\\' => {
                i += 2;
            }
            b'"' | b'\'' => {
                let quote = bytes[i];
                let mut j = i + 1;
                while j < len {
                    if bytes[j] == b'\\' {
                        j += 2;
                        continue;
                    }
                    if bytes[j] == quote {
                        j += 1;
                        break;
                    }
                    j += 1;
                }
                if j <= len && j > i + 1 && bytes.get(j - 1) == Some(&quote) {
                    // Upstream blanks the interior with spaces, newlines included.
                    for b in &mut out[i + 1..j - 1] {
                        *b = b' ';
                    }
                }
                i = j.min(len);
            }
            b'/' if bytes.get(i + 1) == Some(&b'*') => {
                let end = text[i + 2..]
                    .find("*/")
                    .map_or(len, |offset| i + 2 + offset + 2);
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

fn less_parametric_mixin(code: &str) -> bool {
    // /\(@.*\)$/
    let trimmed = code.trim_end();
    if !trimmed.ends_with(')') {
        return false;
    }
    let Some(open) = trimmed.rfind("(@") else {
        return false;
    };
    trimmed[..open].contains('(') || trimmed[open..].ends_with(')')
}

fn less_resolved_mixin(code: &str) -> bool {
    // /\.[\w-]+\(.*\).+/
    let bytes = code.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'.' {
            let mut j = i + 1;
            while j < bytes.len()
                && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'-' || bytes[j] == b'_')
            {
                j += 1;
            }
            if j > i + 1
                && bytes.get(j) == Some(&b'(')
                && let Some(close_rel) = code[j + 1..].find(')')
            {
                let close = j + 1 + close_rel;
                if close + 1 < bytes.len() {
                    return true;
                }
            }
        }
        i += 1;
    }
    false
}

fn less_guard(code: &str) -> bool {
    let bytes = code.as_bytes();
    let mut i = 0usize;
    while let Some(rel) = code[i..].find("when") {
        let at = i + rel;
        if at > 0 && bytes[at - 1].is_ascii_whitespace() {
            let mut j = at + 4;
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            if code[j..].starts_with("not") {
                j += 3;
                while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                    j += 1;
                }
            }
            if bytes.get(j) == Some(&b'(') {
                return true;
            }
        }
        i = at + 4;
    }
    false
}

// ---------------------------------------------------------------------------
// Address/parenthesis guard model (PostCSS tokenizer without its own `//`
// tokenizer, matching the CSS conformance cases).
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct AddressToken {
    open: usize,
    token_end: Option<usize>,
}

/// Minimal PostCSS tokenizer/parser state used by fix guards: unterminated
/// strings or comments/address tokens, open parser groups and address spans.
#[derive(Debug, Default)]
struct ParseState {
    open_token: bool,
    open_group: bool,
    addresses: Vec<AddressToken>,
}

fn keeps_parentheses_code(text: &str, open: usize, tokenizes: bool) -> bool {
    let behind = text[open + 1..].chars().next();
    if tokenizes {
        matches!(behind, Some('"' | '\''))
    } else {
        behind.is_some_and(|c| matches!(c, '"' | '\'' | ' ' | '\t' | '\n' | '\r' | '\x0c'))
    }
}

fn closing_parenthesis_index(text: &str, open_index: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut i = open_index;
    while i < bytes.len() {
        if bytes[i] == b')' {
            let mut backslashes = 0usize;
            let mut k = i;
            while k > 0 && bytes[k - 1] == b'\\' {
                backslashes += 1;
                k -= 1;
            }
            if backslashes.is_multiple_of(2) {
                return Some(i);
            }
        }
        i += 1;
    }
    None
}

fn scss_token_closing_index(text: &str, open_index: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut depth = 1usize;
    let mut i = open_index;
    while i < bytes.len() {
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

fn parentheses_read_as_code(parentheses: &str) -> bool {
    let chars: Vec<char> = parentheses.chars().collect();
    chars.windows(2).any(|w| {
        !matches!(w[0], '\n' | '\r') && matches!(w[1], '\r' | '\n' | '"' | '\'' | '(' | '/' | '\\')
    })
}

fn leaves_a_group_open(content: &str, in_custom_property: bool) -> bool {
    let mut closers: Vec<char> = Vec::new();
    for c in content.chars() {
        if c == '[' {
            closers.push(']');
        } else if c == '{' && in_custom_property {
            closers.push('}');
        } else if closers.last().copied() == Some(c) {
            closers.pop();
        }
    }
    !closers.is_empty()
}

fn break_rereads_parentheses(text: &str, open: usize, in_custom_property: bool) -> bool {
    let Some(close_rel) = text[open + 1..].find(')') else {
        return false;
    };
    let close = open + 1 + close_rel;
    let parentheses = &text[open..=close];
    if parentheses_read_as_code(parentheses) {
        return false;
    }
    leaves_a_group_open(&parentheses[1..parentheses.len() - 1], in_custom_property)
}

pub(super) fn break_at_rereads_parentheses(text: &str, index: usize, tokenizes: bool) -> bool {
    if text.is_empty() {
        return false;
    }
    let upto = (index + 1).min(text.len());
    let Some(open) = text[..upto].rfind('(') else {
        return false;
    };
    let Some(close_rel) = text[open + 1..].find(')') else {
        return false;
    };
    let close = open + 1 + close_rel;
    if close <= index {
        return false;
    }
    let state = parse_state(text, tokenizes);
    if let Some(addr) = state
        .addresses
        .iter()
        .find(|a| a.open < index && a.token_end.is_none_or(|te| index < te))
        && (tokenizes || index != addr.open + 1)
    {
        return false;
    }
    break_rereads_parentheses(text, open, false)
}

#[derive(Debug)]
enum Wordless {
    Token(usize),
    Open,
    Word,
}

fn postcss_word_end(bytes: &[u8], j: usize) -> bool {
    let b = bytes[j];
    matches!(
        b,
        b'\t'
            | b'\n'
            | 0x0c
            | b'\r'
            | b' '
            | b'!'
            | b'"'
            | b'#'
            | b'\''
            | b'('
            | b')'
            | b':'
            | b';'
            | b'@'
            | b'['
            | b'\\'
            | b']'
            | b'{'
            | b'}'
    ) || (b == b'/' && bytes.get(j + 1) == Some(&b'*'))
}

fn scss_word_end(bytes: &[u8], j: usize) -> bool {
    postcss_word_end(bytes, j) || bytes[j] == b','
}

fn word_end(text: &str, index: usize, tokenizes: bool) -> usize {
    let bytes = text.as_bytes();
    let mut j = index + 1;
    while j < bytes.len() {
        let end = if tokenizes {
            scss_word_end(bytes, j)
        } else {
            postcss_word_end(bytes, j)
        };
        if end {
            break;
        }
        let ch_len = text[j..].chars().next().map_or(1, char::len_utf8);
        j += ch_len;
    }
    j
}

fn skip_scss_interpolation(text: &str, i: usize, tokenizes: bool) -> usize {
    let bytes = text.as_bytes();
    let mut depth = 0usize;
    let mut j = i + 1;
    while j < bytes.len() {
        match bytes[j] {
            b'\\' => j += 2,
            b'"' | b'\'' => {
                let end = skip_string_raw(text, j);
                j = if end > bytes.len() { bytes.len() } else { end };
            }
            b'{' => {
                depth += 1;
                j += 1;
            }
            b'}' => {
                depth = depth.saturating_sub(1);
                j += 1;
                if depth == 0 {
                    return j;
                }
            }
            b'/' if bytes.get(j + 1) == Some(&b'/') && tokenizes => {
                while j < bytes.len() && !matches!(bytes[j], b'\n' | b'\r' | 0x0c) {
                    j += 1;
                }
            }
            _ => j += 1,
        }
    }
    bytes.len()
}

fn wordless_token_end(
    text: &str,
    index: usize,
    tokenizes: bool,
    ends_on_form_feed: bool,
) -> Wordless {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let b = bytes[index];
    if b == b'"' || b == b'\'' {
        let end = skip_string_raw(text, index);
        if end > len {
            return Wordless::Open;
        }
        return Wordless::Token(end);
    }
    if b == b'/' && bytes.get(index + 1) == Some(&b'*') {
        let Some(close_rel) = text[index + 2..].find("*/") else {
            return Wordless::Open;
        };
        return Wordless::Token(index + 2 + close_rel + 2);
    }
    if tokenizes && b == b'/' && bytes.get(index + 1) == Some(&b'/') {
        let mut j = index + 2;
        while j < len {
            let c = bytes[j];
            if c == b'\n' || c == b'\r' || (ends_on_form_feed && c == 0x0c) {
                return Wordless::Token(j);
            }
            j += 1;
        }
        return Wordless::Open;
    }
    if tokenizes && b == b'#' && bytes.get(index + 1) == Some(&b'{') {
        return Wordless::Token(skip_scss_interpolation(text, index, tokenizes));
    }
    if b == b')' || (tokenizes && b == b',') {
        return Wordless::Token(index + 1);
    }
    if matches!(b, b'\t' | b'\n' | 0x0c | b'\r' | b' ') {
        let mut j = index + 1;
        while j < len && matches!(bytes[j], b'\t' | b'\n' | 0x0c | b'\r' | b' ') {
            j += 1;
        }
        return Wordless::Token(j);
    }
    if b == b'@' {
        let mut j = index + 1;
        while j < len {
            let c = bytes[j];
            if matches!(
                c,
                b'\t'
                    | b'\n'
                    | 0x0c
                    | b'\r'
                    | b' '
                    | b'"'
                    | b'#'
                    | b'\''
                    | b'('
                    | b')'
                    | b'/'
                    | b';'
                    | b'['
                    | b'\\'
                    | b']'
                    | b'{'
                    | b'}'
            ) {
                break;
            }
            j += 1;
        }
        return Wordless::Token(j);
    }
    if matches!(b, b':' | b';' | b'[' | b']' | b'{' | b'}') {
        return Wordless::Token(index + 1);
    }
    if b == b'\\' {
        // Escapes are wordless tokens when they do not cover a line break.
        if let Some(end) = escape_span_end(text, index) {
            return Wordless::Token(end);
        }
        return Wordless::Token(index + 1);
    }
    Wordless::Word
}

struct ParenStep {
    code_end: isize,
    index: usize,
    stepped_in: bool,
}

/// Handles a `(` with the word popped from the tokenizer stack: `url` opens
/// an address token unless a quote/whitespace keeps the parentheses as code.
fn read_popped_parentheses(
    text: &str,
    open_index: usize,
    popped: Option<&str>,
    tokenizes: bool,
    code_end: isize,
) -> Option<ParenStep> {
    if popped == Some("url") && !keeps_parentheses_code(text, open_index, tokenizes) {
        let token_end = if tokenizes {
            scss_token_closing_index(text, open_index + 1)
        } else {
            closing_parenthesis_index(text, open_index + 1)
        }?;
        return Some(ParenStep {
            code_end,
            index: token_end + 1,
            stepped_in: token_end + 1 == open_index + 1,
        });
    }
    let close_index = text[open_index + 1..].find(')').map(|o| open_index + 1 + o);
    let reads_as_code = (open_index as isize) <= code_end
        || close_index.is_none()
        || parentheses_read_as_code(&text[open_index..=close_index.unwrap_or(open_index)]);
    if !reads_as_code {
        return Some(ParenStep {
            code_end,
            index: close_index.map_or(text.len(), |c| c + 1),
            stepped_in: false,
        });
    }
    let new_code_end = if tokenizes || (open_index as isize) <= code_end {
        code_end
    } else {
        close_index.map_or(text.len() as isize, |c| c as isize)
    };
    Some(ParenStep {
        code_end: new_code_end,
        index: open_index + 1,
        stepped_in: true,
    })
}

fn parse_state(text: &str, tokenizes: bool) -> ParseState {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut state = ParseState::default();
    let mut stack: Vec<(usize, &str)> = Vec::new();
    let mut closers: Vec<u8> = Vec::new();
    let mut code_end: isize = -1;
    let mut i = 0usize;
    while i < len {
        let b = bytes[i];
        if b == b'(' {
            let popped = stack.pop();
            let popped_text = popped.map(|(_, t)| t);
            let Some(step) = read_popped_parentheses(text, i, popped_text, tokenizes, code_end)
            else {
                state.open_token = true;
                state.open_group = !closers.is_empty();
                return state;
            };
            if popped_text == Some("url") && !keeps_parentheses_code(text, i, tokenizes) {
                let token_end = if tokenizes {
                    scss_token_closing_index(text, i + 1)
                } else {
                    closing_parenthesis_index(text, i + 1)
                };
                state.addresses.push(AddressToken { open: i, token_end });
            }
            if step.stepped_in {
                closers.push(b')');
            }
            code_end = step.code_end;
            i = step.index;
            continue;
        }
        if b == b')' {
            if closers.last().copied() == Some(b')') {
                closers.pop();
            }
            i += 1;
            continue;
        }
        if b == b'[' {
            closers.push(b']');
            i += 1;
            continue;
        }
        if b == b']' {
            if closers.last().copied() == Some(b']') {
                closers.pop();
            }
            i += 1;
            continue;
        }
        match wordless_token_end(text, i, tokenizes, false) {
            Wordless::Open => {
                state.open_token = true;
                state.open_group = !closers.is_empty();
                return state;
            }
            Wordless::Token(end) => {
                if end > len {
                    state.open_token = true;
                    state.open_group = !closers.is_empty();
                    return state;
                }
                i = end.max(i + 1);
            }
            Wordless::Word => {
                let end = word_end(text, i, tokenizes);
                stack.push((end, &text[i..end]));
                i = end;
            }
        }
    }
    state.open_group = !closers.is_empty();
    state
}

/// Applies span edits in ascending order, shifting later offsets.
pub(super) fn apply_edits(text: &str, edits: &[(usize, usize, String)]) -> String {
    let mut out = text.to_owned();
    let mut sorted: Vec<&(usize, usize, String)> = edits.iter().collect();
    sorted.sort_by_key(|(start, end, _)| (*start, *end));
    let mut offset: isize = 0;
    for (start, end, replacement) in sorted {
        let s = (*start as isize + offset).max(0) as usize;
        let e = (*end as isize + offset).max(0) as usize;
        if s <= e && e <= out.len() && out.is_char_boundary(s) && out.is_char_boundary(e) {
            out.replace_range(s..e, replacement);
            offset += replacement.len() as isize - (e - s) as isize;
        }
    }
    out
}

/// Refuses an edit that leaves an unterminated string/comment/address token or
/// an open parser group where the original selector had none.
pub(super) fn edits_reread_address_refuse(
    selector: &str,
    edits: &[(usize, usize, String)],
    tokenizes: bool,
) -> bool {
    let edited = apply_edits(selector, edits);
    let original = parse_state(selector, tokenizes);
    let rewritten = parse_state(&edited, tokenizes);
    if !original.open_token && rewritten.open_token {
        return true;
    }
    if !original.open_group && rewritten.open_group {
        return true;
    }
    false
}

fn whitespace_after_comma_violates(run: &str, index: usize, expectation: Expectation) -> bool {
    let after_char = run.as_bytes().get(index + 1).copied();
    if expectation.is_always() {
        let one = after_char;
        let two = run.as_bytes().get(index + 2).copied();
        match one {
            None => false,
            Some(b' ') => two.is_some_and(|b| is_whitespace(char::from(b))),
            Some(_) => true,
        }
    } else {
        after_char.is_some_and(|b| is_whitespace(char::from(b)))
    }
}

/// Builds the list-lineness string; a leading comma includes the rule's raw
/// leading whitespace, matching stylelint-stylistic's `listLines`.
pub(super) fn selector_line_check(selector: &str, raw_before: &str, first_comma: usize) -> String {
    if first_comma == 0 {
        format!("{raw_before}{selector}")
    } else {
        selector.to_owned()
    }
}

/// Returns (base, selector, raw_before) candidates from the AST, or raw source
/// scanning when the parser left no rule nodes (fatal-error fallback / partial parse).
pub(super) fn rule_selectors<'a>(
    source: &'a str,
    tree: &Tree<'a>,
    syntax: Syntax,
) -> Vec<(usize, Cow<'a, str>, Cow<'a, str>)> {
    let mut out = Vec::new();
    for node in tree.nodes.iter().skip(1) {
        let Some((_, selector_span)) = node.rule_selector() else {
            continue;
        };
        let (base, selector, raw_before) = selector_slice(source, selector_span);
        out.push((base, Cow::Borrowed(selector), Cow::Borrowed(raw_before)));
    }
    if !out.is_empty() {
        return out;
    }
    for (base, selector, raw_before) in raw_rule_selectors(source, syntax) {
        out.push((base, Cow::Owned(selector), Cow::Owned(raw_before)));
    }
    out
}

/// Scans top-level rule preludes before `{` when no AST rule nodes exist.
fn raw_rule_selectors(source: &str, syntax: Syntax) -> Vec<(usize, String, String)> {
    let scan = scan_selector(source, syntax);
    let mut masked = source.as_bytes().to_vec();
    let len = masked.len();
    for c in &scan.comments {
        let start = c.start.min(len);
        let end = c.end.min(len);
        for b in &mut masked[start..end] {
            *b = b' ';
        }
    }
    for r in scan
        .strings
        .iter()
        .chain(scan.escapes.iter())
        .chain(scan.addresses.iter())
    {
        let start = r.start.min(len);
        let end = r.end.min(len);
        for b in &mut masked[start..end] {
            *b = b' ';
        }
    }
    let mut out = Vec::new();
    let mut statement_start = 0usize;
    let mut i = 0usize;
    while i < len {
        match masked[i] {
            b'{' => {
                let raw = &source[statement_start.min(len)..i];
                let trimmed = raw.trim_matches(is_css_ws_char);
                if !trimmed.is_empty() && !trimmed.starts_with('@') {
                    let lead_len = raw.len() - raw.trim_start_matches(is_css_ws_char).len();
                    let base = statement_start + lead_len;
                    let before_start = raw_css_ws_start(source, base);
                    let raw_before = source.get(before_start..base).unwrap_or("").to_owned();
                    out.push((base, trimmed.to_owned(), raw_before));
                }
                let mut depth = 0usize;
                let mut j = i;
                while j < len {
                    match masked[j] {
                        b'{' => depth += 1,
                        b'}' => {
                            depth = depth.saturating_sub(1);
                            if depth == 0 {
                                j += 1;
                                break;
                            }
                        }
                        _ => {}
                    }
                    j += 1;
                }
                i = j;
                statement_start = i;
            }
            b';' | b'}' => {
                statement_start = i + 1;
                i += 1;
            }
            _ => i += 1,
        }
    }
    out
}

crate::impl_rule_runner!(StylisticSelectorListCommaSpaceAfter, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::StylisticSelectorListCommaSpaceAfter;
    use crate::tester::{FailCase, Tester, reject, reject_messages, reject_start};

    fn reject_starts<'a>(
        code: &'a str,
        fixed: Option<&'a str>,
        warnings: &[(&str, (usize, usize))],
    ) -> FailCase<'a> {
        let messages = warnings.iter().map(|(m, _)| (*m).to_owned()).collect();
        let mut case = reject_messages(code, fixed, messages);
        for (warning, (_, (line, column))) in case.warnings.iter_mut().zip(warnings) {
            warning.span = Some(((*line, *column), None));
        }
        case
    }

    const NAME: &str = StylisticSelectorListCommaSpaceAfter::NAME;

    #[test]
    fn css_always() {
        let pass = &[
            "a, b {}",
            "a, b, c {}",
            "a , b {}",
            "a\n, b {}",
            "a\r\n, b {}",
            "a, b[data-foo=\"tr,tr\"] {}",
            "a:matches(:hover,:focus) {}",
            ":not(:hover,:focus) {}",
            ":root { --foo: 1px; }",
            "html { --foo: 1px; }",
            ":root { --custom-property-set: {} }",
            "html { --custom-property-set: {} }",
            "a/*comment,comment*/, /*comment*/b {}",
        ];
        let fail = vec![
            reject_start(
                "a,b {}",
                Some("a, b {}"),
                "Expected single space after \",\" (@stylistic/selector-list-comma-space-after)",
                (1, 2),
            ),
            reject_start(
                "a,  b {}",
                Some("a, b {}"),
                "Expected single space after \",\" (@stylistic/selector-list-comma-space-after)",
                (1, 2),
            ),
            reject_start(
                "a,\nb {}",
                Some("a, b {}"),
                "Expected single space after \",\" (@stylistic/selector-list-comma-space-after)",
                (1, 2),
            ),
            reject_start(
                "a,\r\nb {}",
                Some("a, b {}"),
                "Expected single space after \",\" (@stylistic/selector-list-comma-space-after)",
                (1, 2),
            ),
            reject_start(
                "a,\tb {}",
                Some("a, b {}"),
                "Expected single space after \",\" (@stylistic/selector-list-comma-space-after)",
                (1, 2),
            ),
            reject_start(
                "a, b,c {}",
                Some("a, b, c {}"),
                "Expected single space after \",\" (@stylistic/selector-list-comma-space-after)",
                (1, 5),
            ),
            reject_start(
                "a, b,  c {}",
                Some("a, b, c {}"),
                "Expected single space after \",\" (@stylistic/selector-list-comma-space-after)",
                (1, 5),
            ),
            reject_start(
                "a/*comment*/,/*comment*/b {}",
                Some("a/*comment*/, /*comment*/b {}"),
                "Expected single space after \",\" (@stylistic/selector-list-comma-space-after)",
                (1, 13),
            ),
            reject_starts(
                "a,b,c {}",
                Some("a, b, c {}"),
                &[
                    (
                        "Expected single space after \",\" (@stylistic/selector-list-comma-space-after)",
                        (1, 2),
                    ),
                    (
                        "Expected single space after \",\" (@stylistic/selector-list-comma-space-after)",
                        (1, 4),
                    ),
                ],
            ),
            reject_starts(
                "a,b,c,d,e,f,g {}",
                Some("a, b, c, d, e, f, g {}"),
                &[
                    (
                        "Expected single space after \",\" (@stylistic/selector-list-comma-space-after)",
                        (1, 2),
                    ),
                    (
                        "Expected single space after \",\" (@stylistic/selector-list-comma-space-after)",
                        (1, 4),
                    ),
                    (
                        "Expected single space after \",\" (@stylistic/selector-list-comma-space-after)",
                        (1, 6),
                    ),
                    (
                        "Expected single space after \",\" (@stylistic/selector-list-comma-space-after)",
                        (1, 8),
                    ),
                    (
                        "Expected single space after \",\" (@stylistic/selector-list-comma-space-after)",
                        (1, 10),
                    ),
                    (
                        "Expected single space after \",\" (@stylistic/selector-list-comma-space-after)",
                        (1, 12),
                    ),
                ],
            ),
            reject_start(
                "[a=\"b\\\\\"],c {}",
                Some("[a=\"b\\\\\"], c {}"),
                "Expected single space after \",\" (@stylistic/selector-list-comma-space-after)",
                (1, 10),
            ),
            reject_start(
                ":is(url(x'y)),c {}",
                Some(":is(url(x'y)), c {}"),
                "Expected single space after \",\" (@stylistic/selector-list-comma-space-after)",
                (1, 14),
            ),
            reject_start(
                "a/*\"*/,c {}",
                Some("a/*\"*/, c {}"),
                "Expected single space after \",\" (@stylistic/selector-list-comma-space-after)",
                (1, 7),
            ),
            {
                let mut case = reject_start(
                    "[a, url a (y,\nz)(b\"c)d\")] {}",
                    Some("[a, url a (y,\nz)(b\"c)d\")] {}"),
                    "Expected single space after \",\" (@stylistic/selector-list-comma-space-after)",
                    (1, 13),
                );
                case.unfixable = true;
                case
            },
            reject_start(
                "[a,url(a(b)c)] {}",
                Some("[a, url(a(b)c)] {}"),
                "Expected single space after \",\" (@stylistic/selector-list-comma-space-after)",
                (1, 3),
            ),
        ];
        Tester::new(NAME, json!(["always"]), pass, &fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn css_never() {
        let pass = &[
            "a,b {}",
            "a,b,c {}",
            "a ,b {}",
            "a\n,b {}",
            "a\r\n,b {}",
            "a,b[data-foo=\"tr, tr\"] {}",
            "a:matches(:hover, :focus) {}",
            ":not(:hover, :focus) {}",
            "a/*comment, comment*/,/*comment*/b {}",
        ];
        let fail = vec![
            reject_start(
                "a, b {}",
                Some("a,b {}"),
                "Unexpected whitespace after \",\" (@stylistic/selector-list-comma-space-after)",
                (1, 2),
            ),
            reject_start(
                "a,  b {}",
                Some("a,b {}"),
                "Unexpected whitespace after \",\" (@stylistic/selector-list-comma-space-after)",
                (1, 2),
            ),
            reject_start(
                "a,\nb {}",
                Some("a,b {}"),
                "Unexpected whitespace after \",\" (@stylistic/selector-list-comma-space-after)",
                (1, 2),
            ),
            reject_start(
                "a,\r\nb {}",
                Some("a,b {}"),
                "Unexpected whitespace after \",\" (@stylistic/selector-list-comma-space-after)",
                (1, 2),
            ),
            reject_start(
                "a,\tb {}",
                Some("a,b {}"),
                "Unexpected whitespace after \",\" (@stylistic/selector-list-comma-space-after)",
                (1, 2),
            ),
            reject_start(
                "a,b, c {}",
                Some("a,b,c {}"),
                "Unexpected whitespace after \",\" (@stylistic/selector-list-comma-space-after)",
                (1, 4),
            ),
            reject_start(
                "a,b,  c {}",
                Some("a,b,c {}"),
                "Unexpected whitespace after \",\" (@stylistic/selector-list-comma-space-after)",
                (1, 4),
            ),
            reject_start(
                "a/*comment*/, /*comment*/b {}",
                Some("a/*comment*/,/*comment*/b {}"),
                "Unexpected whitespace after \",\" (@stylistic/selector-list-comma-space-after)",
                (1, 13),
            ),
            reject_starts(
                "a, b, c {}",
                Some("a,b,c {}"),
                &[
                    (
                        "Unexpected whitespace after \",\" (@stylistic/selector-list-comma-space-after)",
                        (1, 2),
                    ),
                    (
                        "Unexpected whitespace after \",\" (@stylistic/selector-list-comma-space-after)",
                        (1, 5),
                    ),
                ],
            ),
            {
                let mut case = reject_start(
                    "[a, url(a\"b)] {}",
                    Some("[a, url(a\"b)] {}"),
                    "Unexpected whitespace after \",\" (@stylistic/selector-list-comma-space-after)",
                    (1, 3),
                );
                case.unfixable = true;
                case
            },
        ];
        Tester::new(NAME, json!(["never"]), pass, &fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn css_always_single_line() {
        let pass = &["x {}\n,b,c {}", "a, b {}", "a, b {\n}", "a, b {\r\n}"];
        let fail = vec![
            reject_start(
                "a,b {}",
                Some("a, b {}"),
                "Expected single space after \",\" in a single-line list (@stylistic/selector-list-comma-space-after)",
                (1, 2),
            ),
            reject_start(
                "a,b {\n}",
                Some("a, b {\n}"),
                "Expected single space after \",\" in a single-line list (@stylistic/selector-list-comma-space-after)",
                (1, 2),
            ),
            reject_start(
                "a\u{c},b {}",
                Some("a\u{c}, b {}"),
                "Expected single space after \",\" in a single-line list (@stylistic/selector-list-comma-space-after)",
                (1, 3),
            ),
            reject_start(
                "a,b {\r\n}",
                Some("a, b {\r\n}"),
                "Expected single space after \",\" in a single-line list (@stylistic/selector-list-comma-space-after)",
                (1, 2),
            ),
        ];
        Tester::new(NAME, json!(["always-single-line"]), pass, &fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn css_never_single_line() {
        let pass = &["a,b {}", "a,b {\n}", "a,b {\r\n}"];
        let fail = vec![
            reject_start(
                "a, b {}",
                Some("a,b {}"),
                "Unexpected whitespace after \",\" in a single-line list (@stylistic/selector-list-comma-space-after)",
                (1, 2),
            ),
            reject_start(
                "a, b {\n}",
                Some("a,b {\n}"),
                "Unexpected whitespace after \",\" in a single-line list (@stylistic/selector-list-comma-space-after)",
                (1, 2),
            ),
            reject_start(
                "a, b {\r\n}",
                Some("a,b {\r\n}"),
                "Unexpected whitespace after \",\" in a single-line list (@stylistic/selector-list-comma-space-after)",
                (1, 2),
            ),
        ];
        Tester::new(NAME, json!(["never-single-line"]), pass, &fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn css_always_vertical_tab_after_comma() {
        let pass: &[&str] = &[];
        let fail = vec![reject(
            "a,\u{b}b {}",
            Some("a, \u{b}b {}"),
            "Expected single space after \",\" (@stylistic/selector-list-comma-space-after)",
            (1, 2, 1, 3),
        )];
        Tester::new(NAME, json!(["always"]), pass, &fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn css_never_vertical_tab_after_run() {
        let pass: &[&str] = &[];
        let fail = vec![reject(
            "a, \u{b}b {}",
            Some("a,\u{b}b {}"),
            "Unexpected whitespace after \",\" (@stylistic/selector-list-comma-space-after)",
            (1, 2, 1, 3),
        )];
        Tester::new(NAME, json!(["never"]), pass, &fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn less_always() {
        let pass = &[".col( @a,@b ) {}", ".col3( @a,@b ) {}"];
        let fail = Vec::<FailCase>::new();
        Tester::new(
            "@stylistic/less/selector-list-comma-space-after",
            json!(["always"]),
            pass,
            &fail,
        )
        .with_custom_syntax("postcss-less")
        .with_fix(true)
        .test();
    }

    #[test]
    fn scss_always() {
        let pass: &[&str] = &[];
        let fail = vec![reject_start(
            ".a // c\n.b,.c {}",
            Some(".a // c\n.b, .c {}"),
            "Expected single space after \",\" (@stylistic/scss/selector-list-comma-space-after)",
            (2, 3),
        )];
        Tester::new(
            "@stylistic/scss/selector-list-comma-space-after",
            json!(["always"]),
            pass,
            &fail,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }
}
