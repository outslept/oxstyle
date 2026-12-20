//! Disallows end-of-line whitespace (`@stylistic/no-eol-whitespace`).
//!
//! # Checked constructs
//!
//! 1. Trailing spaces and tabs before a line break or at end of file, reported at the
//!    last space/tab of the run.
//! 2. Strings are masked whole (including line breaks inside them) so their contents
//!    are ignored. Comments are checked as prose, with backslashes not escaping
//!    whitespace inside them.
//! 3. A whitespace run inside a bare `url(...)` address is part of the address and is
//!    left alone.
//! 4. A space or tab escaped by an odd backslash run, or the single whitespace closing
//!    a hexadecimal escape, is kept and the run starts behind it.
//! 5. `ignore: ["empty-lines"]` skips lines holding only CSS whitespace.
//! 6. Fix deletes each reported run; bare carriage returns before a line break are
//!    part of the run and are removed with the spaces around them.

use serde_json::Value;

use super::common::{point, report_charset_warning, span};
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Disallow end-of-line whitespace.
    ///
    /// Primary option: `true`. Secondary option: `ignore: ["empty-lines"]` allows
    /// whitespace on lines that contain nothing else.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/no-eol-whitespace/README.md>
    ///
    /// ### What it does
    ///
    /// Reports spaces and tabs at the end of any line, including inside comments, and
    /// removes them in fixes.
    ///
    /// ### Why is this bad?
    ///
    /// Trailing whitespace creates noisy diffs and is easy to leave behind.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code:
    ///
    /// ```css
    /// a {
    ///   color: pink;  // trailing spaces after the semicolon
    /// }
    /// ```
    ///
    /// Examples of **correct** code:
    ///
    /// ```css
    /// a {
    ///   color: pink;
    /// }
    /// ```
    "@stylistic/no-eol-whitespace", style, fix = fix;
    #[derive(Debug, Clone)]
    pub struct StylisticNoEolWhitespace {
        /// Whether whitespace-only lines are ignored (`ignore: ["empty-lines"]`).
        ignore_empty_lines: bool,
    }
}

impl CssRule for StylisticNoEolWhitespace {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        if primary != Some(&Value::Bool(true)) {
            return None;
        }
        let mut ignore_empty_lines = false;
        if let Some(secondary) = secondary {
            let obj = secondary.as_object()?;
            if !obj.is_empty() {
                if obj.keys().any(|k| k != "ignore") {
                    return None;
                }
                if let Some(ignore) = obj.get("ignore") {
                    let values: Vec<&str> = match ignore {
                        Value::String(s) => vec![s.as_str()],
                        Value::Array(items) => {
                            let mut out = Vec::new();
                            for item in items {
                                out.push(item.as_str()?);
                            }
                            out
                        }
                        _ => return None,
                    };
                    if values.iter().any(|v| *v != "empty-lines") {
                        return None;
                    }
                    ignore_empty_lines = values.contains(&"empty-lines");
                }
            }
        }
        Some(Self { ignore_empty_lines })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        report_charset_warning(ctx, Self::NAME);
        let source = ctx.source;
        let syntax = ctx.syntax;
        if source.is_empty() {
            return;
        }
        let bytes = source.as_bytes();
        let comments = find_comment_spans(bytes, syntax);
        let strings = find_string_spans(bytes, syntax, &comments);
        let addresses = find_bare_address_spans(bytes, &comments);

        // Mark string spans so line feeds inside strings are skipped the way
        // style-search skips masked strings.
        let mut in_string = vec![false; bytes.len()];
        for range in &strings {
            for slot in &mut in_string[range.start.min(bytes.len())..range.end.min(bytes.len())] {
                *slot = true;
            }
        }

        let mut results: Vec<(usize, usize, usize)> = Vec::new();
        let mut line_start = 0usize;
        let mut eval_line = |line_end: usize, line_start: usize, has_break: bool| {
            if line_end > bytes.len() {
                return;
            }
            if !has_break && line_end == 0 {
                return;
            }
            // Index of the line break (or the text length at EOF).
            let eol_index = if has_break {
                if line_end == 0 {
                    return;
                }
                line_end - 1
            } else {
                line_end
            };
            let Some(mut ws_index) = eol_index.checked_sub(1) else {
                return;
            };
            if has_break && ws_index < bytes.len() && bytes[ws_index] == b'\r' {
                let Some(previous) = ws_index.checked_sub(1) else {
                    return;
                };
                ws_index = previous;
            }
            if ws_index < line_start || !matches!(bytes.get(ws_index), Some(b' ' | b'\t')) {
                return;
            }
            let last = ws_index;
            let mut start = last;
            // A bare carriage return before a break belongs to the run; at EOF the
            // run stops at spaces and tabs only.
            let crosses_returns = has_break;
            while start > line_start {
                let c = bytes[start - 1];
                if c == b' ' || c == b'\t' || (crosses_returns && c == b'\r') {
                    start -= 1;
                } else {
                    break;
                }
            }
            // A space escaped by a backslash or closing a hexadecimal escape is part
            // of the word, so the run opens behind that first character. Inside a
            // comment, backslashes are prose and never escape whitespace.
            let first = start;
            if first < bytes.len()
                && !in_comment(&comments, first.saturating_sub(1))
                && (is_escaped_at(bytes, first) || closes_hex_escape(bytes, first))
            {
                start += 1;
            }
            if start > last {
                return;
            }
            if self.ignore_empty_lines {
                let before_last = &bytes[line_start..last];
                if before_last.iter().all(|&b| is_css_whitespace(b)) {
                    return;
                }
            }
            if addresses
                .iter()
                .any(|a| last > a.start && last < a.end.saturating_sub(1))
            {
                return;
            }
            results.push((last, start, last + 1));
        };

        // Evaluate each line with a line break, then the final line.
        let mut i = 0usize;
        while i < bytes.len() {
            if bytes[i] == b'\n' {
                if !in_string[i] {
                    eval_line(i + 1, line_start, true);
                }
                line_start = i + 1;
            }
            i += 1;
        }
        if line_start <= bytes.len() && line_start < bytes.len() {
            eval_line(bytes.len(), line_start, false);
        }

        for (index, start, end) in results {
            let fix = Fix::delete(span(start, end));
            ctx.report_with_fix(
                Self::NAME,
                point(index),
                "Unexpected whitespace at end of line",
                fix,
            );
        }
    }
}

fn is_css_whitespace(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0c)
}

/// Whether `index` is preceded by an odd number of backslashes.
fn is_escaped_at(bytes: &[u8], index: usize) -> bool {
    let mut count = 0usize;
    let mut i = index;
    while i > 0 && bytes[i - 1] == b'\\' {
        count += 1;
        i -= 1;
    }
    count % 2 == 1
}

/// Whether the character at `index` is the one whitespace closing a preceding
/// hexadecimal escape (`\31 `). Seven hex digits leave the extra digit outside the
/// escape, so that whitespace is ordinary whitespace.
fn closes_hex_escape(bytes: &[u8], index: usize) -> bool {
    if index == 0 {
        return false;
    }
    let mut j = index;
    let mut digits = 0usize;
    while j > 0 && digits < 7 && bytes[j - 1].is_ascii_hexdigit() {
        j -= 1;
        digits += 1;
    }
    if digits == 0 || digits > 6 || j == 0 || bytes[j - 1] != b'\\' {
        return false;
    }
    // The backslash itself must not be escaped.
    let mut backslashes = 0usize;
    let mut k = j;
    while k > 0 && bytes[k - 1] == b'\\' {
        backslashes += 1;
        k -= 1;
    }
    backslashes % 2 == 1
}

#[derive(Clone, Copy)]
struct Range {
    start: usize,
    end: usize,
}

fn in_comment(spans: &[Range], index: usize) -> bool {
    spans.iter().any(|s| index >= s.start && index < s.end)
}

fn find_comment_spans(bytes: &[u8], syntax: oxc_css_parser::Syntax) -> Vec<Range> {
    let len = bytes.len();
    let spells_inline = !matches!(syntax, oxc_css_parser::Syntax::Css);
    let ends_on_form_feed = matches!(
        syntax,
        oxc_css_parser::Syntax::Scss | oxc_css_parser::Syntax::Sass
    );
    let mut spans = Vec::new();
    let mut i = 0usize;
    while i < len {
        if bytes[i] == b'"' || bytes[i] == b'\'' {
            if let Some(close) = find_string_end(bytes, i, len) {
                i = close + 1;
            } else {
                break;
            }
            continue;
        }
        if bytes[i] == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            let end = skip_block_comment(bytes, i, len);
            spans.push(Range { start: i, end });
            i = end;
            continue;
        }
        if spells_inline && bytes[i] == b'/' && i + 1 < len && bytes[i + 1] == b'/' {
            let mut j = i + 2;
            while j < len {
                let b = bytes[j];
                if b == b'\n' || b == b'\r' || (ends_on_form_feed && b == 0x0c) {
                    break;
                }
                j += 1;
            }
            spans.push(Range { start: i, end: j });
            i = j;
            continue;
        }
        i += 1;
    }
    spans
}

fn find_bare_address_spans(bytes: &[u8], comments: &[Range]) -> Vec<Range> {
    let len = bytes.len();
    let mut code = bytes.to_vec();
    for c in comments {
        for slot in &mut code[c.start.min(len)..c.end.min(len)] {
            if !matches!(*slot, b'\n' | b'\r') {
                *slot = b' ';
            }
        }
    }
    let mut spans = Vec::new();
    let mut i = 0usize;
    while i + 4 <= len {
        let b = code[i];
        if (b == b'u' || b == b'U')
            && code[i + 1].eq_ignore_ascii_case(&b'r')
            && code[i + 2].eq_ignore_ascii_case(&b'l')
            && code[i + 3] == b'('
            && !preceded_by_ident(code.get(i.wrapping_sub(1)).copied())
            && !ends_with_escape(&code[..i])
        {
            let after = i + 4;
            let mut j = after;
            while j < len && matches!(code[j], b' ' | b'\t' | b'\n' | b'\r' | 0x0c) {
                j += 1;
            }
            if j < len && (code[j] == b'"' || code[j] == b'\'') {
                i += 1;
                continue;
            }
            let mut close = after;
            let mut found = None;
            while close < len {
                if code[close] == b')' {
                    let mut count = 0usize;
                    let mut k = close;
                    while k > after && code[k - 1] == b'\\' {
                        count += 1;
                        k -= 1;
                    }
                    if count.is_multiple_of(2) {
                        found = Some(close + 1);
                        break;
                    }
                }
                close += 1;
            }
            let end = found.unwrap_or(len);
            spans.push(Range {
                start: after - 1,
                end,
            });
            i = end.max(i + 1);
            continue;
        }
        i += 1;
    }
    spans
}

/// Finds quoted strings outside comments and bare addresses. Quotes inside a bare
/// address are address characters and must not open a string across a line break.
fn find_string_spans(
    bytes: &[u8],
    _syntax: oxc_css_parser::Syntax,
    comments: &[Range],
) -> Vec<Range> {
    let len = bytes.len();
    let mut code = bytes.to_vec();
    for c in comments {
        for slot in &mut code[c.start.min(len)..c.end.min(len)] {
            if !matches!(*slot, b'\n' | b'\r') {
                *slot = b' ';
            }
        }
    }
    let addresses = find_bare_address_spans(bytes, comments);
    let mut spans = Vec::new();
    let mut i = 0usize;
    while i < len {
        if let Some(a) = addresses.iter().find(|a| i >= a.start && i < a.end) {
            i = a.end.max(i + 1);
            continue;
        }
        if in_comment(comments, i)
            && let Some(c) = comments.iter().find(|c| i >= c.start && i < c.end)
        {
            i = c.end.max(i + 1);
            continue;
        }
        if code[i] == b'"' || code[i] == b'\'' {
            if let Some(close) = find_string_end(bytes, i, len) {
                spans.push(Range {
                    start: i,
                    end: close + 1,
                });
                i = close + 1;
            } else {
                spans.push(Range { start: i, end: len });
                break;
            }
            continue;
        }
        i += 1;
    }
    spans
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

fn preceded_by_ident(byte: Option<u8>) -> bool {
    byte.is_some_and(|b| {
        b.is_ascii_alphanumeric()
            || matches!(b, b'_' | b'-' | b'#' | b'@' | b'\\' | b'}')
            || b >= 0x80
    })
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

crate::impl_rule_runner!(StylisticNoEolWhitespace, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::tester::{ExpectedWarning, FailCase, Tester, reject_start};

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
    fn stylelint_css_default() {
        let pass = vec![
            "a { b: url(c   \nd) 1px; }",
            "",
            "\n",
            "a {}",
            "a::before { content: \"  \n\t\n\"; }",
            "a,\nb {}",
            "a\n{}",
            "a {\n  color: pink; }",
            "a { color: pink;\n}",
            "a { color: pink; }\nb { color: orange; }",
            "a { color: pink; }\n\n\nb { color: orange; }",
            "a { color: pink;\n  top: 0; }",
            "a { color:\n\tpink; }",
            "a { background-position: top left,\ntop right; }",
            "@media print,\nscreen {}",
            "@media print {\n  a { color: pink; } }",
            "a\r{}",
            "a\n{\n\tcolor: pink;\n\ttop: 0;\n}",
            "@media print {\n  a {\n  color: pink;\n  }\n}\n\n@media screen {\n  b { color: orange; }\n}",
            "/* comment\n*/",
            "/* comment\r\n*/\r\n",
            "/*  */\na {}",
            "a { color: a\\ \n}",
            "a { color: a\\ \r\n}\r\n",
            "a { color: a\\\t\n/* c */ }",
            "a\\ \n{}\n@media b\\ \n{}\nc { color\\ \n: red; }",
            "a { color: red }\nb: a\\ ",
            "a { color: \\31 \n}",
            "a { color: \\31 \r\n}\r\n",
            "a { color: \\31\t\n}",
            "a\\31 \n{}\n@media b\\31 \n{}\nc { color\\31 \n: red; }",
        ];
        let fail = vec![
            reject_start(
                "a { b: 1url(c   \nd) 1px; }",
                Some("a { b: 1url(c\nd) 1px; }"),
                "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                (1, 16),
            ),
            reject_start(
                "a {}\n  \r  \nb {}",
                Some("a {}\n\nb {}"),
                "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                (2, 5),
            ),
            reject_start(
                "a { color: a\\  \n}",
                Some("a { color: a\\ \n}"),
                "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                (1, 15),
            ),
            reject_start(
                "a { color: a\\\\ \n}",
                Some("a { color: a\\\\\n}"),
                "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                (1, 15),
            ),
            reject_start(
                "a { color: \\31  \n}",
                Some("a { color: \\31 \n}"),
                "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                (1, 16),
            ),
            reject_start(
                "/* a\\ \n*/",
                Some("/* a\\\n*/"),
                "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                (1, 6),
            ),
            reject_start(
                "b: a\\  ",
                Some("b: a\\ "),
                "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                (1, 7),
            ),
            reject_start(
                " \n",
                Some("\n"),
                "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                (1, 1),
            ),
            reject_start(
                "a {}  \n  ;",
                Some("a {}\n  ;"),
                "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                (1, 6),
            ),
            reject_start(
                "/* foo  \nbar */ a { color: pink; }",
                Some("/* foo\nbar */ a { color: pink; }"),
                "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                (1, 8),
            ),
            reject_start(
                "/* \nfoo */ a { color: pink; }",
                Some("/*\nfoo */ a { color: pink; }"),
                "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                (1, 3),
            ),
            reject_start(
                "a, \nb {}",
                Some("a,\nb {}"),
                "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                (1, 3),
            ),
            reject_start(
                "a\t\n{}",
                Some("a\n{}"),
                "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                (1, 2),
            ),
            reject_start(
                "a { \n  color: pink; }",
                Some("a {\n  color: pink; }"),
                "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                (1, 4),
            ),
            reject_start(
                "a { color: pink; \n}",
                Some("a { color: pink;\n}"),
                "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                (1, 17),
            ),
            reject_start(
                "a { color: pink; }\t\nb { color: orange; }",
                Some("a { color: pink; }\nb { color: orange; }"),
                "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                (1, 19),
            ),
            reject_start(
                "a { color: pink; } \n\n\nb { color: orange; }",
                Some("a { color: pink; }\n\n\nb { color: orange; }"),
                "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                (1, 19),
            ),
            reject_start(
                "a { color: pink; }\n \n\nb { color: orange; }",
                Some("a { color: pink; }\n\n\nb { color: orange; }"),
                "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                (2, 1),
            ),
            reject_start(
                "a { color: pink; }\n\n \nb { color: orange; }",
                Some("a { color: pink; }\n\n\nb { color: orange; }"),
                "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                (3, 1),
            ),
            reject_start(
                "a { color: pink; \n  top: 0; }",
                Some("a { color: pink;\n  top: 0; }"),
                "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                (1, 17),
            ),
            reject_start(
                "a { color:\t\n\tpink; }",
                Some("a { color:\n\tpink; }"),
                "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                (1, 11),
            ),
            reject_start(
                "a { background-position: top left, \ntop right; }",
                Some("a { background-position: top left,\ntop right; }"),
                "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                (1, 35),
            ),
            reject_start(
                "@media print, \nscreen {}",
                Some("@media print,\nscreen {}"),
                "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                (1, 14),
            ),
            reject_start(
                "@media print { \n  a { color: pink; } }",
                Some("@media print {\n  a { color: pink; } }"),
                "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                (1, 15),
            ),
            reject_start(
                "a \n{\n\tcolor: pink;\n\ttop: 0;\n}",
                Some("a\n{\n\tcolor: pink;\n\ttop: 0;\n}"),
                "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                (1, 2),
            ),
            reject_start(
                "a\n{\t\n\tcolor: pink;\n\ttop: 0;\n}",
                Some("a\n{\n\tcolor: pink;\n\ttop: 0;\n}"),
                "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                (2, 2),
            ),
            reject_start(
                "a\n{\n\tcolor: pink; \n\ttop: 0;\n}",
                Some("a\n{\n\tcolor: pink;\n\ttop: 0;\n}"),
                "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                (3, 14),
            ),
            reject_start(
                "a\n{\n\tcolor: pink;\n\ttop: 0;  \n}",
                Some("a\n{\n\tcolor: pink;\n\ttop: 0;\n}"),
                "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                (4, 10),
            ),
            reject_start(
                "@media print { \n  a {\n  color: pink;\n  }\n}\n\n@media screen {\n  b { color: orange; }\n}",
                Some(
                    "@media print {\n  a {\n  color: pink;\n  }\n}\n\n@media screen {\n  b { color: orange; }\n}",
                ),
                "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                (1, 15),
            ),
            reject_start(
                "@media print {\n  a { \n  color: pink;\n  }\n}\n\n@media screen {\n  b { color: orange; }\n}",
                Some(
                    "@media print {\n  a {\n  color: pink;\n  }\n}\n\n@media screen {\n  b { color: orange; }\n}",
                ),
                "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                (2, 6),
            ),
            reject_start(
                "@media print {\n  a {\n  color: pink; \n  }\n}\n\n@media screen {\n  b { color: orange; }\n}",
                Some(
                    "@media print {\n  a {\n  color: pink;\n  }\n}\n\n@media screen {\n  b { color: orange; }\n}",
                ),
                "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                (3, 15),
            ),
            reject_start(
                "@media print {\n  a {\n  color: pink;\n  } \n}\n\n@media screen {\n  b { color: orange; }\n}",
                Some(
                    "@media print {\n  a {\n  color: pink;\n  }\n}\n\n@media screen {\n  b { color: orange; }\n}",
                ),
                "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                (4, 4),
            ),
            reject_start(
                "@media print {\n  a {\n  color: pink;\n  }\n} \n\n@media screen {\n  b { color: orange; }\n}",
                Some(
                    "@media print {\n  a {\n  color: pink;\n  }\n}\n\n@media screen {\n  b { color: orange; }\n}",
                ),
                "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                (5, 2),
            ),
            reject_start(
                "@media print {\n  a {\n  color: pink;\n  }\n}\n \n@media screen {\n  b { color: orange; }\n}",
                Some(
                    "@media print {\n  a {\n  color: pink;\n  }\n}\n\n@media screen {\n  b { color: orange; }\n}",
                ),
                "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                (6, 1),
            ),
            reject_start(
                "@media print {\n  a {\n  color: pink;\n  }\n}\n\n@media screen { \n  b { color: orange; }\n}",
                Some(
                    "@media print {\n  a {\n  color: pink;\n  }\n}\n\n@media screen {\n  b { color: orange; }\n}",
                ),
                "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                (7, 16),
            ),
            reject_start(
                "@media print {\n  a {\n  color: pink;\n  }\n}\n\n@media screen {\n  b { color: orange; } \n}",
                Some(
                    "@media print {\n  a {\n  color: pink;\n  }\n}\n\n@media screen {\n  b { color: orange; }\n}",
                ),
                "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                (8, 23),
            ),
            reject_starts(
                "a { color \n: \npink; }",
                Some("a { color\n:\npink; }"),
                vec![
                    (
                        "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                        (1, 10),
                    ),
                    (
                        "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                        (2, 2),
                    ),
                ],
            ),
            reject_starts(
                "a { padding: 0 \n0 \n0 \n0 \n; }",
                Some("a { padding: 0\n0\n0\n0\n; }"),
                vec![
                    (
                        "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                        (1, 15),
                    ),
                    (
                        "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                        (2, 2),
                    ),
                    (
                        "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                        (3, 2),
                    ),
                    (
                        "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                        (4, 2),
                    ),
                ],
            ),
            reject_starts(
                "a { padding: 0 /* \n \n*/0 0 0; }",
                Some("a { padding: 0 /*\n\n*/0 0 0; }"),
                vec![
                    (
                        "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                        (1, 18),
                    ),
                    (
                        "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                        (2, 1),
                    ),
                ],
            ),
            reject_starts(
                "a/* \n*/ \n.b { }",
                Some("a/*\n*/\n.b { }"),
                vec![
                    (
                        "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                        (1, 4),
                    ),
                    (
                        "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                        (2, 3),
                    ),
                ],
            ),
            reject_start(
                "@media \n print {}",
                Some("@media\n print {}"),
                "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                (1, 7),
            ),
            reject_start(
                "@media/* \n*/ print {}",
                Some("@media/*\n*/ print {}"),
                "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                (1, 9),
            ),
            reject_start(
                "@media print,/* \n*/screen {}",
                Some("@media print,/*\n*/screen {}"),
                "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                (1, 16),
            ),
            reject_starts(
                "/* comment      \n*/   \n",
                Some("/* comment\n*/\n"),
                vec![
                    (
                        "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                        (1, 16),
                    ),
                    (
                        "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                        (2, 5),
                    ),
                ],
            ),
            reject_starts(
                "/* comment      \n*/   ",
                Some("/* comment\n*/"),
                vec![
                    (
                        "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                        (1, 16),
                    ),
                    (
                        "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                        (2, 5),
                    ),
                ],
            ),
            reject_starts(
                "/* comment      \r\n*/   \r\n",
                Some("/* comment\r\n*/\r\n"),
                vec![
                    (
                        "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                        (1, 16),
                    ),
                    (
                        "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                        (2, 5),
                    ),
                ],
            ),
            reject_starts(
                "/* comment      \r\n*/   ",
                Some("/* comment\r\n*/"),
                vec![
                    (
                        "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                        (1, 16),
                    ),
                    (
                        "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                        (2, 5),
                    ),
                ],
            ),
            reject_starts(
                "a\n{ color: red \n}  ",
                Some("a\n{ color: red\n}"),
                vec![
                    (
                        "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                        (2, 13),
                    ),
                    (
                        "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                        (3, 3),
                    ),
                ],
            ),
            reject_starts(
                "/* This \n * fix \n * isn't \n * working. \n */",
                Some("/* This\n * fix\n * isn't\n * working.\n */"),
                vec![
                    (
                        "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                        (1, 8),
                    ),
                    (
                        "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                        (2, 7),
                    ),
                    (
                        "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                        (3, 9),
                    ),
                    (
                        "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                        (4, 12),
                    ),
                ],
            ),
            reject_starts(
                "/* This \r\n * isn't \r\n * ok. \r\n */",
                Some("/* This\r\n * isn't\r\n * ok.\r\n */"),
                vec![
                    (
                        "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                        (1, 8),
                    ),
                    (
                        "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                        (2, 9),
                    ),
                    (
                        "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                        (3, 7),
                    ),
                ],
            ),
            reject_starts(
                "/* say \" \n hi \n */",
                Some("/* say \"\n hi\n */"),
                vec![
                    (
                        "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                        (1, 9),
                    ),
                    (
                        "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                        (2, 4),
                    ),
                ],
            ),
            reject_starts(
                "/* a { color: 'x \n b \n */",
                Some("/* a { color: 'x\n b\n */"),
                vec![
                    (
                        "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                        (1, 17),
                    ),
                    (
                        "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                        (2, 3),
                    ),
                ],
            ),
            reject_starts(
                "/* a \"b \n c\" d \n */",
                Some("/* a \"b\n c\" d\n */"),
                vec![
                    (
                        "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                        (1, 8),
                    ),
                    (
                        "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                        (2, 6),
                    ),
                ],
            ),
            reject_start(
                "a { b: url(x'y) }\nc {}  \nd {}",
                Some("a { b: url(x'y) }\nc {}\nd {}"),
                "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                (2, 6),
            ),
            reject_start(
                "a { b: \"a\\\\\" }\nc {}  \nd {}",
                Some("a { b: \"a\\\\\" }\nc {}\nd {}"),
                "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                (2, 6),
            ),
        ];
        Tester::new("@stylistic/no-eol-whitespace", json!([true]), pass, fail)
            .with_fix(true)
            .test();
    }
    #[test]
    fn stylelint_html_embedded() {
        let pass = vec![
            "<div> /* After this comment we have eol whitespace */\n<style>\na {\n  color: red;\n}\n</style>\n\n</div>",
        ];
        let fail = vec![reject_start(
            "<style>\na {\n  color: red; \n}\n</style>",
            Some("<style>\na {\n  color: red;\n}\n</style>"),
            "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
            (3, 14),
        )];
        Tester::new("@stylistic/no-eol-whitespace", json!([true]), pass, fail)
            .with_custom_syntax("postcss-html")
            .with_fix(true)
            .test();
    }
    #[test]
    fn stylelint_css_ignore_empty_lines() {
        let pass = vec![
            "--x: a\n\t",
            "a {}\n     \nb {}",
            "a {}\r\n\t\r\nb {}",
            "a {}\n  \t\nb {}",
            " \n",
        ];
        let fail = vec![
            reject_start(
                "--x: a  \n\t",
                Some("--x: a\n\t"),
                "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                (1, 8),
            ),
            reject_start(
                "--x: a !important  \n\t",
                Some("--x: a !important\n\t"),
                "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                (1, 19),
            ),
            reject_start(
                "--x:  \n\t",
                Some("--x:\n\t"),
                "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                (1, 6),
            ),
            reject_start(
                "a {}  \nb {}\n  ",
                Some("a {}\nb {}\n  "),
                "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                (1, 6),
            ),
            reject_start(
                "a { color: pink; \n}",
                Some("a { color: pink;\n}"),
                "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                (1, 17),
            ),
            reject_start(
                "a { color: pink; }\t\n",
                Some("a { color: pink; }\n"),
                "Unexpected whitespace at end of line (@stylistic/no-eol-whitespace)",
                (1, 19),
            ),
        ];
        Tester::new(
            "@stylistic/no-eol-whitespace",
            json!([true, {"ignore": ["empty-lines"]}]),
            pass,
            fail,
        )
        .with_fix(true)
        .test();
    }
    #[test]
    fn stylelint_scss_default() {
        let pass = vec![
            "// comment 1\n",
            "//\n//comment\n  a\n{ color: red\n}",
            "// c\na {}",
            "/*  */\na {}",
            "$x: a\\ ",
            "$x: \\31 ",
        ];
        let fail = vec![
            reject_start(
                "a { color: b // x\\ \n}",
                Some("a { color: b // x\\\n}"),
                "Unexpected whitespace at end of line (@stylistic/scss/no-eol-whitespace)",
                (1, 19),
            ),
            reject_start(
                "//  \nb {}",
                Some("//\nb {}"),
                "Unexpected whitespace at end of line (@stylistic/scss/no-eol-whitespace)",
                (1, 4),
            ),
            reject_start(
                "//  \r\nb {}",
                Some("//\r\nb {}"),
                "Unexpected whitespace at end of line (@stylistic/scss/no-eol-whitespace)",
                (1, 4),
            ),
            reject_start(
                "//  ",
                Some("//"),
                "Unexpected whitespace at end of line (@stylistic/scss/no-eol-whitespace)",
                (1, 4),
            ),
            reject_start(
                "a {\n\tcolor: red; //  \n}",
                Some("a {\n\tcolor: red; //\n}"),
                "Unexpected whitespace at end of line (@stylistic/scss/no-eol-whitespace)",
                (2, 17),
            ),
            reject_start(
                "// comment 2  ",
                Some("// comment 2"),
                "Unexpected whitespace at end of line (@stylistic/scss/no-eol-whitespace)",
                (1, 14),
            ),
            reject_start(
                "// comment 3  \r\n",
                Some("// comment 3\r\n"),
                "Unexpected whitespace at end of line (@stylistic/scss/no-eol-whitespace)",
                (1, 14),
            ),
        ];
        Tester::new(
            "@stylistic/scss/no-eol-whitespace",
            json!([true]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }
    #[test]
    fn stylelint_scss_inline_comment_text() {
        let fail = vec![reject_start(
            ".a // c \n.b {}",
            Some(".a // c\n.b {}"),
            "Unexpected whitespace at end of line (@stylistic/scss/no-eol-whitespace)",
            (1, 8),
        )];
        Tester::new("@stylistic/scss/no-eol-whitespace", json!([true]), [], fail)
            .with_custom_syntax("postcss-scss")
            .with_fix(true)
            .test();
    }
    #[test]
    fn stylelint_less_default() {
        let pass = vec!["a { color: \\31 \n}"];
        let fail = vec![
            reject_start(
                "a { color: b // x\\ \n}",
                Some("a { color: b // x\\\n}"),
                "Unexpected whitespace at end of line (@stylistic/less/no-eol-whitespace)",
                (1, 19),
            ),
            reject_start(
                "//  ",
                Some("//"),
                "Unexpected whitespace at end of line (@stylistic/less/no-eol-whitespace)",
                (1, 4),
            ),
            reject_start(
                "a {} \n.m() !important",
                Some("a {}\n.m() !important"),
                "Unexpected whitespace at end of line (@stylistic/less/no-eol-whitespace)",
                (1, 5),
            ),
            reject_start(
                "@foo: (\n\ta,   \n\tb\n);",
                Some("@foo: (\n\ta,\n\tb\n);"),
                "Unexpected whitespace at end of line (@stylistic/less/no-eol-whitespace)",
                (2, 6),
            ),
            reject_start(
                "a {\n\t.m() !important \n\t;\n}",
                Some("a {\n\t.m() !important\n\t;\n}"),
                "Unexpected whitespace at end of line (@stylistic/less/no-eol-whitespace)",
                (2, 17),
            ),
        ];
        Tester::new(
            "@stylistic/less/no-eol-whitespace",
            json!([true]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-less")
        .with_fix(true)
        .test();
    }
}
