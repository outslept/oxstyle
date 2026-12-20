//! Disallows multiple whitespaces (`@stylistic/no-multiple-whitespaces`).
//!
//! # Checked constructs
//!
//! 1. Declaration values only. Runs of more than one inline CSS whitespace (` `, tab,
//!    bare carriage return, form feed) are reported and collapsed to one space.
//! 2. Indentation behind a line break is kept. Line breaks themselves are not runs.
//! 3. Comments, escape sequences and bare address parentheses are masked before the
//!    walk so whitespace inside them is not read as a run. Strings are skipped by the
//!    run scanner; a CSS line break ending a string unescaped stops the walk.
//! 4. When a backslash in front of a run escapes its first character, the fix keeps
//!    that character instead of writing a space (e.g. an escaped CR or form feed).
//! 5. A value's trailing whitespace before a semicolon is included; the block-owned
//!    run before a closing brace is not part of the value text.

use serde_json::Value;

use super::common::{NodeKind, report_charset_warning, span, tree};
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Disallow multiple whitespaces.
    ///
    /// Primary option: `true`.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/no-multiple-whitespaces/README.md>
    ///
    /// ### What it does
    ///
    /// Reports runs of multiple inline whitespace in declaration values and collapses
    /// each to one space. Indentation after a line break is left alone.
    ///
    /// ### Why is this bad?
    ///
    /// Multiple spaces are usually accidental and make values inconsistent.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code:
    ///
    /// ```css
    /// a { gap: 1em  2em; }
    /// ```
    ///
    /// Examples of **correct** code:
    ///
    /// ```css
    /// a { gap: 1em 2em; }
    /// ```
    "@stylistic/no-multiple-whitespaces", style, fix = fix;
    #[derive(Debug, Clone)]
    pub struct StylisticNoMultipleWhitespaces {}
}

impl CssRule for StylisticNoMultipleWhitespaces {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        if primary == Some(&Value::Bool(true)) {
            Some(Self {})
        } else {
            None
        }
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        report_charset_warning(ctx, Self::NAME);
        let tree = tree(ctx);
        let syntax = ctx.syntax;
        let source = ctx.source;
        for node in tree.nodes.iter().skip(1) {
            let NodeKind::Declaration { value_span, .. } = node.kind else {
                continue;
            };
            let base = value_span.start as usize;
            // Match PostCSS's raw value extent: trailing whitespace before the
            // semicolon belongs to the value, while a run before a closing brace is
            // owned by the block.
            let end = if node.has_semicolon {
                (node.range.end as usize).saturating_sub(1).max(base)
            } else {
                (node.end as usize).max(base)
            }
            .min(source.len());
            if base >= end {
                continue;
            }
            let value = &source[base..end];
            let errors = find_runs(value, syntax);
            for run in errors {
                let original = &value[run.start..run.start + run.count];
                let replacement = if keeps_escaped_character(value, run.start, " ") {
                    " ".to_owned()
                } else {
                    original[..original.chars().next().map_or(1, char::len_utf8)].to_owned()
                };
                let edit_span = span(base + run.start, base + run.start + run.count);
                ctx.report_with_fix(
                    Self::NAME,
                    edit_span,
                    "Unexpected multiple whitespace",
                    Fix::single(edit_span, replacement),
                );
            }
        }
    }
}

/// A collapsible whitespace run: byte offset and length in the declaration value.
struct Run {
    start: usize,
    count: usize,
}

/// Stylelint's `editKeepsEscapedCharacter`: a replacement after an odd backslash run
/// may not change the escaped character, so keep the run's own first character.
fn keeps_escaped_character(value: &str, start: usize, written: &str) -> bool {
    let bytes = value.as_bytes();
    let mut backslashes = 0usize;
    let mut i = start;
    while i > 0 && bytes[i - 1] == b'\\' {
        backslashes += 1;
        i -= 1;
    }
    if backslashes.is_multiple_of(2) {
        return true;
    }
    let original = value[start..].chars().next();
    let written_first = written.chars().next();
    original == written_first
}

#[derive(Clone, Copy)]
struct Range {
    start: usize,
    end: usize,
}

fn is_line_break_at(bytes: &[u8], i: usize) -> bool {
    bytes[i] == b'\n' || (bytes[i] == b'\r' && bytes.get(i + 1) == Some(&b'\n'))
}

fn is_css_line_break(byte: u8) -> bool {
    matches!(byte, b'\n' | b'\r' | 0x0c)
}

fn is_blank_byte(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\r' | 0x0c)
}

fn is_hex_digit(byte: u8) -> bool {
    byte.is_ascii_hexdigit()
}

fn skip_escape(bytes: &[u8], i: usize, end: usize) -> (usize, bool) {
    // Returns (end, has_character). A backslash at the end or before a CSS line
    // break is a delimiter and spells nothing.
    if i + 1 >= end {
        return (i + 1, false);
    }
    let next = bytes[i + 1];
    if is_css_line_break(next) {
        return (i + 1, false);
    }
    if is_hex_digit(next) {
        let mut j = i + 1;
        let mut digits = 0;
        while j < end && digits < 6 && is_hex_digit(bytes[j]) {
            j += 1;
            digits += 1;
        }
        if j < end {
            if bytes[j] == b'\r' && j + 1 < end && bytes[j + 1] == b'\n' {
                j += 2;
            } else if matches!(bytes[j], b' ' | b'\t' | b'\n' | b'\r' | 0x0c) {
                j += 1;
            }
        }
        return (j, true);
    }
    // A non-hex escape covers the following character (which may be multibyte).
    let ch_len = std::str::from_utf8(&bytes[i + 1..end])
        .ok()
        .and_then(|s| s.chars().next())
        .map_or(1, char::len_utf8);
    ((i + 1 + ch_len).min(end), true)
}

fn skip_string(bytes: &[u8], i: usize, end: usize) -> usize {
    let quote = bytes[i];
    let mut j = i + 1;
    while j < end {
        if bytes[j] == b'\\' {
            j = (j + 2).min(end);
            continue;
        }
        if bytes[j] == quote {
            return j + 1;
        }
        j += 1;
    }
    end
}

fn skip_block_comment(bytes: &[u8], i: usize, end: usize) -> usize {
    let mut j = i + 2;
    while j + 1 < end {
        if bytes[j] == b'*' && bytes[j + 1] == b'/' {
            return j + 2;
        }
        j += 1;
    }
    end
}

fn line_comment_end(bytes: &[u8], i: usize, end: usize, form_feed: bool) -> usize {
    let mut j = i + 2;
    while j < end {
        let b = bytes[j];
        if b == b'\n' || b == b'\r' || (form_feed && b == 0x0c) {
            break;
        }
        j += 1;
    }
    j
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
    // Backslash run at the end.
    let mut run = 0usize;
    let mut i = prefix.len();
    while i > 0 && prefix[i - 1] == b'\\' {
        run += 1;
        i -= 1;
    }
    if run % 2 == 1 {
        return true;
    }
    // A hex escape whose one closing whitespace is the final byte.
    let mut end = prefix.len();
    if matches!(prefix[end - 1], b' ' | b'\t' | b'\n' | b'\r' | 0x0c) {
        if end >= 2 && prefix[end - 1] == b'\n' && prefix[end - 2] == b'\r' {
            end -= 1;
        }
        end -= 1;
        let mut j = end;
        let mut digits = 0usize;
        while j > 0 && digits < 6 && is_hex_digit(prefix[j - 1]) {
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

fn bare_address_end(bytes: &[u8], name_at: usize, end: usize) -> Option<usize> {
    let after_open = name_at + 4;
    if after_open > end || bytes[name_at + 3] != b'(' {
        return None;
    }
    if preceded_by_ident(name_at.checked_sub(1).and_then(|i| bytes.get(i).copied())) {
        return None;
    }
    if ends_with_escape(&bytes[..name_at]) {
        return None;
    }
    let mut j = after_open;
    while j < end {
        let b = bytes[j];
        if matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0c) {
            j += 1;
        } else {
            break;
        }
    }
    if j < end && (bytes[j] == b'"' || bytes[j] == b'\'') {
        return None;
    }
    // First `)` not behind an odd run of backslashes.
    let mut close = after_open;
    while close < end {
        if bytes[close] == b')' {
            let mut count = 0usize;
            let mut k = close;
            while k > after_open && bytes[k - 1] == b'\\' {
                count += 1;
                k -= 1;
            }
            if count.is_multiple_of(2) {
                return Some(close + 1);
            }
        }
        close += 1;
    }
    Some(end)
}

/// Finds runs in a declaration value after locating comments, escapes and bare
/// address parentheses, then masks their bytes in a same-length copy.
fn find_runs(value: &str, syntax: oxc_css_parser::Syntax) -> Vec<Run> {
    let bytes = value.as_bytes();
    let len = bytes.len();
    let mut comments: Vec<Range> = Vec::new();
    let mut comment_breaks: Vec<usize> = Vec::new();
    let mut escapes: Vec<Range> = Vec::new();
    let mut addresses: Vec<Range> = Vec::new();
    let spells_inline = matches!(
        syntax,
        oxc_css_parser::Syntax::Scss | oxc_css_parser::Syntax::Sass | oxc_css_parser::Syntax::Less
    );
    let scss_or_sass = matches!(
        syntax,
        oxc_css_parser::Syntax::Scss | oxc_css_parser::Syntax::Sass
    );

    let mut i = 0usize;
    while i < len {
        let b = bytes[i];
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            let end = skip_block_comment(bytes, i, len);
            comments.push(Range { start: i, end });
            i = end;
            continue;
        }
        if spells_inline && b == b'/' && i + 1 < len && bytes[i + 1] == b'/' {
            let end = line_comment_end(bytes, i, len, scss_or_sass);
            comments.push(Range { start: i, end });
            comment_breaks.push(end);
            i = end;
            continue;
        }
        if b == b'"' || b == b'\'' {
            i = skip_string(bytes, i, len);
            continue;
        }
        if (b == b'u' || b == b'U')
            && i + 3 < len
            && bytes[i + 1].eq_ignore_ascii_case(&b'r')
            && bytes[i + 2].eq_ignore_ascii_case(&b'l')
            && bytes[i + 3] == b'('
            && let Some(end) = bare_address_end(bytes, i, len)
        {
            // A Sass interpolation inside a bare address is code to the compiler, so
            // the parentheses are masked in pieces around each interpolation.
            let mut piece_start = i + 3;
            let mut search = piece_start;
            while let Some(rel) = value[search..end].find("#{") {
                let at = search + rel;
                if at > piece_start {
                    addresses.push(Range {
                        start: piece_start,
                        end: at,
                    });
                }
                let mut depth = 1usize;
                let mut close = at + 2;
                while close < end && depth > 0 {
                    let b = bytes[close];
                    if b == b'"' || b == b'\'' {
                        close = skip_string(bytes, close, end);
                    } else if b == b'/' && close + 1 < end && bytes[close + 1] == b'*' {
                        close = skip_block_comment(bytes, close, end);
                    } else if spells_inline
                        && b == b'/'
                        && close + 1 < end
                        && bytes[close + 1] == b'/'
                    {
                        close = line_comment_end(bytes, close, end, scss_or_sass);
                    } else if b == b'\\' {
                        let (escape_end, has_character) = skip_escape(bytes, close, end);
                        if has_character {
                            escapes.push(Range {
                                start: close,
                                end: escape_end,
                            });
                        }
                        close = escape_end.max(close + 1);
                    } else {
                        match b {
                            b'{' => depth += 1,
                            b'}' => depth -= 1,
                            _ => {}
                        }
                        close += 1;
                    }
                }
                piece_start = close;
                search = close;
            }
            if piece_start < end {
                addresses.push(Range {
                    start: piece_start,
                    end,
                });
            }
            i = end;
            continue;
        }
        if b == b'\\' {
            let (end, has_character) = skip_escape(bytes, i, len);
            if has_character {
                escapes.push(Range { start: i, end });
            }
            i = end.max(i + 1);
            continue;
        }
        i += 1;
    }

    let mut walked = bytes.to_vec();
    let preserve_linebreaks = |walked: &mut [u8], range: Range| {
        for at in range.start..range.end.min(walked.len()) {
            if is_line_break_at(bytes, at) {
                walked[at] = bytes[at];
            } else {
                walked[at] = b'x';
            }
        }
    };

    for range in escapes {
        // The line break closing a hexadecimal escape stays a break in the
        // copy, as it does for the run scanner that counts lines.
        let keep_from = if range.end >= range.start + 3 && bytes[range.end - 1] == b'\n' {
            if range.end >= range.start + 4 && bytes[range.end - 2] == b'\r' {
                range.end - 2
            } else {
                range.end - 1
            }
        } else {
            range.end
        };
        for at in range.start..range.end.min(walked.len()) {
            walked[at] = if at >= keep_from { bytes[at] } else { b'x' };
        }
    }
    for range in comments {
        preserve_linebreaks(&mut walked, range);
    }
    for range in addresses {
        preserve_linebreaks(&mut walked, range);
    }

    find_runs_walked(&walked, &comment_breaks)
}

fn is_escaped_at(bytes: &[u8], pos: usize) -> bool {
    let mut count = 0usize;
    let mut j = pos;
    while j > 0 && bytes[j - 1] == b'\\' {
        count += 1;
        j -= 1;
    }
    count % 2 == 1
}

fn continues_string(bytes: &[u8], pos: usize) -> bool {
    let check = if bytes[pos] == b'\n' && pos > 0 && bytes[pos - 1] == b'\r' {
        pos - 1
    } else {
        pos
    };
    is_escaped_at(bytes, check)
}

/// Walks the masked copy tracking strings and line starts. Keep in sync with
/// stylelint-stylistic's `findRuns`: escaped newlines continue a string, while an
/// unescaped CSS line break in a string ends the walk before later runs.
fn find_runs_walked(walked: &[u8], comment_breaks: &[usize]) -> Vec<Run> {
    let len = walked.len();
    let mut in_string = false;
    let mut string_char = 0u8;
    let mut after_newline = true;
    let mut errors = Vec::new();
    let mut i = 0usize;

    while i < len {
        let byte = walked[i];

        if in_string && is_css_line_break(byte) && !continues_string(walked, i) {
            break;
        }

        if !in_string && (byte == b'"' || byte == b'\'') {
            in_string = true;
            string_char = byte;
            after_newline = false;
            i += 1;
            continue;
        }
        if in_string {
            if byte == string_char && !is_escaped_at(walked, i) {
                in_string = false;
            }
            after_newline = false;
            i += 1;
            continue;
        }

        if is_line_break_at(walked, i) || comment_breaks.contains(&i) {
            after_newline = true;
            i += 1;
            continue;
        }

        if is_blank_byte(byte) {
            if after_newline {
                while i < len && is_blank_byte(walked[i]) && !is_line_break_at(walked, i) {
                    i += 1;
                }
                after_newline = false;
                continue;
            }

            let start = i;
            let mut count = 0usize;
            while i < len && is_blank_byte(walked[i]) && !is_line_break_at(walked, i) {
                count += 1;
                i += 1;
            }
            if count > 1 {
                errors.push(Run { start, count });
            }
            after_newline = false;
            continue;
        }

        after_newline = false;
        i += 1;
    }

    errors
}

crate::impl_rule_runner!(StylisticNoMultipleWhitespaces, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::tester::{ExpectedWarning, FailCase, Tester, reject_messages, reject_start};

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
            "a { b: \"c\r\"\r  d; e: f }",
            "a { b: \"c\u{c}  d  e\"; f: g }",
            "a { b: c\\\t ; d: e }",
            "a { b: c\\2c  d }",
            "a { b: c\\1f60  d; e: f }",
            "a { b: url(c\\  d) }",
            "a { b: url(c\\2c  d) }",
            "/* This  is  comment */\na { gap: 0 /* And   another   comment */ }",
            "a { b: c /* x  y */ d }",
            "a { b: c /* x\\\t  y */ d }",
            "a { b: c /* \" */ \"x  y\" }",
            "a::before { content: \"   \" }",
            "a { grid-template-areas: \"a  b\" \"c  d\" }",
            "a { gap: 1em 2em }",
            "a { aspect-ratio: 1 / 2 }",
            "a { aspect-ratio: 1/2 }",
            "a { color: rgb(0 0 0) }",
            "a { color: rgb(0 0 0/0) }",
            "a { color: rgb(0 0 0 / 0) }",
            "a { transform: translate(50%,50%) }",
            "a { transform: translate(50%, 50%) }",
            "a {\n  color: pink }",
            "a { color: red;\n  top: 0 }",
            "a {\n  background-position:\n    top left,\n    top right;\n}",
            "a { --b: red\t }",
        ];
        let fail = vec![
            reject_starts(
                "a { b: c  /* x  y */  d }",
                Some("a { b: c /* x  y */ d }"),
                vec![
                    (
                        "Unexpected multiple whitespace (@stylistic/no-multiple-whitespaces)",
                        (1, 9),
                    ),
                    (
                        "Unexpected multiple whitespace (@stylistic/no-multiple-whitespaces)",
                        (1, 21),
                    ),
                ],
            ),
            reject_start(
                "a { b: c /* \" */ d  e }",
                Some("a { b: c /* \" */ d e }"),
                "Unexpected multiple whitespace (@stylistic/no-multiple-whitespaces)",
                (1, 19),
            ),
            reject_start(
                "a { b: c\\\t  d; e: f }",
                Some("a { b: c\\\t d; e: f }"),
                "Unexpected multiple whitespace (@stylistic/no-multiple-whitespaces)",
                (1, 11),
            ),
            reject_start(
                "a { b: c\\2c   d }",
                Some("a { b: c\\2c  d }"),
                "Unexpected multiple whitespace (@stylistic/no-multiple-whitespaces)",
                (1, 13),
            ),
            reject_start(
                "a { b: c\\'d  e; f: g }",
                Some("a { b: c\\'d e; f: g }"),
                "Unexpected multiple whitespace (@stylistic/no-multiple-whitespaces)",
                (1, 12),
            ),
            reject_start(
                "a { b: c\\1f60   d; e: f }",
                Some("a { b: c\\1f60  d; e: f }"),
                "Unexpected multiple whitespace (@stylistic/no-multiple-whitespaces)",
                (1, 15),
            ),
            reject_start(
                "a { b: c\\2c\u{c}  d; e: f }",
                Some("a { b: c\\2c\u{c} d; e: f }"),
                "Unexpected multiple whitespace (@stylistic/no-multiple-whitespaces)",
                (1, 13),
            ),
            reject_start(
                "a { b: c\\\\  d; e: f }",
                Some("a { b: c\\\\ d; e: f }"),
                "Unexpected multiple whitespace (@stylistic/no-multiple-whitespaces)",
                (1, 11),
            ),
            reject_messages(
                "a { b: url(c\\\t  d) }",
                Some("a { b: url(c\\\t  d) }"),
                vec![],
            ),
            reject_messages(
                "a { b: url(c\\\t  \n d) }",
                Some("a { b: url(c\\\t  \n d) }"),
                vec![],
            ),
            reject_messages("a { b: url(c  d) }", Some("a { b: url(c  d) }"), vec![]),
            reject_start(
                "a { b: 1url(c  d) }",
                Some("a { b: 1url(c d) }"),
                "Unexpected multiple whitespace (@stylistic/no-multiple-whitespaces)",
                (1, 14),
            ),
            reject_start(
                "a { b: \"c\\\r\n  d\"  e; f: g }",
                Some("a { b: \"c\\\r\n  d\" e; f: g }"),
                "Unexpected multiple whitespace (@stylistic/no-multiple-whitespaces)",
                (2, 5),
            ),
            reject_start(
                "a {\n\tb: c\r\t\td;\n}",
                Some("a {\n\tb: c d;\n}"),
                "Unexpected multiple whitespace (@stylistic/no-multiple-whitespaces)",
                (2, 6),
            ),
            reject_start(
                "a { b: c \r d; e: f }",
                Some("a { b: c d; e: f }"),
                "Unexpected multiple whitespace (@stylistic/no-multiple-whitespaces)",
                (1, 9),
            ),
            reject_start(
                "a { b: c\\\r  d; e: f }",
                Some("a { b: c\\\rd; e: f }"),
                "Unexpected multiple whitespace (@stylistic/no-multiple-whitespaces)",
                (1, 10),
            ),
            reject_start(
                "a { b: c\\\u{c}  d; e: f }",
                Some("a { b: c\\\u{c}d; e: f }"),
                "Unexpected multiple whitespace (@stylistic/no-multiple-whitespaces)",
                (1, 10),
            ),
            reject_start(
                "a { b: url(c\"d)  e; f: g }",
                Some("a { b: url(c\"d) e; f: g }"),
                "Unexpected multiple whitespace (@stylistic/no-multiple-whitespaces)",
                (1, 16),
            ),
            reject_start(
                "a { b: url(c'd)  e, url(f'g  h); i: j }",
                Some("a { b: url(c'd) e, url(f'g  h); i: j }"),
                "Unexpected multiple whitespace (@stylistic/no-multiple-whitespaces)",
                (1, 16),
            ),
            reject_messages(
                "a { b: url(c\\2c\r  d) }",
                Some("a { b: url(c\\2c\r  d) }"),
                vec![],
            ),
            reject_start(
                "a { gap: 1em  2em }",
                Some("a { gap: 1em 2em }"),
                "Unexpected multiple whitespace (@stylistic/no-multiple-whitespaces)",
                (1, 13),
            ),
            reject_start(
                "a { grid-template-areas: \"a  b\"  \"c  d\" }",
                Some("a { grid-template-areas: \"a  b\" \"c  d\" }"),
                "Unexpected multiple whitespace (@stylistic/no-multiple-whitespaces)",
                (1, 32),
            ),
            reject_start(
                "a { aspect-ratio: 1  / 2 }",
                Some("a { aspect-ratio: 1 / 2 }"),
                "Unexpected multiple whitespace (@stylistic/no-multiple-whitespaces)",
                (1, 20),
            ),
            reject_start(
                "a { aspect-ratio: 1 /  2 }",
                Some("a { aspect-ratio: 1 / 2 }"),
                "Unexpected multiple whitespace (@stylistic/no-multiple-whitespaces)",
                (1, 22),
            ),
            reject_start(
                "a { color: rgb(0  0 0) }",
                Some("a { color: rgb(0 0 0) }"),
                "Unexpected multiple whitespace (@stylistic/no-multiple-whitespaces)",
                (1, 17),
            ),
            reject_start(
                "a { color: rgb(0 0  0) }",
                Some("a { color: rgb(0 0 0) }"),
                "Unexpected multiple whitespace (@stylistic/no-multiple-whitespaces)",
                (1, 19),
            ),
            reject_start(
                "a { color: rgb(0 0 0  / 0) }",
                Some("a { color: rgb(0 0 0 / 0) }"),
                "Unexpected multiple whitespace (@stylistic/no-multiple-whitespaces)",
                (1, 21),
            ),
            reject_start(
                "a { color: rgb(0 0 0 /  0) }",
                Some("a { color: rgb(0 0 0 / 0) }"),
                "Unexpected multiple whitespace (@stylistic/no-multiple-whitespaces)",
                (1, 23),
            ),
            reject_start(
                "a { transform: translate(50%,  50%) }",
                Some("a { transform: translate(50%, 50%) }"),
                "Unexpected multiple whitespace (@stylistic/no-multiple-whitespaces)",
                (1, 30),
            ),
            reject_start(
                "a {\n  background-position:\n    top  left,\n    top right;\n}",
                Some("a {\n  background-position:\n    top left,\n    top right;\n}"),
                "Unexpected multiple whitespace (@stylistic/no-multiple-whitespaces)",
                (3, 8),
            ),
            reject_start(
                "a {\n  background-position:\n    top left,\n    top  right;\n}",
                Some("a {\n  background-position:\n    top left,\n    top right;\n}"),
                "Unexpected multiple whitespace (@stylistic/no-multiple-whitespaces)",
                (4, 8),
            ),
            reject_starts(
                "a {\n  background-position:\n    top  left,\n    top  right;\n}",
                Some("a {\n  background-position:\n    top left,\n    top right;\n}"),
                vec![
                    (
                        "Unexpected multiple whitespace (@stylistic/no-multiple-whitespaces)",
                        (3, 8),
                    ),
                    (
                        "Unexpected multiple whitespace (@stylistic/no-multiple-whitespaces)",
                        (4, 8),
                    ),
                ],
            ),
            reject_start(
                "a { --b: red  blue\t }",
                Some("a { --b: red blue\t }"),
                "Unexpected multiple whitespace (@stylistic/no-multiple-whitespaces)",
                (1, 13),
            ),
            reject_start(
                "a { b: red\t ; --z: q }",
                Some("a { b: red ; --z: q }"),
                "Unexpected multiple whitespace (@stylistic/no-multiple-whitespaces)",
                (1, 11),
            ),
            reject_start(
                "a { --b: red\t ; --z: q }",
                Some("a { --b: red ; --z: q }"),
                "Unexpected multiple whitespace (@stylistic/no-multiple-whitespaces)",
                (1, 13),
            ),
        ];
        Tester::new(
            "@stylistic/no-multiple-whitespaces",
            json!([true]),
            pass,
            fail,
        )
        .with_fix(true)
        .test();
    }

    // Upstream fix-only `describe` cases also cover second linting of the fixed
    // output; putting that output in `pass` checks it stays clean and stable.

    #[test]
    fn css_double_slash_comment_run() {
        Tester::new(
            "@stylistic/no-multiple-whitespaces",
            json!([true]),
            vec!["a { b: c // x y\n; }"],
            vec![reject_start(
                "a { b: c // x  y\n; }",
                Some("a { b: c // x y\n; }"),
                "Unexpected multiple whitespace (@stylistic/no-multiple-whitespaces)",
                (1, 14),
            )],
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn css_url_string_run() {
        Tester::new(
            "@stylistic/no-multiple-whitespaces",
            json!([true]),
            vec!["a { b: url(c\"d  e\") f }"],
            vec![reject_start(
                "a { b: url(c\"d  e\")  f }",
                Some("a { b: url(c\"d  e\") f }"),
                "Unexpected multiple whitespace (@stylistic/no-multiple-whitespaces)",
                (1, 20),
            )],
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn scss_escaped_tab_in_url_interpolation() {
        let fixed = "a { b: url(c#{d\\\t e}f) }";
        Tester::new(
            "@stylistic/scss/no-multiple-whitespaces",
            json!([true]),
            vec![fixed],
            vec![reject_start(
                "a { b: url(c#{d\\\t  e}f) }",
                Some(fixed),
                "Unexpected multiple whitespace (@stylistic/scss/no-multiple-whitespaces)",
                (1, 18),
            )],
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }

    #[test]
    fn scss_escaped_space_in_url_interpolation() {
        let code = "a { b: url(c#{d\\  e}f) }";
        Tester::new(
            "@stylistic/scss/no-multiple-whitespaces",
            json!([true]),
            vec![code],
            [],
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }

    #[test]
    fn scss_hex_escape_closing_space_in_url_interpolation() {
        let code = "a { b: url(c#{d\\2c  e}f) }";
        Tester::new(
            "@stylistic/scss/no-multiple-whitespaces",
            json!([true]),
            vec![code],
            [],
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }

    #[test]
    fn scss_run_in_url_interpolation() {
        Tester::new(
            "@stylistic/scss/no-multiple-whitespaces",
            json!([true]),
            vec!["a { b: url(c#{d e}f) }"],
            vec![reject_start(
                "a { b: url(c#{d  e}f) }",
                Some("a { b: url(c#{d e}f) }"),
                "Unexpected multiple whitespace (@stylistic/scss/no-multiple-whitespaces)",
                (1, 16),
            )],
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }

    #[test]
    fn scss_double_slash_comment_of_value() {
        let code = "a { b: c // x  y\n; }";
        Tester::new(
            "@stylistic/scss/no-multiple-whitespaces",
            json!([true]),
            vec![code],
            [],
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }

    #[test]
    fn scss_url_address_double_slash_comment() {
        let address = "a { b: url(http://x/y  z.png) }";
        Tester::new(
            "@stylistic/scss/no-multiple-whitespaces",
            json!([true]),
            vec![address],
            [],
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }

    #[test]
    fn scss_string_in_url_run_behind_it() {
        Tester::new(
            "@stylistic/scss/no-multiple-whitespaces",
            json!([true]),
            vec!["a { b: url(c\"d  e\") f }"],
            vec![reject_start(
                "a { b: url(c\"d  e\")  f }",
                Some("a { b: url(c\"d  e\") f }"),
                "Unexpected multiple whitespace (@stylistic/scss/no-multiple-whitespaces)",
                (1, 20),
            )],
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }

    #[test]
    fn scss_string_in_url_interpolation_run_behind_it() {
        Tester::new(
            "@stylistic/scss/no-multiple-whitespaces",
            json!([true]),
            vec!["a { b: url(c#{\"d  e\"}) f }"],
            vec![reject_start(
                "a { b: url(c#{\"d  e\"})  f }",
                Some("a { b: url(c#{\"d  e\"}) f }"),
                "Unexpected multiple whitespace (@stylistic/scss/no-multiple-whitespaces)",
                (1, 23),
            )],
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }

    #[test]
    fn scss_carriage_return_closes_double_slash_comment() {
        let code = "a {\n\tb: c // x\r  y\n\t\td;\n}";
        Tester::new(
            "@stylistic/scss/no-multiple-whitespaces",
            json!([true]),
            vec![code],
            [],
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }

    #[test]
    fn less_double_slash_comment_of_value() {
        let code = "a { b: c // x  y\n; }";
        Tester::new(
            "@stylistic/less/no-multiple-whitespaces",
            json!([true]),
            vec![code],
            [],
        )
        .with_custom_syntax("postcss-less")
        .with_fix(true)
        .test();
    }

    #[test]
    fn less_url_address_double_slash_comment() {
        let address = "a { b: url(http://x/y  z.png) }";
        Tester::new(
            "@stylistic/less/no-multiple-whitespaces",
            json!([true]),
            vec![address],
            [],
        )
        .with_custom_syntax("postcss-less")
        .with_fix(true)
        .test();
    }

    #[test]
    fn less_escaped_string_in_url_run_behind_it() {
        Tester::new(
            "@stylistic/less/no-multiple-whitespaces",
            json!([true]),
            vec!["a { b: url(~\"c  d\") e }"],
            vec![reject_start(
                "a { b: url(~\"c  d\")  e }",
                Some("a { b: url(~\"c  d\") e }"),
                "Unexpected multiple whitespace (@stylistic/less/no-multiple-whitespaces)",
                (1, 20),
            )],
        )
        .with_custom_syntax("postcss-less")
        .with_fix(true)
        .test();
    }

    #[test]
    fn less_carriage_return_closes_double_slash_comment() {
        let code = "a {\n\tb: c // x\r  y\n\t\td;\n}";
        Tester::new(
            "@stylistic/less/no-multiple-whitespaces",
            json!([true]),
            vec![code],
            [],
        )
        .with_custom_syntax("postcss-less")
        .with_fix(true)
        .test();
    }
}
