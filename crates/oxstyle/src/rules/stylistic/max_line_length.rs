//! Limits the length of a line (`@stylistic/max-line-length`).
//!
//! # Checked constructs
//!
//! 1. Every line of the stylesheet, split on `\n`; the `\r` of a CRLF pair is not part of
//!    the line and is neither measured nor excluded.
//! 2. Columns are counted in UTF-16 code units. A tab reaches the next `tabSize` stop, the
//!    way `tab-size` counts one, taking as many columns as remain to that stop.
//! 3. Addresses are left out of the count: the string of an `@import`, of a Sass `@use` or
//!    `@forward`, and of a Less `@plugin`, plus the address of every `url()` call. A bare
//!    `url()` address drops whole, whitespace at its edges aside; a quoted one drops only
//!    the string, so anything behind it still counts.
//! 4. Lines matching `ignorePattern` are skipped. `ignore: "comments"` limits the check to
//!    non-comment lines, `ignore: "non-comments"` limits it to comment lines, and a line
//!    with no space past its indentation is left alone by default.

use serde_json::Value;

use super::common::{point, report_charset_warning};
use crate::{context::LintContext, rules::CssRule, utils::OptionMatcher};

crate::define_oxstyle_rule! {
    /// Limit the length of a line.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/max-line-length/README.md>
    ///
    /// ### What it does
    ///
    /// Reports every line longer than the configured maximum number of characters, leaving
    /// out the addresses a stylesheet imports or references through `url()`. Secondary
    /// options limit the check to comment or non-comment lines, skip lines by pattern, and
    /// measure tabs to the next tab stop of a configured width.
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to enforce a maximum line length for readable stylesheets and
    /// consistent review diffs.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule with `20`:
    /// ```css
    /// a { color: 0; top: 0; }
    /// ```
    ///
    /// Examples of **correct** code for this rule with `20`:
    /// ```css
    /// a {
    ///   color: 0;
    ///   top: 0;
    /// }
    /// ```
    "@stylistic/max-line-length", style;
    #[derive(Debug, Clone)]
    pub struct StylisticMaxLineLength {
        /// Maximum line width in columns.
        max: i64,
        /// Ignore lines lying inside or beginning with a comment.
        ignore_comments: bool,
        /// Report only lines lying inside or beginning with a comment.
        ignore_non_comments: bool,
        /// Skip lines matching any of these configured patterns.
        ignore_patterns: Vec<OptionMatcher>,
        /// Width of one tab stop; `1` unless configured, so a tab is one character.
        tab_size: usize,
    }
}

impl CssRule for StylisticMaxLineLength {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        // The primary option is a number; a non-number or missing value disables the rule.
        let max = primary?.as_i64()?;
        let mut ignore_comments = false;
        let mut ignore_non_comments = false;
        let mut ignore_patterns = Vec::new();
        let mut tab_size = 1usize;

        if let Some(sec) = secondary {
            if sec.is_null() {
                return Some(Self {
                    max,
                    ignore_comments,
                    ignore_non_comments,
                    ignore_patterns,
                    tab_size,
                });
            }
            let obj = sec.as_object()?;
            // Stylelint's validateOptions rejects any secondary key not in its schema.
            if obj
                .keys()
                .any(|key| !matches!(key.as_str(), "ignore" | "ignorePattern" | "tabSize"))
            {
                return None;
            }
            if let Some(ignore) = obj.get("ignore") {
                let mut apply = |s: &str| -> bool {
                    match s {
                        "comments" => ignore_comments = true,
                        "non-comments" => ignore_non_comments = true,
                        _ => return false,
                    }
                    true
                };
                match ignore {
                    Value::String(s) => {
                        if !apply(s) {
                            return None;
                        }
                    }
                    Value::Array(arr) => {
                        for item in arr {
                            if !apply(item.as_str()?) {
                                return None;
                            }
                        }
                    }
                    _ => return None,
                }
            }
            if let Some(pat) = obj.get("ignorePattern") {
                // OptionMatcher parses `/pattern/flags` as a regex and keeps a plain string
                // as a literal, matching Stylelint's matchesStringOrRegExp.
                match pat {
                    Value::String(s) => ignore_patterns.push(OptionMatcher::parse(s)),
                    Value::Array(arr) => {
                        for item in arr {
                            ignore_patterns.push(OptionMatcher::parse(item.as_str()?));
                        }
                    }
                    _ => return None,
                }
            }
            if let Some(ts) = obj.get("tabSize") {
                // Stylelint requires a positive integer here: fractional numbers, strings,
                // zero and negative numbers are invalid.
                let n = ts.as_i64()?;
                if n <= 0 {
                    return None;
                }
                tab_size = n as usize;
            }
        }

        Some(Self {
            max,
            ignore_comments,
            ignore_non_comments,
            ignore_patterns,
            tab_size,
        })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        // The plugin's shared `@charset` hint is reported before the rule's own problems,
        // exactly as defineRule places it in front of the first rule reading the root.
        report_charset_warning(ctx, Self::NAME);
        let source = ctx.source;
        let reading = reading_for_syntax(ctx.syntax);
        let addressing = address_at_rules_for_syntax(ctx.syntax);

        let scan = scan_text(source, reading, addressing);
        let comments = &scan.comments;
        let addresses = &scan.addresses;

        let mut line_start = 0usize;
        let mut inside_comment = false;
        loop {
            let next_lf = source[line_start..]
                .find('\n')
                .map_or(source.len(), |rel| line_start + rel);
            let mut line_end = next_lf;
            // PostCSS counts a line up to its line feed; the carriage return of a CRLF
            // pair is not part of the line.
            if next_lf < source.len()
                && line_end > line_start
                && source.as_bytes()[line_end - 1] == b'\r'
            {
                line_end -= 1;
            }
            let line_text = &source[line_start..line_end];

            // Address spans never contain a line break (push_* omits those that do), so
            // filtering by overlap assigns each one to exactly one line.
            let excluded: Vec<(usize, usize)> = addresses
                .iter()
                .filter(|a| a.start < line_end && a.end > line_start)
                .map(|a| {
                    (
                        a.start.max(line_start) - line_start,
                        a.end.min(line_end) - line_start,
                    )
                })
                .collect();

            if !is_ignored(line_text, &self.ignore_patterns) {
                let width = measure_line(line_text, &excluded, self.tab_size);
                if width > self.max {
                    // Upstream trims the rest of the stylesheet from the line start, so a
                    // blank or whitespace-only line followed by a comment is read as a
                    // comment line too.
                    let rest =
                        source[line_start..].trim_start_matches(crate::utils::is_js_whitespace);
                    let starts_like_comment = rest.starts_with("/*") || rest.starts_with("//");
                    let comment_line = inside_comment || starts_like_comment;
                    // `ignore: "comments"` lets comment lines stand and checks other lines;
                    // `ignore: "non-comments"` checks only comment lines. With both names
                    // configured, upstream's two guards skip every line.
                    let should_report = if self.ignore_comments {
                        !(comment_line || self.ignore_non_comments)
                    } else if self.ignore_non_comments {
                        comment_line
                    } else {
                        // A line with no space past its indentation is left alone.
                        line_text
                            .trim_start_matches(crate::utils::is_js_whitespace)
                            .contains(' ')
                    };
                    if should_report {
                        // Report on the last character before the line break, matching
                        // upstream's `nextNewlineIndex - 1`.
                        let complaint = if line_end > line_start {
                            let mut c = line_end - 1;
                            while c > line_start && !source.is_char_boundary(c) {
                                c -= 1;
                            }
                            c
                        } else {
                            line_end
                        };
                        let message = format!(
                            "Expected line length to be no more than {} {}",
                            self.max,
                            if self.max == 1 {
                                "character"
                            } else {
                                "characters"
                            }
                        );
                        ctx.report(Self::NAME, point(complaint), message);
                    }
                }
            }

            if next_lf >= source.len() {
                break;
            }
            // style-search marks a line as inside a comment when its opening newline lies
            // within a comment span; a `//` comment ends before its newline.
            inside_comment = comments
                .iter()
                .any(|c| c.start <= next_lf && next_lf < c.end);
            line_start = next_lf + 1;
        }
    }
}

/// Returns `true` when any `ignorePattern` entry matches the whole line.
fn is_ignored(line: &str, patterns: &[OptionMatcher]) -> bool {
    patterns.iter().any(|pattern| pattern.is_match(line))
}

/// Measures a line in columns, expanding tabs to the next `tab_size` stop and subtracting
/// the widths of the excluded byte ranges. Tabs inside an excluded span are measured at
/// their position in the full line, before their width is subtracted.
fn measure_line(line: &str, excluded: &[(usize, usize)], tab_size: usize) -> i64 {
    let mut column = 0i64;
    let mut excluded_width = 0i64;
    let mut span_idx = 0usize;
    for (index, ch) in line.char_indices() {
        let width = if ch == '\t' {
            (tab_size as i64) - (column % (tab_size as i64))
        } else {
            ch.len_utf16() as i64
        };
        while span_idx < excluded.len() && excluded[span_idx].1 <= index {
            span_idx += 1;
        }
        if span_idx < excluded.len()
            && index >= excluded[span_idx].0
            && index < excluded[span_idx].1
        {
            excluded_width += width;
        }
        column += width;
    }
    column - excluded_width
}

// ---------------------------------------------------------------------------------------------
// Comment/address scanner shared by the stylistic rules.
// ---------------------------------------------------------------------------------------------

/// What a syntax makes of a `//` comment: whether one opens, whether the parser's own
/// tokenizer reads one (`postcss-scss`), and whether a form feed closes one (Sass, not Less).
#[derive(Debug, Clone, Copy)]
pub(super) struct CommentReading {
    pub spells: bool,
    pub tokenizes: bool,
    pub ends_on_form_feed: bool,
}

/// Byte range of one comment, including its delimiters; `//` stops before the break.
#[derive(Debug, Clone, Copy)]
pub(super) struct CommentSpan {
    pub start: usize,
    pub end: usize,
    pub is_inline: bool,
}

/// Byte range of a `url()` address or an at-rule address.
#[derive(Debug, Clone, Copy)]
pub(super) struct AddressSpan {
    pub start: usize,
    pub end: usize,
}

/// Byte range of a string, quotation marks included.
pub(super) type StringSpan = AddressSpan;

/// Byte range of an escape; one spelling nothing is a delimiter and no span.
#[derive(Debug, Clone, Copy)]
pub(super) struct EscapeSpan {
    pub start: usize,
    pub end: usize,
}

/// One at-rule name read for an address, with whether it matches in any case.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct AddressAtRuleName {
    pub name: &'static str,
    pub any_case: bool,
}

/// The at-rules a syntax reads an address behind and whether Less's option/argument group
/// in front of the address is skipped.
#[derive(Debug, Clone, Copy)]
pub(super) struct AddressAtRules {
    pub import_any_case: bool,
    pub use_lower: bool,
    pub forward_lower: bool,
    pub less_plugin: bool,
    pub less_skip_group: bool,
}

/// Plain CSS reads `@import` in any case and nothing else.
const CSS_ADDRESS_AT_RULES: AddressAtRules = AddressAtRules {
    import_any_case: true,
    use_lower: false,
    forward_lower: false,
    less_plugin: false,
    less_skip_group: false,
};

/// Selects the inline-comment reading matching the file's own syntax, not this rule's
/// namespace: plain CSS spells no `//` comment, SCSS/Sass both spell and tokenize one, and
/// Less spells one without tokenizing it or ending it on a form feed.
pub(super) fn reading_for_syntax(syntax: oxc_css_parser::Syntax) -> CommentReading {
    match syntax {
        oxc_css_parser::Syntax::Css => CommentReading {
            spells: false,
            tokenizes: false,
            ends_on_form_feed: false,
        },
        oxc_css_parser::Syntax::Scss | oxc_css_parser::Syntax::Sass => CommentReading {
            spells: true,
            tokenizes: true,
            ends_on_form_feed: true,
        },
        oxc_css_parser::Syntax::Less => CommentReading {
            spells: true,
            tokenizes: false,
            ends_on_form_feed: false,
        },
    }
}

/// Selects the at-rules whose address is left out of the count: CSS and Sass read
/// `@import` in any case, Sass adds lower-case `@use` and `@forward`, and Less adds
/// lower-case `@plugin` with a skipped option or argument group.
pub(super) fn address_at_rules_for_syntax(syntax: oxc_css_parser::Syntax) -> AddressAtRules {
    match syntax {
        oxc_css_parser::Syntax::Css => CSS_ADDRESS_AT_RULES,
        oxc_css_parser::Syntax::Scss | oxc_css_parser::Syntax::Sass => AddressAtRules {
            import_any_case: true,
            use_lower: true,
            forward_lower: true,
            less_plugin: false,
            less_skip_group: false,
        },
        oxc_css_parser::Syntax::Less => AddressAtRules {
            import_any_case: true,
            use_lower: false,
            forward_lower: false,
            less_plugin: true,
            less_skip_group: true,
        },
    }
}

/// Replaces every byte of the given spans with a space, keeping byte offsets unchanged.
pub(super) fn blank_comments(text: &str, spans: &[impl SpanLike]) -> String {
    if spans.is_empty() {
        return text.to_owned();
    }
    let bytes = text.as_bytes();
    let mut out = bytes.to_vec();
    let mut ordered: Vec<(usize, usize)> = spans.iter().map(|s| (s.start(), s.end())).collect();
    ordered.sort_by_key(|s| s.0);
    let mut index = 0usize;
    for (start, end) in ordered {
        if end <= index || start >= out.len() {
            continue;
        }
        let start = start.max(index);
        let end = end.min(out.len());
        for b in &mut out[start..end] {
            *b = b' ';
        }
        index = end;
    }
    String::from_utf8(out).unwrap_or_else(|_| text.to_owned())
}

/// A span with start and end byte offsets, readable as a length-preserving mask.
pub(super) trait SpanLike {
    fn start(&self) -> usize;
    fn end(&self) -> usize;
}

impl SpanLike for CommentSpan {
    fn start(&self) -> usize {
        self.start
    }
    fn end(&self) -> usize {
        self.end
    }
}
impl SpanLike for AddressSpan {
    fn start(&self) -> usize {
        self.start
    }
    fn end(&self) -> usize {
        self.end
    }
}

/// Everything one scan of a text finds.
pub(super) struct ScanResult {
    pub comments: Vec<CommentSpan>,
    pub addresses: Vec<AddressSpan>,
    pub strings: Vec<StringSpan>,
    pub escapes: Vec<EscapeSpan>,
}

/// Finds the comments of a text under the syntax' reading.
pub(super) fn comment_spans(text: &str, reading: CommentReading) -> Vec<CommentSpan> {
    scan_text(text, reading, CSS_ADDRESS_AT_RULES).comments
}

/// Finds the strings of a text under the syntax' reading.
pub(super) fn find_string_spans(text: &str, reading: CommentReading) -> Vec<StringSpan> {
    scan_text(text, reading, CSS_ADDRESS_AT_RULES).strings
}

/// Finds the escapes of a text under the syntax' reading.
pub(super) fn find_escape_spans(text: &str, reading: CommentReading) -> Vec<EscapeSpan> {
    scan_text(text, reading, CSS_ADDRESS_AT_RULES).escapes
}

/// Returns the character starting at byte `index`, without panicking off a char boundary.
pub(super) fn char_at(text: &str, index: usize) -> Option<char> {
    text.get(index..)?.chars().next()
}

/// UTF-8 width of the character at `index`, or `0` at the end.
pub(super) fn next_char_len(text: &str, index: usize) -> usize {
    char_at(text, index).map_or(0, char::len_utf8)
}

/// The five characters CSS and PostCSS treat as whitespace (`WHITESPACE_ONLY` and
/// `isWhitespace`), excluding the wider JavaScript `\s` set.
pub(super) fn is_css_whitespace_char(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r' | '\u{0c}')
}

/// Checks membership in Stylelint's `IDENTIFIER_CODE_POINT` class. Characters above the
/// basic plane count because the JS regex reads their surrogate halves, each in range.
pub(super) fn is_identifier_code_point(c: char) -> bool {
    if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
        return true;
    }
    let u = c as u32;
    if u >= 0x10000 {
        return true;
    }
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
            | 0xF900..=0xFDCF
            | 0xFDF0..=0xFFFD
    )
}

/// Reads one identifier character, resolving an escape of up to six hex digits (with its
/// optional closing whitespace) or a backslash and one character. A backslash before a CSS
/// line break or at the end spells nothing and advances past itself only.
pub(super) fn read_identifier_character(text: &str, index: usize) -> (Option<char>, usize) {
    let Some(c) = char_at(text, index) else {
        return (None, index + 1);
    };
    if c != '\\' {
        return (Some(c), index + c.len_utf8());
    }
    let after = index + 1;
    let Some(next) = char_at(text, after) else {
        return (None, index + 1);
    };
    if matches!(next, '\n' | '\r' | '\u{0c}') {
        return (None, index + 1);
    }
    if next.is_ascii_hexdigit() {
        let bytes = text.as_bytes();
        let mut j = after;
        let mut count = 0;
        while j < bytes.len() && count < 6 && bytes[j].is_ascii_hexdigit() {
            j += 1;
            count += 1;
        }
        let point = u32::from_str_radix(&text[after..j], 16).unwrap_or(0);
        let character = if point > 0 && point <= 0x10FFFF && !(0xD800..=0xDFFF).contains(&point) {
            char::from_u32(point)
        } else {
            Some('\u{FFFD}')
        };
        if j < bytes.len() && bytes[j] == b'\r' && j + 1 < bytes.len() && bytes[j + 1] == b'\n' {
            j += 2;
        } else if j < bytes.len() && matches!(bytes[j], b' ' | b'\t' | b'\n' | b'\r' | 0x0c) {
            j += 1;
        }
        (character, j)
    } else {
        (Some(next), after + next.len_utf8())
    }
}

/// Reads an escaped character as `read_identifier_character` does, except that PostCSS's
/// tokenizer refuses a backslash before a comment delimiter: `\/*` always opens a block
/// comment, and `\//` opens an inline comment under a syntax whose own tokenizer reads one.
/// `reading` is `None` inside a `url()` token, where the tokenizer reads no comment.
pub(super) fn read_escaped_character(
    text: &str,
    index: usize,
    reading: Option<CommentReading>,
) -> (Option<char>, usize) {
    if char_at(text, index) == Some('\\') {
        if text[index..].starts_with("\\/*") {
            return (None, index + 1);
        }
        if let Some(r) = reading
            && r.spells
            && r.tokenizes
            && text[index + 1..].starts_with("//")
        {
            return (None, index + 1);
        }
    }
    read_identifier_character(text, index)
}

/// Skips a quoted string, treating a backslash and the following character as escaped.
/// An unclosed string returns one past the end so callers can tell it never closed.
pub(super) fn skip_string(text: &str, open_index: usize) -> usize {
    let Some(quote) = char_at(text, open_index) else {
        return text.len() + 1;
    };
    let mut index = open_index + quote.len_utf8();
    while index < text.len() {
        let Some(c) = char_at(text, index) else { break };
        if c == quote {
            return index + c.len_utf8();
        }
        if c == '\\' {
            let next = index + 1;
            if next < text.len() {
                let len = next_char_len(text, next);
                index = next + len;
            } else {
                index = next;
            }
            continue;
        }
        index += c.len_utf8();
    }
    text.len() + 1
}

/// Finds the break closing a `//` comment: `\n`, `\r`, or also a form feed where the syntax
/// ends one there (Sass, not Less); returns the text's length where none closes it.
pub(super) fn find_inline_comment_end(
    text: &str,
    open_index: usize,
    reading: CommentReading,
) -> usize {
    let bytes = text.as_bytes();
    let mut i = open_index;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\n' || b == b'\r' || (reading.ends_on_form_feed && b == 0x0c) {
            return i;
        }
        i += 1;
    }
    bytes.len()
}

/// Returns the offset behind the `*/` closing a block comment, or the text's end.
pub(super) fn skip_block_comment_end(text: &str, open_index: usize) -> usize {
    text[open_index + 2..]
        .find("*/")
        .map_or(text.len(), |rel| open_index + 2 + rel + 2)
}

/// Walks a text once for comments, addresses, strings and escapes. A comment hides any
/// `url(` inside it; a `url(` hides comments and strings in its bare address where the
/// parser reads one; and a string hides everything inside it. The walk mirrors Stylelint's
/// `findCommentSpans` scanner so address spans agree with its comment reading.
fn scan_text(text: &str, reading: CommentReading, addressing: AddressAtRules) -> ScanResult {
    let mut comments: Vec<CommentSpan> = Vec::new();
    let mut addresses: Vec<AddressSpan> = Vec::new();
    let mut strings: Vec<StringSpan> = Vec::new();
    let mut escapes: Vec<EscapeSpan> = Vec::new();

    let mut index = 0usize;
    let mut behind_identifier = false;
    let mut awaits_address = false;
    let mut last_code: Option<char> = None;
    let mut previous_step: Option<usize> = None;
    let mut url_token_end = 0usize;

    while index < text.len() {
        let Some(character) = char_at(text, index) else {
            break;
        };
        let mut step = index;
        let next = char_at(text, index + character.len_utf8());

        if character == '\\' {
            // An escape can spell a letter of `url`, so look for an address first. Inside a
            // `url()` token the tokenizer reads no `//` comment, so `\//` is an escape there.
            let behind_url = skip_url(
                text,
                index,
                behind_identifier,
                reading,
                &mut comments,
                &mut addresses,
                &mut strings,
                &mut escapes,
            );
            if behind_url == index {
                let escaping_reading = if index < url_token_end {
                    None
                } else {
                    Some(reading)
                };
                let escaped = read_escaped_character(text, index, escaping_reading);
                if escaped.0.is_some() {
                    escapes.push(EscapeSpan {
                        start: index,
                        end: escaped.1.min(text.len()),
                    });
                }
                index = escaped.1;
                behind_identifier = escaped.0.is_some();
            } else {
                step = behind_url.saturating_sub(1);
                index = behind_url;
                behind_identifier = false;
            }
            awaits_address = false;
            last_code = Some('\\');
        } else if character == '"' || character == '\'' {
            // `postcss-scss` cuts a string at the end of the `url()` token it opens in.
            let end = skip_string_in_url_token(text, index, url_token_end);
            strings.push(StringSpan {
                start: index,
                end: end.min(text.len()),
            });
            if awaits_address {
                push_quoted_address(text, index, end, &mut addresses);
            }
            index = end;
            behind_identifier = false;
            awaits_address = false;
            last_code = Some(character);
        } else if character == 'u' || character == 'U' {
            // `postcss-scss` reads a `url(` whose parentheses balance as one token, inside
            // which a `//` or string is not read the usual way.
            if reading.tokenizes {
                url_token_end =
                    url_token_end.max(find_url_token_end(text, index, previous_step, reading));
            }
            let behind_url = skip_url(
                text,
                index,
                behind_identifier,
                reading,
                &mut comments,
                &mut addresses,
                &mut strings,
                &mut escapes,
            );
            if behind_url == index {
                index += character.len_utf8();
                behind_identifier = true;
            } else {
                step = behind_url.saturating_sub(1);
                index = behind_url;
                behind_identifier = false;
            }
            awaits_address = false;
            last_code = Some(character);
        } else if character == '@' {
            let behind_name = skip_address_at_rule_name(text, index, last_code, addressing);
            awaits_address = behind_name != index;
            index = if awaits_address {
                behind_name
            } else {
                index + 1
            };
            behind_identifier = false;
            last_code = Some('@');
        } else if character == '/' && next == Some('*') {
            let end = skip_block_comment_end(text, index);
            comments.push(CommentSpan {
                start: index,
                end,
                is_inline: false,
            });
            index = end;
            behind_identifier = false;
        } else if character == '/' && next == Some('/') && reading.spells {
            let end = find_inline_comment_end(text, index, reading);
            comments.push(CommentSpan {
                start: index,
                end,
                is_inline: true,
            });
            index = end;
            behind_identifier = false;
        } else {
            behind_identifier = character == '}' || is_identifier_code_point(character);
            index += character.len_utf8();
            if !is_css_whitespace_char(character) {
                awaits_address = false;
                last_code = Some(character);
            }
        }
        previous_step = Some(step);
        if index > text.len() {
            break;
        }
    }

    ScanResult {
        comments,
        addresses,
        strings,
        escapes,
    }
}

/// Reads an at-rule name naming an address only where a statement can open; behind a
/// selector, value or other prelude the `@name` is text and its following string counts.
fn skip_address_at_rule_name(
    text: &str,
    open_index: usize,
    last_code: Option<char>,
    addressing: AddressAtRules,
) -> usize {
    let opens_statement = matches!(last_code, None | Some('{' | '}' | ';'));
    if !opens_statement {
        return open_index;
    }
    let mut spellings: Vec<AddressAtRuleName> = Vec::new();
    if addressing.import_any_case {
        spellings.push(AddressAtRuleName {
            name: "import",
            any_case: true,
        });
    }
    if addressing.use_lower {
        spellings.push(AddressAtRuleName {
            name: "use",
            any_case: false,
        });
    }
    if addressing.forward_lower {
        spellings.push(AddressAtRuleName {
            name: "forward",
            any_case: false,
        });
    }
    if addressing.less_plugin {
        spellings.push(AddressAtRuleName {
            name: "plugin",
            any_case: false,
        });
    }
    for spelling in spellings {
        let behind = skip_name(text, open_index, spelling);
        if behind != open_index {
            let group = if addressing.less_skip_group {
                address_group_length(&text[behind..], spelling.name)
            } else {
                0
            };
            return behind + group;
        }
    }
    open_index
}

/// Matches one at-rule name letter by letter, resolving escapes, and rejects names that
/// continue with another identifier character or escape (`@imports`, `@usex`).
fn skip_name(text: &str, open_index: usize, spelling: AddressAtRuleName) -> usize {
    let mut index = open_index + 1;
    for letter in spelling.name.chars() {
        let (character, end) = read_identifier_character(text, index);
        let matches = match character {
            Some(c) => {
                if spelling.any_case {
                    c.to_lowercase().eq(std::iter::once(letter))
                } else {
                    c == letter
                }
            }
            None => false,
        };
        if !matches {
            return open_index;
        }
        index = end;
    }
    let next = char_at(text, index);
    if next == Some('\\') || next.is_some_and(is_identifier_code_point) {
        return open_index;
    }
    index
}

/// Measures the Less group between `@import`/`@plugin` and its address, including the
/// leading whitespace Less requires. `@import` takes comma-separated options (an empty list
/// or trailing comma allowed); `@plugin` takes anything up to `)` without a semicolon.
fn address_group_length(text: &str, name: &str) -> usize {
    let Some(first) = char_at(text, 0) else {
        return 0;
    };
    if !crate::utils::is_js_whitespace(first) {
        return 0;
    }
    let comments = comment_spans(
        text,
        CommentReading {
            spells: true,
            tokenizes: false,
            ends_on_form_feed: false,
        },
    );
    let open = skip_less_whitespace(text, 0, &comments);
    if char_at(text, open) != Some('(') {
        return 0;
    }
    if name == "plugin" {
        let behind_open = skip_less_whitespace(text, open + 1, &comments);
        let rest = &text[behind_open..];
        let bytes = rest.as_bytes();
        let mut i = 0usize;
        while i < bytes.len() && bytes[i] != b')' && bytes[i] != b';' {
            i += 1;
        }
        if i > 0 && i < bytes.len() && bytes[i] == b')' {
            return behind_open + i + 1;
        }
        return 0;
    }

    let mut at = skip_less_whitespace(text, open + 1, &comments);
    loop {
        let rest = &text[at..];
        let option = [
            "less",
            "css",
            "multiple",
            "once",
            "inline",
            "reference",
            "optional",
        ]
        .iter()
        .find(|opt| rest.starts_with(**opt))
        .map(|opt| opt.len());
        let Some(option_len) = option else { break };
        at = skip_less_whitespace(text, at + option_len, &comments);
        if char_at(text, at) != Some(',') {
            break;
        }
        at = skip_less_whitespace(text, at + 1, &comments);
    }
    if char_at(text, at) == Some(')') {
        at + 1
    } else {
        0
    }
}

/// Steps over what Less's `skipWhitespace` steps over: spaces, tabs, line feeds, carriage
/// returns and comments.
fn skip_less_whitespace(text: &str, start: usize, comments: &[CommentSpan]) -> usize {
    let mut at = start;
    while at < text.len() {
        if let Some(comment) = comments.iter().find(|c| c.start == at) {
            at = comment.end;
        } else if matches!(char_at(text, at), Some(' ' | '\t' | '\n' | '\r')) {
            at += 1;
        } else {
            break;
        }
    }
    at
}

/// Skips a `url(` call and records its address. A quoted address is one string; a bare
/// address runs to the first unescaped `)` outside comments, strings and interpolations and
/// yields the room before its first comment. Names glued to a longer word (`image-url(`,
/// `$url(`) open no call. Returns the offset behind the call, or `open_index` if none opened.
fn skip_url(
    text: &str,
    open_index: usize,
    behind_identifier: bool,
    reading: CommentReading,
    comments: &mut Vec<CommentSpan>,
    addresses: &mut Vec<AddressSpan>,
    strings: &mut Vec<StringSpan>,
    escapes: &mut Vec<EscapeSpan>,
) -> usize {
    if behind_identifier || lengthens_the_name(&text[..open_index.min(text.len())], reading) {
        return open_index;
    }
    let behind_name = skip_url_name(text, open_index);
    if behind_name == open_index {
        return open_index;
    }
    let name = &text[open_index..behind_name - 1];
    let address = read_address(text, behind_name, name, reading);
    if address.is_quoted {
        let end = skip_string(text, address.index);
        strings.push(StringSpan {
            start: address.index,
            end: end.min(text.len()),
        });
        push_quoted_address(text, address.index, end, addresses);
        return end;
    }
    let (start, end) = bare_address_room(text, behind_name, &address);
    comments.extend(address.comments);
    strings.extend(address.strings);
    escapes.extend(address.escapes);
    push_bare_address(text, start, end, addresses);
    address.index + 1
}

/// Reads three identifier characters (each may be an escape) and `(`; returns behind `(`
/// only when the name spells `url` in any case.
fn skip_url_name(text: &str, open_index: usize) -> usize {
    let mut index = open_index;
    for _ in 0..3 {
        index = read_identifier_character(text, index).1;
        if index > text.len() {
            return open_index;
        }
    }
    if char_at(text, index) != Some('(') {
        return open_index;
    }
    if names_an_address(&text[open_index..index]) {
        index + 1
    } else {
        open_index
    }
}

/// Whether `name` spells `url` exactly, each letter possibly escaped, in any ASCII case.
fn names_an_address(name: &str) -> bool {
    let mut index = 0usize;
    for letter in "url".chars() {
        let (character, end) = read_identifier_character(name, index);
        match character {
            Some(c) if c.to_lowercase().eq(std::iter::once(letter)) => index = end,
            _ => return false,
        }
    }
    index == name.len()
}

/// Whether the text in front of a `url(` makes its name part of a longer word to PostCSS's
/// tokenizer or `postcss-value-parser` (`$url(`, `!url(`, `aurl(`). Sass's own tokenizer
/// decides the boundaries, so this never lengthens a name under Sass.
fn lengthens_the_name(text: &str, reading: CommentReading) -> bool {
    if reading.tokenizes {
        return false;
    }
    let Some(last) = text.chars().next_back() else {
        return false;
    };
    joins_the_name(text, reading) && !value_parser_word_end(last)
}

/// Whether the last token of `text` joins a following name: a token boundary or a comment
/// close parts it, an odd run of backslashes escapes the last character, and under Sass's
/// tokenizer a comma ends a plain word but not an at-word (`@var,url(`).
fn joins_the_name(text: &str, reading: CommentReading) -> bool {
    let Some(last) = text.chars().next_back() else {
        return false;
    };
    if matches!(
        last,
        '\t' | '\n'
            | '\u{0c}'
            | '\r'
            | ' '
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
    ) {
        return false;
    }
    if text.ends_with("*/") {
        return false;
    }
    let before_last = &text[..text.len() - last.len_utf8()];
    let bytes = before_last.as_bytes();
    let mut backslashes = 0usize;
    let mut i = bytes.len();
    while i > 0 && bytes[i - 1] == b'\\' {
        backslashes += 1;
        i -= 1;
    }
    if backslashes % 2 == 1 {
        return false;
    }
    if reading.tokenizes && last == ',' {
        return at_word_at_end(text);
    }
    true
}

/// Matches Stylelint's `AT_WORD_AT_END`: the text ends in an at-word the tokenizer keeps
/// whole, including commas.
fn at_word_at_end(text: &str) -> bool {
    for c in text.chars().rev() {
        if c == '@' {
            return true;
        }
        if matches!(
            c,
            '\t' | '\n'
                | '\u{0c}'
                | '\r'
                | ' '
                | '"'
                | '#'
                | '\''
                | '('
                | ')'
                | '/'
                | ';'
                | '['
                | '\\'
                | ']'
                | '{'
                | '}'
        ) {
            return false;
        }
    }
    false
}

/// Whether `postcss-value-parser` ends a word on `c` (`VALUE_PARSER_WORD_END`); a surrogate
/// half of an astral character counts as allowed because the JS regex sees UTF-16 units.
fn value_parser_word_end(c: char) -> bool {
    let allowed = c == '!'
        || matches!(c, '#'..='&')
        || matches!(c, '*' | '+' | '-' | '.')
        || c.is_ascii_digit()
        || {
            let u = c as u32;
            u >= 59
        };
    !allowed
}

/// The reading of a `url()`'s parentheses: quoted when a quotation mark opens after
/// whitespace, otherwise a bare address ending at `index` with any comments, strings and
/// escapes read inside.
struct Address {
    is_quoted: bool,
    index: usize,
    comments: Vec<CommentSpan>,
    strings: Vec<StringSpan>,
    escapes: Vec<EscapeSpan>,
}

/// Reads the parentheses of a `url()` call. A quotation mark after whitespace makes a
/// quoted address; otherwise a bare address runs to the first `)` outside comments, strings
/// and Sass interpolations. PostCSS reads comments inside a bare address behind whitespace
/// or a name spelled other than `url`, while Sass reads code instead where the parentheses
/// do not look like an address.
fn read_address(text: &str, open_index: usize, name: &str, reading: CommentReading) -> Address {
    // Quoted address: whitespace (JS whitespace) followed by a quotation mark.
    let mut probe = open_index;
    while let Some(c) = char_at(text, probe) {
        if crate::utils::is_js_whitespace(c) {
            probe += c.len_utf8();
        } else {
            break;
        }
    }
    // `OPENS_WITH_QUOTE` accepts every JavaScript `\s`, wider than the tokenizer's own
    // whitespace, so a no-break space or vertical tab before the mark still opens a string.
    if matches!(char_at(text, probe), Some('"' | '\'')) {
        return Address {
            is_quoted: true,
            index: probe,
            comments: Vec::new(),
            strings: Vec::new(),
            escapes: Vec::new(),
        };
    }

    // Under `postcss-scss` Sass decides whether an unquoted `url()` holds an address or
    // code; elsewhere PostCSS's tokenizer treats a comment as code behind whitespace or a
    // name that is not `url`.
    let is_sass_code = reading.tokenizes && !reads_as_sass_address(text, open_index, reading);
    let reads_block_comments = is_sass_code || tokenizes_as_code(text, open_index, name, reading);
    let reads_inline_comments = is_sass_code && reading.spells;

    let mut comments: Vec<CommentSpan> = Vec::new();
    let mut strings: Vec<StringSpan> = Vec::new();
    let mut escapes: Vec<EscapeSpan> = Vec::new();
    let mut index = open_index;

    while index < text.len() && char_at(text, index) != Some(')') {
        let behind_whole = skip_whole(
            text,
            index,
            reading,
            reads_block_comments,
            reads_inline_comments,
            &mut comments,
            &mut escapes,
            is_sass_code,
        );
        if behind_whole != index {
            index = behind_whole;
            continue;
        }
        let Some(character) = char_at(text, index) else {
            break;
        };
        if reads_block_comments && (character == '"' || character == '\'') {
            let end = skip_string(text, index);
            // A mark nothing closes stays a character of the address; otherwise every
            // compiler refuses such a file.
            if end > text.len() {
                index += character.len_utf8();
            } else {
                strings.push(StringSpan { start: index, end });
                index = end;
            }
        } else if reads_block_comments && character == '/' && char_at(text, index + 1) == Some('*')
        {
            let end = skip_block_comment_end(text, index);
            comments.push(CommentSpan {
                start: index,
                end,
                is_inline: false,
            });
            index = end;
        } else if reads_inline_comments && character == '/' && char_at(text, index + 1) == Some('/')
        {
            let end = find_inline_comment_end(text, index, reading);
            comments.push(CommentSpan {
                start: index,
                end,
                is_inline: true,
            });
            index = end;
        } else {
            index += character.len_utf8();
        }
    }

    Address {
        is_quoted: false,
        index: index.min(text.len()),
        comments,
        strings,
        escapes,
    }
}

/// Whether Sass reads these parentheses as an unquoted `url()` address: only escapes,
/// interpolations, `SASS_URL_CODE_POINT` characters and whitespace up to `)`.
fn reads_as_sass_address(text: &str, open_index: usize, reading: CommentReading) -> bool {
    let mut index = open_index;
    while let Some(c) = char_at(text, index) {
        if is_css_whitespace_char(c) {
            index += c.len_utf8();
        } else {
            break;
        }
    }
    while index < text.len() {
        let Some(character) = char_at(text, index) else {
            break;
        };
        if character == ')' {
            return true;
        }
        if character == '\\' {
            let (_, end) = read_escaped_character(text, index, None);
            let mut next = end;
            if end >= 2 && &text.as_bytes()[end - 2..end] == b"\r\n" {
                next = end - 1;
            }
            index = next;
        } else if character == '#' && char_at(text, index + 1) == Some('{') {
            index = skip_interpolation(
                text,
                index,
                reading,
                false,
                false,
                &mut Vec::new(),
                &mut Vec::new(),
            )
            .unwrap_or(text.len());
        } else if is_css_whitespace_char(character) {
            while let Some(c) = char_at(text, index) {
                if is_css_whitespace_char(c) {
                    index += c.len_utf8();
                } else {
                    break;
                }
            }
            return index == text.len() || char_at(text, index) == Some(')');
        } else if sass_url_code_point(character) {
            index += character.len_utf8();
        } else {
            return false;
        }
    }
    true
}

/// `SASS_URL_CODE_POINT`: ASCII characters Sass accepts in an unquoted URL beyond
/// whitespace, `"`, `$`, `'`, `(`, `)`, plus every non-ASCII character.
fn sass_url_code_point(c: char) -> bool {
    matches!(c, '!' | '#' | '%' | '&') || ('*'..='~').contains(&c) || c as u32 >= 0x80
}

/// Whether PostCSS's tokenizer takes the parentheses as code, so a block comment inside is
/// a comment: behind whitespace, behind any name but `url`, or behind a sign glued to the
/// name. Sass decides instead when the parser's own tokenizer reads inline comments.
fn tokenizes_as_code(text: &str, open_index: usize, name: &str, reading: CommentReading) -> bool {
    if char_at(text, open_index).is_some_and(is_css_whitespace_char) {
        return true;
    }
    if !reading.tokenizes && name != "url" {
        return true;
    }
    if !reading.tokenizes {
        let prefix_end = open_index.saturating_sub(1).saturating_sub(name.len());
        let prefix = text.get(..prefix_end).unwrap_or("");
        return joins_the_name(prefix, reading);
    }
    false
}

/// Skips one piece the closing-parenthesis search reads whole: an escape, or an
/// interpolation under a parser whose tokenizer reads `//` (Sass reads an interpolation
/// whole, so a `)` inside it closes nothing). Escaped `)` closes Sass code, matching
/// `postcss-scss`'s tokenizer.
fn skip_whole(
    text: &str,
    index: usize,
    reading: CommentReading,
    reads_block_comments: bool,
    reads_inline_comments: bool,
    comments: &mut Vec<CommentSpan>,
    escapes: &mut Vec<EscapeSpan>,
    is_sass_code: bool,
) -> usize {
    if char_at(text, index) == Some('\\') {
        let escaped = read_escaped_character(text, index, None);
        if escaped.0.is_some() {
            escapes.push(EscapeSpan {
                start: index,
                end: escaped.1.min(text.len()),
            });
        }
        if is_sass_code && char_at(text, index + 1) == Some(')') {
            return index + 1;
        }
        return escaped.1;
    }
    if reading.tokenizes
        && char_at(text, index) == Some('#')
        && char_at(text, index + 1) == Some('{')
    {
        return skip_interpolation(
            text,
            index,
            reading,
            reads_block_comments,
            reads_inline_comments,
            comments,
            escapes,
        )
        .unwrap_or(index);
    }
    index
}

/// Skips a `#{…}` Sass interpolation, whose expression may hold braces, strings, both
/// comment kinds and escapes. Comments and escapes are recorded only for the kinds the
/// caller asks for and only once the closing brace is found; an unclosed attempt returns
/// `None` so the caller can walk it again.
fn skip_interpolation(
    text: &str,
    open_index: usize,
    reading: CommentReading,
    record_block: bool,
    record_inline: bool,
    comments: &mut Vec<CommentSpan>,
    escapes: &mut Vec<EscapeSpan>,
) -> Option<usize> {
    let mut depth = 0usize;
    let mut index = open_index + 1;
    let mut found_escapes: Vec<EscapeSpan> = Vec::new();
    let mut found_comments: Vec<CommentSpan> = Vec::new();
    while index < text.len() {
        let Some(character) = char_at(text, index) else {
            break;
        };
        if character == '\\' {
            let escaped = read_escaped_character(text, index, None);
            if escaped.0.is_some() {
                found_escapes.push(EscapeSpan {
                    start: index,
                    end: escaped.1.min(text.len()),
                });
            }
            index = escaped.1.max(index + 1);
        } else if character == '"' || character == '\'' {
            let quote = character;
            index += character.len_utf8();
            while index < text.len() {
                let Some(c) = char_at(text, index) else { break };
                if c == quote {
                    index += c.len_utf8();
                    break;
                }
                if c == '\\' {
                    index += 1;
                    if index < text.len() {
                        index += next_char_len(text, index);
                    }
                } else {
                    index += c.len_utf8();
                }
            }
        } else if character == '/'
            && (char_at(text, index + 1) == Some('*') || char_at(text, index + 1) == Some('/'))
        {
            let is_inline = char_at(text, index + 1) == Some('/');
            let end = if is_inline {
                find_inline_comment_end(text, index, reading)
            } else {
                skip_block_comment_end(text, index)
            };
            if (is_inline && record_inline) || (!is_inline && record_block) {
                found_comments.push(CommentSpan {
                    start: index,
                    end,
                    is_inline,
                });
            }
            index = end;
        } else if character == '{' {
            depth += 1;
            index += 1;
        } else if character == '}' {
            depth -= 1;
            if depth == 0 {
                comments.extend(found_comments);
                escapes.extend(found_escapes);
                return Some(index + 1);
            }
            index += 1;
        } else {
            index += character.len_utf8();
        }
    }
    None
}

/// The room a bare address occupies: the first run of parentheses text that is not
/// whitespace alone, ending before the first comment that separates it.
fn bare_address_room(text: &str, open_index: usize, address: &Address) -> (usize, usize) {
    let mut start = open_index;
    for comment in &address.comments {
        if !is_only_whitespace(&text[start..comment.start.min(text.len())]) {
            return (start, comment.start);
        }
        start = comment.end;
    }
    (start, address.index)
}

/// Whether every character is CSS whitespace.
fn is_only_whitespace(input: &str) -> bool {
    input.chars().all(is_css_whitespace_char)
}

/// Length of the trailing CSS whitespace run, less what a hexadecimal escape owns: in
/// `a\41 ` the space closes the escape and is not trailing whitespace.
fn trailing_whitespace_length(text: &str) -> usize {
    let bytes = text.as_bytes();
    let mut run = 0usize;
    let mut i = bytes.len();
    while i > 0 && is_css_whitespace_char(bytes[i - 1] as char) {
        run += 1;
        i -= 1;
    }
    if run == 0 {
        return 0;
    }
    let run_start = bytes.len() - run;
    let head = &text[..run_start];
    let hb = head.as_bytes();
    let escape = {
        let mut k = hb.len();
        while k > 0 && hb[k - 1].is_ascii_hexdigit() {
            k -= 1;
        }
        let digits = hb.len() - k;
        if digits > 0 && digits <= 6 && k > 0 && hb[k - 1] == b'\\' {
            Some(k - 1)
        } else if hb.last() == Some(&b'\\') {
            Some(hb.len() - 1)
        } else {
            None
        }
    };
    let Some(open_index) = escape else {
        return run;
    };
    let mut backslashes = 0usize;
    let mut at = open_index;
    loop {
        if hb.get(at).copied() != Some(b'\\') {
            break;
        }
        backslashes += 1;
        if at == 0 {
            break;
        }
        at -= 1;
    }
    if backslashes.is_multiple_of(2) {
        return run;
    }
    let end = read_identifier_character(text, open_index).1;
    run - (end.saturating_sub(run_start))
}

/// Records a bare address from the first non-whitespace character to the end less trailing
/// whitespace. An empty span and one reaching past a line break are not recorded.
fn push_bare_address(
    text: &str,
    open_index: usize,
    close_index: usize,
    addresses: &mut Vec<AddressSpan>,
) {
    let held = &text[open_index..close_index.min(text.len())];
    let bytes = held.as_bytes();
    let mut leading = 0usize;
    while leading < bytes.len() && is_css_whitespace_char(bytes[leading] as char) {
        leading += 1;
    }
    let start = open_index + leading;
    let trailing = trailing_whitespace_length(held);
    let end = close_index.saturating_sub(trailing);
    if start < end && !text[start..end].contains('\n') {
        addresses.push(AddressSpan { start, end });
    }
}

/// Records a quoted address including its quotation marks. An unclosed string and one
/// containing a line break are not recorded.
fn push_quoted_address(
    text: &str,
    open_index: usize,
    end: usize,
    addresses: &mut Vec<AddressSpan>,
) {
    if end <= text.len() && !text[open_index..end].contains('\n') {
        addresses.push(AddressSpan {
            start: open_index,
            end,
        });
    }
}

/// Skips a string, cut at the end of the `url()` token it opens inside: the tokenizer reads
/// no string there, so the `)` closing the token closes the string too.
fn skip_string_in_url_token(text: &str, index: usize, url_token_end: usize) -> usize {
    let end = skip_string(text, index);
    if index < url_token_end {
        end.min(url_token_end)
    } else {
        end
    }
}

/// Finds where a `url(` token of `postcss-scss`'s tokenizer ends: the `)` balancing its
/// parentheses, not counting those in escapes, strings or block comments. Parentheses
/// holding braces count only outside an already open interpolation and without an unclosed
/// brace. Returns `index` when no such token opens.
fn find_url_token_end(
    text: &str,
    index: usize,
    previous_step: Option<usize>,
    reading: CommentReading,
) -> usize {
    let open_index = index + 3;
    if open_index >= text.len() {
        return index;
    }
    let opens_url_token = reading.tokenizes
        && text[index..].starts_with("url(")
        && ends_token(text, previous_step)
        && !matches!(char_at(text, open_index + 1), Some('"' | '\''));
    if !opens_url_token {
        return index;
    }

    let mut depth = 0i32;
    let mut position = open_index;
    let len = text.len();
    while position < len {
        let skipped = step_over_url_token(text, position);
        if skipped != position {
            position = skipped + 1;
            continue;
        }
        let Some(character) = char_at(text, position) else {
            break;
        };
        if character == '(' {
            depth += 1;
        } else if character == ')' {
            depth -= 1;
        }
        if depth == 0 {
            break;
        }
        position += character.len_utf8();
    }
    let end = (position + 1).min(len);
    let slice = text.get(open_index..end).unwrap_or("");
    let holds_brace = slice.contains('{') || slice.contains('}');
    if holds_brace && depth == 0 && !has_open_interpolation_before(text, index) {
        end
    } else if holds_brace {
        index
    } else {
        end
    }
}

/// Whether the step at `step` ends a token of Sass's tokenizer, letting a following `url(`
/// be a word of its own: CSS whitespace, punctuation, a string, a block comment, or an
/// escape of anything but `/`, which leaves the solidus to open the next word.
fn ends_token(text: &str, step: Option<usize>) -> bool {
    let Some(step) = step else {
        return true;
    };
    let Some(character) = char_at(text, step) else {
        return true;
    };
    is_css_whitespace_char(character)
        || matches!(character, ',' | '(' | ')' | '[' | ']' | '}' | '"' | '\'')
        || (character == '/' && char_at(text, step + 1) == Some('*'))
        || (character == '\\' && char_at(text, step + 1) != Some('/'))
}

/// Steps over an escape, string or block comment inside a `url()` token; parentheses there
/// do not count. Returns the same position when nothing is skipped.
fn step_over_url_token(text: &str, position: usize) -> usize {
    let Some(character) = char_at(text, position) else {
        return position;
    };
    if character == '\\' {
        return position + 1;
    }
    if character == '"' || character == '\'' {
        return skip_string(text, position).saturating_sub(1);
    }
    if character == '/' && char_at(text, position + 1) == Some('*') {
        return text[position + 2..].find("*/").map_or_else(
            || text.len().saturating_sub(1),
            |rel| position + 2 + rel + 1,
        );
    }
    position
}

/// Whether a `#{` interpolation opens before `index` and is still open there.
fn has_open_interpolation_before(text: &str, index: usize) -> bool {
    let bytes = text.as_bytes();
    let mut depth = 0usize;
    let mut at = index;
    while at > 0 {
        at -= 1;
        if bytes[at] == b'}' {
            depth += 1;
        } else if bytes[at] == b'{' && at > 0 && bytes[at - 1] == b'#' {
            if depth == 0 {
                return true;
            }
            depth -= 1;
        }
    }
    false
}

crate::impl_rule_runner!(StylisticMaxLineLength, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::StylisticMaxLineLength;
    use crate::tester::{Tester, reject, reject_warnings};

    const NAME: &str = StylisticMaxLineLength::NAME;
    const SCSS_NAME: &str = "@stylistic/scss/max-line-length";
    const LESS_NAME: &str = "@stylistic/less/max-line-length";

    fn expected(max: usize) -> String {
        format!(
            "Expected line length to be no more than {max} {}",
            if max == 1 { "character" } else { "characters" }
        )
    }

    #[test]
    fn stylelint_max_20() {
        let pass = [
            "a { color: 0; }",
            "a {  color   : 0 ; }",
            "a { color: 0;\n  top: 0; }",
            "@media print {\n  a {\n    color: pink;\n }\n}",
            "a {\n background: url(\"somethingsomething something\tsomething\");\n}",
            "a {\n b: \\\u{0c}url(somethingsomethingsomething/something.png);\n}",
            "@import 'somethingsomething something\tsomething';\na {\n background: url(\"somethingsomething something\tsomething\");\n}",
            "a {\n background: uRl(\"somethingsomething something\tsomething\");\n}",
            "a {\n background: URL(\"somethingsomething something\tsomething\");\n}",
            "a {\n  background: url(\n  \"somethingsomething something\tsomething\"\n  );\n}",
            "a {\n  background: uRl(\n  \"somethingsomething something\tsomething\"\n  );\n}",
            "a {\n  background: URL(\n  \"somethingsomething something\tsomething\"\n  );\n}",
            "a {\n  background: URL(\n  \"somethingsomething something\tsomething\"\n  );\nbackground: url(\n  \"somethingsomething something\tsomething\"\n);\n}",
            "a { margin: 0 2px; }\r\n",
            "a { margin: 0 2px; }\r\na { margin: 4px 0; }\n",
            "@import url(\"somethingsomething something\tsomething\") print;",
            "@import 'somethingsomething something\tsomething';",
            "@import \"somethingsomething something\tsomething\";",
            "@import url(\"somethingsomething something\tsomething\");",
            "@import 'svg-something<id=\"horse\">' projection;",
            "a {\n background-image:\nurl(\n                    \"somethingsomething something\tsomething\"\n); }",
            "a {\n background-image:\nurl(\n\"somethingsomething something\tsomething\"                    \n); }",
        ];
        let fail = [
            reject("a {   color   : 0  ;}", None, expected(20), (1, 21, 1, 22)),
            reject(
                "a { color: 0; top: 0; }",
                None,
                expected(20),
                (1, 23, 1, 24),
            ),
            reject(
                "a { color: 0;\n  top: 0; bottom: 0; right: 0; \n  left: 0; }",
                None,
                expected(20),
                (2, 31, 2, 32),
            ),
            reject(
                "a { color: 0;\n  top: 0;\n  left: 0; bottom: 0; right: 0; }",
                None,
                expected(20),
                (3, 33, 3, 34),
            ),
            reject(
                "a {\n  background: URL(\n  \"somethingsomething something\tsomething\"\n  );\n           background: url(\n  \"somethingsomething something\tsomething\"\n);\n}",
                None,
                expected(20),
                (5, 27, 5, 28),
            ),
            reject(
                "@media print {\n  a {\n    color: pink; background: orange;\n }\n}",
                None,
                expected(20),
                (3, 36, 3, 37),
            ),
            reject(
                "@media (min-width: 30px) and screen {}",
                None,
                expected(20),
                (1, 38, 1, 39),
            ),
            reject(
                "a { margin: 0 2rem; }\r\n",
                None,
                expected(20),
                (1, 21, 1, 22),
            ),
            reject(
                "@import url(\"somethingsomething something\tsomething\") projection, tv;",
                None,
                expected(20),
                (1, 69, 1, 70),
            ),
            reject(
                "@import 'somethingsomething something\tsomething' projection, tv;",
                None,
                expected(20),
                (1, 64, 1, 65),
            ),
            reject(
                "@import \"somethingsomething something\tsomething\" projection, tv;",
                None,
                expected(20),
                (1, 64, 1, 65),
            ),
            reject(
                "@import 'svg-something<id=\"horse\">' screens, tv;",
                None,
                expected(20),
                (1, 48, 1, 49),
            ),
            reject(
                "a { background-image: url(\"somethingsomething something\tsomething\"); }",
                None,
                expected(20),
                (1, 70, 1, 71),
            ),
            reject(
                "a {\n    /* Lorem ipsum dolor sit amet. The comment Lorem ipsum dolor sit amet, consectetur adipisicing elit. Praesentium officia fugiat unde deserunt sit, tenetur! Incidunt similique blanditiis placeat ad quia possimus libero, reiciendis excepturi non esse deserunt a odit. */\n}",
                None,
                expected(20),
                (2, 272, 2, 273),
            ),
            reject(
                "a {\n        background-image:\n        url(\n                             \"somethingsomething something\tsomething\"\n        );\n      }",
                None,
                expected(20),
                (4, 69, 4, 70),
            ),
            reject(
                "a {\n        background-image:\n        url(\n        \"somethingsomething something\tsomething\"                     \n        );\n      }",
                None,
                expected(20),
                (4, 69, 4, 70),
            ),
            reject(
                "@import 'somethingsomething something\tsomething';\na {\n background: url(\"somethingsomething something\tsomething\"                     );\n}",
                None,
                expected(20),
                (3, 80, 3, 81),
            ),
            reject(
                "@import url(\"somethingsomething something\tsomething\"                     );",
                None,
                expected(20),
                (1, 75, 1, 76),
            ),
            reject_warnings(
                "@import 'somethingsomething something\tsomething'                     ;\na {\n background: url(\"somethingsomething something\tsomething\"                     );\n}",
                None,
                vec![
                    (expected(20), (1, 70, 1, 71)),
                    (expected(20), (3, 80, 3, 81)),
                ],
            ),
            reject(
                "a { b: url(x'y) }\nc { d: eeeeeeeeeeeeeeeeeeee; }",
                None,
                expected(20),
                (2, 30, 2, 31),
            ),
            reject(
                "a { b: \"a\\\\\" }\nc { d: eeeeeeeeeeeeeeeeeeee; }",
                None,
                expected(20),
                (2, 30, 2, 31),
            ),
        ];
        Tester::new(NAME, json!([20]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_postcss_html() {
        let pass = [
            "<div>\n<div>Very very very very very very very very very very very very very long line</div>\n<style>\na {\n  color: red;\n}\n</style>\n\n</div>",
        ];
        let fail = [
            reject(
                "<div>\n<style>\na {\n  color     :      red;\n}\n</style>\n\n</div>",
                None,
                expected(20),
                (4, 23, 4, 24),
            ),
            reject(
                "<div>\n<div>Very very very very very very very very very very very very very long line</div>\n<div>Very very very very very very very very very very very very very long line</div>\n<style>\na {\n  color     :      red;\n}\n</style>\n\n</div>",
                None,
                expected(20),
                (6, 23, 6, 24),
            ),
        ];
        Tester::new(NAME, json!([20]), pass, fail)
            .with_custom_syntax("postcss-html")
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_max_30() {
        let pass = [
            "a { color: 0;\n  top: 0; left: 0; right: 0; \n  bottom: 0; }",
            "@import url(\"somethingsomethingsomethingsomething.css\") print;",
            "@import url(\"somethingsomethingsomethingsomething.css\") projection, tv;",
            "@import url(\"chrome://somethingsomethingsomethingsomething/\");",
            "@import \"somethingsomethingsomethingsomething.css\" screen, projection;",
        ];
        let fail = [
            reject(
                "a { color: 0;\n  top: 0; left: 0; right: 0; background: pink; \n  bottom: 0; }",
                None,
                expected(30),
                (2, 47, 2, 48),
            ),
            reject(
                "@import url(\"somethingsomethingsomethingsomething.css\") projection, screen;",
                None,
                expected(30),
                (1, 75, 1, 76),
            ),
            reject(
                "@import \"somethingsomethingsomethingsomething.css\" screen, projection, tv;",
                None,
                expected(30),
                (1, 74, 1, 75),
            ),
        ];
        Tester::new(NAME, json!([30]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_ignore_non_comments() {
        let pass = [
            "a { color: 0; top: 0; bottom: 0; }",
            "a { color: 0; top: 0; /* too long comment here */ bottom: 0; }",
            "/* short nuff */",
            "/* short\nnuff */",
            "/**\n * each line\n * short nuff\n */",
            "a { color: 0; }\n/* short nuff */\nb {}",
            "a {}\n/**\n * each line\n * short nuff\n */\nb {}",
            "a { /* this comment is too long for the max length */ }",
        ];
        let fail = [
            reject(
                "/* comment that is too long */",
                None,
                expected(20),
                (1, 30, 1, 31),
            ),
            reject(
                "a {}\n  /* comment that is too long */\nb {}",
                None,
                expected(20),
                (2, 32, 2, 33),
            ),
            reject(
                "/* this comment is too long for the max length */",
                None,
                expected(20),
                (1, 49, 1, 50),
            ),
            reject(
                "a {}\n/**\n * each line\n * short nuff\n * except this one which is too long\n */\nb {}",
                None,
                expected(20),
                (5, 36, 5, 37),
            ),
        ];
        Tester::new(NAME, json!([20, { "ignore": "non-comments" }]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_ignore_comments() {
        let pass = [
            "/* comment that is too long */",
            "       /* comment that is too long */",
            "/* short */ a { color: 0; }",
            "a {}\n/* comment that is too long\n*/ a { color: 0; top: 0; }",
            "/**\n comment that is too long #1\n comment that is too long #2 */",
        ];
        let fail = [
            reject(
                "a { color: 0; } /* comment that is too long */",
                None,
                expected(20),
                (1, 46, 1, 47),
            ),
            reject(
                "a { /* this comment is too long for the max length */ }",
                None,
                expected(20),
                (1, 55, 1, 56),
            ),
        ];
        Tester::new(NAME, json!([20, { "ignore": "comments" }]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_ignore_pattern_property() {
        let pass = ["my-property: has-a-really-long-declaration-value-for-some-reason"];
        let fail = [];
        Tester::new(NAME, json!([30, { "ignorePattern": "/^my-/" }]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_ignore_pattern_url() {
        let pass = ["/* ignore urls https://www.example.com */"];
        let fail = [reject(
            "/* don't ignore lines without urls something something */",
            None,
            expected(20),
            (1, 57, 1, 58),
        )];
        Tester::new(
            NAME,
            json!([20, { "ignorePattern": "/https?://[0-9,a-z]*.*/" }]),
            pass,
            fail,
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn stylelint_ignore_pattern_import() {
        let pass = [
            "@import \"../../../something/something/something/something.css\" screen, projection, tv;",
        ];
        let fail = [
            reject(
                "a { color: 0;\n  top: 0; left: 0; right: 0; background: pink; \n  bottom: 0; }",
                None,
                expected(30),
                (2, 47, 2, 48),
            ),
            reject(
                "@import \"../../../something/something/something/something.css\";\na { color: 0;\n  top: 0; left: 0; right: 0; background: pink; \n  bottom: 0; }",
                None,
                expected(30),
                (3, 47, 3, 48),
            ),
        ];
        Tester::new(
            NAME,
            json!([30, { "ignorePattern": "/@import\\s+/" }]),
            pass,
            fail,
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn stylelint_ignore_pattern_multiline_comments() {
        let pass =
            ["/*\n Multiple: lines in multiline comments\n Should: be able to be ignored\n*/"];
        let fail = [reject(
            "/*\n multiple: lines in multiline comments\n Should: be able to be ignored\n*/",
            None,
            expected(20),
            (2, 38, 2, 39),
        )];
        Tester::new(
            NAME,
            json!([20, { "ignorePattern": "/(Multiple:.+)|(Should:.+)/" }]),
            pass,
            fail,
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn stylelint_ignore_pattern_regex_literal_property() {
        let pass = ["my-property: has-a-really-long-declaration-value-for-some-reason"];
        let fail = [];
        Tester::new(
            NAME,
            json!([30, { "ignorePattern": "/^my-/u" }]),
            pass,
            fail,
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn stylelint_ignore_pattern_regex_literal_multiline_comments() {
        let pass =
            ["/*\n Multiple: lines in multiline comments\n Should: be able to be ignored\n*/"];
        let fail = [reject(
            "/*\n multiple: lines in multiline comments\n Should: be able to be ignored\n*/",
            None,
            expected(20),
            (2, 38, 2, 39),
        )];
        Tester::new(
            NAME,
            json!([20, { "ignorePattern": "/(Multiple:.+)|(Should:.+)/u" }]),
            pass,
            fail,
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn stylelint_tab_size_4() {
        let pass = [
            "a {\tcolor: pink; }",
            "a {\n\t\tcolor: pink;\n}",
            "a { cursor: url(\"somethingsomething something\tsomething\"); }",
            "a { mask: url(\"x\");\t}",
            "a {\r\n\t\tcolor: pink;\r\n}",
        ];
        let fail = [
            reject(
                "a {\n\t\tcolor: black;\n}",
                None,
                expected(20),
                (2, 15, 2, 16),
            ),
            reject("a\t{\tcolor: pink }", None, expected(20), (1, 17, 1, 18)),
            reject(
                "a {\n\tbackground: url(\"somethingsomething something\tsomething\");\n}",
                None,
                expected(20),
                (2, 59, 2, 60),
            ),
            reject(
                "a {\r\n\t\tcolor: black;\r\n}",
                None,
                expected(20),
                (2, 15, 2, 16),
            ),
            reject(
                "a {\n\t\t/* a comment here */\n}",
                None,
                expected(20),
                (2, 22, 2, 23),
            ),
        ];
        Tester::new(NAME, json!([20, { "tabSize": 4 }]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_tab_size_4_ignore_comments() {
        let pass = ["a {\n\t\t/* a comment here */\n}"];
        let fail = [];
        Tester::new(
            NAME,
            json!([20, { "tabSize": 4, "ignore": "comments" }]),
            pass,
            fail,
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn stylelint_tab_size_2() {
        let pass = ["a {\n\t\t\tcolor: black;\n}"];
        let fail = [reject(
            "a {\n\t\t\t\tcolor: black;\n}",
            None,
            expected(20),
            (2, 17, 2, 18),
        )];
        Tester::new(NAME, json!([20, { "tabSize": 2 }]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_tab_size_2_limit_100() {
        let pass: [&str; 0] = [];
        let fail = [reject(
            "a {\n\tb {\n\t\tc {\n\t\t\td {\n\t\t\t\t--background-color: color-mix(in srgb, var(--button-background-color), var(--link-color) 20%);\n\t\t\t}\n\t\t}\n\t}\n}",
            None,
            expected(100),
            (5, 98, 5, 99),
        )];
        Tester::new(NAME, json!([100, { "tabSize": 2 }]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_addresses_leave_one_line_only() {
        let pass = [
            "@import \"aaaaaaaaaaaaaaa\";a{b:url(bbbbbbbbbbbbbbbb)}",
            "@import \"aaaaa\" url(\"bb\") aaaa;",
        ];
        let fail = [
            reject(
                "@import \"a.css\" screen; a { background: url(bb) }\na { color: pink; }",
                None,
                expected(20),
                (1, 49, 1, 50),
            ),
            reject(
                "@import \"aaaaa\" url(\"bb\") aaaaa;",
                None,
                expected(20),
                (1, 32, 1, 33),
            ),
        ];
        Tester::new(NAME, json!([20]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_url_address_spans() {
        let pass: [&str; 0] = [];
        let fail = [
            reject(
                "a { background: url(a.png) no-repeat, linear-gradient(red, blue); }",
                None,
                expected(30),
                (1, 67, 1, 68),
            ),
            reject(
                "@import url(a.css) screen and (orientation:landscape);",
                None,
                expected(30),
                (1, 54, 1, 55),
            ),
            reject(
                "a { background: image-url(aaaaaaaaaaaa); }",
                None,
                expected(30),
                (1, 42, 1, 43),
            ),
            reject(
                "/* a { background: url(\"http://x/y.png\") } */",
                None,
                expected(30),
                (1, 45, 1, 46),
            ),
        ];
        Tester::new(NAME, json!([30]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_import_address_spans() {
        let pass = [
            "@import\"a.css\"; a{b:1}",
            "@import /* c */ \"a.css\";a{}",
            "@i\\6dport \"aaaaaaaa\"; a{}",
        ];
        let fail = [
            reject(
                "@import \"a.css\"; a { b: \"x\"; }",
                None,
                expected(20),
                (1, 30, 1, 31),
            ),
            reject(
                "/* @import \"a.css\"; */ a{}",
                None,
                expected(20),
                (1, 26, 1, 27),
            ),
            reject(
                "a { b: \"@import 'x.css'; c\" }",
                None,
                expected(20),
                (1, 29, 1, 30),
            ),
            reject(
                "a { b: @import \"aaaaaaaa\"; }",
                None,
                expected(20),
                (1, 28, 1, 29),
            ),
            reject(
                "a { b: @import\"aaaaaaaa\"; }",
                None,
                expected(20),
                (1, 27, 1, 28),
            ),
        ];
        Tester::new(NAME, json!([20]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_import_opens_only_at_statement() {
        let pass = ["a { b: 1; } @import \"aaaaaaaa\"; c{}"];
        let fail = [reject(
            "a:not(@import\"aaaaaaaa\") { b: 1px; }",
            None,
            expected(30),
            (1, 36, 1, 37),
        )];
        Tester::new(NAME, json!([30]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_single_character_and_escaped_url_names() {
        let pass = [
            "bbbbbbbbbbbbbbbb: url(a);",
            "a { background: u\\rl(http://x) }",
        ];
        let fail = [];
        Tester::new(NAME, json!([24]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_url_comments_and_outer_parentheses() {
        let pass = ["a { b: url( aaaaaaaaaaaaaaaaaaaaaaaaaa.png ) }"];
        let fail = [
            reject(
                "a { b: url( aaaaaaaaaaaaaaaa\\/*c*/ ) }",
                None,
                expected(20),
                (1, 38, 1, 39),
            ),
            reject(
                "a { b: url( aaaaaaaaaaaaaaaaaaaaaaaaaa.png /* c */ ) }",
                None,
                expected(20),
                (1, 54, 1, 55),
            ),
            reject(
                "a { b: URL(aaaaaaaaaaaaaaaaaaaaaaaaaa.png/* cccc */) }",
                None,
                expected(20),
                (1, 54, 1, 55),
            ),
            reject(
                ".m(url(a,b)) { c: 2px; }",
                None,
                expected(20),
                (1, 24, 1, 25),
            ),
        ];
        Tester::new(NAME, json!([20]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_url_form_feed_and_stray_parenthesis() {
        let pass = [
            "a { background: url(qqqqqqqqqqqq\u{0c}qqqqqqqqqqqq.png) qqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqq }",
            "a { background: url(a(b.png) qqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqq }\n.c { d: e) }",
        ];
        let fail = [reject(
            "a { b: url(a(b)c.png) qqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqq }",
            None,
            expected(60),
            (1, 66, 1, 67),
        )];
        Tester::new(NAME, json!([60]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_double_slash_in_plain_css() {
        let pass = ["a { b: 1px //url(bbbbbbbbbbbbbbbbbbbb.png)\n}"];
        let fail = [];
        Tester::new(NAME, json!([22]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_scss_max_20() {
        let pass = ["@\\69 mport \"a.css\"; a{}"];
        let fail = [reject(
            "a {\n    // Lorem ipsum dolor sit amet. The comment Lorem ipsum dolor sit amet, consectetur adipisicing elit. Praesentium officia fugiat unde deserunt sit, tenetur! Incidunt similique blanditiis placeat ad quia possimus libero, reiciendis excepturi non esse deserunt a odit.\n}",
            None,
            expected(20),
            (2, 269, 2, 270),
        )];
        Tester::new(SCSS_NAME, json!([20]), pass, fail)
            .with_custom_syntax("postcss-scss")
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_scss_max_10_use_forward() {
        let pass = [
            "@use \"aaaaaaaaaaaaaaaaaaaaaaaa.scss\";",
            "@forward \"aaaaaaaaaaaaaaaaaaaa.scss\";",
        ];
        let fail = [
            reject(
                "@USE \"aaaaaaaaaaaaaaaaaaaaaaaa.scss\";",
                None,
                expected(10),
                (1, 37, 1, 38),
            ),
            reject(
                "@usex \"aaaaaaaaaaaaaaaaaaaa.scss\";",
                None,
                expected(10),
                (1, 34, 1, 35),
            ),
        ];
        Tester::new(SCSS_NAME, json!([10]), pass, fail)
            .with_custom_syntax("postcss-scss")
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_less_max_22_double_slash_comment() {
        let pass: [&str; 0] = [];
        let fail = [reject(
            "a { b: 1px //url(bbbbbbbbbbbbbbbbbbbb.png)\n}",
            None,
            expected(22),
            (1, 42, 1, 43),
        )];
        Tester::new(LESS_NAME, json!([22]), pass, fail)
            .with_custom_syntax("postcss-less")
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_less_max_21_import_option_and_plugin() {
        let pass = [
            "@import (reference) \"aaaaaaaaaaaaaaaaaaaa.less\";",
            "@plugin (a: 1) \"aaaaaaaaaaaaaaaaaaaa.js\";",
            "@plugin \"aaaaaaaaaaaaaaaaaaaa.js\";",
        ];
        let fail = [
            reject(
                "@import(reference) \"aaaaaaaaaaaaaaaaaaaa.less\";",
                None,
                expected(21),
                (1, 47, 1, 48),
            ),
            reject(
                "@import (foo) \"aaaaaaaaaaaaaaaaaaaa.less\";",
                None,
                expected(21),
                (1, 42, 1, 43),
            ),
            reject(
                "@PLUGIN \"aaaaaaaaaaaaaaaaaaaa.js\";",
                None,
                expected(21),
                (1, 34, 1, 35),
            ),
            reject(
                "@use \"aaaaaaaaaaaaaaaaaaaaaaaa.scss\";",
                None,
                expected(21),
                (1, 37, 1, 38),
            ),
        ];
        Tester::new(LESS_NAME, json!([21]), pass, fail)
            .with_custom_syntax("postcss-less")
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_less_max_33_import_comments() {
        let pass = ["@import /*c*/ (reference /*d*/) \"aaaaaaaaaaaaaaaaaaaa.less\";"];
        let fail = [];
        Tester::new(LESS_NAME, json!([33]), pass, fail)
            .with_custom_syntax("postcss-less")
            .with_fix(true)
            .test();
    }
}
