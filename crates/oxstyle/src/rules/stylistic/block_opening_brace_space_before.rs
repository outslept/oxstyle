//! Requires a single space or disallows whitespace before the opening brace of non-empty
//! blocks (`@stylistic/block-opening-brace-space-before`).
//!
//! - Primary options: `"always"`, `"never"`, `"always-single-line"`, `"never-single-line"`,
//!   `"always-multi-line"` and `"never-multi-line"`.
//! - Secondary `ignoreAtRules` and `ignoreSelectors` accept names and `/regex/` patterns.
//! - Rules report before at-rules; the trailing whitespace run of the head is split from
//!   whitespace owned by a CSS escape, and fixes are refused when they would land inside
//!   an SCSS/Less inline comment or change an escaped character.
//! - Escape and inline-comment helpers in this module are shared with the other block
//!   brace rules.

use serde_json::Value;

use super::common::{Expectation, point, report_charset_warning, span, tree};
use crate::{
    context::LintContext,
    diagnostic::Fix,
    rules::CssRule,
    utils::{OptionMatcher, options_matches, parse_option_matchers},
};

crate::define_oxstyle_rule! {
    /// Requires a single space or disallows whitespace before the opening brace of blocks.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/block-opening-brace-space-before/README.md>
    ///
    /// ### Options
    ///
    /// `"always"` requires one space before every opening brace; `"never"` disallows
    /// whitespace there. The `-single-line` and `-multi-line` forms apply only to blocks of
    /// that shape.
    ///
    /// Secondary `ignoreAtRules` and `ignoreSelectors` accept names and `/regex/` patterns
    /// for the at-rule names or selectors to skip.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for `"always"`:
    /// ```css
    /// a{ color: pink; }
    /// ```
    ///
    /// Examples of **correct** code for `"always"`:
    /// ```css
    /// a { color: pink; }
    /// ```
    ///
    /// Examples of **incorrect** code for `"never"`:
    /// ```css
    /// a { color: pink; }
    /// ```
    ///
    /// Examples of **correct** code for `"never"`:
    /// ```css
    /// a{ color: pink; }
    /// ```
    "@stylistic/block-opening-brace-space-before", style, fix = fix;
    #[derive(Debug, Clone)]
    pub struct StylisticBlockOpeningBraceSpaceBefore {
        /// Primary option, including its single-line/multi-line qualifier.
        expectation: Expectation,
        /// Secondary `ignoreAtRules` matchers.
        ignore_at_rules: Vec<OptionMatcher>,
        /// Secondary `ignoreSelectors` matchers.
        ignore_selectors: Vec<OptionMatcher>,
    }
}

impl CssRule for StylisticBlockOpeningBraceSpaceBefore {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        let expectation = Expectation::parse(primary?.as_str()?)?;
        let mut ignore_at_rules = Vec::new();
        let mut ignore_selectors = Vec::new();
        if let Some(secondary) = secondary {
            let obj = secondary.as_object()?;
            ignore_at_rules = parse_option_matchers(Some(obj), "ignoreAtRules");
            ignore_selectors = parse_option_matchers(Some(obj), "ignoreSelectors");
        }
        Some(Self {
            expectation,
            ignore_at_rules,
            ignore_selectors,
        })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        report_charset_warning(ctx, Self::NAME);
        let tree = tree(ctx);
        let source = tree.source;
        // Rules report before at-rules, matching Stylelint's walk order.
        for is_at_rule in [false, true] {
            for node in tree.nodes.iter().skip(1) {
                let is_rule = node.is_rule();
                if is_at_rule {
                    if !node.is_at_rule() {
                        continue;
                    }
                } else if !is_rule {
                    continue;
                }
                let (Some(open), Some(close)) = (node.open_brace, node.close_brace) else {
                    continue;
                };
                if node.children.is_empty() {
                    continue;
                }
                if is_at_rule
                    && let Some(at_rule) = node.at_rule()
                    && options_matches(&self.ignore_at_rules, at_rule.name)
                {
                    continue;
                }
                if is_rule
                    && let Some((selector, _)) = node.rule_selector()
                    && options_matches(&self.ignore_selectors, selector)
                {
                    continue;
                }
                let open = open as usize;
                let close = close as usize;
                let node_start = node.start as usize;
                let head = source.get(node_start..open).unwrap_or("");
                if head.is_empty() {
                    continue;
                }
                let block = source.get(open..=close).unwrap_or("");
                if !self.expectation.asks_of(block) {
                    continue;
                }
                // Locate the trailing whitespace run while leaving whitespace owned by a
                // CSS escape on the head side.
                let run_start = opening_run_start(head);
                let run = &head[run_start..];
                let violation = if self.expectation.is_always() {
                    run != " "
                } else {
                    !run.is_empty()
                };
                if !violation {
                    continue;
                }
                let message = opening_brace_message("space", "before", self.expectation);
                let offset = report_before_brace_offset(source, open);
                let boundary = node_start + run_start;
                let head_before = &head[..run_start];
                let mut written = String::new();
                if self.expectation.is_always() {
                    written.push(' ');
                    // A hex escape abutting the brace needs a terminator before the wanted
                    // single space, so write two spaces in that case.
                    if trailing_hex_escape_open(source, boundary) {
                        written.insert(0, ' ');
                    }
                }
                // A brace moved onto an inline comment line would be swallowed in SCSS/Less,
                // and rewriting behind a trailing backslash could change its escaped
                // character; leave both cases without a fix.
                let fix = if !head_ends_with_inline_comment(ctx, head)
                    && edit_keeps_escaped_character(source, boundary, open, &written)
                {
                    let mut new_head = String::with_capacity(head_before.len() + written.len());
                    new_head.push_str(head_before);
                    new_head.push_str(&written);
                    Some(Fix::single(span(node_start, open), new_head))
                } else {
                    None
                };
                ctx.report_with_fix(Self::NAME, point(offset), message, fix);
            }
        }
    }
}

crate::impl_rule_runner!(StylisticBlockOpeningBraceSpaceBefore, run_once);

/// Whether any rule inside the given range has no line break before its opening brace and
/// has a single-line block; used by `block-opening-brace-newline-before`'s at-rule guard.
pub(super) fn rule_would_insert_newline_before(
    source: &str,
    tree: &super::common::Tree<'_>,
    node_start: usize,
    node_end: usize,
) -> bool {
    for other in tree.nodes.iter().skip(1) {
        if !other.is_rule() {
            continue;
        }
        let (Some(open), Some(close)) = (other.open_brace, other.close_brace) else {
            continue;
        };
        let start = other.start as usize;
        if start < node_start || start >= node_end {
            continue;
        }
        let open = open as usize;
        let close = close as usize;
        let head = source.get(start..open).unwrap_or("");
        let run_start = opening_run_start(head);
        let run = &head[run_start..];
        let trimmed = run.trim_end_matches([' ', '\t']);
        if !trimmed.ends_with('\n') {
            // Only a rule standing in the same single-line block is fixed.
            let block = source.get(open..=close).unwrap_or("");
            if !block.contains('\n') {
                return true;
            }
        }
    }
    false
}

/// Formats an opening-brace message for `whitespace` (`space` or `newline`) and `side`
/// (`before` or `after`), appending the single/multi-line suffix when applicable.
pub(super) fn opening_brace_message(
    whitespace: &str,
    side: &str,
    expectation: Expectation,
) -> String {
    let expected = expectation.is_always();
    let base = match (whitespace, expected) {
        ("space", true) => format!("Expected single space {side} \"{{\""),
        ("newline", true) => format!("Expected newline {side} \"{{\""),
        _ => format!("Unexpected whitespace {side} \"{{\""),
    };
    let suffix = if expectation.is_single_line() {
        " of a single-line block"
    } else if expectation.is_multi_line() {
        " of a multi-line block"
    } else {
        ""
    };
    format!("{base}{suffix}")
}

/// Whether `b` is CSS whitespace for these brace rules.
pub(super) fn is_css_whitespace_byte(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0c)
}

/// Index in `head` where the trailing whitespace run subject to the brace
/// rules opens, allowing for whitespace owned by a CSS escape at the boundary.
pub(super) fn opening_run_start(head: &str) -> usize {
    let bytes = head.as_bytes();
    let len = bytes.len();
    let mut ws_start = len;
    while ws_start > 0 && is_css_whitespace_byte(bytes[ws_start - 1]) {
        ws_start -= 1;
    }
    if ws_start == len {
        return len;
    }
    let pos = ws_start;
    // A backslash escaping a space or tab owns that whitespace character.
    let bs = bytes[..pos]
        .iter()
        .rev()
        .take_while(|&&b| b == b'\\')
        .count();
    if bs % 2 == 1 {
        if matches!(bytes[pos], b' ' | b'\t') {
            return pos + 1;
        }
        return pos;
    }
    // Whitespace closing a hexadecimal escape is part of the head, except a
    // line break (which PostCSS files with the run).
    if hex_escape_digits_before(bytes, pos).is_some() {
        if pos + 1 < len && bytes[pos] == b'\r' && bytes[pos + 1] == b'\n' {
            return pos;
        }
        if bytes[pos] == b'\n' {
            return pos;
        }
        return pos + 1;
    }
    pos
}

/// If `bytes[pos]` follows a hexadecimal escape (`\` + 1..=6 hex digits) whose
/// backslash is unescaped, returns the backslash index.
pub(super) fn hex_escape_digits_before(bytes: &[u8], pos: usize) -> Option<usize> {
    let mut digits = 0usize;
    let mut i = pos;
    while i > 0 && bytes[i - 1].is_ascii_hexdigit() {
        digits += 1;
        i -= 1;
        if digits > 6 {
            return None;
        }
    }
    if digits == 0 || i == 0 || bytes[i - 1] != b'\\' {
        return None;
    }
    let backslash_idx = i - 1;
    let mut bs = 0usize;
    let mut j = backslash_idx;
    while j > 0 && bytes[j - 1] == b'\\' {
        bs += 1;
        j -= 1;
    }
    if bs.is_multiple_of(2) {
        Some(backslash_idx)
    } else {
        None
    }
}

/// Whether the text up to `index` ends with an open hexadecimal escape.
pub(super) fn trailing_hex_escape_open(source: &str, index: usize) -> bool {
    let bytes = source.as_bytes();
    let end = index.min(bytes.len());
    let Some(bs_idx) = hex_escape_digits_before(bytes, end) else {
        return false;
    };
    bs_idx + 7 >= end
}

/// Report offset for a warning before `{`: the previous character, or the `\r` of a `\r\n`
/// break directly before the brace.
pub(super) fn report_before_brace_offset(source: &str, open: usize) -> usize {
    let bytes = source.as_bytes();
    if open >= 2 && bytes[open - 2] == b'\r' && bytes[open - 1] == b'\n' {
        open - 2
    } else {
        open.saturating_sub(1)
    }
}

/// Mirrors `endsWithInlineComment` for the current syntax on the selector/prelude `head`.
/// CSS has no inline comments and always returns `false`; the scanner skips strings,
/// comments, escapes and unquoted `url(...)` contents, and in SCSS/Sass a form feed also
/// ends an inline comment.
pub(super) fn head_ends_with_inline_comment(ctx: &LintContext<'_>, head: &str) -> bool {
    if ctx.syntax == oxc_css_parser::Syntax::Css {
        return false;
    }
    let bytes = head.as_bytes();
    let mut end = bytes.len();
    while end > 0 && is_css_whitespace_byte(bytes[end - 1]) {
        end -= 1;
    }
    let text = &head[..end];
    let ends_on_form_feed =
        ctx.syntax == oxc_css_parser::Syntax::Scss || ctx.syntax == oxc_css_parser::Syntax::Sass;
    let mut i = 0usize;
    let mut state = ScanState::Code;
    let mut word_start = 0usize;
    while i < text.len() {
        let b = text.as_bytes()[i];
        match state {
            ScanState::Code => {
                if b == b'\\' {
                    // An escape is one identifier character; it neither resets the word nor
                    // ends a comment by itself.
                    i = skip_escape_for_comment_scan(text, i);
                    continue;
                }
                if b == b'"' || b == b'\'' {
                    state = ScanState::String(b);
                    i += 1;
                    continue;
                }
                if b == b'/' && text.as_bytes().get(i + 1) == Some(&b'*') {
                    state = ScanState::BlockComment;
                    i += 2;
                    continue;
                }
                if b == b'/' && text.as_bytes().get(i + 1) == Some(&b'/') {
                    state = ScanState::InlineComment;
                    i += 2;
                    continue;
                }
                if b == b'(' {
                    let word = &text[word_start..i];
                    if names_an_address(word)
                        && !lengthens_the_name(&text[..word_start], ctx.syntax)
                        && let Some(next) = skip_address_from_open(text, i)
                    {
                        i = next;
                        word_start = next;
                        continue;
                    }
                    word_start = i + 1;
                    i += 1;
                    continue;
                }
                let ch = text[i..].chars().next().unwrap_or('\0');
                if ch != '}' && !is_identifier_code_point(ch) {
                    word_start = i + ch.len_utf8();
                }
                i += ch.len_utf8().max(1);
            }
            ScanState::String(q) => {
                if b == b'\\' {
                    i = (i + 2).min(text.len());
                    continue;
                }
                if b == q {
                    state = ScanState::Code;
                }
                i += 1;
            }
            ScanState::BlockComment => {
                if b == b'*' && text.as_bytes().get(i + 1) == Some(&b'/') {
                    state = ScanState::Code;
                    i += 2;
                } else {
                    i += 1;
                }
            }
            ScanState::InlineComment => {
                if b == b'\n' || b == b'\r' || (ends_on_form_feed && b == 0x0c) {
                    state = ScanState::Code;
                }
                i += 1;
            }
        }
    }
    matches!(state, ScanState::InlineComment)
}

/// Whether `ch` is a CSS identifier code point, as the comment walk reads one.
fn is_identifier_code_point(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-') || (ch as u32) >= 0x80
}

/// Reads one identifier character at `name[index]`, resolving a CSS escape.
fn read_identifier_character(name: &str, index: usize) -> Option<(char, usize)> {
    let bytes = name.as_bytes();
    let &first = bytes.get(index)?;
    if first != b'\\' {
        let ch = name[index..].chars().next()?;
        return Some((ch, index + ch.len_utf8()));
    }
    let next = *bytes.get(index + 1)?;
    if matches!(next, b'\n' | b'\r' | b'\x0c') {
        return None;
    }
    if next.is_ascii_hexdigit() {
        let mut end = index + 1;
        let mut digits = 0usize;
        while end < bytes.len() && digits < 6 && bytes[end].is_ascii_hexdigit() {
            end += 1;
            digits += 1;
        }
        if end < bytes.len() && matches!(bytes[end], b' ' | b'\t' | b'\n' | b'\r' | b'\x0c') {
            if bytes[end] == b'\r' && bytes.get(end + 1) == Some(&b'\n') {
                end += 2;
            } else {
                end += 1;
            }
        }
        let point =
            u32::from_str_radix(name[index + 1..end.min(name.len())].trim(), 16).unwrap_or(0);
        let ch = if point > 0 && point <= 0x10FFFF && !(0xD800..=0xDFFF).contains(&point) {
            char::from_u32(point).unwrap_or('?')
        } else {
            '?'
        };
        return Some((ch, end));
    }
    let ch = next as char;
    Some((ch, index + 2))
}

/// Whether `name` spells `url` alone, allowing CSS escapes and any ASCII case.
fn names_an_address(name: &str) -> bool {
    let mut index = 0usize;
    for letter in ['u', 'r', 'l'] {
        let Some((ch, end)) = read_identifier_character(name, index) else {
            return false;
        };
        if !ch.eq_ignore_ascii_case(&letter) {
            return false;
        }
        index = end;
    }
    index == name.len()
}

/// Approximation of upstream `lengthensTheName`: a sign glued to the name in front of
/// `url(` keeps it from opening an address.
fn lengthens_the_name(prefix: &str, syntax: oxc_css_parser::Syntax) -> bool {
    if syntax == oxc_css_parser::Syntax::Scss {
        return false;
    }
    let Some(last) = prefix.chars().last() else {
        return false;
    };
    let token_end = matches!(
        last,
        '\t' | '\n'
            | '\x0c'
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
    );
    if token_end || prefix.ends_with("*/") {
        return false;
    }
    // `postcss-value-parser` parts a name behind a comma or solidus.
    last.is_ascii_alphanumeric() || matches!(last, '_' | '-' | '\\' | '#' | '@' | '$' | '!')
}

/// If `text[open]` is `(` and the run behind it is unquoted, returns the index just after
/// the first unescaped `)` (or the text end). Quoted addresses return `None` so the string
/// scanner handles their contents.
fn skip_address_from_open(text: &str, open: usize) -> Option<usize> {
    if text.as_bytes().get(open) != Some(&b'(') {
        return None;
    }
    let bytes = text.as_bytes();
    let mut j = open + 1;
    while j < bytes.len() && is_css_whitespace_byte(bytes[j]) {
        j += 1;
    }
    if j < bytes.len() && matches!(bytes[j], b'"' | b'\'') {
        return None;
    }
    while j < bytes.len() {
        match bytes[j] {
            b'\\' => {
                j = skip_escape_for_comment_scan(text, j);
            }
            b'"' | b'\'' => {
                j = skip_quoted(text, j);
            }
            b'/' if bytes.get(j + 1) == Some(&b'*') => {
                let close = text[j + 2..]
                    .find("*/")
                    .map_or(bytes.len(), |at| j + 2 + at + 2);
                j = close;
            }
            b')' => return Some(j + 1),
            _ => j += 1,
        }
    }
    Some(bytes.len())
}

fn skip_quoted(text: &str, start: usize) -> usize {
    let bytes = text.as_bytes();
    let quote = bytes[start];
    let mut j = start + 1;
    while j < bytes.len() {
        if bytes[j] == b'\\' {
            j = skip_escape_for_comment_scan(text, j);
            continue;
        }
        if bytes[j] == quote {
            return j + 1;
        }
        j += 1;
    }
    bytes.len()
}

enum ScanState {
    Code,
    String(u8),
    BlockComment,
    InlineComment,
}

/// Returns the index just after the CSS escape beginning at `start` (`\`), including a
/// following whitespace terminator for hexadecimal escapes.
fn skip_escape_for_comment_scan(text: &str, start: usize) -> usize {
    let bytes = text.as_bytes();
    let mut j = start + 1;
    if j >= bytes.len() {
        return bytes.len();
    }
    if bytes[j].is_ascii_hexdigit() {
        let mut count = 0;
        while j < bytes.len() && count < 6 && bytes[j].is_ascii_hexdigit() {
            j += 1;
            count += 1;
        }
        if j < bytes.len() && is_css_whitespace_byte(bytes[j]) {
            if bytes[j] == b'\r' && bytes.get(j + 1) == Some(&b'\n') {
                j += 2;
            } else {
                j += 1;
            }
        }
        j
    } else if bytes[j] == b'\n' || bytes[j] == b'\r' || bytes[j] == 0x0c {
        start + 1
    } else {
        j + 1
    }
}

/// Keeps `head_before` from ending in a hexadecimal escape terminator when a
/// line break is about to close that escape.
pub(super) fn strip_hex_terminator_on_break<'a>(head_before: &'a str, written: &str) -> &'a str {
    let bytes = head_before.as_bytes();
    if bytes.is_empty() || !(written.starts_with('\n') || written.starts_with("\r\n")) {
        return head_before;
    }
    let last = bytes[bytes.len() - 1];
    if !matches!(last, b' ' | b'\t' | 0x0c | b'\r') {
        return head_before;
    }
    let terminator_start = bytes.len() - 1;
    if hex_escape_digits_before(bytes, terminator_start).is_some() {
        &head_before[..terminator_start]
    } else {
        head_before
    }
}

/// Whether replacing `source[start..end]` with `written` preserves the character escaped by
/// an odd run of backslashes directly before `start`.
pub(super) fn edit_keeps_escaped_character(
    source: &str,
    start: usize,
    end: usize,
    written: &str,
) -> bool {
    let bytes = source.as_bytes();
    let start = start.min(bytes.len());
    let end = end.min(bytes.len());
    let bs = bytes[..start]
        .iter()
        .rev()
        .take_while(|&&b| b == b'\\')
        .count();
    if bs % 2 == 0 {
        return true;
    }
    let old = source.get(start..).and_then(|s| s.chars().next());
    let new_first = if written.is_empty() {
        source.get(end..).and_then(|s| s.chars().next())
    } else {
        written.chars().next()
    };
    old == new_first
}

// ---- Upstream testRule conformance tests ----

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::StylisticBlockOpeningBraceSpaceBefore;
    use crate::rules::stylistic::block_closing_brace_space_before::test_support::{
        test_with_extra_rules, unchanged,
    };
    use crate::tester::{Tester, reject_start, reject_warnings};

    const NAME: &str = StylisticBlockOpeningBraceSpaceBefore::NAME;

    #[test]
    fn css_always() {
        let pass: &[&str] = &[
            "a\\  { b: c }",
            "a\\31  { b: c }",
            "@import url(x.css)",
            "a { color: pink; }",
            "@media print { a { color: pink; } }",
            "a {{ &:hover { color: pink; }}}",
            "a {\n&:hover { color: pink; }}",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a\\ { b: c }",
                Some("a\\  { b: c }"),
                "Expected single space before \"{\"",
                (1, 3),
            ),
            reject_start(
                "a\\31{ b: c }",
                Some("a\\31  { b: c }"),
                "Expected single space before \"{\"",
                (1, 4),
            ),
            unchanged(
                reject_start(
                    "a\\\n{ b: c }",
                    Some("a\\\n{ b: c }"),
                    "Expected single space before \"{\"",
                    (1, 3),
                ),
                "a\\\n{ b: c }",
            ),
            reject_start(
                "a{ color: pink; }",
                Some("a { color: pink; }"),
                "Expected single space before \"{\"",
                (1, 1),
            ),
            reject_start(
                "a  { color: pink; }",
                Some("a { color: pink; }"),
                "Expected single space before \"{\"",
                (1, 3),
            ),
            reject_start(
                "a\t{ color: pink; }",
                Some("a { color: pink; }"),
                "Expected single space before \"{\"",
                (1, 2),
            ),
            reject_start(
                "a\n{ color: pink; }",
                Some("a { color: pink; }"),
                "Expected single space before \"{\"",
                (1, 2),
            ),
            reject_start(
                "a\r\n{ color: pink; }",
                Some("a { color: pink; }"),
                "Expected single space before \"{\"",
                (1, 2),
            ),
            reject_start(
                "@media print\n{ a { color: pink; } }",
                Some("@media print { a { color: pink; } }"),
                "Expected single space before \"{\"",
                (1, 13),
            ),
            reject_start(
                "@media print { a\n{ color: pink; } }",
                Some("@media print { a { color: pink; } }"),
                "Expected single space before \"{\"",
                (1, 17),
            ),
            reject_start(
                ".some-class /* v3+ */\n{\n\tcolor: green;\n}",
                Some(".some-class /* v3+ */ {\n\tcolor: green;\n}"),
                "Expected single space before \"{\"",
                (1, 22),
            ),
            reject_start(
                ".some-class /* https://foo.bar/ */\n{\n\tcolor: green;\n}",
                Some(".some-class /* https://foo.bar/ */ {\n\tcolor: green;\n}"),
                "Expected single space before \"{\"",
                (1, 35),
            ),
            reject_start(
                ".some-class /* v3+ */\r\n{ color: pink; }",
                Some(".some-class /* v3+ */ { color: pink; }"),
                "Expected single space before \"{\"",
                (1, 22),
            ),
        ];
        Tester::new(NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn css_always_ignore_at_rules_for_for_i_for_iu() {
        let pass: &[&str] = &[
            "a { color: pink; }",
            "@for ...\n{ color: pink; }",
            "@for ...\r\n{ color: pink; }",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[reject_start(
            "a{ color: pink; }",
            Some("a { color: pink; }"),
            "Expected single space before \"{\"",
            (1, 1),
        )];
        Tester::new(
            NAME,
            json!(["always",{"ignoreAtRules":["for","/for/i","/for/iu"]}]),
            pass,
            fail,
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn css_always_ignore_selectors_a_a_a_u() {
        let pass: &[&str] = &[
            "a { color: pink; }",
            "a{ color: pink; }",
            "a\n{ color: pink; }",
            "a\r\n{ color: pink; }",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[reject_start(
            "b{ color: pink; }",
            Some("b { color: pink; }"),
            "Expected single space before \"{\"",
            (1, 1),
        )];
        Tester::new(
            NAME,
            json!(["always",{"ignoreSelectors":["a","/a/","/a/u"]}]),
            pass,
            fail,
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn css_never() {
        let pass: &[&str] = &[
            "a\\31 { b: c }",
            "a\\ { b: c }",
            "a{ color: pink; }",
            "a\\0000311{ b: c }",
            "@media print{ a{ color: pink; } }",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a\\31  { b: c }",
                Some("a\\31 { b: c }"),
                "Unexpected whitespace before \"{\"",
                (1, 6),
            ),
            unchanged(
                reject_start(
                    "a\\\n{ b: c }",
                    Some("a\\\n{ b: c }"),
                    "Unexpected whitespace before \"{\"",
                    (1, 3),
                ),
                "a\\\n{ b: c }",
            ),
            reject_start(
                "a\\  { b: c }",
                Some("a\\ { b: c }"),
                "Unexpected whitespace before \"{\"",
                (1, 4),
            ),
            reject_start(
                "a\\0000311 { b: c }",
                Some("a\\0000311{ b: c }"),
                "Unexpected whitespace before \"{\"",
                (1, 10),
            ),
            reject_start(
                "a\\0000311  { b: c }",
                Some("a\\0000311{ b: c }"),
                "Unexpected whitespace before \"{\"",
                (1, 11),
            ),
            reject_start(
                "@media x\\0000311 { a: b }",
                Some("@media x\\0000311{ a: b }"),
                "Unexpected whitespace before \"{\"",
                (1, 17),
            ),
            reject_start(
                "a { color: pink; }",
                Some("a{ color: pink; }"),
                "Unexpected whitespace before \"{\"",
                (1, 2),
            ),
            reject_start(
                "a  { color: pink; }",
                Some("a{ color: pink; }"),
                "Unexpected whitespace before \"{\"",
                (1, 3),
            ),
            reject_start(
                "a\t{ color: pink; }",
                Some("a{ color: pink; }"),
                "Unexpected whitespace before \"{\"",
                (1, 2),
            ),
            reject_start(
                "a\n{ color: pink; }",
                Some("a{ color: pink; }"),
                "Unexpected whitespace before \"{\"",
                (1, 2),
            ),
            reject_start(
                "a\r\n{ color: pink; }",
                Some("a{ color: pink; }"),
                "Unexpected whitespace before \"{\"",
                (1, 2),
            ),
            reject_start(
                "@media print { a{ color: pink; } }",
                Some("@media print{ a{ color: pink; } }"),
                "Unexpected whitespace before \"{\"",
                (1, 13),
            ),
            reject_start(
                "@media print{ a { color: pink; } }",
                Some("@media print{ a{ color: pink; } }"),
                "Unexpected whitespace before \"{\"",
                (1, 16),
            ),
            reject_start(
                ".some-class /* v3+ */\n{\n\tcolor: green;\n}",
                Some(".some-class /* v3+ */{\n\tcolor: green;\n}"),
                "Unexpected whitespace before \"{\"",
                (1, 22),
            ),
        ];
        Tester::new(NAME, json!(["never"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn css_always_single_line() {
        let pass: &[&str] = &[
            "a { color: pink; }",
            "@media print { a { color: pink; } }",
            "a{ color:\npink; }",
            "@media print { a{ color:\npink; } }",
            "@media print{ a { color:\npink; } }",
            "@media print{\na { color: pink; } }",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a{ color: pink; }",
                Some("a { color: pink; }"),
                "Expected single space before \"{\" of a single-line block",
                (1, 1),
            ),
            reject_start(
                "a  { color: pink; }",
                Some("a { color: pink; }"),
                "Expected single space before \"{\" of a single-line block",
                (1, 3),
            ),
            reject_start(
                "a\t{ color: pink; }",
                Some("a { color: pink; }"),
                "Expected single space before \"{\" of a single-line block",
                (1, 2),
            ),
            reject_start(
                "a\n{ color: pink; }",
                Some("a { color: pink; }"),
                "Expected single space before \"{\" of a single-line block",
                (1, 2),
            ),
            reject_start(
                "a\r\n{ color: pink; }",
                Some("a { color: pink; }"),
                "Expected single space before \"{\" of a single-line block",
                (1, 2),
            ),
            reject_start(
                "@media print\n{ a { color: pink; } }",
                Some("@media print { a { color: pink; } }"),
                "Expected single space before \"{\" of a single-line block",
                (1, 13),
            ),
            reject_start(
                "@media print { a\n{ color: pink; } }",
                Some("@media print { a { color: pink; } }"),
                "Expected single space before \"{\" of a single-line block",
                (1, 17),
            ),
        ];
        Tester::new(NAME, json!(["always-single-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn css_never_single_line() {
        let pass: &[&str] = &[
            "a{ color: pink; }",
            "@media print{ a{ color: pink; } }",
            "a { color:\npink; }",
            "a { color:\r\npink; }",
            "@media print { a { color:\npink; } }",
            "@media print{ a{ color:\npink; } }",
            "@media print {\na{ color: pink; } }",
            "@media print{\na{ color: pink; } }",
            "@media print{\r\na{ color: pink; } }",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a { color: pink; }",
                Some("a{ color: pink; }"),
                "Unexpected whitespace before \"{\" of a single-line block",
                (1, 2),
            ),
            reject_start(
                "a  { color: pink; }",
                Some("a{ color: pink; }"),
                "Unexpected whitespace before \"{\" of a single-line block",
                (1, 3),
            ),
            reject_start(
                "a\t{ color: pink; }",
                Some("a{ color: pink; }"),
                "Unexpected whitespace before \"{\" of a single-line block",
                (1, 2),
            ),
            reject_start(
                "a\n{ color: pink; }",
                Some("a{ color: pink; }"),
                "Unexpected whitespace before \"{\" of a single-line block",
                (1, 2),
            ),
            reject_start(
                "a\r\n{ color: pink; }",
                Some("a{ color: pink; }"),
                "Unexpected whitespace before \"{\" of a single-line block",
                (1, 2),
            ),
            reject_start(
                "@media print { a{ color: pink; } }",
                Some("@media print{ a{ color: pink; } }"),
                "Unexpected whitespace before \"{\" of a single-line block",
                (1, 13),
            ),
            reject_start(
                "@media print{ a { color: pink; } }",
                Some("@media print{ a{ color: pink; } }"),
                "Unexpected whitespace before \"{\" of a single-line block",
                (1, 16),
            ),
        ];
        Tester::new(NAME, json!(["never-single-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn css_always_multi_line() {
        let pass: &[&str] = &[
            "a { color: pink;\nbackground: orange; }",
            "@media print {\na { color: pink;\nbackground: orange } }",
            "@media print {\r\na { color: pink;\r\nbackground: orange } }",
            "a { color: pink; }",
            "@media print { a { color: pink; } }",
            "a{ color: pink; }",
            "a  { color: pink; }",
            "a\t{ color: pink; }",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a{ color: pink;\nbackground: orange; }",
                Some("a { color: pink;\nbackground: orange; }"),
                "Expected single space before \"{\" of a multi-line block",
                (1, 1),
            ),
            reject_start(
                "a  { color: pink;\nbackground: orange; }",
                Some("a { color: pink;\nbackground: orange; }"),
                "Expected single space before \"{\" of a multi-line block",
                (1, 3),
            ),
            reject_start(
                "a\t{ color: pink;\nbackground: orange; }",
                Some("a { color: pink;\nbackground: orange; }"),
                "Expected single space before \"{\" of a multi-line block",
                (1, 2),
            ),
            reject_start(
                "a\n{ color: pink;\nbackground: orange; }",
                Some("a { color: pink;\nbackground: orange; }"),
                "Expected single space before \"{\" of a multi-line block",
                (1, 2),
            ),
            reject_start(
                "a\r\n{ color: pink;\r\nbackground: orange; }",
                Some("a { color: pink;\r\nbackground: orange; }"),
                "Expected single space before \"{\" of a multi-line block",
                (1, 2),
            ),
            reject_start(
                "@media print\n{\na { color: pink;\nbackground: orange; } }",
                Some("@media print {\na { color: pink;\nbackground: orange; } }"),
                "Expected single space before \"{\" of a multi-line block",
                (1, 13),
            ),
            reject_start(
                "@media print { a\n{ color: pink;\nbackground: orange; } }",
                Some("@media print { a { color: pink;\nbackground: orange; } }"),
                "Expected single space before \"{\" of a multi-line block",
                (1, 17),
            ),
        ];
        Tester::new(NAME, json!(["always-multi-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn css_never_multi_line() {
        let pass: &[&str] = &[
            "a{ color: pink;\nbackground: orange; }",
            "@media print{\na{ color: pink;\nbackground: orange } }",
            "@media print{\r\na{ color: pink;\r\nbackground: orange } }",
            "a { color: pink; }",
            "@media print { a { color: pink; } }",
            "a{ color: pink; }",
            "a  { color: pink; }",
            "a\t{ color: pink; }",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a { color: pink;\nbackground: orange; }",
                Some("a{ color: pink;\nbackground: orange; }"),
                "Unexpected whitespace before \"{\" of a multi-line block",
                (1, 2),
            ),
            reject_start(
                "a  { color: pink;\nbackground: orange; }",
                Some("a{ color: pink;\nbackground: orange; }"),
                "Unexpected whitespace before \"{\" of a multi-line block",
                (1, 3),
            ),
            reject_start(
                "a\t{ color: pink;\nbackground: orange; }",
                Some("a{ color: pink;\nbackground: orange; }"),
                "Unexpected whitespace before \"{\" of a multi-line block",
                (1, 2),
            ),
            reject_start(
                "a\n{ color: pink;\nbackground: orange; }",
                Some("a{ color: pink;\nbackground: orange; }"),
                "Unexpected whitespace before \"{\" of a multi-line block",
                (1, 2),
            ),
            reject_start(
                "@media print\n{\na{ color: pink;\nbackground: orange; } }",
                Some("@media print{\na{ color: pink;\nbackground: orange; } }"),
                "Unexpected whitespace before \"{\" of a multi-line block",
                (1, 13),
            ),
            reject_start(
                "@media print{ a\n{ color: pink;\nbackground: orange; } }",
                Some("@media print{ a{ color: pink;\nbackground: orange; } }"),
                "Unexpected whitespace before \"{\" of a multi-line block",
                (1, 16),
            ),
            reject_start(
                "@media print{ a\r\n{ color: pink;\r\nbackground: orange; } }",
                Some("@media print{ a{ color: pink;\r\nbackground: orange; } }"),
                "Unexpected whitespace before \"{\" of a multi-line block",
                (1, 16),
            ),
        ];
        Tester::new(NAME, json!(["never-multi-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn css_always_multi_line_extra_declaration_block_semicolon_newline_after() {
        let pass: &[&str] = &[];
        let fail: &[crate::tester::FailCase<'_>] = &[reject_warnings(
            "@media screen{\na{b:c;d:e}\n}",
            Some("@media screen {\na {b:c;\nd:e}\n}"),
            vec![
                (
                    "Expected newline after \";\" (@stylistic/declaration-block-semicolon-newline-after)",
                    (2, 7, 2, 8),
                ),
                (
                    "Expected single space before \"{\" of a multi-line block (@stylistic/block-opening-brace-space-before)",
                    (1, 13, 1, 14),
                ),
            ],
        )];
        let rules = json!({
            "@stylistic/block-opening-brace-space-before": ["always-multi-line"],
            "@stylistic/declaration-block-semicolon-newline-after": "always"
        });
        test_with_extra_rules(rules, None, pass, fail);
    }

    #[test]
    fn css_always_multi_line_disable_fix_extra_declaration_block_semicolon_newline_after() {
        let pass: &[&str] = &[];
        let fail: &[crate::tester::FailCase<'_>] = &[reject_warnings(
            "@media screen{\na{b:c;d:e}\n}",
            Some("@media screen{\na{b:c;\nd:e}\n}"),
            vec![
                (
                    "Expected newline after \";\" (@stylistic/declaration-block-semicolon-newline-after)",
                    (2, 7, 2, 8),
                ),
                (
                    "Expected single space before \"{\" of a multi-line block (@stylistic/block-opening-brace-space-before)",
                    (1, 13, 1, 14),
                ),
            ],
        )];
        let rules = json!({
            "@stylistic/block-opening-brace-space-before": ["always-multi-line",{"disableFix":true}],
            "@stylistic/declaration-block-semicolon-newline-after": "always"
        });
        test_with_extra_rules(rules, None, pass, fail);
    }

    #[test]
    fn scss_always() {
        let pass: &[&str] = &[];
        let fail: &[crate::tester::FailCase<'_>] = &[
            unchanged(
                reject_start(
                    ".some-class // v3+\n{\n\tcolor: green;\n}",
                    Some(".some-class // v3+\n{\n\tcolor: green;\n}"),
                    "Expected single space before \"{\"",
                    (1, 19),
                ),
                ".some-class // v3+\n{\n\tcolor: green;\n}",
            ),
            unchanged(
                reject_start(
                    ".some-class // v3+\r\n{ color: pink; }",
                    Some(".some-class // v3+\r\n{ color: pink; }"),
                    "Expected single space before \"{\"",
                    (1, 19),
                ),
                ".some-class // v3+\r\n{ color: pink; }",
            ),
        ];
        Tester::new(
            "@stylistic/scss/block-opening-brace-space-before",
            json!(["always"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }

    #[test]
    fn scss_never() {
        let pass: &[&str] = &[];
        let fail: &[crate::tester::FailCase<'_>] = &[
            unchanged(
                reject_start(
                    ".some-class // v3+\n{\n\tcolor: green;\n}",
                    Some(".some-class // v3+\n{\n\tcolor: green;\n}"),
                    "Unexpected whitespace before \"{\"",
                    (1, 19),
                ),
                ".some-class // v3+\n{\n\tcolor: green;\n}",
            ),
            unchanged(
                reject_start(
                    "a// c\n{\ncolor: pink;\n}",
                    Some("a// c\n{\ncolor: pink;\n}"),
                    "Unexpected whitespace before \"{\"",
                    (1, 6),
                ),
                "a// c\n{\ncolor: pink;\n}",
            ),
        ];
        Tester::new(
            "@stylistic/scss/block-opening-brace-space-before",
            json!(["never"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }

    #[test]
    fn scss_never_multi_line() {
        let pass: &[&str] = &["@media (min-width: 100px // c\n\t) { a { color: red; } }"];
        let fail: &[crate::tester::FailCase<'_>] = &[];
        Tester::new(
            "@stylistic/scss/block-opening-brace-space-before",
            json!(["never-multi-line"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }

    #[test]
    fn less_always() {
        let pass: &[&str] = &[];
        let fail: &[crate::tester::FailCase<'_>] = &[
            unchanged(
                reject_start(
                    "a // c\n{\ncolor: pink;\n}",
                    Some("a // c\n{\ncolor: pink;\n}"),
                    "Expected single space before \"{\"",
                    (1, 7),
                ),
                "a // c\n{\ncolor: pink;\n}",
            ),
            unchanged(
                reject_start(
                    "@media screen // c\n{\ncolor: pink;\n}",
                    Some("@media screen // c\n{\ncolor: pink;\n}"),
                    "Expected single space before \"{\"",
                    (1, 19),
                ),
                "@media screen // c\n{\ncolor: pink;\n}",
            ),
        ];
        Tester::new(
            "@stylistic/less/block-opening-brace-space-before",
            json!(["always"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-less")
        .with_fix(true)
        .test();
    }

    #[test]
    fn less_never() {
        let pass: &[&str] = &[];
        let fail: &[crate::tester::FailCase<'_>] = &[
            unchanged(
                reject_start(
                    "a // c\n{\ncolor: pink;\n}",
                    Some("a // c\n{\ncolor: pink;\n}"),
                    "Unexpected whitespace before \"{\"",
                    (1, 7),
                ),
                "a // c\n{\ncolor: pink;\n}",
            ),
            unchanged(
                reject_start(
                    "@media screen // c\n{\ncolor: pink;\n}",
                    Some("@media screen // c\n{\ncolor: pink;\n}"),
                    "Unexpected whitespace before \"{\"",
                    (1, 19),
                ),
                "@media screen // c\n{\ncolor: pink;\n}",
            ),
            reject_start(
                "a // c\n/* d */ {\ncolor: pink;\n}",
                Some("a // c\n/* d */{\ncolor: pink;\n}"),
                "Unexpected whitespace before \"{\"",
                (2, 8),
            ),
        ];
        Tester::new(
            "@stylistic/less/block-opening-brace-space-before",
            json!(["never"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-less")
        .with_fix(true)
        .test();
    }
}
