//! Limits the number of adjacent empty lines (`@stylistic/max-empty-lines`).
//!
//! The warning pass scans raw line feeds while blanking strings, bare `url(...)`
//! addresses and, with `ignore: ["comments"]`, comments. It reproduces Stylelint's
//! special handling of a run opening the file and of the line a file ends on: `0`
//! does not count the final break as an extra empty line. The fix collapses runs of
//! `\r\n`/`\n` breaks outside skipped spans, using separate caps for a leading run and
//! the trailing whitespace run.

use serde_json::Value;

use super::common::{point, report_charset_warning, span};
use super::function_comma_space_after::{reading_of, scan_comments_and_addresses};
use super::function_max_empty_lines::bare_address_spans;
use super::max_line_length::{AddressSpan, CommentReading, blank_comments, find_string_spans};
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Limit the number of adjacent empty lines.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/max-empty-lines/README.md>
    ///
    /// ### What it does
    ///
    /// Allows at most the configured integer number of consecutive empty lines, with
    /// optional `ignore: ["comments"]` to skip runs covered by comments. Strings and
    /// bare `url(...)` address text are skipped; the autofix collapses excessive runs
    /// while preserving each break's `\r\n` or `\n` spelling.
    ///
    /// ### Why is this bad?
    ///
    /// Long runs of blank lines interrupt scanning and usually accumulate by accident.
    /// Limiting them keeps stylesheets compact while allowing an optional convention
    /// for spacing.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for `2`:
    /// ```css
    /// a {}
    ///
    ///
    ///
    /// b {}
    /// ```
    ///
    /// Examples of **correct** code for `2`:
    /// ```css
    /// a {}
    ///
    ///
    /// b {}
    /// ```
    "@stylistic/max-empty-lines", style, fix = fix;
    #[derive(Debug, Clone, Copy)]
    pub struct StylisticMaxEmptyLines {
        /// Maximum number of empty lines allowed between adjacent line breaks.
        max: i64,
        /// Whether line breaks inside comments are skipped from warnings and fixes.
        ignore_comments: bool,
    }
}

fn is_css_ws_byte(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0c)
}

fn break_slices(run: &str) -> Vec<&str> {
    let bytes = run.as_bytes();
    let mut breaks = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'\r' && i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
            breaks.push(&run[i..i + 2]);
            i += 2;
        } else if bytes[i] == b'\n' {
            breaks.push(&run[i..i + 1]);
            i += 1;
        } else {
            i += 1;
        }
    }
    breaks
}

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

fn in_spans(index: usize, spans: &[AddressSpan]) -> bool {
    spans
        .iter()
        .any(|span| span.start <= index && index < span.end)
}

impl CssRule for StylisticMaxEmptyLines {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        let primary = primary?;
        let max = primary.as_i64().or_else(|| {
            primary
                .as_f64()
                .filter(|v| v.fract() == 0.0)
                .map(|v| v as i64)
        })?;
        let mut ignore_comments = false;
        if let Some(secondary) = secondary {
            let obj = secondary.as_object()?;
            if !obj.is_empty() {
                if obj.keys().any(|k| k != "ignore") {
                    return None;
                }
                if let Some(ignore) = obj.get("ignore") {
                    let mut apply = |s: &str| -> bool {
                        match s {
                            "comments" => {
                                ignore_comments = true;
                                true
                            }
                            _ => false,
                        }
                    };
                    match ignore {
                        Value::String(s) => {
                            if !apply(s) {
                                return None;
                            }
                        }
                        Value::Array(items) => {
                            for item in items {
                                if !apply(item.as_str()?) {
                                    return None;
                                }
                            }
                        }
                        _ => return None,
                    }
                }
            }
        }
        Some(Self {
            max,
            ignore_comments,
        })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        report_charset_warning(ctx, Self::NAME);
        let source = ctx.source;
        let reading = reading_of(ctx.syntax);
        let plain_css = CommentReading {
            spells: false,
            tokenizes: false,
            ends_on_form_feed: false,
        };
        // Locate comments first, then scan strings and bare addresses in the
        // comment-blanked copy so comment delimiters or quotes cannot hide each other.
        let comments = scan_comments_and_addresses(source, reading).0;
        let code_blank = blank_comments(source, comments.as_slice());
        let strings = find_string_spans(&code_blank, plain_css);
        let bare = bare_address_spans(&code_blank);

        let mut skip_for_fix: Vec<AddressSpan> = Vec::new();
        skip_for_fix.extend_from_slice(&strings);
        skip_for_fix.extend_from_slice(&bare);
        if self.ignore_comments {
            skip_for_fix.extend(comments.iter().map(|span| AddressSpan {
                start: span.start,
                end: span.end,
            }));
        }

        // Build the search text where ignored spans are blanked to spaces.
        let mut search = source.as_bytes().to_vec();
        let mut spans_to_blank: Vec<AddressSpan> = Vec::new();
        spans_to_blank.extend_from_slice(&strings);
        spans_to_blank.extend_from_slice(&bare);
        if self.ignore_comments {
            spans_to_blank.extend(comments.iter().map(|span| AddressSpan {
                start: span.start,
                end: span.end,
            }));
        }
        for span in &spans_to_blank {
            let start = span.start.min(search.len());
            let end = span.end.min(search.len());
            for b in &mut search[start..end] {
                *b = b' ';
            }
        }

        // Count empty lines on the blanked search copy, but report offsets in the
        // original source. Adjacent breaks are recognized by exact byte adjacency so
        // whitespace between them resets the count (Stylelint checks only `\r?\n` runs).
        let max = self.max;
        let end_of_file = source.trim_end_matches([' ', '\t']).len();
        // `opensALine`: a standalone file's text opens a line; an embedded section's
        // text opens one only when the host code before it ends on a line break.
        let head_opens_a_line = match ctx.embedded() {
            Some(embedded) => {
                embedded.code_before.is_empty() || embedded.code_before.ends_with('\n')
            }
            None => true,
        };
        let is_eof_node = ctx.embedded().is_none();
        let mut empty_lines: i64 = 0;
        let mut last_index: Option<usize> = None;
        let mut opens_the_file = false;
        let mut warnings: Vec<usize> = Vec::new();

        let mut index = 0usize;
        while index < search.len() {
            if search[index] != b'\n' {
                index += 1;
                continue;
            }
            let match_start = if index > 0
                && source.as_bytes().get(index - 1) == Some(&b'\r')
                && source.as_bytes().get(index) == Some(&b'\n')
            {
                index - 1
            } else {
                index
            };
            let match_end = index + 1;
            let eof = match_end >= end_of_file;
            let opens_the_text = match_start == 0 && head_opens_a_line;
            if opens_the_text || last_index == Some(match_start) {
                empty_lines += 1;
            } else {
                empty_lines = 0;
            }
            opens_the_file = opens_the_text || (opens_the_file && last_index == Some(match_start));
            last_index = Some(match_end);
            let problem = empty_lines > max;
            if !eof && !problem {
                index += 1;
                continue;
            }
            if problem {
                warnings.push(match_start);
            }
            // For positive maxima, the final break counts as one more line unless the
            // whole file was an opening run of breaks, which is already reported.
            if eof && max != 0 && !opens_the_file {
                empty_lines += 1;
                if empty_lines > max && is_eof_node {
                    warnings.push(match_end);
                }
            }
            index += 1;
        }

        // Build the collapsed text once, skipping strings, bare addresses and ignored
        // comments. A run at the start keeps `max` breaks; an interior run keeps
        // `max + 1`; a run at the trailing whitespace keeps at least one final break
        // (or `max` when larger), matching Stylelint's edit caps.
        let tail_start = {
            let bytes = source.as_bytes();
            let mut i = bytes.len();
            while i > 0 && is_css_ws_byte(bytes[i - 1]) {
                i -= 1;
            }
            i
        };
        let mut edits: Vec<(usize, usize, String)> = Vec::new();
        for (start, end) in break_runs(source) {
            let Some(run) = source.get(start..end) else {
                continue;
            };
            if in_spans(start, &skip_for_fix) {
                continue;
            }
            let cap: i64 = if start == 0 {
                if head_opens_a_line { max } else { max + 1 }
            } else if start >= tail_start {
                if is_eof_node { max.max(1) } else { max + 1 }
            } else {
                max + 1
            };
            let cap = cap.max(0) as usize;
            let breaks = break_slices(run);
            if breaks.len() > cap {
                let replacement: String = breaks.iter().take(cap).copied().collect();
                edits.push((start, end, replacement));
            }
        }
        let fixed_source = if edits.is_empty() {
            None
        } else {
            let mut text = source.to_owned();
            let mut sorted = edits;
            sorted.sort_by_key(|edit| std::cmp::Reverse(edit.0));
            for (start, end, replacement) in sorted {
                if start <= end && end <= text.len() {
                    text.replace_range(start..end, &replacement);
                }
            }
            Some(text)
        };
        let message = if max == 1 {
            "Expected no more than 1 empty line".to_owned()
        } else {
            format!("Expected no more than {max} empty lines")
        };
        for warning_offset in warnings {
            // Stylelint's file-wide fix rewrites every offending run; attach the same
            // full-source replacement to each reported warning so any fix pass applies it.
            let fix = fixed_source
                .as_ref()
                .map(|text| Fix::single(span(0, source.len()), text.clone()));
            ctx.report_with_fix(Self::NAME, point(warning_offset), message.clone(), fix);
        }
    }
}

crate::impl_rule_runner!(StylisticMaxEmptyLines, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::tester::{FailCase, Tester, reject_messages, reject_start};

    const CSS_RULE_NAME: &str = "@stylistic/max-empty-lines";
    const SCSS_RULE_NAME: &str = "@stylistic/scss/max-empty-lines";
    const LESS_RULE_NAME: &str = "@stylistic/less/max-empty-lines";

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
    fn stylelint_max_0_a_blank_line_opening_stylesheet() {
        let pass: &[&str] = &["a {}\n", "a {}\n   "];
        let fail: &[FailCase] = &[
            reject_start(
                "\na {}",
                "a {}",
                "Expected no more than 0 empty lines",
                (1, 1),
            ),
            reject_start(
                "a {}\n\n   ",
                "a {}\n   ",
                "Expected no more than 0 empty lines",
                (2, 1),
            ),
            reject_start(
                "a {\n\tb: c;\n\n}\n",
                "a {\n\tb: c;\n}\n",
                "Expected no more than 0 empty lines",
                (3, 1),
            ),
            reject_start(
                "\n   ",
                "   ",
                "Expected no more than 0 empty lines",
                (1, 1),
            ),
            reject_start(
                "\r\n   ",
                "   ",
                "Expected no more than 0 empty lines",
                (1, 1),
            ),
            reject_warnings_start(
                "\n\n   ",
                "   ",
                vec![
                    ("Expected no more than 0 empty lines".to_owned(), 1, 1),
                    ("Expected no more than 0 empty lines".to_owned(), 2, 1),
                ],
            ),
            reject_start(
                "\n   \n",
                "   \n",
                "Expected no more than 0 empty lines",
                (1, 1),
            ),
            reject_start("\n;", ";", "Expected no more than 0 empty lines", (1, 1)),
            reject_start(
                "\n;a {}",
                ";a {}",
                "Expected no more than 0 empty lines",
                (1, 1),
            ),
            reject_start(
                ";\n\na {}",
                ";\na {}",
                "Expected no more than 0 empty lines",
                (2, 1),
            ),
            reject_start(
                "\n\ta {}",
                "\ta {}",
                "Expected no more than 0 empty lines",
                (1, 1),
            ),
            reject_warnings_start(
                "﻿\n\na {}",
                "﻿a {}",
                vec![
                    ("Expected no more than 0 empty lines".to_owned(), 1, 1),
                    ("Expected no more than 0 empty lines".to_owned(), 2, 1),
                ],
            ),
            reject_start(
                "a {\n\t--b: red\n\n}\n",
                "a {\n\t--b: red\n}\n",
                "Expected no more than 0 empty lines",
                (3, 1),
            ),
        ];
        Tester::new(CSS_RULE_NAME, json!([0]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_max_1_two_blank_lines_opening_stylesheet() {
        let pass: &[&str] = &[
            "\na {}",
            "\r\na {}",
            "a {}\n",
            "a {}\r\n",
            "a {}\n   ",
            "a {}\nb {}",
            "a {}\r\nb {}",
            "a {}\n\nb {}",
            "a {}\r\n\r\nb {}",
            "/** horse */\n\nb {}",
            "/** horse */\r\n\r\nb {}",
            "a {}\n\n/** horse */\n\nb {}",
            "a {}\r\n\r\n/** horse */\r\n\r\nb {}",
            "\n",
            "\r\n",
            "\n   ",
            "a {}\r\n\nb {}",
            "a { b: url(//x.y/z) \"c\\\n\n\nd\" }",
        ];
        let fail: &[FailCase] = &[
            reject_start(
                "\n\na {}",
                "\na {}",
                "Expected no more than 1 empty line",
                (2, 1),
            ),
            reject_start(
                "\r\n\r\na {}",
                "\r\na {}",
                "Expected no more than 1 empty line",
                (2, 1),
            ),
            reject_start(
                "a {}\n\n",
                "a {}\n",
                "Expected no more than 1 empty line",
                (3, 1),
            ),
            reject_start(
                "a {}\r\n\r\n",
                "a {}\r\n",
                "Expected no more than 1 empty line",
                (3, 1),
            ),
            reject_start(
                "a {}\n\n   ",
                "a {}\n   ",
                "Expected no more than 1 empty line",
                (3, 1),
            ),
            reject_start(
                "a {}\r\n\r\n   ",
                "a {}\r\n   ",
                "Expected no more than 1 empty line",
                (3, 1),
            ),
            reject_start(
                "a {}\n\n\t",
                "a {}\n\t",
                "Expected no more than 1 empty line",
                (3, 1),
            ),
            reject_start(
                "a {}\n\n\nb {}",
                "a {}\n\nb {}",
                "Expected no more than 1 empty line",
                (3, 1),
            ),
            reject_start(
                "a {}\r\n\r\n\r\nb {}",
                "a {}\r\n\r\nb {}",
                "Expected no more than 1 empty line",
                (3, 1),
            ),
            reject_start(
                "a {}\n\n/** horse */\n\n\nb {}",
                "a {}\n\n/** horse */\n\nb {}",
                "Expected no more than 1 empty line",
                (5, 1),
            ),
            reject_start(
                "a {}\n\n\n/** horse */\n\nb {}",
                "a {}\n\n/** horse */\n\nb {}",
                "Expected no more than 1 empty line",
                (3, 1),
            ),
            reject_start(
                "a {}\r\n\r\n/** horse */\r\n\r\n\r\nb {}",
                "a {}\r\n\r\n/** horse */\r\n\r\nb {}",
                "Expected no more than 1 empty line",
                (5, 1),
            ),
            reject_start(
                "/* horse\n\n\n */\na {}",
                "/* horse\n\n */\na {}",
                "Expected no more than 1 empty line",
                (3, 1),
            ),
            reject_start(
                "/* horse\r\n\r\n\r\n */\r\na {}",
                "/* horse\r\n\r\n */\r\na {}",
                "Expected no more than 1 empty line",
                (3, 1),
            ),
            reject_start(
                "a {\n\tb: c;\n\n\n}\n",
                "a {\n\tb: c;\n\n}\n",
                "Expected no more than 1 empty line",
                (4, 1),
            ),
            reject_start(
                "a {\r\n\tb: c;\r\n\r\n\r\n}\r\n",
                "a {\r\n\tb: c;\r\n\r\n}\r\n",
                "Expected no more than 1 empty line",
                (4, 1),
            ),
            reject_start(
                "a {\n\n\n}\n",
                "a {\n\n}\n",
                "Expected no more than 1 empty line",
                (3, 1),
            ),
            reject_start(
                "@media (x) {\n\ta {}\n\n\n}\n",
                "@media (x) {\n\ta {}\n\n}\n",
                "Expected no more than 1 empty line",
                (4, 1),
            ),
            reject_start(
                "@media (x) {\n\ta {\n\t\tb: c;\n\n\n\t}\n}\n",
                "@media (x) {\n\ta {\n\t\tb: c;\n\n\t}\n}\n",
                "Expected no more than 1 empty line",
                (5, 1),
            ),
            reject_start(
                "a {\n\tb: c;\n\n\n;\n}\n",
                "a {\n\tb: c;\n\n;\n}\n",
                "Expected no more than 1 empty line",
                (4, 1),
            ),
            reject_start(
                "a {\n\tb {}\n\n\n;\n}\n",
                "a {\n\tb {}\n\n;\n}\n",
                "Expected no more than 1 empty line",
                (4, 1),
            ),
            reject_start(
                "a {\r\n\tb {}\r\n\r\n\r\n;\r\n}\r\n",
                "a {\r\n\tb {}\r\n\r\n;\r\n}\r\n",
                "Expected no more than 1 empty line",
                (4, 1),
            ),
            reject_warnings_start(
                "a {\n\tb {}\n\n\n;\n\n\n}\n",
                "a {\n\tb {}\n\n;\n\n}\n",
                vec![
                    ("Expected no more than 1 empty line".to_owned(), 4, 1),
                    ("Expected no more than 1 empty line".to_owned(), 7, 1),
                ],
            ),
            reject_start(
                "a {}\n\n\n;\n",
                "a {}\n\n;\n",
                "Expected no more than 1 empty line",
                (3, 1),
            ),
            reject_start(
                "a\n\n\n{}\n",
                "a\n\n{}\n",
                "Expected no more than 1 empty line",
                (3, 1),
            ),
            reject_start(
                "a\r\n\r\n\r\n{}\r\n",
                "a\r\n\r\n{}\r\n",
                "Expected no more than 1 empty line",
                (3, 1),
            ),
            reject_start(
                "a {\n\tb:\n\n\nc;\n}\n",
                "a {\n\tb:\n\nc;\n}\n",
                "Expected no more than 1 empty line",
                (4, 1),
            ),
            reject_start(
                "a {\n\tb\n\n\n: c;\n}\n",
                "a {\n\tb\n\n: c;\n}\n",
                "Expected no more than 1 empty line",
                (4, 1),
            ),
            reject_start(
                "a {\n\tb: c\n\n\n;\n}\n",
                "a {\n\tb: c\n\n;\n}\n",
                "Expected no more than 1 empty line",
                (4, 1),
            ),
            reject_start(
                "a {\n\t--b: c\n\n\n;\n}\n",
                "a {\n\t--b: c\n\n;\n}\n",
                "Expected no more than 1 empty line",
                (4, 1),
            ),
            reject_warnings_start(
                "--x: a\n\n\n",
                "--x: a\n",
                vec![
                    ("Expected no more than 1 empty line".to_owned(), 3, 1),
                    ("Expected no more than 1 empty line".to_owned(), 4, 1),
                ],
            ),
            reject_start(
                "--x: a\n\n",
                "--x: a\n",
                "Expected no more than 1 empty line",
                (3, 1),
            ),
            reject_warnings_start(
                "--x: a !important\n\n\n",
                "--x: a !important\n",
                vec![
                    ("Expected no more than 1 empty line".to_owned(), 3, 1),
                    ("Expected no more than 1 empty line".to_owned(), 4, 1),
                ],
            ),
            reject_start(
                "a {\n\tb: c !important\n\n\n;\n}\n",
                "a {\n\tb: c !important\n\n;\n}\n",
                "Expected no more than 1 empty line",
                (4, 1),
            ),
            reject_start(
                "a {\n\tb: c\n\n\n!important;\n}\n",
                "a {\n\tb: c\n\n!important;\n}\n",
                "Expected no more than 1 empty line",
                (4, 1),
            ),
            reject_start(
                "a {\n\tb: c !\n\n\nimportant;\n}\n",
                "a {\n\tb: c !\n\nimportant;\n}\n",
                "Expected no more than 1 empty line",
                (4, 1),
            ),
            reject_start(
                "@media\n\n\n(x) {}\n",
                "@media\n\n(x) {}\n",
                "Expected no more than 1 empty line",
                (3, 1),
            ),
            reject_start(
                "@media (x)\n\n\n{}\n",
                "@media (x)\n\n{}\n",
                "Expected no more than 1 empty line",
                (3, 1),
            ),
            reject_start(
                "@import \"x\"\n\n\n;\n",
                "@import \"x\"\n\n;\n",
                "Expected no more than 1 empty line",
                (3, 1),
            ),
            reject_start(
                "a {\n\t@extend .b\n\n\n;\n}\n",
                "a {\n\t@extend .b\n\n;\n}\n",
                "Expected no more than 1 empty line",
                (4, 1),
            ),
            reject_start(
                "a {\n\t@extend .b\n\n\n\t/* c */\n}\n",
                "a {\n\t@extend .b\n\n\t/* c */\n}\n",
                "Expected no more than 1 empty line",
                (4, 1),
            ),
            reject_warnings_start(
                ";\n\n\n\na {}",
                ";\n\na {}",
                vec![
                    ("Expected no more than 1 empty line".to_owned(), 3, 1),
                    ("Expected no more than 1 empty line".to_owned(), 4, 1),
                ],
            ),
            reject_start("\n\n", "\n", "Expected no more than 1 empty line", (2, 1)),
            reject_start(
                "\r\n\r\n",
                "\r\n",
                "Expected no more than 1 empty line",
                (2, 1),
            ),
            reject_start(
                "\n\n   ",
                "\n   ",
                "Expected no more than 1 empty line",
                (2, 1),
            ),
            reject_start(
                "\n   \n\n",
                "\n   \n",
                "Expected no more than 1 empty line",
                (4, 1),
            ),
            reject_start(
                "﻿\n\na {}",
                "﻿\na {}",
                "Expected no more than 1 empty line",
                (2, 1),
            ),
            reject_warnings_start(
                "﻿a {}\n\n\n",
                "﻿a {}\n",
                vec![
                    ("Expected no more than 1 empty line".to_owned(), 3, 1),
                    ("Expected no more than 1 empty line".to_owned(), 4, 1),
                ],
            ),
            reject_warnings_start(
                "a {\r\n\tb: c;\r\n\n\r\n\n}\r\n",
                "a {\r\n\tb: c;\r\n\n}\r\n",
                vec![
                    ("Expected no more than 1 empty line".to_owned(), 4, 1),
                    ("Expected no more than 1 empty line".to_owned(), 5, 1),
                ],
            ),
            reject_warnings_start(
                "a {\r\n\tb: c;\n\n\n\n}\r\n",
                "a {\r\n\tb: c;\n\n}\r\n",
                vec![
                    ("Expected no more than 1 empty line".to_owned(), 4, 1),
                    ("Expected no more than 1 empty line".to_owned(), 5, 1),
                ],
            ),
            reject_warnings_start(
                "a {}\r\n  \n\n\n\nb {}",
                "a {}\r\n  \n\nb {}",
                vec![
                    ("Expected no more than 1 empty line".to_owned(), 4, 1),
                    ("Expected no more than 1 empty line".to_owned(), 5, 1),
                ],
            ),
            reject_warnings_start(
                "a {}\n\r\n\n\r\nb {}",
                "a {}\n\r\nb {}",
                vec![
                    ("Expected no more than 1 empty line".to_owned(), 3, 1),
                    ("Expected no more than 1 empty line".to_owned(), 4, 1),
                ],
            ),
            reject_warnings_start(
                "\n\r\n\na {}",
                "\na {}",
                vec![
                    ("Expected no more than 1 empty line".to_owned(), 2, 1),
                    ("Expected no more than 1 empty line".to_owned(), 3, 1),
                ],
            ),
            reject_warnings_start(
                "a {}\n\r\n\n\r\n",
                "a {}\n",
                vec![
                    ("Expected no more than 1 empty line".to_owned(), 3, 1),
                    ("Expected no more than 1 empty line".to_owned(), 4, 1),
                    ("Expected no more than 1 empty line".to_owned(), 5, 1),
                ],
            ),
            reject_warnings_start(
                "/* horse\n\r\n\n\r\n */\na {}",
                "/* horse\n\r\n */\na {}",
                vec![
                    ("Expected no more than 1 empty line".to_owned(), 3, 1),
                    ("Expected no more than 1 empty line".to_owned(), 4, 1),
                ],
            ),
            reject_start(
                "a { b: url(x'y) }\n\n\nc {}",
                "a { b: url(x'y) }\n\nc {}",
                "Expected no more than 1 empty line",
                (3, 1),
            ),
            reject_start(
                "a { b: \"a\\\\\" }\n\n\nc {}",
                "a { b: \"a\\\\\" }\n\nc {}",
                "Expected no more than 1 empty line",
                (3, 1),
            ),
            reject_start(
                "a {\n\tb: \"c\n\n\n\nd\";\n}\n\n\ne {}\n",
                "a {\n\tb: \"c\n\n\n\nd\";\n}\n\ne {}\n",
                "Expected no more than 1 empty line",
                (9, 1),
            ),
            reject_start(
                "a,\n\n\nb {}\n",
                "a,\n\nb {}\n",
                "Expected no more than 1 empty line",
                (3, 1),
            ),
            reject_start(
                "a,\r\n\r\n\r\nb {}\r\n",
                "a,\r\n\r\nb {}\r\n",
                "Expected no more than 1 empty line",
                (3, 1),
            ),
            reject_start(
                "@media (x)\n\n\nand (y) {}\n",
                "@media (x)\n\nand (y) {}\n",
                "Expected no more than 1 empty line",
                (3, 1),
            ),
            reject_start(
                "a {\n\tb: c\n\n\nd;\n}\n",
                "a {\n\tb: c\n\nd;\n}\n",
                "Expected no more than 1 empty line",
                (4, 1),
            ),
            reject_start(
                "a {\n\t--b: c\n\n\nd;\n}\n",
                "a {\n\t--b: c\n\nd;\n}\n",
                "Expected no more than 1 empty line",
                (4, 1),
            ),
            reject_messages("a {\n\tb: url(c\n\n\nd);\n}\n", None, vec![]),
            reject_start(
                "/* a\n\n\nb */\n",
                "/* a\n\nb */\n",
                "Expected no more than 1 empty line",
                (3, 1),
            ),
            reject_start(
                "a {\n\tb: c /* x\n\n\ny */ d;\n}\n",
                "a {\n\tb: c /* x\n\ny */ d;\n}\n",
                "Expected no more than 1 empty line",
                (4, 1),
            ),
            reject_start(
                "a /* x\n\n\ny */ {}\n",
                "a /* x\n\ny */ {}\n",
                "Expected no more than 1 empty line",
                (3, 1),
            ),
        ];
        Tester::new(CSS_RULE_NAME, json!([1]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_max_1_two_blank_lines_opening_embedded_stylesheet_run() {
        let pass: &[&str] = &[
            "<div>\n\n\n\n\n<style>\n/* horse */\n</style>\n\n\n\n</div>",
            "<div>\n<style>\n/* horse */\n\n</style>\n</div>",
            "<div style=\"\ncolor: pink;\n\n\">\n<style>\n/* style1 */\n\n</style>\n<style>\n/* style2 */\n\n</style>\n</div>",
            "<html><!-- when there is no end tag -->\n<style>\na {color: pink;}\n\n",
            "<div style=\"\n\ncolor: pink\"></div>",
        ];
        let fail: &[FailCase] = &[
            reject_start(
                "<style>\n\n\na {}\n</style>",
                "<style>\n\na {}\n</style>",
                "Expected no more than 1 empty line",
                (3, 1),
            ),
            reject_start(
                "<div>\n<style>\n/* horse */\n\n\n</style>\n</div>",
                "<div>\n<style>\n/* horse */\n\n</style>\n</div>",
                "Expected no more than 1 empty line",
                (5, 1),
            ),
            reject_start(
                "<div style=\"color: pink;\n\n\n\">\n</div>",
                "<div style=\"color: pink;\n\n\">\n</div>",
                "Expected no more than 1 empty line",
                (3, 1),
            ),
            reject_start(
                "<div style=\"color: pink;\">\n<style>\na {}\n\n</style>\n<style>\na {}\n\n\n</style>\n</div>",
                "<div style=\"color: pink;\">\n<style>\na {}\n\n</style>\n<style>\na {}\n\n</style>\n</div>",
                "Expected no more than 1 empty line",
                (9, 1),
            ),
            reject_start(
                "<style>\na {\n\tb: c;\n\n\n}\n</style>\n",
                "<style>\na {\n\tb: c;\n\n}\n</style>\n",
                "Expected no more than 1 empty line",
                (5, 1),
            ),
            reject_start(
                "<style>﻿a {}\n\n\nb {}</style>",
                "<style>﻿a {}\n\nb {}</style>",
                "Expected no more than 1 empty line",
                (3, 1),
            ),
        ];
        Tester::new(CSS_RULE_NAME, json!([1]), pass, fail)
            .with_fix(true)
            .with_custom_syntax("postcss-html")
            .test();
    }

    #[test]
    fn stylelint_max_0_a_blank_line_closing_embedded_stylesheet() {
        let pass: &[&str] = &["<div style=\"\ncolor: pink\"></div>"];
        let fail: &[FailCase] = &[
            reject_start(
                "<style>\na {}\n\n</style>",
                "<style>\na {}\n</style>",
                "Expected no more than 0 empty lines",
                (3, 1),
            ),
            reject_start(
                "<div style=\"color: pink;\n\n\"></div>",
                "<div style=\"color: pink;\n\"></div>",
                "Expected no more than 0 empty lines",
                (2, 1),
            ),
            reject_start(
                "<style>\n\na {}\n</style>",
                "<style>\na {}\n</style>",
                "Expected no more than 0 empty lines",
                (2, 1),
            ),
            reject_start(
                "<div style=\"\n\ncolor: pink\"></div>",
                "<div style=\"\ncolor: pink\"></div>",
                "Expected no more than 0 empty lines",
                (2, 1),
            ),
            reject_warnings_start(
                "<style>\n\n\n;\n\n</style>",
                "<style>\n;\n</style>",
                vec![
                    ("Expected no more than 0 empty lines".to_owned(), 2, 1),
                    ("Expected no more than 0 empty lines".to_owned(), 3, 1),
                    ("Expected no more than 0 empty lines".to_owned(), 5, 1),
                ],
            ),
        ];
        Tester::new(CSS_RULE_NAME, json!([0]), pass, fail)
            .with_fix(true)
            .with_custom_syntax("postcss-html")
            .test();
    }

    #[test]
    fn stylelint_max_2() {
        let pass: &[&str] = &[
            "a {}\nb {}",
            "a {}\n\nb {}",
            "a {}\n\n\nb {}",
            "a {}\r\n\r\n\r\nb {}",
            "a {}\n\n\n/** horse */\n\n\nb {}",
            "a {}\r\n\r\n\r\n/** horse */\r\n\r\n\r\nb {}",
            "a {}\n\n   ",
            "\n\n",
        ];
        let fail: &[FailCase] = &[
            reject_start(
                "a {}\n\n\n   ",
                "a {}\n\n   ",
                "Expected no more than 2 empty lines",
                (4, 1),
            ),
            reject_start(
                "a {}\n\n\n\nb {}",
                "a {}\n\n\nb {}",
                "Expected no more than 2 empty lines",
                (4, 1),
            ),
            reject_start(
                "a {}\r\n\r\n\r\n\r\nb {}",
                "a {}\r\n\r\n\r\nb {}",
                "Expected no more than 2 empty lines",
                (4, 1),
            ),
            reject_start(
                "a {}\n\n/** horse */\n\n\n\nb {}",
                "a {}\n\n/** horse */\n\n\nb {}",
                "Expected no more than 2 empty lines",
                (6, 1),
            ),
            reject_start(
                "a {}\r\n\r\n/** horse */\r\n\r\n\r\n\r\nb {}",
                "a {}\r\n\r\n/** horse */\r\n\r\n\r\nb {}",
                "Expected no more than 2 empty lines",
                (6, 1),
            ),
            reject_start(
                "/* horse\n\n\n\n */\na {}",
                "/* horse\n\n\n */\na {}",
                "Expected no more than 2 empty lines",
                (4, 1),
            ),
            reject_start(
                "/* horse\r\n\r\n\r\n\r\n */\r\na {}",
                "/* horse\r\n\r\n\r\n */\r\na {}",
                "Expected no more than 2 empty lines",
                (4, 1),
            ),
            reject_start(
                "a {\n\tb: c;\n\n\n\n}\n",
                "a {\n\tb: c;\n\n\n}\n",
                "Expected no more than 2 empty lines",
                (5, 1),
            ),
            reject_start(
                "\n\n\n",
                "\n\n",
                "Expected no more than 2 empty lines",
                (3, 1),
            ),
        ];
        Tester::new(CSS_RULE_NAME, json!([2]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_max_2_ignore_comments() {
        let pass: &[&str] = &[
            "a {}\n\n/*\n\n\n\n*/\n\nb {}",
            "a {}\r\n\r\n/*\r\n\r\n\r\n\r\n*/\r\n\r\nb {}",
            "a {}\n\n/**\n\n\n\n\n\n\n*/\n\nb {}",
            "a {}\r\n\r\n/**\r\n\r\n\r\n\r\n\r\n\r\n\r\n*/\r\n\r\nb {}",
            "a {\n display: block;\n /*\n\n\n\n */\n}\n\n",
            "a {\r\n display: block;\r\n /*\r\n\r\n\r\n\r\n */\r\n}\r\n\r\n",
            "a { b: url(//x.y/z) \"c\\\n\n\n\nd\" }",
            "a { b: url(x'y) }\n/* c\n\n\n\nd */\ne {}",
        ];
        let fail: &[FailCase] = &[
            reject_start(
                "a { b: 1\\2c\n\n\n\n}",
                "a { b: 1\\2c\n\n\n}",
                "Expected no more than 2 empty lines",
                (4, 1),
            ),
            reject_start(
                "a {}\n\n/*\n\n\n\n\n*/\n\n\n\nb {}",
                "a {}\n\n/*\n\n\n\n\n*/\n\n\nb {}",
                "Expected no more than 2 empty lines",
                (11, 1),
            ),
            reject_start(
                "a {}\r\n\r\n/**\r\n\r\n\r\n\r\n\r\n*/\r\n\r\n\r\n\r\nb {}",
                "a {}\r\n\r\n/**\r\n\r\n\r\n\r\n\r\n*/\r\n\r\n\r\nb {}",
                "Expected no more than 2 empty lines",
                (11, 1),
            ),
            reject_start(
                "a {}\n\n\n   ",
                "a {}\n\n   ",
                "Expected no more than 2 empty lines",
                (4, 1),
            ),
            reject_warnings_start(
                "a {}\n\n/*\n\n\n\n\n*/\r\n\n\r\n\n\r\nb {}",
                "a {}\n\n/*\n\n\n\n\n*/\r\n\n\r\nb {}",
                vec![
                    ("Expected no more than 2 empty lines".to_owned(), 11, 1),
                    ("Expected no more than 2 empty lines".to_owned(), 12, 1),
                ],
            ),
            reject_start(
                "a { b: url(http://x.y/z) }\n\n\n\nc {}",
                "a { b: url(http://x.y/z) }\n\n\nc {}",
                "Expected no more than 2 empty lines",
                (4, 1),
            ),
            reject_start(
                "a {\n\tb: url(//x.y/z)\n\n\n\n}\n",
                "a {\n\tb: url(//x.y/z)\n\n\n}\n",
                "Expected no more than 2 empty lines",
                (5, 1),
            ),
            reject_start(
                "a { b: url(/*x) }\n\n\n\nc {}",
                "a { b: url(/*x) }\n\n\nc {}",
                "Expected no more than 2 empty lines",
                (4, 1),
            ),
            reject_warnings_start(
                "/* a *//* b */\n\n\n\n\nc {}",
                "/* a *//* b */\n\n\nc {}",
                vec![
                    ("Expected no more than 2 empty lines".to_owned(), 4, 1),
                    ("Expected no more than 2 empty lines".to_owned(), 5, 1),
                ],
            ),
            reject_warnings_start(
                "a {\n\tb: c /* x\n\n\n\ny */ d;\n}\n\n\n\n\ne {}\n",
                "a {\n\tb: c /* x\n\n\n\ny */ d;\n}\n\n\ne {}\n",
                vec![
                    ("Expected no more than 2 empty lines".to_owned(), 10, 1),
                    ("Expected no more than 2 empty lines".to_owned(), 11, 1),
                ],
            ),
            reject_warnings_start(
                "a /* x\n\n\n\ny */ {}\n\n\n\n\nb {}\n",
                "a /* x\n\n\n\ny */ {}\n\n\nb {}\n",
                vec![
                    ("Expected no more than 2 empty lines".to_owned(), 8, 1),
                    ("Expected no more than 2 empty lines".to_owned(), 9, 1),
                ],
            ),
        ];
        Tester::new(CSS_RULE_NAME, json!([2,{"ignore":"comments"}]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_scss_max_2() {
        let pass: &[&str] = &["\n\n// one", "// one\n\n", "// one\n\n\n// two\n"];
        let fail: &[FailCase] = &[
            reject_start(
                "\n\n\n// one",
                "\n\n// one",
                "Expected no more than 2 empty lines",
                (3, 1),
            ),
            reject_start(
                "// one\n\n\n",
                "// one\n\n",
                "Expected no more than 2 empty lines",
                (4, 1),
            ),
            reject_start(
                "// one\n\n\n\n// two\n",
                "// one\n\n\n// two\n",
                "Expected no more than 2 empty lines",
                (4, 1),
            ),
            reject_start(
                "a {\n\t@include x\n\n\n\n}\n",
                "a {\n\t@include x\n\n\n}\n",
                "Expected no more than 2 empty lines",
                (5, 1),
            ),
            reject_start(
                "a {\n\tfont: {\n\t\tfamily: x;\n\n\n\n\t}\n}\n",
                "a {\n\tfont: {\n\t\tfamily: x;\n\n\n\t}\n}\n",
                "Expected no more than 2 empty lines",
                (6, 1),
            ),
            reject_start(
                "a {\n\tfont: 12px {\n\t\tfamily: x;\n\n\n\n\t}\n}\n",
                "a {\n\tfont: 12px {\n\t\tfamily: x;\n\n\n\t}\n}\n",
                "Expected no more than 2 empty lines",
                (6, 1),
            ),
            reject_start(
                "a {\n\tfont: 12px {\n\t\tfamily: x;\n\t}\n}\n\n\n\nb {}\n",
                "a {\n\tfont: 12px {\n\t\tfamily: x;\n\t}\n}\n\n\nb {}\n",
                "Expected no more than 2 empty lines",
                (8, 1),
            ),
            reject_start(
                "a {} // it's\n\n\n\nb { c: 'd' }",
                "a {} // it's\n\n\nb { c: 'd' }",
                "Expected no more than 2 empty lines",
                (4, 1),
            ),
            reject_start(
                "a {\n\tb:\n\n\n\n{ c: d; }\n}\n",
                "a {\n\tb:\n\n\n{ c: d; }\n}\n",
                "Expected no more than 2 empty lines",
                (5, 1),
            ),
        ];
        Tester::new(SCSS_RULE_NAME, json!([2]), pass, fail)
            .with_fix(true)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn stylelint_scss_max_1_ignore_comments() {
        let pass: &[&str] = &[];
        let fail: &[FailCase] = &[
            reject_start(
                "// one\n\n\n// two\n",
                "// one\n\n// two\n",
                "Expected no more than 1 empty line",
                (3, 1),
            ),
            reject_warnings_start(
                "a {} // c\r\n\n\r\n\nb {}",
                "a {} // c\r\n\nb {}",
                vec![
                    ("Expected no more than 1 empty line".to_owned(), 3, 1),
                    ("Expected no more than 1 empty line".to_owned(), 4, 1),
                ],
            ),
            reject_start(
                "a {\n\tb: url(//x.y/z);\n\n\n}\n",
                "a {\n\tb: url(//x.y/z);\n\n}\n",
                "Expected no more than 1 empty line",
                (4, 1),
            ),
        ];
        Tester::new(
            SCSS_RULE_NAME,
            json!([1,{"ignore":["comments"]}]),
            pass,
            fail,
        )
        .with_fix(true)
        .with_custom_syntax("postcss-scss")
        .test();
    }

    #[test]
    fn stylelint_less_max_1() {
        let pass: &[&str] = &["a {\n\t.m()\n\n}\n"];
        let fail: &[FailCase] = &[
            reject_start(
                "a {\n\t.m()\n\n\n}\n",
                "a {\n\t.m()\n\n}\n",
                "Expected no more than 1 empty line",
                (4, 1),
            ),
            reject_start(
                "// one\n\n\n// two\n",
                "// one\n\n// two\n",
                "Expected no more than 1 empty line",
                (3, 1),
            ),
            reject_start(
                "a {\n\t.m() !important;\n\n\n\tcolor: pink;\n}\n",
                "a {\n\t.m() !important;\n\n\tcolor: pink;\n}\n",
                "Expected no more than 1 empty line",
                (4, 1),
            ),
            reject_start(
                "a {} // it's\n\n\nb { c: 'd' }",
                "a {} // it's\n\nb { c: 'd' }",
                "Expected no more than 1 empty line",
                (3, 1),
            ),
            reject_start(
                "a {\n\t.m() !important\n\n\n;\n}\n",
                "a {\n\t.m() !important\n\n;\n}\n",
                "Expected no more than 1 empty line",
                (4, 1),
            ),
        ];
        Tester::new(LESS_RULE_NAME, json!([1]), pass, fail)
            .with_fix(true)
            .with_custom_syntax("postcss-less")
            .test();
    }

    #[test]
    fn stylelint_less_max_1_ignore_comments() {
        let pass: &[&str] = &[];
        let fail: &[FailCase] = &[
            reject_start(
                "// one\n\n\n// two\n",
                "// one\n\n// two\n",
                "Expected no more than 1 empty line",
                (3, 1),
            ),
            reject_warnings_start(
                "a {} // c\r\n\n\r\n\nb {}",
                "a {} // c\r\n\nb {}",
                vec![
                    ("Expected no more than 1 empty line".to_owned(), 3, 1),
                    ("Expected no more than 1 empty line".to_owned(), 4, 1),
                ],
            ),
            reject_start(
                "a {\n\tb: url(//x.y/z);\n\n\n}\n",
                "a {\n\tb: url(//x.y/z);\n\n}\n",
                "Expected no more than 1 empty line",
                (4, 1),
            ),
        ];
        Tester::new(
            LESS_RULE_NAME,
            json!([1,{"ignore":["comments"]}]),
            pass,
            fail,
        )
        .with_fix(true)
        .with_custom_syntax("postcss-less")
        .test();
    }
}
