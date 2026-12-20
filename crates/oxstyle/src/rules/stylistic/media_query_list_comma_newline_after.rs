//! `@stylistic/media-query-list-comma-newline-after` - require a newline or disallow whitespace after media query list commas.
//!
//! Checks commas in `@media` preludes for `"always"`, `"always-multi-line"` and
//! `"never-multi-line"`. The shared media-query scanner and parser model in this file are
//! also used by the `newline-before` and `space-*` comma rules: they match PostCSS's params
//! boundaries, ignore comments, strings, escapes and commas inside `url()` arguments, and
//! keep fix edits from changing how a bare address or parentheses token is read.

use cow_utils::CowUtils;

use oxc_css_parser::Syntax;
use serde_json::Value;

use super::common::{Tree, point, report_charset_warning, span, tree};
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule, utils::is_js_whitespace};

crate::define_oxstyle_rule! {
    /// Require a newline or disallow whitespace after the commas of media query lists.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/media-query-list-comma-newline-after/README.md>
    ///
    /// ### What it does
    ///
    /// Enforces `"always"`, `"always-multi-line"` or `"never-multi-line"` after the commas
    /// of `@media` query lists. The `"always"` forms skip trailing block comments and
    /// comments ending the comma's line; the `"never-multi-line"` form rejects any CSS
    /// whitespace after the comma. Fixes write a newline (or remove the CSS whitespace run)
    /// unless that would change how an address token or one-token parentheses are parsed.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for `"always"`:
    /// ```css
    /// @media screen and (color), projection and (color) {}
    /// ```
    ///
    /// Examples of **correct** code for `"always"`:
    /// ```css
    /// @media screen and (color),
    /// projection and (color) {}
    /// ```
    "@stylistic/media-query-list-comma-newline-after", style, fix = fix;
    #[derive(Debug, Clone, Copy)]
    pub struct StylisticMediaQueryListCommaNewlineAfter {
        /// The primary option, one of `"always"`, `"always-multi-line"` or `"never-multi-line"`.
        expectation: &'static str,
    }
}

impl CssRule for StylisticMediaQueryListCommaNewlineAfter {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let expectation = match primary?.as_str()? {
            "always" => "always",
            "always-multi-line" => "always-multi-line",
            "never-multi-line" => "never-multi-line",
            _ => return None,
        };
        Some(Self { expectation })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        report_charset_warning(ctx, Self::NAME);
        let line_break = super::common::line_break(ctx, ctx.source);
        let tree = tree(ctx);
        let at_rules = media_at_rules(&tree, ctx.syntax);
        let allow_trailing_comments = self.expectation.starts_with("always");
        for (at_rule, analysis) in at_rules {
            let params = at_rule.params;
            let commas = find_list_commas(params, &analysis);
            if commas.is_empty() {
                continue;
            }
            let line_check = list_lines(&at_rule, &analysis, params.starts_with(','));
            // Stylelint evaluates the comma opening the parameters last and reports it first,
            // because its fix writes the raw run behind the at-rule name.
            let edge_idx = commas
                .first()
                .is_some_and(|c| c.comma == 0)
                .then_some(0usize);
            let mut order: Vec<usize> =
                (0..commas.len()).filter(|&i| Some(i) != edge_idx).collect();
            if let Some(e) = edge_idx {
                order.push(e);
            }
            let mut problems: Vec<Problem> = Vec::new();
            for &idx in &order {
                let comma = commas[idx].comma;
                let checked = if allow_trailing_comments {
                    commas[idx].past_comments
                } else {
                    comma
                };
                if !check_after_violation(
                    WsKind::Newline,
                    self.expectation,
                    &analysis.run_string,
                    checked,
                    &line_check,
                    true,
                ) {
                    continue;
                }
                let text = match self.expectation {
                    "always" => "Expected newline after \",\"",
                    "always-multi-line" => "Expected newline after \",\" in a multi-line list",
                    _ => "Unexpected whitespace after \",\" in a multi-line list",
                };
                let abs_index = checked + at_rule.params_start;
                let edit = if self.expectation.starts_with("never") {
                    let run = run_behind(params, comma);
                    Some(EditSpec {
                        start: comma + 1,
                        end: comma + 1 + run.len(),
                        text: String::new(),
                    })
                } else {
                    newline_after_always_edit(params, checked, line_break)
                };
                problems.push(Problem {
                    checked,
                    comma,
                    abs_index,
                    text,
                    edit,
                    edge_fix: None,
                });
            }
            if problems.is_empty() {
                continue;
            }
            let given = resolve_given(params, &problems, &mut |problem_idx, edited, mover| {
                let checked = problems[problem_idx].checked;
                // A break inside one-token parentheses makes PostCSS read them as code, so
                // refuse it when that would leave an unclosed `[` or `{` group open.
                !self.expectation.starts_with("always")
                    || !break_at_rereads_parentheses(edited, mover(checked), true)
            });
            report_problems(ctx, Self::NAME, &at_rule, &problems, &given);
        }
    }
}

crate::impl_rule_runner!(StylisticMediaQueryListCommaNewlineAfter, run_once);

// ---------------------------------------------------------------------------
// Shared media query list comma helpers (also used by the sibling rules).
// ---------------------------------------------------------------------------

/// A `@media` at-rule's parameters, split the way PostCSS does from `raws.afterName`.
#[derive(Debug, Clone, Copy)]
pub(super) struct MediaAtRule<'a> {
    pub name: &'a str,
    pub params: &'a str,
    pub after_name: &'a str,
    pub params_start: usize,
}

/// Finds the end of an at-rule's parameters as PostCSS reads them from the source.
///
/// `oxc_css_parser` stops at a `{` inside parentheses, while PostCSS keeps `{...}` inside
/// an open parenthesis group in the prelude; scanning to the first top-level `{`, `;` or
/// `}` recovers the full params and keeps spans valid for the original source.
fn media_params_end(source: &str, start: usize) -> usize {
    let bytes = source.as_bytes();
    let len = bytes.len();
    let mut i = start.min(len);
    let mut paren_depth = 0usize;
    let mut bracket_depth = 0usize;
    let mut end = len;
    while i < len {
        let b = bytes[i];
        if b == b'"' || b == b'\'' {
            i = skip_quoted_region(source, i, len);
            continue;
        }
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            i = source[i + 2..].find("*/").map_or(len, |r| i + 2 + r + 2);
            continue;
        }
        if b == b'\\' {
            if let Some(l) = escape_span_len(source, i, len) {
                i += l;
                continue;
            }
            i += 1;
            continue;
        }
        match b {
            b'(' => paren_depth += 1,
            b')' => paren_depth = paren_depth.saturating_sub(1),
            b'[' => bracket_depth += 1,
            b']' => bracket_depth = bracket_depth.saturating_sub(1),
            b'{' | b';' | b'}' if paren_depth == 0 && bracket_depth == 0 => {
                end = i;
                break;
            }
            _ => {}
        }
        i += 1;
    }
    let mut end = end.min(len);
    while end > start && is_css_ws(bytes[end - 1]) {
        end -= 1;
    }
    end
}

/// Collects every `@media` at-rule (`media` in any case) and analyzes its parameters.
pub(super) fn media_at_rules<'a>(
    tree: &Tree<'a>,
    syntax: Syntax,
) -> Vec<(MediaAtRule<'a>, Analysis)> {
    let source = tree.source;
    let mut out = Vec::new();
    for node in tree.nodes.iter().skip(1) {
        let Some(at_rule) = node.at_rule() else {
            continue;
        };
        if !at_rule.name.eq_ignore_ascii_case("media") {
            continue;
        }
        let raw_start = at_rule.name_span.end as usize;
        let params_end = media_params_end(source, raw_start);
        if params_end <= raw_start {
            continue;
        }
        let segment = source.get(raw_start..params_end).unwrap_or("");
        let mut offset = 0usize;
        let bytes = segment.as_bytes();
        // PostCSS files whitespace and comments between `@media` and its params in
        // `raws.afterName`; skip both so params starts at the first real token.
        loop {
            while offset < bytes.len() {
                let b = bytes[offset];
                if b == b' ' || b == b'\t' || b == b'\n' || b == b'\r' || b == 0x0c {
                    offset += 1;
                } else {
                    break;
                }
            }
            if offset + 1 < bytes.len()
                && bytes[offset] == b'/'
                && bytes[offset + 1] == b'*'
                && let Some(rel) = segment[offset + 2..].find("*/")
            {
                offset += 2 + rel + 2;
                continue;
            }
            break;
        }
        let params_start = raw_start + offset;
        let params = source.get(params_start..params_end).unwrap_or("");
        let after_name = source.get(raw_start..params_start).unwrap_or("");
        if params.is_empty() {
            continue;
        }
        let at_rule_info = MediaAtRule {
            name: at_rule.name,
            params,
            after_name,
            params_start,
        };
        let analysis = analyze(params, syntax);
        out.push((at_rule_info, analysis));
    }
    out
}

/// A comment found in a node's text, in byte offsets.
#[derive(Debug, Clone, Copy)]
pub(super) struct CommentSpan {
    pub start: usize,
    pub end: usize,
    pub inline: bool,
}

/// A replacement edit indexed in a node's text.
#[derive(Debug, Clone)]
pub(super) struct EditSpec {
    pub start: usize,
    pub end: usize,
    pub text: String,
}

/// The text copies and comment spans the media query list rules scan.
pub(super) struct Analysis {
    /// Original text with escapes masked; used to read whitespace runs and trailing comments.
    pub run_string: String,
    /// Comments blanked, strings masked and escapes masked; used to find commas and calls.
    pub search_string: String,
    pub comments: Vec<CommentSpan>,
}

struct UrlCall {
    open: usize,
    quoted: bool,
}

pub(super) fn is_css_ws(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0c)
}

fn is_js_ws_byte_not_nl(b: u8) -> bool {
    b != b'\n' && is_js_whitespace(char::from(b))
}

fn is_ident_start_byte(b: u8) -> bool {
    b.is_ascii_alphabetic() || matches!(b, b'_' | b'-' | b'\\') || b >= 0x80
}

fn is_ident_code_point_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-') || b >= 0x80
}

fn read_ident_char_local(text: &str, index: usize, end: usize) -> Option<(char, usize)> {
    let bytes = text.as_bytes();
    if index >= end {
        return None;
    }
    if bytes[index] != b'\\' {
        let ch = text.get(index..end)?.chars().next()?;
        return Some((ch, index + ch.len_utf8()));
    }
    let next = index + 1;
    if next >= end || matches!(bytes[next], b'\n' | b'\r' | 0x0c) {
        return None;
    }
    if bytes[next].is_ascii_hexdigit() {
        let mut j = next;
        let mut count = 0;
        while j < end && count < 6 && bytes[j].is_ascii_hexdigit() {
            j += 1;
            count += 1;
        }
        let code = u32::from_str_radix(&text[next..j], 16).ok().unwrap_or(0);
        let ch = char::from_u32(code)
            .filter(|c| *c != '\0')
            .unwrap_or('\u{fffd}');
        if j < end {
            if bytes[j] == b'\r' && j + 1 < end && bytes[j + 1] == b'\n' {
                j += 2;
            } else if is_css_ws(bytes[j]) {
                j += 1;
            }
        }
        return Some((ch, j));
    }
    let ch = text.get(next..end)?.chars().next()?;
    Some((ch, next + ch.len_utf8()))
}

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
        let (ch, next) = read_ident_char_local(text, i, end)?;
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
    while j < end && is_css_ws(bytes[j]) {
        j += 1;
    }
    let quoted = j < end && (bytes[j] == b'"' || bytes[j] == b'\'');
    Some(UrlCall { open, quoted })
}

fn skip_quoted_region(text: &str, start: usize, end: usize) -> usize {
    let bytes = text.as_bytes();
    let q = bytes[start];
    let mut i = start + 1;
    while i < end {
        if bytes[i] == b'\\' {
            i = (i + 2).min(end);
            continue;
        }
        if bytes[i] == q {
            return i + 1;
        }
        i += 1;
    }
    end
}

fn inline_end(text: &str, start: usize, end: usize, syntax: Syntax) -> usize {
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

fn escape_span_len(text: &str, i: usize, end: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    if i >= end || bytes[i] != b'\\' {
        return None;
    }
    let next = i + 1;
    if next >= end {
        return None;
    }
    if matches!(bytes[next], b'\n' | b'\r' | 0x0c) {
        return None;
    }
    if bytes[next] == b'/' && next + 1 < end && bytes[next + 1] == b'*' {
        return None;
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
            } else if is_css_ws(bytes[j]) {
                j += 1;
            }
        }
        return Some(j - i);
    }
    let ch_len = text
        .get(next..end)
        .and_then(|s| s.chars().next())
        .map_or(1, char::len_utf8);
    Some(1 + ch_len)
}

fn first_close_paren(text: &str, start: usize, end: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut i = start;
    while i < end {
        if bytes[i] == b')' {
            let mut backslashes = 0usize;
            let mut j = i;
            while j > 0 && bytes[j - 1] == b'\\' {
                backslashes += 1;
                j -= 1;
            }
            if backslashes.is_multiple_of(2) {
                return Some(i);
            }
        }
        i += 1;
    }
    None
}

type ScanRegions = (Vec<CommentSpan>, Vec<(usize, usize)>, Vec<(usize, usize)>);

fn scan_regions(text: &str, syntax: Syntax) -> ScanRegions {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut comments = Vec::new();
    let mut strings = Vec::new();
    let mut addresses = Vec::new();
    let mut i = 0usize;
    while i < len {
        let b = bytes[i];
        if b == b'"' || b == b'\'' {
            let end = skip_quoted_region(text, i, len);
            strings.push((i, end));
            i = end;
            continue;
        }
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            let end = text[i + 2..].find("*/").map_or(len, |r| i + 2 + r + 2);
            comments.push(CommentSpan {
                start: i,
                end,
                inline: false,
            });
            i = end;
            continue;
        }
        if syntax != Syntax::Css && b == b'/' && i + 1 < len && bytes[i + 1] == b'/' {
            let end = inline_end(text, i, len, syntax);
            comments.push(CommentSpan {
                start: i,
                end,
                inline: true,
            });
            i = end;
            continue;
        }
        if is_ident_start_byte(b)
            && let Some(call) = match_url_call(text, i, len)
        {
            let open = call.open;
            if call.quoted {
                let mut j = open + 1;
                while j < len && is_css_ws(bytes[j]) {
                    j += 1;
                }
                if j < len && (bytes[j] == b'"' || bytes[j] == b'\'') {
                    let end = skip_quoted_region(text, j, len);
                    strings.push((j, end));
                    i = end;
                    continue;
                }
            } else if let Some(close) = first_close_paren(text, open + 1, len) {
                addresses.push((open, close + 1));
                i = close + 1;
                continue;
            }
        }
        if b == b'\\' {
            if let Some(l) = escape_span_len(text, i, len) {
                i += l;
                continue;
            }
            i += 1;
            continue;
        }
        i += 1;
    }
    (comments, strings, addresses)
}

fn mask_comments(text: &str, comments: &[CommentSpan]) -> String {
    if comments.is_empty() {
        return text.to_owned();
    }
    let mut bytes = text.as_bytes().to_vec();
    for c in comments {
        for b in &mut bytes[c.start..c.end] {
            if *b != b'\n' && *b != b'\r' {
                *b = b' ';
            }
        }
    }
    String::from_utf8(bytes).unwrap_or_else(|_| text.to_owned())
}

fn mask_strings(text: &str, strings: &[(usize, usize)], addresses: &[(usize, usize)]) -> String {
    if strings.is_empty() && addresses.is_empty() {
        return text.to_owned();
    }
    let mut bytes = text.as_bytes().to_vec();
    for &(start, end) in strings {
        for b in &mut bytes[start..end] {
            *b = b'?';
        }
    }
    for &(start, end) in addresses {
        for b in &mut bytes[start..end] {
            if *b == b'"' || *b == b'\'' {
                *b = b'?';
            }
        }
    }
    String::from_utf8(bytes).unwrap_or_else(|_| text.to_owned())
}

fn mask_escapes(text: &str, escapes: &[(usize, usize)], terminator_stays: bool) -> String {
    if escapes.is_empty() {
        return text.to_owned();
    }
    let mut bytes = text.as_bytes().to_vec();
    for &(start, end) in escapes {
        let span_len = end - start;
        let mut terminator_len = 0usize;
        if span_len > 2 {
            let mut t = end;
            while t > start && is_css_ws(bytes[t - 1]) {
                t -= 1;
            }
            terminator_len = end - t;
            if terminator_len > 0 {
                let term = &text[t..end];
                if !(terminator_stays || term.contains('\n') || term.contains('\r')) {
                    terminator_len = 0;
                }
            }
        }
        let mask_end = end - terminator_len;
        for b in &mut bytes[start..mask_end] {
            *b = b'x';
        }
    }
    String::from_utf8(bytes).unwrap_or_else(|_| text.to_owned())
}

/// Builds the same-length search and run copies of a node's text.
///
/// Comments become spaces, strings and quotes inside addresses become `?`, and escapes become
/// `x`; `run_string` keeps its escapes masked but leaves whitespace as written so escaped
/// spaces are not mistaken for a run. All copies preserve byte offsets.
fn analyze(text: &str, syntax: Syntax) -> Analysis {
    let (comments, strings, addresses) = scan_regions(text, syntax);
    let mut escapes = Vec::new();
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut skip_spans: Vec<(usize, usize)> = Vec::new();
    for c in &comments {
        skip_spans.push((c.start, c.end));
    }
    for &s in &strings {
        skip_spans.push(s);
    }
    skip_spans.sort_by_key(|s| s.0);
    let mut span_idx = 0usize;
    let mut i = 0usize;
    while i < len {
        while span_idx < skip_spans.len() && skip_spans[span_idx].1 <= i {
            span_idx += 1;
        }
        if span_idx < skip_spans.len() && skip_spans[span_idx].0 <= i && i < skip_spans[span_idx].1
        {
            i = skip_spans[span_idx].1;
            continue;
        }
        if bytes[i] == b'\\'
            && let Some(l) = escape_span_len(text, i, len)
        {
            escapes.push((i, i + l));
            i += l;
            continue;
        }
        i += 1;
    }
    let blanked = mask_comments(text, &comments);
    let masked_strings = mask_strings(&blanked, &strings, &addresses);
    let search_string = mask_escapes(&masked_strings, &escapes, false);
    let run_string = mask_escapes(text, &escapes, true);
    Analysis {
        run_string,
        search_string,
        comments,
    }
}

/// A comma of a media query list and the index checks move to past its trailing comments.
#[derive(Debug, Clone, Copy)]
pub(super) struct ListComma {
    pub comma: usize,
    pub past_comments: usize,
}

fn opens_no_identifier(run: &str) -> bool {
    let bytes = run.as_bytes();
    if bytes.is_empty() {
        return false;
    }
    if bytes == b"-" {
        return true;
    }
    if bytes[0] == b'-' {
        return bytes.get(1).is_some_and(u8::is_ascii_digit);
    }
    bytes[0].is_ascii_digit()
}

/// Finds argument spans of calls whose commas are not list commas.
///
/// A `(` opens a call only behind an identifier that is not a number or a media query
/// combinator (`and`, `not`, `only`, `or`); the name is read over the masked copy, matching
/// `findFunctionArgumentSpans` in stylelint-stylistic.
fn excluded_function_argument_spans(search: &str) -> Vec<(usize, usize)> {
    let bytes = search.as_bytes();
    let len = bytes.len();
    let mut spans = Vec::new();
    let mut openings: Vec<Option<(usize, String)>> = Vec::new();
    let mut index = 0usize;
    let mut run_start: Option<usize> = None;
    let mut run_end: isize = -1;
    while index < len {
        let b = bytes[index];
        if b == b'(' {
            let name = if let Some(start) = run_start {
                let run = &search[start..index];
                if opens_no_identifier(run) {
                    String::new()
                } else {
                    run.cow_to_ascii_lowercase().into_owned()
                }
            } else if index > 0 && bytes[index - 1] == b'%' && run_end != (index as isize - 1) {
                "%".to_owned()
            } else {
                String::new()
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
        } else if b == b')' {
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
        } else if is_ident_code_point_byte(b) {
            if run_start.is_none() {
                run_start = Some(index);
            }
            index += 1;
        } else {
            if run_start.is_some() {
                run_end = index as isize;
            }
            run_start = None;
            index += 1;
        }
    }
    for (start, name) in openings.into_iter().flatten() {
        spans.push((start, len, name));
    }
    spans
        .into_iter()
        .filter(|(_, _, name)| !matches!(name.as_str(), "and" | "not" | "only" | "or"))
        .map(|(start, end, _)| (start, end))
        .collect()
}

/// Finds the commas of a media query list and computes each comma's trailing-comment index.
///
/// The loop mirrors `mediaQueryListCommaWhitespaceChecker`: it adds a leading block comment's
/// match length to the comma index (so `past_comments` ends on the comment's last character,
/// where warnings are reported) and moves past an inline comment that closes inside params.
pub(super) fn find_list_commas(params: &str, analysis: &Analysis) -> Vec<ListComma> {
    let function_arguments = excluded_function_argument_spans(&analysis.search_string);
    let search = analysis.search_string.as_bytes();
    let mut commas = Vec::new();
    for (comma, &byte) in search.iter().enumerate() {
        if byte != b',' {
            continue;
        }
        if function_arguments
            .iter()
            .any(|&(start, end)| comma >= start && comma < end)
        {
            continue;
        }
        let mut index = comma;
        loop {
            let rest_start = index + 1;
            if rest_start > params.len() {
                break;
            }
            let rest = &params[rest_start..];
            let rb = rest.as_bytes();
            let mut k = 0usize;
            while k < rb.len() && is_js_ws_byte_not_nl(rb[k]) {
                k += 1;
            }
            if k + 1 < rb.len()
                && rb[k] == b'/'
                && rb[k + 1] == b'*'
                && let Some(rel) = rest[k + 2..].find("*/")
            {
                let match_len = k + 2 + rel + 2;
                index += match_len;
                continue;
            }
            break;
        }
        let rest_start = index + 1;
        if rest_start <= params.len() {
            let rest = &params[rest_start..];
            let rb = rest.as_bytes();
            let mut k = 0usize;
            while k < rb.len() && is_js_ws_byte_not_nl(rb[k]) {
                k += 1;
            }
            if k + 1 < rb.len() && rb[k] == b'/' && rb[k + 1] == b'/' {
                let comment_start = rest_start + k;
                if let Some(c) = analysis
                    .comments
                    .iter()
                    .find(|c| c.inline && c.start == comment_start)
                    && c.end < params.len()
                {
                    index = c.end - 1;
                }
            }
        }
        commas.push(ListComma {
            comma,
            past_comments: index,
        });
    }
    commas
}

fn is_single_line_upstream(text: &str) -> bool {
    !text.as_bytes().contains(&b'\n')
}

fn asks_of(expectation: &str, line_check: &str) -> bool {
    if expectation.ends_with("-single-line") {
        is_single_line_upstream(line_check)
    } else if expectation.ends_with("-multi-line") {
        !is_single_line_upstream(line_check)
    } else {
        true
    }
}

#[derive(Clone, Copy)]
pub(super) enum WsKind {
    Space,
    Newline,
}

fn is_ws_char(c: char) -> bool {
    matches!(c, ' ' | '\n' | '\t' | '\r' | '\u{000c}')
}

fn char_before(text: &str, index: usize) -> Option<char> {
    if index == 0 || index > text.len() {
        return None;
    }
    text.get(..index)?.chars().next_back()
}

fn two_chars_before(text: &str, index: usize) -> Option<char> {
    let mut chars = text.get(..index)?.chars().rev();
    chars.next()?;
    chars.next()
}

/// Mirrors `whitespaceChecker.after`/`afterOneOnly`: returns true when the text at `index`
/// violates the configured expectation.
pub(super) fn check_after_violation(
    kind: WsKind,
    expectation: &str,
    source: &str,
    index: usize,
    line_check: &str,
    only_one: bool,
) -> bool {
    if !asks_of(expectation, line_check) {
        return false;
    }
    let bytes = source.as_bytes();
    if expectation.starts_with("always") {
        let one = bytes.get(index + 1).copied();
        let two = bytes.get(index + 2).copied();
        let three = bytes.get(index + 3).copied();
        let Some(one) = one else {
            return false;
        };
        match kind {
            WsKind::Newline => {
                if one == b'\r'
                    && two == Some(b'\n')
                    && (only_one || three.is_none_or(|byte| !is_css_ws(byte)))
                {
                    return false;
                }
                if one == b'\n' && (only_one || two.is_none_or(|byte| !is_css_ws(byte))) {
                    return false;
                }
                true
            }
            WsKind::Space => {
                !(one == b' ' && (only_one || two.is_none_or(|byte| !is_css_ws(byte))))
            }
        }
    } else {
        bytes.get(index + 1).is_some_and(|b| is_css_ws(*b))
    }
}

/// Mirrors `whitespaceChecker.before`/`beforeAllowingIndentation`: `text_before` is prepended
/// so a delimiter opening a node's text is checked against the raw run beside it.
pub(super) fn check_before_violation(
    kind: WsKind,
    expectation: &str,
    source: &str,
    index: usize,
    line_check: &str,
    only_one: bool,
    allow_indent: bool,
    text_before: &str,
) -> bool {
    if !asks_of(expectation, line_check) {
        return false;
    }
    let mut combined = String::with_capacity(text_before.len() + source.len());
    combined.push_str(text_before);
    combined.push_str(source);
    let idx = index + text_before.len();
    if expectation.starts_with("always") {
        if allow_indent {
            let bytes = combined.as_bytes();
            let mut i = idx;
            loop {
                if i == 0 {
                    return true;
                }
                i -= 1;
                match bytes[i] {
                    b'\n' => return false,
                    b'\t' | b' ' => continue,
                    _ => return true,
                }
            }
        }
        let one = char_before(&combined, idx);
        let two = two_chars_before(&combined, idx);
        !(matches!(kind, WsKind::Space)
            && one == Some(' ')
            && (only_one || two.is_none_or(|character| !is_ws_char(character))))
    } else {
        char_before(&combined, idx).is_some_and(is_ws_char)
    }
}

/// Returns the text whose lineness a `-single-line`/`-multi-line` option asks of.
///
/// When the list opens with a comma, `raws.afterName` belongs inside the list, so the
/// at-rule's raw prefix is prepended to the masked params.
pub(super) fn list_lines(
    at_rule: &MediaAtRule<'_>,
    analysis: &Analysis,
    opens_with_comma: bool,
) -> String {
    if !opens_with_comma {
        return analysis.run_string.clone();
    }
    let mut out = String::with_capacity(at_rule.after_name.len() + analysis.run_string.len());
    out.push_str(at_rule.after_name);
    out.push_str(&analysis.run_string);
    out
}

/// CSS whitespace run after the delimiter at `index` (` \t\n\r\f`, not vertical tab).
pub(super) fn run_behind(text: &str, index: usize) -> &str {
    let bytes = text.as_bytes();
    let mut i = (index + 1).min(bytes.len());
    while i < bytes.len() && is_css_ws(bytes[i]) {
        i += 1;
    }
    text.get(index + 1..i).unwrap_or("")
}

/// CSS whitespace run in front of the delimiter at `index`.
pub(super) fn run_in_front(text: &str, index: usize) -> &str {
    let bytes = text.as_bytes();
    let end = index.min(bytes.len());
    let mut start = end;
    while start > 0 && is_css_ws(bytes[start - 1]) {
        start -= 1;
    }
    text.get(start..end).unwrap_or("")
}

pub(super) fn trailing_spaces_tabs_of(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut i = bytes.len();
    while i > 0 && matches!(bytes[i - 1], b' ' | b'\t') {
        i -= 1;
    }
    s[i..].to_owned()
}

pub(super) fn trailing_css_ws_len(s: &str) -> usize {
    let bytes = s.as_bytes();
    let mut i = bytes.len();
    while i > 0 && is_css_ws(bytes[i - 1]) {
        i -= 1;
    }
    bytes.len() - i
}

fn starts_with_line_break_past_css_ws(s: &str) -> bool {
    let bytes = s.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b' ' | b'\t' | 0x0c => i += 1,
            b'\r' if i + 1 >= bytes.len() || bytes[i + 1] != b'\n' => i += 1,
            b'\r' | b'\n' => return true,
            _ => return false,
        }
    }
    false
}

fn leading_ws_without_break_len(s: &str) -> usize {
    let bytes = s.as_bytes();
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

/// Builds the `"always"` fix after a comma: keep an existing break past horizontal
/// whitespace, or insert one before the trailing whitespace.
pub(super) fn newline_after_always_edit(
    params: &str,
    checked: usize,
    line_break: &str,
) -> Option<EditSpec> {
    let rest = params.get(checked + 1..)?;
    if starts_with_line_break_past_css_ws(rest) {
        let lead = leading_ws_without_break_len(rest);
        if lead > 0 {
            Some(EditSpec {
                start: checked + 1,
                end: checked + 1 + lead,
                text: String::new(),
            })
        } else {
            None
        }
    } else {
        Some(EditSpec {
            start: checked + 1,
            end: checked + 1,
            text: line_break.to_owned(),
        })
    }
}

/// One reported comma problem, its local edit and optional raw edge edit.
pub(super) struct Problem {
    pub checked: usize,
    pub comma: usize,
    pub abs_index: usize,
    pub text: &'static str,
    pub edit: Option<EditSpec>,
    pub edge_fix: Option<EditSpec>,
}

pub(super) fn apply_edits_specs(text: &str, edits: &[EditSpec]) -> String {
    let mut sorted: Vec<&EditSpec> = edits.iter().collect();
    sorted.sort_by_key(|edit| std::cmp::Reverse(edit.start));
    let mut out = text.to_owned();
    for e in sorted {
        if e.start <= e.end && e.end <= out.len() {
            out.replace_range(e.start..e.end, &e.text);
        }
    }
    out
}

pub(super) fn mover_over(edits: &[EditSpec], backward: bool) -> impl Fn(usize) -> usize + '_ {
    let mut sorted: Vec<&EditSpec> = edits.iter().collect();
    sorted.sort_by_key(|e| e.start);
    let mut bounds: Vec<(i64, isize)> = Vec::new();
    let mut off: isize = 0;
    for e in sorted {
        let delta = e.text.len() as isize - (e.end as isize - e.start as isize);
        let boundary = if backward {
            e.start as isize + off + e.text.len() as isize
        } else {
            e.end as isize
        };
        bounds.push((boundary as i64, if backward { -delta } else { delta }));
        off += delta;
    }
    move |index: usize| {
        let mut moved = index as isize;
        for &(boundary, shift) in &bounds {
            if index as i64 >= boundary {
                moved += shift;
            }
        }
        moved.max(0) as usize
    }
}

/// Decides which fixes of one at-rule may be applied together.
///
/// Mirrors Stylelint's `writesGiven`: a fix is refused when the writes given so far make it
/// reread an address token or fail its guard, and the loop repeats so a fix refused alone can
/// become valid after another comma's write changes the text. Warnings are still reported.
type HoldsFn<'a> = dyn FnMut(usize, &str, &dyn Fn(usize) -> usize) -> bool + 'a;

pub(super) fn resolve_given(
    params: &str,
    problems: &[Problem],
    holds: &mut HoldsFn<'_>,
) -> Vec<bool> {
    let mut given = vec![false; problems.len()];
    let mut written: Vec<EditSpec> = Vec::new();
    let mut is_growing = true;
    while is_growing {
        is_growing = false;
        for i in 0..problems.len() {
            if given[i] {
                continue;
            }
            let Some(edit) = problems[i].edit.clone() else {
                continue;
            };
            let mut asked = written.clone();
            asked.push(edit);
            if edits_reread_an_address(params, &asked) {
                continue;
            }
            let allowed = {
                let edited = apply_edits_specs(params, &written);
                let mover = mover_over(&written, false);
                holds(i, &edited, &mover)
            };
            if !allowed {
                continue;
            }
            written = asked;
            given[i] = true;
            is_growing = true;
        }
    }
    given
}

/// Reports a node's comma problems, edge comma first, attaching only the fixes `given` allows.
pub(super) fn report_problems(
    ctx: &mut LintContext<'_>,
    rule_name: &'static str,
    at_rule: &MediaAtRule<'_>,
    problems: &[Problem],
    given: &[bool],
) {
    let mut report_order: Vec<usize> = Vec::new();
    let edge_pos = problems.iter().position(|p| p.comma == 0);
    if let Some(edge) = edge_pos {
        report_order.push(edge);
    }
    for i in 0..problems.len() {
        if Some(i) != edge_pos {
            report_order.push(i);
        }
    }
    for i in report_order {
        let p = &problems[i];
        let fix = if given[i] {
            if let Some(edge) = &p.edge_fix {
                Some(Fix::single(span(edge.start, edge.end), edge.text.clone()))
            } else {
                p.edit.as_ref().map(|e| {
                    Fix::single(
                        span(e.start + at_rule.params_start, e.end + at_rule.params_start),
                        e.text.clone(),
                    )
                })
            }
        } else {
            None
        };
        ctx.report_with_fix(rule_name, point(p.abs_index), p.text, fix);
    }
}

/// Rejects an edit that changes the character escaped by a trailing odd backslash.
///
/// PostCSS keeps a backslash before whitespace as part of the word, while the grammar reads
/// `a\,b` as an escaped comma; removing a break after `b\` or inserting a space before a
/// comma would change the token, so the warning stays unfixed.
pub(super) fn edit_keeps_escaped_character(
    text: &str,
    start: usize,
    end: usize,
    written: &str,
) -> bool {
    let cb = text.get(..start).unwrap_or("").as_bytes();
    let mut i = cb.len();
    while i > 0 && cb[i - 1] == b'\\' {
        i -= 1;
    }
    let backslashes = cb.len() - i;
    if backslashes % 2 == 0 {
        return true;
    }
    let existing = text.get(start..).and_then(|s| s.chars().next());
    let mut combined = String::with_capacity(written.len() + text.len().saturating_sub(end));
    combined.push_str(written);
    combined.push_str(text.get(end..).unwrap_or(""));
    let replacement_first = combined.chars().next();
    existing == replacement_first
}

/// Whether `text`, after trimming CSS whitespace, ends inside a `//` comment.
///
/// Used to leave a comma behind an inline comment alone when a fix would pull the comma
/// into the comment's line; plain CSS spells no inline comments and always returns false.
pub(super) fn ends_with_inline_comment(text: &str, syntax: Syntax) -> bool {
    if syntax == Syntax::Css {
        return false;
    }
    let bytes = text.as_bytes();
    let mut end = bytes.len();
    while end > 0 && is_css_ws(bytes[end - 1]) {
        end -= 1;
    }
    let trimmed = text.get(..end).unwrap_or("");
    let analysis = analyze(trimmed, syntax);
    analysis
        .comments
        .iter()
        .any(|c| c.inline && c.end == trimmed.len())
}

// ---------------------------------------------------------------------------
// Minimal parse model used for address/parentheses fix guards.
//
// Mirrors the plain-CSS PostCSS tokenizer's word stack and parser cuts closely enough to
// answer whether an edit changes which parentheses are `url()` address tokens, whether a
// code group is left open, or whether a comma/colon changes call context. Fixes are only
// accepted when both the original and edited texts read the same way.
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CallKind {
    Inside,
    Outside,
    Unknown,
}

#[derive(Debug, Clone)]
struct Cut {
    character: char,
    index: usize,
    call: CallKind,
    groups: usize,
    top: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ParseOpen {
    Group,
    Token,
}

#[derive(Debug, Clone)]
struct ParseRead {
    cuts: Vec<Cut>,
    open: Option<ParseOpen>,
    spans: Vec<(usize, usize)>,
    tokens: Vec<(usize, usize)>,
    address_openings: Vec<usize>,
    address_tokens: Vec<(usize, usize)>,
}

fn parentheses_read_as_code(text: &str, open: usize, close: usize) -> bool {
    let end = (close + 1).min(text.len());
    let slice = text.get(open..end).unwrap_or("");
    let bytes = slice.as_bytes();
    if bytes.len() < 2 {
        return false;
    }
    bytes[1..]
        .iter()
        .any(|b| matches!(*b, b'\r' | b'\n' | b'"' | b'\'' | b'(' | b'/' | b'\\'))
}

fn keeps_parentheses_code(text: &str, open: usize) -> bool {
    let bytes = text.as_bytes();
    let Some(&b) = bytes.get(open + 1) else {
        return false;
    };
    matches!(b, b'\t' | b'\n' | 0x0c | b'\r' | b' ' | b'"' | b'\'')
}

fn closing_parenthesis_index(text: &str, open: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut index = open;
    while index < bytes.len() {
        if bytes[index] == b')' {
            let mut backslashes = 0usize;
            let mut j = index;
            while j > 0 && bytes[j - 1] == b'\\' {
                backslashes += 1;
                j -= 1;
            }
            if backslashes.is_multiple_of(2) {
                return Some(index);
            }
        }
        index += 1;
    }
    None
}

fn skip_string_upstream(text: &str, open: usize) -> usize {
    let bytes = text.as_bytes();
    let quote = bytes[open];
    let mut i = open + 1;
    while i < bytes.len() && bytes[i] != quote {
        i += if bytes[i] == b'\\' { 2 } else { 1 };
    }
    i + 1
}

fn word_end(text: &str, index: usize) -> usize {
    let bytes = text.as_bytes();
    let mut i = index + 1;
    while i < bytes.len() {
        let b = bytes[i];
        if matches!(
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
        ) || (b == b'/' && bytes.get(i + 1) == Some(&b'*'))
        {
            break;
        }
        i += 1;
    }
    i
}

enum Wordless {
    End(usize),
    OpenToken,
    NotWord,
}

fn wordless_token_end(text: &str, index: usize) -> Wordless {
    let bytes = text.as_bytes();
    let b = bytes[index];
    if b == b'"' || b == b'\'' {
        let end = skip_string_upstream(text, index);
        if end > bytes.len() {
            return Wordless::OpenToken;
        }
        return Wordless::End(end);
    }
    if b == b'/' && bytes.get(index + 1) == Some(&b'*') {
        return match text[index + 2..].find("*/") {
            Some(rel) => Wordless::End(index + 2 + rel + 2),
            None => Wordless::OpenToken,
        };
    }
    if b == b')' {
        return Wordless::End(index + 1);
    }
    if matches!(b, b'\t' | b'\n' | 0x0c | b'\r' | b' ') {
        let mut i = index + 1;
        while i < bytes.len() && matches!(bytes[i], b'\t' | b'\n' | 0x0c | b'\r' | b' ') {
            i += 1;
        }
        return Wordless::End(i);
    }
    if b == b'@' {
        let mut i = index + 1;
        while i < bytes.len() {
            let c = bytes[i];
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
            i += 1;
        }
        return Wordless::End(i);
    }
    if matches!(b, b':' | b';' | b'[' | b']' | b'{' | b'}') {
        return Wordless::End(index + 1);
    }
    if b == b'\\' {
        let mut i = index;
        let mut count = 0;
        while i < bytes.len() && bytes[i] == b'\\' {
            i += 1;
            count += 1;
        }
        if count % 2 == 0 {
            return Wordless::End(i);
        }
        if i < bytes.len() {
            let c = bytes[i];
            if c.is_ascii_hexdigit() {
                let mut n = 0;
                while i < bytes.len() && n < 6 && bytes[i].is_ascii_hexdigit() {
                    i += 1;
                    n += 1;
                }
                if i < bytes.len() && matches!(bytes[i], b' ' | b'\t') {
                    i += 1;
                }
            } else if !matches!(c, b'\t' | b'\n' | 0x0c | b'\r' | b' ' | b'/') && i < bytes.len() {
                i += 1;
            }
        }
        return Wordless::End(i);
    }
    Wordless::NotWord
}

fn ends_with_escape_approx(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut backslashes = 0usize;
    let mut i = bytes.len();
    while i > 0 && bytes[i - 1] == b'\\' {
        backslashes += 1;
        i -= 1;
    }
    backslashes % 2 == 1
}

fn trailing_identifier_run(text: &str) -> &str {
    let bytes = text.as_bytes();
    let mut i = bytes.len();
    while i > 0 && is_ident_code_point_byte(bytes[i - 1]) {
        i -= 1;
    }
    &text[i..]
}

fn opening_is_call_params(text: &str, open: usize) -> bool {
    let behind = text.get(..open).unwrap_or("");
    let name = trailing_identifier_run(behind);
    let in_front = &behind[..behind.len().saturating_sub(name.len())];
    let escape_lengthens = ends_with_escape_approx(in_front) || {
        let mut count = 0usize;
        let bytes = in_front.as_bytes();
        let mut i = bytes.len();
        while i > 0 && bytes[i - 1] == b'\\' {
            count += 1;
            i -= 1;
        }
        count % 2 == 1
    };
    let percent_names = name.is_empty()
        && behind.ends_with('%')
        && !behind
            .as_bytes()
            .get(behind.len().saturating_sub(2))
            .is_some_and(|b| is_ident_code_point_byte(*b))
        && !ends_with_escape_approx(&behind[..behind.len().saturating_sub(1)]);
    let run_names = !name.is_empty()
        && !opens_no_identifier(name)
        && !matches!(
            name.cow_to_ascii_lowercase().as_ref(),
            "and" | "not" | "only" | "or"
        );
    escape_lengthens || percent_names || run_names
}

fn read_the_parse(text: &str) -> ParseRead {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut cuts: Vec<Cut> = Vec::new();
    let mut spans: Vec<(usize, usize)> = Vec::new();
    let mut tokens: Vec<(usize, usize)> = Vec::new();
    let mut address_openings: Vec<usize> = Vec::new();
    let mut address_tokens: Vec<(usize, usize)> = Vec::new();
    let mut closers: Vec<char> = Vec::new();
    let mut calls: Vec<CallKind> = Vec::new();
    let mut parentheses: isize = 0;
    let mut code_end: isize = -1;
    let mut stack: Vec<(usize, &str)> = Vec::new();
    let mut open_kind: Option<ParseOpen> = None;

    let cut_at = |character: char,
                  index: usize,
                  calls: &[CallKind],
                  closers_len: usize,
                  parentheses: isize| Cut {
        character,
        index,
        call: if calls.contains(&CallKind::Inside) {
            CallKind::Inside
        } else if calls.iter().all(|c| *c == CallKind::Outside) {
            CallKind::Outside
        } else {
            CallKind::Unknown
        },
        groups: closers_len,
        top: parentheses == 0,
    };

    let mut index = 0usize;
    while index < len {
        let character = text[index..].chars().next().unwrap_or('\0');
        if matches!(character, '(' | ')' | '[' | ']') {
            let ch = bytes[index];
            if ch == b'(' {
                let popped = stack.pop().map(|(_, w)| w);
                let open = index;
                let mut is_address_token = false;
                let pair_index;
                if popped == Some("url") && !keeps_parentheses_code(text, open) {
                    address_openings.push(open);
                    match closing_parenthesis_index(text, open + 1) {
                        Some(close) => {
                            address_tokens.push((open, close));
                            pair_index = close + 1;
                            is_address_token = true;
                        }
                        None => {
                            open_kind = Some(ParseOpen::Token);
                            break;
                        }
                    }
                } else {
                    let close = text[open + 1..].find(')').map(|r| open + 1 + r);
                    let reads_as_code = open as isize <= code_end
                        || close.is_none()
                        || close.is_some_and(|c| parentheses_read_as_code(text, open, c));
                    if reads_as_code {
                        if open as isize > code_end {
                            code_end = match close {
                                Some(c) => c as isize,
                                None => len as isize,
                            };
                        }
                        pair_index = open + 1;
                    } else {
                        pair_index =
                            close.expect("non-code parenthesis has a closing parenthesis") + 1;
                    }
                }
                if pair_index == open + 1 {
                    closers.push(')');
                    calls.push(if opening_is_call_params(text, open) {
                        CallKind::Inside
                    } else {
                        CallKind::Outside
                    });
                    parentheses += 1;
                } else {
                    tokens.push((open, pair_index));
                    let _ = is_address_token;
                }
                index = pair_index;
                continue;
            }
            if ch == b'[' {
                closers.push(']');
                index += 1;
                continue;
            }
            if ch == b']' {
                if closers.last() == Some(&']') {
                    closers.pop();
                }
                index += 1;
                continue;
            }
            if ch == b')' {
                if closers.last() == Some(&')') {
                    closers.pop();
                }
                parentheses -= 1;
                calls.pop();
                index += 1;
                continue;
            }
        }
        if character == ':' || (matches!(character, ';' | '{' | '}') && closers.is_empty()) {
            cuts.push(cut_at(character, index, &calls, closers.len(), parentheses));
        }
        match wordless_token_end(text, index) {
            Wordless::OpenToken => {
                open_kind = Some(ParseOpen::Token);
                break;
            }
            Wordless::End(step) => {
                if step > len {
                    open_kind = Some(ParseOpen::Token);
                    break;
                }
                if matches!(bytes[index], b'"' | b'\'' | b'/') {
                    spans.push((index, step));
                }
                index = step;
            }
            Wordless::NotWord => {
                let end = word_end(text, index);
                let word = &text[index..end];
                for (rel, _) in word.match_indices(',') {
                    cuts.push(cut_at(',', index + rel, &calls, closers.len(), parentheses));
                }
                stack.push((end, word));
                index = end;
            }
        }
    }
    if open_kind.is_none() && !closers.is_empty() {
        open_kind = Some(ParseOpen::Group);
    }
    ParseRead {
        cuts,
        open: open_kind,
        spans,
        tokens,
        address_openings,
        address_tokens,
    }
}

fn cuts_outside_tokens(
    read: &ParseRead,
    other: &ParseRead,
    move_index: &dyn Fn(usize) -> usize,
) -> Vec<Cut> {
    read.cuts
        .iter()
        .filter(|cut| {
            let moved = move_index(cut.index);
            let excluded_inside = cut.character == ',' || (cut.character == ':' && !cut.top);
            if !excluded_inside {
                return true;
            }
            !other.tokens.iter().any(|&(s, e)| s < moved && moved < e)
        })
        .cloned()
        .collect()
}

fn reads_cut_alike(one: &Cut, other: &Cut, calls_hold: bool) -> bool {
    if one.character == ',' || one.character == ':' {
        return one.call == other.call;
    }
    if one.character == ',' {
        return one.groups == other.groups
            || (calls_hold && one.call == CallKind::Inside && other.call == CallKind::Inside);
    }
    one.character != ':' || one.top == other.top
}

fn loses_span(
    spans: &[(usize, usize)],
    other: &ParseRead,
    move_index: &dyn Fn(usize) -> usize,
) -> bool {
    spans.iter().any(|&(start, end)| {
        let moved_start = move_index(start);
        let moved_end = move_index(end.saturating_sub(1)) + 1;
        let same = other
            .spans
            .iter()
            .any(|&(os, oe)| os == moved_start && oe == moved_end);
        if same {
            return false;
        }
        !other
            .tokens
            .iter()
            .any(|&(ts, te)| ts < moved_start && moved_end < te)
    })
}

fn parses_part(text: &str, edited: &str, edits: &[EditSpec], calls_hold: bool) -> bool {
    let standing = read_the_parse(text);
    let rewritten = read_the_parse(edited);
    if standing.open == Some(ParseOpen::Token) && rewritten.open == Some(ParseOpen::Token) {
        return false;
    }
    if standing.open != rewritten.open {
        return true;
    }
    let forward = mover_over(edits, false);
    let backward = mover_over(edits, true);
    let standing_cuts = cuts_outside_tokens(&standing, &rewritten, &forward);
    let rewritten_cuts = cuts_outside_tokens(&rewritten, &standing, &backward);
    if standing_cuts.len() != rewritten_cuts.len() {
        return true;
    }
    for (cut, other) in standing_cuts.iter().zip(&rewritten_cuts) {
        if other.character != cut.character
            || other.index != forward(cut.index)
            || !reads_cut_alike(cut, other, calls_hold)
        {
            return true;
        }
    }
    loses_span(&standing.spans, &rewritten, &forward)
        || loses_span(&rewritten.spans, &standing, &backward)
}

/// Whether applying `edits` changes how the tokenizer opens a `url()` address token and
/// consequently how the prelude is parsed.
pub(super) fn edits_reread_an_address(text: &str, edits: &[EditSpec]) -> bool {
    let edited = apply_edits_specs(text, edits);
    let forward = mover_over(edits, false);
    let standing = read_the_parse(text);
    let rewritten = read_the_parse(&edited);
    let standing_openings = &standing.address_openings;
    let rewritten_openings = &rewritten.address_openings;
    if standing_openings.len() == rewritten_openings.len()
        && standing_openings
            .iter()
            .zip(rewritten_openings)
            .all(|(&open, &new_open)| forward(open) == new_open)
    {
        return false;
    }
    parses_part(text, &edited, edits, true)
}

fn leaves_a_group_open(content: &str, in_custom_property: bool) -> bool {
    let mut closers: Vec<char> = Vec::new();
    for ch in content.chars() {
        if ch == '[' {
            closers.push(']');
        } else if ch == '{' && in_custom_property {
            closers.push('}');
        } else if closers.last() == Some(&ch) {
            closers.pop();
        }
    }
    !closers.is_empty()
}

fn address_holding(read: &ParseRead, index: usize) -> Option<usize> {
    read.address_tokens
        .iter()
        .find(|&&(open, close)| open < index && index < close)
        .map(|&(open, _)| open)
}

/// Whether a newline at `index` would make one-token parentheses read as code and leave
/// an unclosed `[` or `{` group inside them.
///
/// An address token holding the index keeps the parentheses opaque, so the break is free
/// there except right behind the address's `(`. The character set matching PostCSS's
/// `PARENTHESES_READ_AS_CODE` check mirrors `breakRereadsParentheses`.
pub(super) fn break_at_rereads_parentheses(
    text: &str,
    index: usize,
    in_custom_property: bool,
) -> bool {
    let Some(open) = text.get(..index).and_then(|s| s.rfind('(')) else {
        return false;
    };
    let Some(rel_close) = text.get(open + 1..).and_then(|s| s.find(')')) else {
        return false;
    };
    let first_close = open + 1 + rel_close;
    if first_close <= index {
        return false;
    }
    let read = read_the_parse(text);
    if let Some(address_index) = address_holding(&read, index)
        && index != address_index + 1
    {
        return false;
    }
    if parentheses_read_as_code(text, open, first_close) {
        return false;
    }
    let content = text.get(open + 1..first_close).unwrap_or("");
    leaves_a_group_open(content, in_custom_property)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::StylisticMediaQueryListCommaNewlineAfter;
    use crate::tester::{ExpectedWarning, FailCase, Tester, reject, reject_start, reject_warnings};

    const NAME: &str = StylisticMediaQueryListCommaNewlineAfter::NAME;
    const SCSS_NAME: &str = "@stylistic/scss/media-query-list-comma-newline-after";
    const LESS_NAME: &str = "@stylistic/less/media-query-list-comma-newline-after";
    const EXPECTED_AFTER: &str = "Expected newline after \",\"";
    const EXPECTED_AFTER_MULTI_LINE: &str = "Expected newline after \",\" in a multi-line list";
    const REJECTED_AFTER_MULTI_LINE: &str =
        "Unexpected whitespace after \",\" in a multi-line list";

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
            "@import url(x.com?a=b,c=d)",
            "@media (max-width: 600px) {}",
            "@mEdIa (max-width: 600px) {}",
            "@MEDIA (max-width: 600px) {}",
            "@media screen and (color),\nprojection and (color) {}",
            "@media screen and (color),\n\nprojection and (color) {}",
            "@media screen and (color) ,\n  projection and (color) {}",
            "@media screen and (color) ,\r\n  projection and (color) {}",
            "@media screen and (color) ,\r\n\r\n  projection and (color) {}",
            "@media screen and (color)\n,\n\t\t\tprojection and (color) {}",
            "@media screen and (color)\r\n,\r\n\t\t\tprojection and (color) {}",
            "@non-media screen and (color),projection and (color) {}",
            "@media-non screen and (color),projection and (color) {}",
            "@media screen and (color),/*comment*/\nprojection and (color) {}",
            "@media screen and (color), /*comment*/\nprojection and (color) {}",
            "@media screen and (color), /*comment1*/ /*comment2*/\nprojection and (color) {}",
            "@media screen and (color),/*comment*/\r\nprojection and (color) {}",
            "@media screen and (color), /*comment*/\r\nprojection and (color) {}",
            "@media screen and (color), /*comment1*/ /*com\r\nment2*/\r\nprojection and (color) {}",
            "@media (min-width: url(http://x/y.png)),\nprint { a { b: c; } }",
            "@media (min-width: url(x/a,b.png)) { a { b: c; } }",
        ];
        let fail = [
            reject_start(
                "@media screen and (color),  \u{c}projection and (color) {}",
                Some("@media screen and (color),\n  \u{c}projection and (color) {}"),
                EXPECTED_AFTER,
                (1, 26),
            ),
            reject_start(
                "@media screen and (color),projection and (color) {}",
                Some("@media screen and (color),\nprojection and (color) {}"),
                EXPECTED_AFTER,
                (1, 26),
            ),
            reject_start(
                "@mEdIa screen and (color),projection and (color) {}",
                Some("@mEdIa screen and (color),\nprojection and (color) {}"),
                EXPECTED_AFTER,
                (1, 26),
            ),
            reject_start(
                "@MEDIA screen and (color),projection and (color) {}",
                Some("@MEDIA screen and (color),\nprojection and (color) {}"),
                EXPECTED_AFTER,
                (1, 26),
            ),
            reject_start(
                "@media screen and (color), projection and (color) {}",
                Some("@media screen and (color),\n projection and (color) {}"),
                EXPECTED_AFTER,
                (1, 26),
            ),
            reject_start(
                "@media screen and (color),  projection and (color) {}",
                Some("@media screen and (color),\n  projection and (color) {}"),
                EXPECTED_AFTER,
                (1, 26),
            ),
            reject_start(
                "@media screen and (color),\tprojection and (color) {}",
                Some("@media screen and (color),\n\tprojection and (color) {}"),
                EXPECTED_AFTER,
                (1, 26),
            ),
            reject_start(
                "@media screen and (color), \n\tprojection and (color) {}",
                Some("@media screen and (color),\n\tprojection and (color) {}"),
                EXPECTED_AFTER,
                (1, 26),
            ),
            reject_start(
                "@media screen and (color),projection and (color) {\r\n}",
                Some("@media screen and (color),\r\nprojection and (color) {\r\n}"),
                EXPECTED_AFTER,
                (1, 26),
            ),
            reject_start(
                "@media screen and (color), \r\n\tprojection and (color) {}",
                Some("@media screen and (color),\r\n\tprojection and (color) {}"),
                EXPECTED_AFTER,
                (1, 26),
            ),
            reject_start(
                "@media screen and (color),/**/projection and (color) {}",
                Some("@media screen and (color),/**/\nprojection and (color) {}"),
                EXPECTED_AFTER,
                (1, 30),
            ),
            reject_start(
                "@media screen and (color),/**/ \nprojection and (color) {}",
                Some("@media screen and (color),/**/\nprojection and (color) {}"),
                EXPECTED_AFTER,
                (1, 30),
            ),
            reject_start(
                "@media screen and (color), /*comment1*/ /*comment2*/ projection and (color) {}",
                Some(
                    "@media screen and (color), /*comment1*/ /*comment2*/\n projection and (color) {}",
                ),
                EXPECTED_AFTER,
                (1, 52),
            ),
            reject_start(
                "@media screen and (color),\t/*comment1*/\t/*comment2*/ \nprojection and (color) {}",
                Some(
                    "@media screen and (color),\t/*comment1*/\t/*comment2*/\nprojection and (color) {}",
                ),
                EXPECTED_AFTER,
                (1, 52),
            ),
            reject_start(
                "@media screen and (color),\t   \n/*comment*/\nprojection and (color) {}",
                Some("@media screen and (color),\n/*comment*/\nprojection and (color) {}"),
                EXPECTED_AFTER,
                (1, 26),
            ),
            reject_starts(
                "@media tv,tv,tv,print {}",
                Some("@media tv,\ntv,\ntv,\nprint {}"),
                &[
                    (EXPECTED_AFTER, (1, 10)),
                    (EXPECTED_AFTER, (1, 13)),
                    (EXPECTED_AFTER, (1, 16)),
                ],
            ),
            reject_start(
                "@media (min-width: url(http://x/y.png)),print { a { b: c; } }",
                Some("@media (min-width: url(http://x/y.png)),\nprint { a { b: c; } }"),
                EXPECTED_AFTER,
                (1, 40),
            ),
            reject_start("@media a (a,[b) {}", None, EXPECTED_AFTER, (1, 12)),
            reject_start(
                "@media url (b[c,d) {}",
                Some("@media url (b[c,\nd) {}"),
                EXPECTED_AFTER,
                (1, 16),
            ),
            reject_starts(
                "@media a,url (b[c,d) g {}",
                Some("@media a,\nurl (b[c,\nd) g {}"),
                &[(EXPECTED_AFTER, (1, 9)), (EXPECTED_AFTER, (1, 18))],
            ),
            reject_start("@media a (a,{b) {}", None, EXPECTED_AFTER, (1, 12)),
            reject_start(
                "@media (a[b],c) {}",
                Some("@media (a[b],\nc) {}"),
                EXPECTED_AFTER,
                (1, 13),
            ),
            reject_start(
                "@media (a{b},c) {}",
                Some("@media (a{b},\nc) {}"),
                EXPECTED_AFTER,
                (1, 13),
            ),
        ];
        Tester::new(NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_always_multi_line() {
        let pass = [
            "@media screen and (color),\nprojection and (color) {}",
            "@mEdIa screen and (color),\nprojection and (color) {}",
            "@MEDIA screen and (color),\nprojection and (color) {}",
            "@media screen and (color),\r\nprojection and (color) {}",
            "@media screen and (color),\nprojection and (color) {\n}",
            "@media screen and (color),projection and (color) {}",
            "@media screen and (color),projection and (color) {\n}",
            "@media screen and (color),projection and (color) {\r\n}",
            "@non-media screen and (color),projection and (color),\nprint {}",
            "@media-non screen and (color),projection and (color),\nprint {}",
        ];
        let fail = [
            reject_starts(
                "@media\n,a, b {}",
                Some("@media\n,\na,\n b {}"),
                &[
                    (EXPECTED_AFTER_MULTI_LINE, (2, 1)),
                    (EXPECTED_AFTER_MULTI_LINE, (2, 3)),
                ],
            ),
            reject_start(
                "@media screen and (color),projection and (color),\nprint {}",
                Some("@media screen and (color),\nprojection and (color),\nprint {}"),
                EXPECTED_AFTER_MULTI_LINE,
                (1, 26),
            ),
            reject_start(
                "@mEdIa screen and (color),projection and (color),\nprint {}",
                Some("@mEdIa screen and (color),\nprojection and (color),\nprint {}"),
                EXPECTED_AFTER_MULTI_LINE,
                (1, 26),
            ),
            reject_start(
                "@MEDIA screen and (color),projection and (color),\nprint {}",
                Some("@MEDIA screen and (color),\nprojection and (color),\nprint {}"),
                EXPECTED_AFTER_MULTI_LINE,
                (1, 26),
            ),
            reject_start(
                "@media screen and (color),projection and (color),\nprint {\n}",
                Some("@media screen and (color),\nprojection and (color),\nprint {\n}"),
                EXPECTED_AFTER_MULTI_LINE,
                (1, 26),
            ),
            reject_start(
                "@media screen and (color),projection and (color),\r\nprint {\r\n}",
                Some("@media screen and (color),\r\nprojection and (color),\r\nprint {\r\n}"),
                EXPECTED_AFTER_MULTI_LINE,
                (1, 26),
            ),
            reject_start(
                "@media a (a,[b),\nb {}",
                None,
                EXPECTED_AFTER_MULTI_LINE,
                (1, 12),
            ),
        ];
        Tester::new(NAME, json!(["always-multi-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_never_multi_line() {
        let pass = [
            "@media screen and (color)\n,projection and (color) {}",
            "@mEdIa screen and (color)\n,projection and (color) {}",
            "@MEDIA screen and (color)\n,projection and (color) {}",
            "@media screen and (color)\r\n,projection and (color) {}",
            "@media screen and (color)\n,projection and (color) {\n}",
            "@media screen and (color)\r\n,projection and (color) {\r\n}",
            "@media screen and (color), projection and (color) {}",
            "@media screen and (color), projection and (color) {\n}",
            "@non-media screen and (color) ,projection and (color),\nprint {}",
            "@media-non screen and (color) ,projection and (color),\nprint {}",
        ];
        let fail = [
            reject_start(
                "@media screen and (color) ,projection and (color),\nprint {}",
                Some("@media screen and (color) ,projection and (color),print {}"),
                REJECTED_AFTER_MULTI_LINE,
                (1, 50),
            ),
            reject_start(
                "@mEdIa screen and (color) ,projection and (color),\nprint {}",
                Some("@mEdIa screen and (color) ,projection and (color),print {}"),
                REJECTED_AFTER_MULTI_LINE,
                (1, 50),
            ),
            reject_start(
                "@MEDIA screen and (color) ,projection and (color),\nprint {}",
                Some("@MEDIA screen and (color) ,projection and (color),print {}"),
                REJECTED_AFTER_MULTI_LINE,
                (1, 50),
            ),
            reject_start(
                "@media screen and (color) ,projection and (color),\nprint {\n}",
                Some("@media screen and (color) ,projection and (color),print {\n}"),
                REJECTED_AFTER_MULTI_LINE,
                (1, 50),
            ),
            reject_start(
                "@media screen and (color) ,projection and (color),\r\nprint {\r\n}",
                Some("@media screen and (color) ,projection and (color),print {\r\n}"),
                REJECTED_AFTER_MULTI_LINE,
                (1, 50),
            ),
            reject_start(
                "@media screen and (color),\t\n projection and (color) {}",
                Some("@media screen and (color),projection and (color) {}"),
                REJECTED_AFTER_MULTI_LINE,
                (1, 26),
            ),
            reject_start(
                "@media screen and (color),\t\r\n projection and (color) {}",
                Some("@media screen and (color),projection and (color) {}"),
                REJECTED_AFTER_MULTI_LINE,
                (1, 26),
            ),
            reject_start(
                "@media screen and (color),\n\n/**/\nprojection and (color) {}",
                Some("@media screen and (color),/**/\nprojection and (color) {}"),
                REJECTED_AFTER_MULTI_LINE,
                (1, 26),
            ),
            reject_start(
                "@media screen and (color), /*comment1*/\n/*comment2*/\nprojection and (color) {}",
                Some(
                    "@media screen and (color),/*comment1*/\n/*comment2*/\nprojection and (color) {}",
                ),
                REJECTED_AFTER_MULTI_LINE,
                (1, 26),
            ),
            reject_starts(
                "@media tv,\ntv,\ntv,\nprint {\n}",
                Some("@media tv,tv,tv,print {\n}"),
                &[
                    (REJECTED_AFTER_MULTI_LINE, (1, 10)),
                    (REJECTED_AFTER_MULTI_LINE, (2, 3)),
                    (REJECTED_AFTER_MULTI_LINE, (3, 3)),
                ],
            ),
            reject_start(
                "@media a,\nurl(a\"b) {}",
                None,
                REJECTED_AFTER_MULTI_LINE,
                (1, 9),
            ),
        ];
        Tester::new(NAME, json!(["never-multi-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_always_vertical_tab() {
        let pass: [&str; 0] = [];
        let fail = [reject(
            "@media a,\u{b}\nb {}",
            Some("@media a,\n\u{b}\nb {}"),
            EXPECTED_AFTER,
            (1, 9, 1, 10),
        )];
        Tester::new(NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_never_multi_line_vertical_tab() {
        let pass: [&str; 0] = [];
        let fail = [reject_warnings(
            "@media a, \u{b}b,\nc {}",
            Some("@media a,\u{b}b,c {}"),
            vec![
                (REJECTED_AFTER_MULTI_LINE.to_owned(), (1, 9, 1, 10)),
                (REJECTED_AFTER_MULTI_LINE.to_owned(), (1, 13, 1, 14)),
            ],
        )];
        Tester::new(NAME, json!(["never-multi-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn scss_always_end_of_line_comments() {
        let pass = [
            "@media screen and (color),// scss\n projection and (color) {}",
            "@media screen and (color),\t // scss\n projection and (color) {}",
            "@media screen and (color),\n// scss\n projection and (color) {}",
        ];
        let fail = [];
        Tester::new(SCSS_NAME, json!(["always"]), pass, fail)
            .with_custom_syntax("postcss-scss")
            .with_fix(true)
            .test();
    }

    #[test]
    fn less_always_end_of_line_comments() {
        let pass = [
            "@media screen and (color),// less\n projection and (color) {}",
            "@media screen and (color),\t // less\r\n projection and (color) {}",
            "@media screen and (color),\n// less\n projection and (color) {}",
        ];
        let fail = [];
        Tester::new(LESS_NAME, json!(["always"]), pass, fail)
            .with_custom_syntax("postcss-less")
            .with_fix(true)
            .test();
    }
}
