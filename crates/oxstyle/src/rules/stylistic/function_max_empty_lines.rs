//! Limits the number of adjacent empty lines inside functions
//! (`@stylistic/function-max-empty-lines`).
//!
//! The rule reads a declaration's raw value through the same `postcss-value-parser`
//! port used by the comma rules. It counts line breaks as PostCSS does (`\r\n` and
//! `\n` are one break each, in any mixed order), blanking comments before parsing so
//! comment text opens no call; it then blanks bare `url(...)` address contents and
//! quoted strings so empty lines in them count against no function. Each violating
//! function is reported at its opening parenthesis, and one pass can report nested
//! calls too while collapsing all offending runs in the outer call's fix.

use serde_json::Value;

use super::common::{point, report_charset_warning, span, tree};
use super::function_comma_space_after::{parse_value, reading_of, walk_value};
use super::max_line_length::{
    AddressSpan, CommentReading, blank_comments, comment_spans, find_string_spans,
};
use crate::{
    context::LintContext,
    diagnostic::Fix,
    rules::{CssRule, scss::common::NodeKind},
    utils::is_custom_property,
};

type PendingTextReport = (usize, String, Option<(usize, usize, String)>);

crate::define_oxstyle_rule! {
    /// Limit the number of adjacent empty lines within functions.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/function-max-empty-lines/README.md>
    ///
    /// ### What it does
    ///
    /// Allows at most the configured integer number of consecutive empty lines inside
    /// each function call. Comments and strings are blanked before parsing, and bare
    /// `url(...)` address text is skipped as the preprocessors read it. The autofix
    /// collapses each too-long run to the configured number of breaks, keeping the
    /// original line-break spellings.
    ///
    /// ### Why is this bad?
    ///
    /// Large gaps between arguments make calls hard to scan and usually come from
    /// accidental editing. The rule limits them while leaving comments' internal lines
    /// untouched.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for `0`:
    /// ```css
    /// a {
    ///   transform: translate(
    ///
    ///     1, 1
    ///   );
    /// }
    /// ```
    ///
    /// Examples of **correct** code for `0`:
    /// ```css
    /// a {
    ///   transform: translate(
    ///     1, 1
    ///   );
    /// }
    /// ```
    "@stylistic/function-max-empty-lines", style, fix = fix;
    #[derive(Debug, Clone, Copy)]
    pub struct StylisticFunctionMaxEmptyLines {
        /// Maximum number of empty lines allowed between an adjacent pair of breaks.
        max: i64,
    }
}

fn is_css_ws(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0c)
}

fn skip_block_comment_end(text: &str, open: usize) -> usize {
    text[open + 2..]
        .find("*/")
        .map_or(text.len(), |rel| open + 2 + rel + 2)
}

/// Finds the start of a declaration value as Stylelint's `syntax.read(decl)` sees it:
/// after the property colon and after leading CSS whitespace/comments that PostCSS
/// stores in `raws.between` rather than in the value text.
fn value_start_after_colon(source: &str, from: usize, end: usize) -> usize {
    let bytes = source.as_bytes();
    let mut i = from.min(end);
    // Find the colon separating property and raw value.
    let mut colon = None;
    while i < end {
        match bytes[i] {
            b':' => {
                colon = Some(i + 1);
                break;
            }
            b'\\' => i = (i + 2).min(end),
            _ => i += 1,
        }
    }
    let mut i = colon.unwrap_or(from).min(end);
    loop {
        while i < end && is_css_ws(bytes[i]) {
            i += 1;
        }
        if i + 1 < end && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            i = skip_block_comment_end(source, i).min(end);
            continue;
        }
        break;
    }
    i
}

fn skip_scss_interpolation(text: &str, open: usize) -> usize {
    let mut depth = 1usize;
    let mut index = open + 2;
    let bytes = text.as_bytes();
    while index < text.len() {
        match bytes[index] {
            b'"' | b'\'' => {
                let quote = bytes[index];
                index += 1;
                while index < text.len() {
                    if bytes[index] == b'\\' {
                        index += 2;
                    } else if bytes[index] == quote {
                        index += 1;
                        break;
                    } else {
                        index += 1;
                    }
                }
            }
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return index + 1;
                }
                index += 1;
            }
            b'#' if index + 1 < text.len() && bytes[index + 1] == b'{' => {
                depth += 1;
                index += 2;
            }
            _ => index += 1,
        }
    }
    text.len()
}

/// Tests the identifier/astral character class used by the bare-address opener's
/// negative lookbehind. A hash, at sign, backslash or identifier code point before
/// `url(` names a longer function rather than a bare address.
fn is_ident_at(text: &str, index: usize) -> bool {
    let Some(ch) = text.get(index..).and_then(|s| s.chars().next()) else {
        return false;
    };
    if ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-') {
        return true;
    }
    let u = ch as u32;
    matches!(
        u,
        0xB7
            | 0xC0..=0xD6
            | 0xD8..=0xF6
            | 0xF8..=0x37D
            | 0x37F..=0x1FFF
            | 0x200C..=0x200D
            | 0x203F..=0x2040
            | 0x2070..=0x218F
            | 0x2C00..=0x2FEF
            | 0x3001..=0xD7FF
            | 0xF800..=0xFDFF
            | 0x10000..=0x10FFFF
    )
}

fn ends_with_escape(text: &str) -> bool {
    // Matches ENDS_WITH_ESCAPE at the end of a text, approximately.
    let bytes = text.as_bytes();
    let mut i = bytes.len();
    let mut backslashes = 0usize;
    while i > 0 && bytes[i - 1] == b'\\' {
        backslashes += 1;
        i -= 1;
    }
    if backslashes % 2 == 1 {
        return true;
    }
    // A hex escape with optional terminator ending the text.
    let trimmed = text.trim_end_matches([' ', '\t', '\n', '\r', '\u{0c}']);
    let bytes = trimmed.as_bytes();
    let mut j = bytes.len();
    let mut digits = 0usize;
    while j > 0 && digits < 6 && bytes[j - 1].is_ascii_hexdigit() {
        j -= 1;
        digits += 1;
    }
    digits > 0 && j > 0 && bytes[j - 1] == b'\\'
}

/// Returns the parenthesis-to-parenthesis spans of bare `url(...)` addresses, split
/// around Sass interpolations. Used both here and by `max-empty-lines` to skip address
/// bodies; a `url(` preceded by an identifier/#/@/backslash/escape or followed by a
/// quoted address is not treated as a bare address.
pub(super) fn bare_address_spans(text: &str) -> Vec<AddressSpan> {
    let mut spans = Vec::new();
    let bytes = text.as_bytes();
    let mut index = 0usize;
    while index + 4 <= text.len() {
        if !text.is_char_boundary(index) {
            index += 1;
            continue;
        }
        let is_url_open = text
            .get(index..index + 4)
            .is_some_and(|head| head.eq_ignore_ascii_case("url("));
        if is_url_open {
            // Negative lookbehind: no identifier / # / @ / backslash directly before.
            let prev_ok = if index == 0 {
                true
            } else {
                let prev_char = text[..index].chars().next_back();
                let prev_index = index - prev_char.map_or(0, char::len_utf8);
                !is_ident_at(text, prev_index) && !matches!(prev_char, Some('#' | '@' | '\\'))
            };
            let followed_by_quote = {
                let rest = text.get(index + 4..).unwrap_or("");
                let rest = rest.trim_start_matches([' ', '\t', '\n', '\r', '\u{0c}']);
                rest.starts_with('"') || rest.starts_with('\'')
            };
            if prev_ok && !followed_by_quote && !ends_with_escape(&text[..index]) {
                let start = index + 3; // '('
                let mut end_search = start;
                let mut close = None;
                while let Some(rel) = text.get(end_search + 1..).and_then(|rest| rest.find(')')) {
                    let at = end_search + 1 + rel;
                    let mut bs = 0usize;
                    let mut k = at;
                    while k > start && bytes[k - 1] == b'\\' {
                        bs += 1;
                        k -= 1;
                    }
                    if bs % 2 == 1 {
                        end_search = at;
                        continue;
                    }
                    close = Some(at);
                    break;
                }
                let span_end = close.map_or(text.len(), |c| c + 1);
                // Around Sass interpolations.
                let mut piece_start = start;
                let mut search = start;
                while let Some(rel) = text
                    .get(search..span_end.min(text.len()))
                    .and_then(|rest| rest.find("#{"))
                {
                    let at = search + rel;
                    let closed = skip_scss_interpolation(text, at).min(span_end);
                    if at > piece_start {
                        spans.push(AddressSpan {
                            start: piece_start,
                            end: at,
                        });
                    }
                    piece_start = closed;
                    search = closed;
                    if search >= span_end || search >= text.len() || !text.is_char_boundary(search)
                    {
                        break;
                    }
                }
                if piece_start < span_end {
                    spans.push(AddressSpan {
                        start: piece_start,
                        end: span_end,
                    });
                }
                index = span_end.max(index + 1);
                continue;
            }
        }
        index += 1;
    }
    spans
}

fn count_breaks(run: &str) -> usize {
    let bytes = run.as_bytes();
    let mut i = 0usize;
    let mut count = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'\r' && i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
            i += 2;
            count += 1;
        } else if bytes[i] == b'\n' {
            i += 1;
            count += 1;
        } else {
            i += 1;
        }
    }
    count
}

/// Iterates runs of `\r?\n` in text: returns (start, end) byte ranges.
fn break_runs(text: &str) -> Vec<(usize, usize)> {
    let bytes = text.as_bytes();
    let mut runs = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'\n' || (bytes[i] == b'\r' && i + 1 < bytes.len() && bytes[i + 1] == b'\n')
        {
            let start = i;
            loop {
                if i < bytes.len()
                    && bytes[i] == b'\r'
                    && i + 1 < bytes.len()
                    && bytes[i + 1] == b'\n'
                {
                    i += 2;
                } else if i < bytes.len() && bytes[i] == b'\n' {
                    i += 1;
                } else {
                    break;
                }
            }
            runs.push((start, i));
        } else {
            i += 1;
        }
    }
    runs
}

/// Tests whether the blanked slice contains adjacent line breaks beyond the limit.
/// A CRLF pair counts as one break, and only adjacent breaks form one run.
fn holds_longer_break_run(blanked: &str, max_breaks: usize) -> bool {
    break_runs(blanked)
        .into_iter()
        .any(|(start, end)| count_breaks(&blanked[start..end]) > max_breaks)
}

/// Collapses runs found in `blanked` while copying bytes from `text`, so text hidden
/// by blanking (comments, strings) is preserved verbatim and run spellings are kept.
fn collapse_break_runs(text: &str, blanked: &str, max_breaks: usize) -> String {
    let mut out = String::with_capacity(text.len());
    let mut index = 0usize;
    for (start, end) in break_runs(blanked) {
        if start < index || end > text.len() {
            continue;
        }
        out.push_str(&text[index..start]);
        let slice = &text[start..end];
        let breaks: Vec<&str> = {
            let bytes = slice.as_bytes();
            let mut v = Vec::new();
            let mut i = 0usize;
            while i < bytes.len() {
                if bytes[i] == b'\r' && i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
                    v.push(&slice[i..i + 2]);
                    i += 2;
                } else if bytes[i] == b'\n' {
                    v.push(&slice[i..i + 1]);
                    i += 1;
                } else {
                    i += 1;
                }
            }
            v
        };
        if breaks.len() > max_breaks {
            for b in breaks.iter().take(max_breaks) {
                out.push_str(b);
            }
        } else {
            out.push_str(slice);
        }
        index = end;
    }
    out.push_str(&text[index.min(text.len())..]);
    out
}

impl CssRule for StylisticFunctionMaxEmptyLines {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let max = primary?.as_i64()?;
        // Negative maxima are invalid; zero is valid and forbids empty lines.
        if max < 0 {
            return None;
        }
        Some(Self { max })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        report_charset_warning(ctx, Self::NAME);
        let tree = tree(ctx);
        let source = tree.source;
        let syntax = ctx.syntax;
        let reading = reading_of(syntax);
        let max_adjacent_newlines = (self.max + 1) as usize;
        let message = if self.max == 1 {
            format!("Expected no more than {} empty line", self.max)
        } else {
            format!("Expected no more than {} empty lines", self.max)
        };
        let plain_css = CommentReading {
            spells: false,
            tokenizes: false,
            ends_on_form_feed: false,
        };

        for node in tree.nodes.iter().skip(1) {
            let NodeKind::Declaration {
                prop_span,
                value_span,
                ..
            } = node.kind
            else {
                continue;
            };
            let prop = &source[prop_span.start as usize..prop_span.end as usize];
            let decl_end = if node.has_semicolon {
                (node.range.end as usize).saturating_sub(1)
            } else {
                node.range.end as usize
            };
            let value_start = value_start_after_colon(
                source,
                prop_span.end as usize,
                decl_end.max(prop_span.end as usize),
            );
            let value_end = decl_end.min(source.len());
            if value_start >= value_end {
                continue;
            }
            let string_value = &source[value_start..value_end];
            if !string_value.contains('(') {
                continue;
            }
            let value_abs = value_start;
            let _ = (value_span, prop, is_custom_property(prop));

            let comments = comment_spans(string_value, reading);
            // Blank in the upstream order: comments so their parentheses open no call
            // and their empty lines count against none; bare addresses so their text is
            // skipped as compilers/preprocessors skip it; strings so quoted breaks are
            // not counted as empty lines.
            let mut blanked = blank_comments(string_value, comments.as_slice());
            let bare_spans = bare_address_spans(&blanked);
            blanked = blank_comments(&blanked, bare_spans.as_slice());
            let string_spans = find_string_spans(&blanked, plain_css);
            blanked = blank_comments(&blanked, string_spans.as_slice());

            let parsed = parse_value(&blanked);
            let mut reports: Vec<PendingTextReport> = Vec::new();
            walk_value(&parsed, &mut |value_node, _idx, _siblings| {
                if !value_node.is_function() {
                    return true;
                }
                let name = value_node.function_name().unwrap_or("");
                if name.is_empty() {
                    return true;
                }
                let node_start = value_node.source_index.min(string_value.len());
                let node_end = value_node.source_end_index.min(string_value.len());
                let blanked_node = blanked.get(node_start..node_end).unwrap_or("");
                if !holds_longer_break_run(blanked_node, max_adjacent_newlines) {
                    return true;
                }
                let node_string = string_value.get(node_start..node_end).unwrap_or("");
                let problem_index = value_abs.saturating_sub(1) + value_node.source_index;
                // Slice the call from the original value, not the blanked copy, so
                // comments and strings inside its fix keep their exact bytes. Nested
                // calls are also reported before their outer fix collapses the same run.
                let fixed_node =
                    collapse_break_runs(node_string, blanked_node, max_adjacent_newlines);
                reports.push((
                    problem_index,
                    message.clone(),
                    Some((value_abs + node_start, value_abs + node_end, fixed_node)),
                ));
                true
            });

            for (problem_index, message, fix) in reports {
                let fix = fix.map(|(start, end, text)| Fix::single(span(start, end), text));
                ctx.report_with_fix(Self::NAME, point(problem_index), message, fix);
            }
        }
    }
}

crate::impl_rule_runner!(StylisticFunctionMaxEmptyLines, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::tester::{FailCase, Tester, reject_messages, reject_start};

    const CSS_RULE_NAME: &str = "@stylistic/function-max-empty-lines";
    const SCSS_RULE_NAME: &str = "@stylistic/scss/function-max-empty-lines";
    const LESS_RULE_NAME: &str = "@stylistic/less/function-max-empty-lines";

    fn reject_warnings_start<'a>(
        code: &'a str,
        fixed: impl Into<Option<&'a str>>,
        warnings: Vec<(String, usize, usize)>,
    ) -> FailCase<'a> {
        let messages = warnings
            .iter()
            .map(|(message, _, _)| message.clone())
            .collect();
        let mut case = reject_messages(code, fixed, messages);
        for (warning, (_, line, column)) in case.warnings.iter_mut().zip(warnings) {
            warning.span = Some(((line, column), None));
        }
        case
    }

    #[test]
    fn stylelint_max_0() {
        let pass: &[&str] = &[
            "a { transform: translate(1, 1); }",
            "a { b: url(a /* c\n\n\n d */ ) 1px; }",
            "a { b: 1!url(a /* c\n\n\n d */ ) 1px; c: 1! url(a /* c\n\n\n d */ ) 1px; }",
            "a { b: url(a\n\n\nb) 1px; }",
            "a { b: URL(a\n\n\nb) url(\n\n\na) 1px; }",
            "a { b: f(\"a\n\n\nb\") 1px; }",
            "a { b: url(\"a\n\n\nb\") 1px; }",
            "a { b: f('a\n\n\nb') 1px; }",
            "a { --b: f(\"a\n\n\nb\"); }",
            "a { transform: translate(\n1\n,\n1\n); }",
            "a { transform: translate(\r\n1\r\n,\r\n1\r\n); }",
            "a { transform: translate\n\n(1, 1); }",
            "a { transform: translate\r\n\r\n(1, 1); }",
            "a { transform: translate(1, 1)\n\n; }",
            "a { transform: translate(1, 1)\r\n\r\n; }",
            "a { transform:\n\ntranslate(1, 1); }",
            "a { transform:\r\n\r\ntranslate(1, 1); }",
            "a { background: blah,\n\nfoo; }",
            "a { background: blah,\r\n\r\nfoo; }",
            "$list: (value,\n\n\nvalue2)",
            "a { b: f(1,\n/* g(\n\n\n2) */ 3); }",
            "a { b: f(1,\r\n/* g(\r\n\r\n\r\n2) */ 3); }",
            "a { b: f(1,\n/*/ g(\n\n\n2) */ 3); }",
            "a { b: f(/* \n\n\n */ 1); }",
        ];
        let fail: &[FailCase] = &[
            reject_warnings_start(
                "a { b: #url(a\n\n\nb) @url(c\n\n\nd) 𝒳url(e\n\n\nf); }",
                "a { b: #url(a\nb) @url(c\nd) 𝒳url(e\nf); }",
                vec![
                    ("Expected no more than 0 empty lines".to_owned(), 1, 7),
                    ("Expected no more than 0 empty lines".to_owned(), 4, 3),
                    ("Expected no more than 0 empty lines".to_owned(), 7, 3),
                ],
            ),
            reject_start(
                "a { b: \\61 url(a\n\n\nb) 1px; }",
                "a { b: \\61 url(a\nb) 1px; }",
                "Expected no more than 0 empty lines",
                (1, 11),
            ),
            reject_start(
                "a { b: url( \"a\"\n\n\n) 1px; }",
                "a { b: url( \"a\"\n) 1px; }",
                "Expected no more than 0 empty lines",
                (1, 7),
            ),
            reject_start(
                "a { transform: translate(\n\r\n1, 1); }",
                "a { transform: translate(\n1, 1); }",
                "Expected no more than 0 empty lines",
                (1, 15),
            ),
            reject_start(
                "a { transform: translate(\n\r\n\r\n\r\n1, 1); }",
                "a { transform: translate(\n1, 1); }",
                "Expected no more than 0 empty lines",
                (1, 15),
            ),
            reject_start(
                "a { transform: translate(/*c*/\n\n\n1,1); }",
                "a { transform: translate(/*c*/\n1,1); }",
                "Expected no more than 0 empty lines",
                (1, 15),
            ),
            reject_start(
                "a { transform: /*c*/translate(\n\n\n1,1); }",
                "a { transform: /*c*/translate(\n1,1); }",
                "Expected no more than 0 empty lines",
                (1, 20),
            ),
            reject_start(
                "a { transform: translate(\n\n1\n,\n1\n); }",
                "a { transform: translate(\n1\n,\n1\n); }",
                "Expected no more than 0 empty lines",
                (1, 15),
            ),
            reject_start(
                "a { transform: translate(\n\n1\n,\n1\n\n); }",
                "a { transform: translate(\n1\n,\n1\n); }",
                "Expected no more than 0 empty lines",
                (1, 15),
            ),
            reject_start(
                "a { transform: translate(\n\n1\n\n,\n1\n\n); }",
                "a { transform: translate(\n1\n,\n1\n); }",
                "Expected no more than 0 empty lines",
                (1, 15),
            ),
            reject_start(
                "a { transform: translate(\r\n\r\n1\r\n,\r\n1\r\n); }",
                "a { transform: translate(\r\n1\r\n,\r\n1\r\n); }",
                "Expected no more than 0 empty lines",
                (1, 15),
            ),
            reject_start(
                "a { transform: translate(\n1\n\n,\n1\n); }",
                "a { transform: translate(\n1\n,\n1\n); }",
                "Expected no more than 0 empty lines",
                (1, 15),
            ),
            reject_start(
                "a { transform: translate(\r\n1\r\n\r\n,\r\n1\r\n); }",
                "a { transform: translate(\r\n1\r\n,\r\n1\r\n); }",
                "Expected no more than 0 empty lines",
                (1, 15),
            ),
            reject_start(
                "a { transform: translate(\n1\n,\n\n1\n); }",
                "a { transform: translate(\n1\n,\n1\n); }",
                "Expected no more than 0 empty lines",
                (1, 15),
            ),
            reject_start(
                "a { transform: translate(\r\n1\r\n,\r\n\r\n1\r\n); }",
                "a { transform: translate(\r\n1\r\n,\r\n1\r\n); }",
                "Expected no more than 0 empty lines",
                (1, 15),
            ),
            reject_start(
                "a { transform: translate(\n1\n,\n1\n\n); }",
                "a { transform: translate(\n1\n,\n1\n); }",
                "Expected no more than 0 empty lines",
                (1, 15),
            ),
            reject_start(
                "a { transform: translate(\r\n1\r\n,\r\n1\r\n\r\n); }",
                "a { transform: translate(\r\n1\r\n,\r\n1\r\n); }",
                "Expected no more than 0 empty lines",
                (1, 15),
            ),
            reject_start(
                "a { b: f(1) // g(\n\n\n2)\n; }",
                "a { b: f(1) // g(\n2)\n; }",
                "Expected no more than 0 empty lines",
                (1, 15),
            ),
            reject_warnings_start(
                "a { b: f(\n\n\ng(\n\n\n1)); }",
                "a { b: f(\ng(\n1)); }",
                vec![
                    ("Expected no more than 0 empty lines".to_owned(), 1, 7),
                    ("Expected no more than 0 empty lines".to_owned(), 3, 1),
                ],
            ),
            reject_warnings_start(
                "a { b: f(\r\n\r\n\r\ng(\r\n\r\n\r\n1)); }",
                "a { b: f(\r\ng(\r\n1)); }",
                vec![
                    ("Expected no more than 0 empty lines".to_owned(), 1, 7),
                    ("Expected no more than 0 empty lines".to_owned(), 3, 2),
                ],
            ),
            reject_warnings_start(
                "a { b: f(\n\n\ng(\n\n\n1), 2); }",
                "a { b: f(\ng(\n1), 2); }",
                vec![
                    ("Expected no more than 0 empty lines".to_owned(), 1, 7),
                    ("Expected no more than 0 empty lines".to_owned(), 3, 1),
                ],
            ),
            reject_warnings_start(
                "a { b: f(g(\n\n\n1)); }",
                "a { b: f(g(\n1)); }",
                vec![
                    ("Expected no more than 0 empty lines".to_owned(), 1, 7),
                    ("Expected no more than 0 empty lines".to_owned(), 1, 9),
                ],
            ),
            reject_warnings_start(
                "a { b: f(\n\n\ng(\n\n\nh(\n\n\n1))); }",
                "a { b: f(\ng(\nh(\n1))); }",
                vec![
                    ("Expected no more than 0 empty lines".to_owned(), 1, 7),
                    ("Expected no more than 0 empty lines".to_owned(), 3, 1),
                    ("Expected no more than 0 empty lines".to_owned(), 6, 1),
                ],
            ),
            reject_warnings_start(
                "a { b: f(\n\n\n1) g(\n\n\n2); }",
                "a { b: f(\n1) g(\n2); }",
                vec![
                    ("Expected no more than 0 empty lines".to_owned(), 1, 7),
                    ("Expected no more than 0 empty lines".to_owned(), 4, 3),
                ],
            ),
            reject_start(
                "a { b: f(1 /*/x*/\n\n\n2); }",
                "a { b: f(1 /*/x*/\n2); }",
                "Expected no more than 0 empty lines",
                (1, 7),
            ),
            reject_start(
                "a { b: f(1 /*/x*/\r\n\r\n\r\n2); }",
                "a { b: f(1 /*/x*/\r\n2); }",
                "Expected no more than 0 empty lines",
                (1, 7),
            ),
            reject_start(
                "a { b: f(1\n\n\n/*/x*/ 2); }",
                "a { b: f(1\n/*/x*/ 2); }",
                "Expected no more than 0 empty lines",
                (1, 7),
            ),
            reject_start(
                "a { b: f(1 /*/x*/\n\n\n2) zz; }",
                "a { b: f(1 /*/x*/\n2) zz; }",
                "Expected no more than 0 empty lines",
                (1, 7),
            ),
            reject_warnings_start(
                "a { b: f(g(1 /*/x*/\n\n\n2)); }",
                "a { b: f(g(1 /*/x*/\n2)); }",
                vec![
                    ("Expected no more than 0 empty lines".to_owned(), 1, 7),
                    ("Expected no more than 0 empty lines".to_owned(), 1, 9),
                ],
            ),
            reject_start(
                "a { b: f(1 /*/g(*/\n\n\n2); }",
                "a { b: f(1 /*/g(*/\n2); }",
                "Expected no more than 0 empty lines",
                (1, 7),
            ),
            reject_start(
                "a { b: /*/x*/ f(1\n\n\n2); }",
                "a { b: /*/x*/ f(1\n2); }",
                "Expected no more than 0 empty lines",
                (1, 14),
            ),
            reject_start(
                "a { b: f(1,\n\n\n2) /*/ g(\n\n\n2) */ 3; }",
                "a { b: f(1,\n2) /*/ g(\n\n\n2) */ 3; }",
                "Expected no more than 0 empty lines",
                (1, 7),
            ),
            reject_start(
                "a { b: f(1,\n\n\n/* \n\n\n */ 2); }",
                "a { b: f(1,\n/* \n\n\n */ 2); }",
                "Expected no more than 0 empty lines",
                (1, 7),
            ),
            reject_start(
                "a { b: f(1,\r\n\r\n\r\n/* \r\n\r\n\r\n */ 2); }",
                "a { b: f(1,\r\n/* \r\n\r\n\r\n */ 2); }",
                "Expected no more than 0 empty lines",
                (1, 7),
            ),
            reject_start(
                "a { b: f(1\n\n\n/* \n\n\n */\n\n\n2); }",
                "a { b: f(1\n/* \n\n\n */\n2); }",
                "Expected no more than 0 empty lines",
                (1, 7),
            ),
            reject_start(
                "a { b: f(1 /*/ ) */\n\n\n2); }",
                "a { b: f(1 /*/ ) */\n2); }",
                "Expected no more than 0 empty lines",
                (1, 7),
            ),
            reject_start(
                "a { b: f(1 /*/ )\n\n\n */\n\n\n2); }",
                "a { b: f(1 /*/ )\n\n\n */\n2); }",
                "Expected no more than 0 empty lines",
                (1, 7),
            ),
            reject_start(
                "a { b: f(1) /*/ \" */ \"x\" f(1,\n\n\n2); }",
                "a { b: f(1) /*/ \" */ \"x\" f(1,\n2); }",
                "Expected no more than 0 empty lines",
                (1, 25),
            ),
            reject_start(
                "a { b: f(1\r\n\n\n\r\n2); }",
                "a { b: f(1\r\n2); }",
                "Expected no more than 0 empty lines",
                (1, 7),
            ),
        ];
        Tester::new(CSS_RULE_NAME, json!([0]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_max_1() {
        let pass: &[&str] = &[
            "a { b: f(\"a\n\n\nb\") 1px; }",
            "a { transform: translate(\n\r\n1, 1); }",
            "a { transform: translate(\n1\n,\n1\n); }",
            "a { transform: translate(\r\n1\r\n,\r\n1\r\n); }",
            "a { transform: translate(\n\n1\n,\n1\n); }",
            "a { transform: translate(\r\n\r\n1\r\n,\r\n1\r\n); }",
            "a { transform: translate(\n1\n\n,\n1\n); }",
            "a { transform: translate(\r\n1\r\n\r\n,\r\n1\r\n); }",
            "a { transform: translate(\n1\n,\n\n1\n); }",
            "a { transform: translate(\r\n1\r\n,\r\n\r\n1\r\n); }",
            "a { transform: translate(\n1\n,\n1\n\n); }",
            "a { transform: translate(\r\n1\r\n,\r\n1\r\n\r\n); }",
            "a { b: f(1,\n/* \n\n\n */ 2); }",
        ];
        let fail: &[FailCase] = &[
            reject_start(
                "a { transform: translate(\n\r\n\r\n1, 1); }",
                "a { transform: translate(\n\r\n1, 1); }",
                "Expected no more than 1 empty line",
                (1, 15),
            ),
            reject_start(
                "a { b: f(1,\n\n\n\n/* \n\n\n\n */ 2); }",
                "a { b: f(1,\n\n/* \n\n\n\n */ 2); }",
                "Expected no more than 1 empty line",
                (1, 7),
            ),
            reject_start(
                "a { transform: translate(\n\n\n1\n,\n1\n); }",
                "a { transform: translate(\n\n1\n,\n1\n); }",
                "Expected no more than 1 empty line",
                (1, 15),
            ),
            reject_start(
                "a { transform: translate(\r\n\r\n\r\n1\r\n,\r\n1\r\n); }",
                "a { transform: translate(\r\n\r\n1\r\n,\r\n1\r\n); }",
                "Expected no more than 1 empty line",
                (1, 15),
            ),
            reject_start(
                "a { transform: translate(\n1\n\n\n,\n1\n); }",
                "a { transform: translate(\n1\n\n,\n1\n); }",
                "Expected no more than 1 empty line",
                (1, 15),
            ),
            reject_start(
                "a { transform: translate(\r\n1\r\n\r\n\r\n,\r\n1\r\n); }",
                "a { transform: translate(\r\n1\r\n\r\n,\r\n1\r\n); }",
                "Expected no more than 1 empty line",
                (1, 15),
            ),
            reject_start(
                "a { transform: translate(\n1\n,\n\n\n1\n); }",
                "a { transform: translate(\n1\n,\n\n1\n); }",
                "Expected no more than 1 empty line",
                (1, 15),
            ),
            reject_start(
                "a { transform: translate(\r\n1\r\n,\r\n\r\n\r\n1\r\n); }",
                "a { transform: translate(\r\n1\r\n,\r\n\r\n1\r\n); }",
                "Expected no more than 1 empty line",
                (1, 15),
            ),
            reject_start(
                "a { transform: translate(\n1\n,\n1\n\n\n); }",
                "a { transform: translate(\n1\n,\n1\n\n); }",
                "Expected no more than 1 empty line",
                (1, 15),
            ),
            reject_start(
                "a { transform: translate(\r\n1\r\n,\r\n1\r\n\r\n\r\n); }",
                "a { transform: translate(\r\n1\r\n,\r\n1\r\n\r\n); }",
                "Expected no more than 1 empty line",
                (1, 15),
            ),
            reject_warnings_start(
                "a { b: f(\n\n\n\ng(\n\n\n\n1)); }",
                "a { b: f(\n\ng(\n\n1)); }",
                vec![
                    ("Expected no more than 1 empty line".to_owned(), 1, 7),
                    ("Expected no more than 1 empty line".to_owned(), 4, 1),
                ],
            ),
        ];
        Tester::new(CSS_RULE_NAME, json!([1]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_max_2() {
        let pass: &[&str] = &[
            "a { transform: translate(\n1\n,\n1\n); }",
            "a { transform: translate(\r\n1\r\n,\r\n1\r\n); }",
            "a { transform: translate(\n\n1\n,\n1\n); }",
            "a { transform: translate(\r\n\r\n1\r\n,\r\n1\r\n); }",
            "a { transform: translate(\n1\n\n,\n1\n); }",
            "a { transform: translate(\r\n1\r\n\r\n,\r\n1\r\n); }",
            "a { transform: translate(\n1\n,\n\n1\n); }",
            "a { transform: translate(\r\n1\r\n,\r\n\r\n1\r\n); }",
            "a { transform: translate(\n1\n,\n1\n\n); }",
            "a { transform: translate(\r\n1\r\n,\r\n1\r\n\r\n); }",
            "a { transform: translate(\n\n\n1\n,\n1\n); }",
            "a { transform: translate(\r\n\r\n\r\n1\r\n,\r\n1\r\n); }",
            "a { transform: translate(\n1\n\n\n,\n1\n); }",
            "a { transform: translate(\r\n1\r\n\r\n\r\n,\r\n1\r\n); }",
            "a { transform: translate(\n1\n,\n\n\n1\n); }",
            "a { transform: translate(\r\n1\r\n,\r\n\r\n\r\n1\r\n); }",
            "a { transform: translate(\n1\n,\n1\n\n\n); }",
            "a { transform: translate(\r\n1\r\n,\r\n1\r\n\r\n\r\n); }",
        ];
        let fail: &[FailCase] = &[
            reject_start(
                "a { transform: translate(\n\n\n\n1\n,\n1\n); }",
                "a { transform: translate(\n\n\n1\n,\n1\n); }",
                "Expected no more than 2 empty lines",
                (1, 15),
            ),
            reject_start(
                "a { transform: translate(\r\n\r\n\r\n\r\n1\r\n,\r\n1\r\n); }",
                "a { transform: translate(\r\n\r\n\r\n1\r\n,\r\n1\r\n); }",
                "Expected no more than 2 empty lines",
                (1, 15),
            ),
            reject_start(
                "a { transform: translate(\n1\n\n\n\n,\n1\n); }",
                "a { transform: translate(\n1\n\n\n,\n1\n); }",
                "Expected no more than 2 empty lines",
                (1, 15),
            ),
            reject_start(
                "a { transform: translate(\r\n1\r\n\r\n\r\n\r\n,\r\n1\r\n); }",
                "a { transform: translate(\r\n1\r\n\r\n\r\n,\r\n1\r\n); }",
                "Expected no more than 2 empty lines",
                (1, 15),
            ),
            reject_start(
                "a { transform: translate(\n1\n,\n\n\n\n1\n); }",
                "a { transform: translate(\n1\n,\n\n\n1\n); }",
                "Expected no more than 2 empty lines",
                (1, 15),
            ),
            reject_start(
                "a { transform: translate(\r\n1\r\n,\r\n\r\n\r\n\r\n1\r\n); }",
                "a { transform: translate(\r\n1\r\n,\r\n\r\n\r\n1\r\n); }",
                "Expected no more than 2 empty lines",
                (1, 15),
            ),
            reject_start(
                "a { transform: translate(\n1\n,\n1\n\n\n\n); }",
                "a { transform: translate(\n1\n,\n1\n\n\n); }",
                "Expected no more than 2 empty lines",
                (1, 15),
            ),
            reject_start(
                "a { transform: translate(\r\n1\r\n,\r\n1\r\n\r\n\r\n\r\n); }",
                "a { transform: translate(\r\n1\r\n,\r\n1\r\n\r\n\r\n); }",
                "Expected no more than 2 empty lines",
                (1, 15),
            ),
        ];
        Tester::new(CSS_RULE_NAME, json!([2]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_scss_max_0() {
        let pass: &[&str] = &[
            "a { b: f(1) // g(\n\n\n2)\n; }",
            "a { b: f(1) // g(\r\n\r\n\r\n2)\r\n; }",
            "a { b: 1 // g(\n\n\nf(2); }",
            "a { b: f(1) /* g( */\n\n\n2)\n; }",
            "a { b: f(1,\n/* g(\n\n\n2) */ 3); }",
        ];
        let fail: &[FailCase] = &[
            reject_start(
                "a { b: f(1) // g(\nh(\n\n\n2)\n)\n; }",
                "a { b: f(1) // g(\nh(\n2)\n)\n; }",
                "Expected no more than 0 empty lines",
                (1, 18),
            ),
            reject_start(
                "a { b: f(\n\n\n1) // c\n; }",
                "a { b: f(\n1) // c\n; }",
                "Expected no more than 0 empty lines",
                (1, 7),
            ),
            reject_start(
                "a { b: url(http://x) f(\n\n\n1); }",
                "a { b: url(http://x) f(\n1); }",
                "Expected no more than 0 empty lines",
                (1, 21),
            ),
            reject_start(
                "a { b: f(1\n\n\n// x) y\n2); }",
                "a { b: f(1\n// x) y\n2); }",
                "Expected no more than 0 empty lines",
                (1, 7),
            ),
            reject_start(
                "a { b: f(1\n\n\n2 // /*/x\n); }",
                "a { b: f(1\n2 // /*/x\n); }",
                "Expected no more than 0 empty lines",
                (1, 7),
            ),
            reject_start(
                "a { b: f(1 // x)\n\n\n2); }",
                "a { b: f(1 // x)\n2); }",
                "Expected no more than 0 empty lines",
                (1, 7),
            ),
        ];
        Tester::new(SCSS_RULE_NAME, json!([0]), pass, fail)
            .with_fix(true)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn stylelint_less_max_0() {
        let pass: &[&str] = &[
            "a { b: f(1) // g(\n\n\n2)\n; }",
            "a { b: f(1) // c\u{c}g(\n\n\n2)\n; }",
            "a { b: f(1,\n/* g(\n\n\n2) */ 3); }",
        ];
        let fail: &[FailCase] = &[
            reject_start(
                "a { b: f(1) // g(\nh(\n\n\n2)\n)\n; }",
                "a { b: f(1) // g(\nh(\n2)\n)\n; }",
                "Expected no more than 0 empty lines",
                (1, 18),
            ),
            reject_start(
                "a { b: f(1 // x)\n\n\n2); }",
                "a { b: f(1 // x)\n2); }",
                "Expected no more than 0 empty lines",
                (1, 7),
            ),
        ];
        Tester::new(LESS_RULE_NAME, json!([0]), pass, fail)
            .with_fix(true)
            .with_custom_syntax("postcss-less")
            .test();
    }
}
