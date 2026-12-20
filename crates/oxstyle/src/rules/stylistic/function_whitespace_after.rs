//! Requires or disallows whitespace after function closing parentheses
//! (`@stylistic/function-whitespace-after`).
//!
//! The rule walks declaration values and `@import` parameters through a same-length
//! search copy with comments, escapes, quoted strings and nested `url(...)` address
//! internals masked, then reports offsets against the original text. Under `"always"`
//! it skips a call followed by `,`, `)`, `}`, `:` or `/`; it ignores parentheses that
//! name no call, and under `"never"` preserves operator signs that belong to arithmetic
//! instead of a following number (with Sass/Less keeping every spaced sign).

use cow_utils::CowUtils;

use serde_json::Value;

use super::common::{point, report_charset_warning, span, tree};
use super::function_comma_space_after::{
    hide_false_inline_comments, mask_escapes, reading_of, scan_comments_and_addresses,
};
use super::max_line_length::{
    CommentReading, CommentSpan, blank_comments, char_at, comment_spans, find_escape_spans,
    is_identifier_code_point, read_identifier_character, skip_string,
};
use crate::{
    context::LintContext,
    diagnostic::Fix,
    rules::{CssRule, scss::common::NodeKind},
};

crate::define_oxstyle_rule! {
    /// Require or disallow whitespace after functions.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/function-whitespace-after/README.md>
    ///
    /// ### What it does
    ///
    /// Enforces `"always"` or `"never"` between a call's closing `)` and the following
    /// token. No space is required before `,`, `)`, `/`, `}` or `:` (when present
    /// immediately after the call). Under `"never"`, whitespace before an arithmetic
    /// `+`/`-` operator is kept; CSS treats a sign followed by a digit or decimal point
    /// as the start of a number, while Sass and Less keep whitespace before any spaced
    /// sign because it distinguishes a list from subtraction. Parentheses that open no
    /// call (for example nested grouping parentheses) are not checked.
    ///
    /// ### Why is this bad?
    ///
    /// Missing or extra space after a call can obscure where its value ends and the
    /// next token starts. The autofix inserts one space or deletes the whole whitespace
    /// run, unless the next token/operator requires it.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for `"always"`:
    /// ```css
    /// a { transform: translate(1, 1)scale(3); }
    /// ```
    ///
    /// Examples of **correct** code for `"always"`:
    /// ```css
    /// a { transform: translate(1, 1) scale(3); }
    /// ```
    "@stylistic/function-whitespace-after", style, fix = fix;
    #[derive(Debug, Clone, Copy)]
    pub struct StylisticFunctionWhitespaceAfter {
        /// Primary spacing expectation after a function call.
        primary: PrimaryOption,
    }
}

/// Primary option of [`StylisticFunctionWhitespaceAfter`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PrimaryOption {
    Always,
    Never,
}

fn is_whitespace_js_class(ch: char) -> bool {
    matches!(ch, ' ' | '\n' | '\t' | '\r' | '\u{0c}')
}

fn skip_non_code(text: &str, index: usize) -> Option<usize> {
    let character = char_at(text, index)?;
    let next = char_at(text, index + character.len_utf8());
    if character == '"' || character == '\'' {
        return Some(skip_string(text, index));
    }
    if character == '/' && next == Some('*') {
        return Some(
            text[index + 2..]
                .find("*/")
                .map_or(text.len(), |rel| index + 2 + rel + 2),
        );
    }
    if character == '/' && next == Some('/') {
        let rest = &text[index + character.len_utf8()..];
        let Some(rel) = rest.find(['\n', '\r']) else {
            return Some(text.len());
        };
        let mut at = index + character.len_utf8() + rel;
        if text.as_bytes().get(at) == Some(&b'\n')
            && at > index
            && text.as_bytes().get(at - 1) == Some(&b'\r')
        {
            at -= 1;
        }
        return Some(at);
    }
    None
}

fn escape_length(text: &str, index: usize) -> usize {
    let (character, end) = read_identifier_character(text, index);
    if character.is_none() {
        0
    } else {
        end.saturating_sub(index)
    }
}

fn opens_no_identifier(run: &str) -> bool {
    if run == "-" {
        return true;
    }
    let bytes = run.as_bytes();
    match bytes.first() {
        Some(b) if b.is_ascii_digit() => true,
        Some(b'-') => bytes.get(1).is_some_and(|b| b.is_ascii_digit()),
        _ => false,
    }
}

fn read_name(text: &str, run_start: Option<usize>, run_end: isize, index: usize) -> String {
    let Some(run_start) = run_start else {
        let before = if index > 0 {
            text.get(..index).and_then(|s| s.chars().next_back())
        } else {
            None
        };
        return if before == Some('%') && run_end != index as isize - 1 {
            "%".to_owned()
        } else {
            String::new()
        };
    };
    let run = text.get(run_start..index).unwrap_or("");
    if opens_no_identifier(run) {
        String::new()
    } else {
        run.cow_to_lowercase().into_owned()
    }
}

/// Finds call argument spans over the masked search copy. An opener names a call only
/// when preceded by an identifier run that is not a number or lone hyphen; grouping
/// parentheses therefore stay unmatched and their contents are still scanned for nested
/// calls. Unclosed calls extend to the end of the text, matching style-search's reading.
pub(super) fn find_function_argument_spans(text: &str) -> Vec<(usize, usize, String)> {
    let mut spans: Vec<(usize, usize, String)> = Vec::new();
    let mut openings: Vec<Option<(usize, String)>> = Vec::new();
    let mut index = 0usize;
    let mut run_start: Option<usize> = None;
    let mut run_end: isize = -1;
    let len = text.len();
    while index < len {
        let Some(character) = char_at(text, index) else {
            break;
        };
        let skipped = skip_non_code(text, index);
        let escape = if character == '\\' {
            escape_length(text, index)
        } else {
            0
        };
        if let Some(skipped) = skipped {
            if run_start.is_some() {
                run_end = index as isize;
            }
            index = skipped;
            run_start = None;
        } else if escape > 0 {
            if run_start.is_none() {
                run_start = Some(index);
            }
            index += escape;
        } else if character == '(' {
            let name = read_name(text, run_start, run_end, index);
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
        } else if character == ')' {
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
        } else if is_identifier_code_point(character) {
            if run_start.is_none() {
                run_start = Some(index);
            }
            index += character.len_utf8();
        } else {
            if run_start.is_some() {
                run_end = index as isize;
            }
            run_start = None;
            index += character.len_utf8();
        }
    }
    for (start, name) in openings.into_iter().flatten() {
        spans.push((start, text.len(), name));
    }
    spans
}

fn mask_strings_local(text: &str, comments: &[CommentSpan]) -> String {
    if !text.contains('"') && !text.contains('\'') {
        return text.to_owned();
    }
    let code = blank_comments(text, comments);
    let (_, addresses, strings, _) = scan_comments_and_addresses(
        &code,
        CommentReading {
            spells: false,
            tokenizes: false,
            ends_on_form_feed: false,
        },
    );
    if strings.is_empty() && addresses.is_empty() {
        return text.to_owned();
    }
    let mut bytes = text.as_bytes().to_vec();
    for string in &strings {
        let start = string.start.min(text.len());
        let end = string.end.min(text.len());
        for b in &mut bytes[start..end] {
            *b = b'?';
        }
    }
    for address in &addresses {
        let start = address.start.min(text.len());
        let end = address.end.min(text.len());
        for offset in start..end {
            if matches!(code.as_bytes().get(offset), Some(b'"' | b'\'')) && offset < bytes.len() {
                bytes[offset] = b'?';
            }
        }
    }
    String::from_utf8(bytes).unwrap_or_else(|_| text.to_owned())
}

fn mask_address_tokens(copy: &str, text: &str) -> String {
    if !text.contains("url") {
        return copy.to_owned();
    }
    let mut out = copy.as_bytes().to_vec();
    let mut index = 0usize;
    while index + 4 <= text.len() {
        if text[index..].starts_with("url(") {
            let prev = if index > 0 {
                text.as_bytes().get(index - 1).copied()
            } else {
                None
            };
            let starts_word = index == 0
                || prev.is_some_and(|b| {
                    b.is_ascii_whitespace()
                        || matches!(
                            b,
                            b',' | b'('
                                | b')'
                                | b'['
                                | b']'
                                | b'{'
                                | b'}'
                                | b':'
                                | b';'
                                | b'"'
                                | b'\''
                                | b'/'
                                | b'@'
                                | b'\\'
                        )
                });
            if starts_word && let Some(rel) = text[index + 4..].find(')') {
                let close = index + 4 + rel;
                let token = &text[index..=close];
                if token.contains('(') {
                    let mut depth = 0i32;
                    for ch in token.chars() {
                        if ch == '(' {
                            depth += 1;
                        } else if ch == ')' {
                            depth -= 1;
                        }
                    }
                    if depth != 0 {
                        let start = index;
                        let end = (close + 1).min(out.len());
                        if start + 1 < end {
                            for b in &mut out[start + 1..end - 1] {
                                if *b != b'\n' {
                                    *b = b'?';
                                }
                            }
                        }
                    }
                }
                index = close + 1;
                continue;
            }
        }
        index += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| copy.to_owned())
}

/// Builds the same-length copy used for call discovery. Comments are blanked first,
/// then escapes and quoted strings are masked to letters/question marks, nested
/// `url(...)` address internals are masked so their parentheses cannot open calls, and
/// false `//` sequences in plain CSS are hidden. Offsets remain valid for the original.
fn build_search_string(
    text: &str,
    reading: CommentReading,
    escapes: &[super::max_line_length::EscapeSpan],
    comments: &[CommentSpan],
) -> String {
    let _ = reading;
    let no_comments = blank_comments(text, comments);
    let no_escapes = mask_escapes(&no_comments, escapes, false);
    let masked_strings = mask_strings_local(&no_escapes, &[]);
    let masked_addresses = mask_address_tokens(&masked_strings, text);
    hide_false_inline_comments(&masked_addresses, &[])
}

/// Checks for leading whitespace followed by `+` or `-`. When `require_operator` is
/// true (plain CSS under `"never"`), a sign followed by a digit or decimal point starts
/// a number and is not treated as an operator; Sass/Less pass false and keep every
/// spaced sign because it can identify a list separator.
fn starts_spaced_sign(text: &str, require_operator: bool) -> bool {
    let bytes = text.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() && matches!(bytes[i], b' ' | b'\t' | b'\n' | b'\r' | 0x0c) {
        i += 1;
    }
    if i == 0 || i >= bytes.len() {
        return false;
    }
    let sign = bytes[i];
    if sign != b'+' && sign != b'-' {
        return false;
    }
    if require_operator {
        let next = bytes.get(i + 1).copied();
        if next.is_some_and(|b| b.is_ascii_digit() || b == b'.') {
            return false;
        }
    }
    true
}

impl CssRule for StylisticFunctionWhitespaceAfter {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let primary = match primary?.as_str()? {
            "always" => PrimaryOption::Always,
            "never" => PrimaryOption::Never,
            _ => return None,
        };
        Some(Self { primary })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        report_charset_warning(ctx, Self::NAME);
        let tree = tree(ctx);
        let source = tree.source;
        let syntax = ctx.syntax;
        let reading = reading_of(syntax);
        // Sass and Less read whitespace before any sign as meaningful list/operator
        // spacing; plain CSS only preserves signs that cannot begin a number.
        let spells_own_arithmetic = syntax != oxc_css_parser::Syntax::Css;

        // The rule checks declaration values and the params of `@import`.
        let mut jobs: Vec<(usize, &str)> = Vec::new();
        for node in tree.nodes.iter().skip(1) {
            if let NodeKind::Declaration { value_span, .. } = node.kind {
                let text = &source[value_span.start as usize..value_span.end as usize];
                jobs.push((value_span.start as usize, text));
            } else if let Some(at_rule) = node.at_rule()
                && at_rule.name.eq_ignore_ascii_case("import")
            {
                let text =
                    &source[at_rule.params_span.start as usize..at_rule.params_span.end as usize];
                jobs.push((at_rule.params_span.start as usize, text));
            }
        }

        for (node_abs, value) in jobs {
            if !value.contains(')') {
                continue;
            }
            let comments = comment_spans(value, reading);
            let escapes = find_escape_spans(value, reading);
            let search_string = build_search_string(value, reading, &escapes, &comments);
            let spans = find_function_argument_spans(&search_string);
            for (_, end, _name) in spans {
                if char_at(&search_string, end) != Some(')') {
                    continue;
                }
                let index = end + 1;
                let Some(next_char) = char_at(value, index) else {
                    continue;
                };
                let problem_index = node_abs + index;
                match self.primary {
                    PrimaryOption::Always => {
                        // Already separated by a CSS space or break, or followed by a
                        // token that never takes a space after `)`.
                        if next_char == ' '
                            || next_char == '\n'
                            || value[index..].starts_with("\r\n")
                            || matches!(next_char, ')' | ',' | '}' | ':' | '/')
                        {
                            continue;
                        }
                        let fix = Fix::single(span(problem_index, problem_index), " ");
                        ctx.report_with_fix(
                            Self::NAME,
                            point(problem_index),
                            "Expected whitespace after \")\"",
                            fix,
                        );
                    }
                    PrimaryOption::Never => {
                        if !is_whitespace_js_class(next_char) {
                            continue;
                        }
                        let tail = &search_string[index.min(search_string.len())..];
                        if spells_own_arithmetic {
                            if starts_spaced_sign(tail, false) {
                                continue;
                            }
                        } else if starts_spaced_sign(tail, true) {
                            continue;
                        }
                        // Delete the whole tokenizer-whitespace run Stylelint's
                        // isWhitespace recognizes (space, tab, line breaks, form feed;
                        // not a no-break space or vertical tab).
                        let mut ws_end = index + next_char.len_utf8();
                        while let Some(ch) = char_at(value, ws_end) {
                            if is_whitespace_js_class(ch) {
                                ws_end += ch.len_utf8();
                            } else {
                                break;
                            }
                        }
                        let fix = Fix::delete(span(node_abs + index, node_abs + ws_end));
                        ctx.report_with_fix(
                            Self::NAME,
                            point(problem_index),
                            "Unexpected whitespace after \")\"",
                            fix,
                        );
                    }
                }
            }
        }
    }
}

crate::impl_rule_runner!(StylisticFunctionWhitespaceAfter, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::tester::{FailCase, Tester, reject_messages, reject_start};

    const CSS_RULE_NAME: &str = "@stylistic/function-whitespace-after";
    const SCSS_RULE_NAME: &str = "@stylistic/scss/function-whitespace-after";
    const LESS_RULE_NAME: &str = "@stylistic/less/function-whitespace-after";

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
    fn stylelint_always() {
        let pass: &[&str] = &[
            "a::before { content: \"var(--hoot)color(blue)\"; }",
            "a::before { background: url('var(--hoot)color(blue)'); }",
            "a::before { content: attr(data-foo); }",
            "a { transform: translate(1, 1); }",
            "a { transform: translate(1, 1) }",
            "a { transform: translate(1, 1)}",
            "a { transform: translate(1, 1) scale(3); }",
            "a { color: color(rgb(0,0,0) lightness(50%)) };",
            "a { background-image: linear-gradient(#f3c, #4ec), linear-gradient(#f3c, #4ec); }",
            "a { border-color: color(rgb(0,0,0) lightness(50%)) red pink orange; }",
            "a { transform: translate(1, 1)  scale(3); }",
            "a { transform: translate(1, 1)\nscale(3); }",
            "a { transform: translate(1, 1)\r\nscale(3); }",
            "a { color: color(rgb(0,0,0)  lightness(50%)) };",
            "a { color: color(rgb(0,0,0)\nlightness(50%)) };",
            "a { color: color(rgb(0,0,0)\r\nlightness(50%)) };",
            "@import url(example.css) screen;",
            "$list: (value, value2);$thingTwo: 0px",
            ".foo { $(x): calc(1px + 0px); }",
            ".foo { border-$(x)-left: 10px; }",
            ".foo { font: calc(16px + .2vw)/1 }",
            "a { width: calc((100% - 20px) - 1rem); }",
            "a { width: calc((100% - 20px)-1rem); }",
            "a { b: calc((1px)+(2px)); }",
            "a { b: 50%(1)red; }",
            "a { b: 2日e(1)red; }",
            "a { b: 2\\65 f(1)red; }",
        ];
        let fail: &[FailCase] = &[
            reject_start(
                "a { transform: translate(1, 1)scale(3); }",
                "a { transform: translate(1, 1) scale(3); }",
                "Expected whitespace after \")\"",
                (1, 31),
            ),
            reject_start(
                "a { color: color(rgb(0,0,0)lightness(50%)) };",
                "a { color: color(rgb(0,0,0) lightness(50%)) };",
                "Expected whitespace after \")\"",
                (1, 28),
            ),
            reject_start(
                "@import url(example.css)screen;",
                "@import url(example.css) screen;",
                "Expected whitespace after \")\"",
                (1, 25),
            ),
            reject_warnings_start(
                "a { transform: translateX(1)translateY(1)scale(3); }",
                "a { transform: translateX(1) translateY(1) scale(3); }",
                vec![
                    ("Expected whitespace after \")\"".to_owned(), 1, 29),
                    ("Expected whitespace after \")\"".to_owned(), 1, 42),
                ],
            ),
            reject_start(
                "@import url(example.css)scree/**/n;",
                "@import url(example.css) scree/**/n;",
                "Expected whitespace after \")\"",
                (1, 25),
            ),
            reject_start(
                "a { transform: translate(1/**/, 1)scale(3); }",
                "a { transform: translate(1/**/, 1) scale(3); }",
                "Expected whitespace after \")\"",
                (1, 35),
            ),
            reject_start(
                "a { b: myurl(//a)red; }",
                "a { b: myurl(//a) red; }",
                "Expected whitespace after \")\"",
                (1, 18),
            ),
            reject_start(
                "@import myurl(//a)red;",
                "@import myurl(//a) red;",
                "Expected whitespace after \")\"",
                (1, 19),
            ),
            reject_start(
                "a { b: url(http://x/y.png)red; }",
                "a { b: url(http://x/y.png) red; }",
                "Expected whitespace after \")\"",
                (1, 27),
            ),
            reject_start(
                "a { transform: translate(1px)rotate(2deg); }",
                "a { transform: translate(1px) rotate(2deg); }",
                "Expected whitespace after \")\"",
                (1, 30),
            ),
            reject_start(
                "a { b: f(1)(2); }",
                "a { b: f(1) (2); }",
                "Expected whitespace after \")\"",
                (1, 12),
            ),
            reject_start(
                "a { b: url(a\\)b)red; }",
                "a { b: url(a\\)b) red; }",
                "Expected whitespace after \")\"",
                (1, 17),
            ),
            reject_start(
                "a { b: atan2(1,2)red; }",
                "a { b: atan2(1,2) red; }",
                "Expected whitespace after \")\"",
                (1, 18),
            ),
            reject_start(
                "a { b: a_(1)red; }",
                "a { b: a_(1) red; }",
                "Expected whitespace after \")\"",
                (1, 13),
            ),
            reject_start(
                "@import col-6(a)screen;",
                "@import col-6(a) screen;",
                "Expected whitespace after \")\"",
                (1, 17),
            ),
            reject_start(
                "a { b: 日本(1)red; }",
                "a { b: 日本(1) red; }",
                "Expected whitespace after \")\"",
                (1, 13),
            ),
            reject_start(
                "a { b: foo-(1)red; }",
                "a { b: foo-(1) red; }",
                "Expected whitespace after \")\"",
                (1, 15),
            ),
            reject_start(
                "a { b: --1(2)red; }",
                "a { b: --1(2) red; }",
                "Expected whitespace after \")\"",
                (1, 14),
            ),
            reject_start(
                "a { b: fo\\6f(1)red; }",
                "a { b: fo\\6f(1) red; }",
                "Expected whitespace after \")\"",
                (1, 16),
            ),
            reject_start(
                "a { b: e(foo-(1)red); }",
                "a { b: e(foo-(1) red); }",
                "Expected whitespace after \")\"",
                (1, 17),
            ),
            reject_start(
                "@import 日本(a)screen;",
                "@import 日本(a) screen;",
                "Expected whitespace after \")\"",
                (1, 14),
            ),
            reject_start(
                "a { b: url(x'y) c(d)e; }",
                "a { b: url(x'y) c(d) e; }",
                "Expected whitespace after \")\"",
                (1, 21),
            ),
        ];
        Tester::new(CSS_RULE_NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_never() {
        let pass: &[&str] = &[
            "a::before { content: \"var(--hoot) color(blue)\"; }",
            "a::before { background: url('var(--hoot) color(blue)'); }",
            "a::before { content: attr(data-foo); }",
            "a { transform: translate(1, 1); }",
            "a { transform: translate(1, 1) }",
            "a { transform: translate(1, 1)}",
            "a { transform: translate(1, 1)scale(3); }",
            "a { color: color(rgb(0,0,0)lightness(50%)) };",
            ".foo { font: calc(16px + .2vw)/1 }",
            "a { b: url(x)-1px; }",
            "a { width: calc((100% - 20px) - 1rem); }",
            "a { b: clamp(1px, (2px + 3px) - 1px, 4px); }",
            "a { b: calc(var(--x) + 1px); }",
            "a { b: calc(var(--x) - 1px); }",
            "a { b: clamp(1px, attr(data-x) + 2px, 3px); }",
            "a { b: calc(var(--x)\n+ 1px); }",
            "a { b: calc(var(--x)\u{c}+ 1px); }",
            "a { b: calc(min(1px, 2px) /**/+ 1px); }",
            "a { b: calc(min(1px, 2px) +(3px)); }",
            "a { b: calc(min(1px, 2px) +min(3px, 4px)); }",
            "a { b: calc(min(1px, 2px) -/**/ 1px); }",
            "a { b: calc(env(safe-area-inset-top, max(1px, 2px)) + 3px); }",
            "a { b: translate(1px) + 2px; }",
        ];
        let fail: &[FailCase] = &[
            reject_start(
                "a { transform: translate(1, 1) scale(3); }",
                "a { transform: translate(1, 1)scale(3); }",
                "Unexpected whitespace after \")\"",
                (1, 31),
            ),
            reject_start(
                "a { transform: translate(1, 1)  scale(3); }",
                "a { transform: translate(1, 1)scale(3); }",
                "Unexpected whitespace after \")\"",
                (1, 31),
            ),
            reject_start(
                "a { transform: translate(1, 1)\nscale(3); }",
                "a { transform: translate(1, 1)scale(3); }",
                "Unexpected whitespace after \")\"",
                (1, 31),
            ),
            reject_start(
                "a { transform: translate(1, 1)\r\nscale(3); }",
                "a { transform: translate(1, 1)scale(3); }",
                "Unexpected whitespace after \")\"",
                (1, 31),
            ),
            reject_start(
                "a { color: color(rgb(0,0,0) lightness(50%)) };",
                "a { color: color(rgb(0,0,0)lightness(50%)) };",
                "Unexpected whitespace after \")\"",
                (1, 28),
            ),
            reject_start(
                "a { color: color(rgb(0,0,0)  lightness(50%)) };",
                "a { color: color(rgb(0,0,0)lightness(50%)) };",
                "Unexpected whitespace after \")\"",
                (1, 28),
            ),
            reject_start(
                "a { color: color(rgb(0,0,0)\nlightness(50%)) };",
                "a { color: color(rgb(0,0,0)lightness(50%)) };",
                "Unexpected whitespace after \")\"",
                (1, 28),
            ),
            reject_warnings_start(
                "a { transform: translateX(1) translateY(1) scale(3); }",
                "a { transform: translateX(1)translateY(1)scale(3); }",
                vec![
                    ("Unexpected whitespace after \")\"".to_owned(), 1, 29),
                    ("Unexpected whitespace after \")\"".to_owned(), 1, 43),
                ],
            ),
            reject_warnings_start(
                "a { transform: /**/ translateX(1) /**/ translateY(1) /**/ scale(3); }",
                "a { transform: /**/ translateX(1)/**/ translateY(1)/**/ scale(3); }",
                vec![
                    ("Unexpected whitespace after \")\"".to_owned(), 1, 34),
                    ("Unexpected whitespace after \")\"".to_owned(), 1, 53),
                ],
            ),
            reject_start(
                "@import url(example.css) screen;",
                "@import url(example.css)screen;",
                "Unexpected whitespace after \")\"",
                (1, 25),
            ),
            reject_start(
                "@import url(example.css) /**/ screen;",
                "@import url(example.css)/**/ screen;",
                "Unexpected whitespace after \")\"",
                (1, 25),
            ),
            reject_start(
                "a { b: myurl(//a) red; }",
                "a { b: myurl(//a)red; }",
                "Unexpected whitespace after \")\"",
                (1, 18),
            ),
            reject_start(
                "a { b: url(a\\)b) red; }",
                "a { b: url(a\\)b)red; }",
                "Unexpected whitespace after \")\"",
                (1, 17),
            ),
            reject_start(
                "a { b: foo-(1) red; }",
                "a { b: foo-(1)red; }",
                "Unexpected whitespace after \")\"",
                (1, 15),
            ),
            reject_start(
                "a { b: 日本(1) red; }",
                "a { b: 日本(1)red; }",
                "Unexpected whitespace after \")\"",
                (1, 13),
            ),
            reject_start(
                "a { b: calc(var(--x) * 2); }",
                "a { b: calc(var(--x)* 2); }",
                "Unexpected whitespace after \")\"",
                (1, 21),
            ),
            reject_start(
                "a { b: url(x) -1px; }",
                "a { b: url(x)-1px; }",
                "Unexpected whitespace after \")\"",
                (1, 14),
            ),
            reject_start(
                "a { b: url(x) -.5px; }",
                "a { b: url(x)-.5px; }",
                "Unexpected whitespace after \")\"",
                (1, 14),
            ),
            reject_start(
                "a { b: c(d) \"x\" - e; }",
                "a { b: c(d)\"x\" - e; }",
                "Unexpected whitespace after \")\"",
                (1, 12),
            ),
        ];
        Tester::new(CSS_RULE_NAME, json!(["never"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_scss_always_comments_standing_between_values_call_behind_them() {
        let pass: &[&str] = &[
            "h1 { max-height: #{($line-height) * ($lines-to-show)}em; }",
            "h1 { width: (1 + 2)px; }",
            "h1 { max-height: ((1) * (2))em; }",
            "a { b: translate((1 + 2)px); }",
            "a { b: #{$name}(1)px; }",
            "h1 { width: -(1 + 2)px; }",
            "h1 { width: 2-(1)px; }",
            "a {\n\tb: 1px // c(1)x\n\t2px;\n}",
        ];
        let fail: &[FailCase] = &[reject_start(
            "a { padding:\n  10px\n  /* comment one*/\n  /* comment two*/\n  var(--boo)orange}",
            "a { padding:\n  10px\n  /* comment one*/\n  /* comment two*/\n  var(--boo) orange}",
            "Expected whitespace after \")\"",
            (5, 13),
        )];
        Tester::new(SCSS_RULE_NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn stylelint_scss_always_the_fix_reaches_value_this_syntax_prints() {
        let pass: &[&str] = &[];
        let fail: &[FailCase] = &[
            reject_start(
                "a { padding:\n  10px\n  // comment one\n  // comment two\n  var(--boo)orange}",
                "a { padding:\n  10px\n  // comment one\n  // comment two\n  var(--boo) orange}",
                "Expected whitespace after \")\"",
                (5, 13),
            ),
            reject_start(
                "a {\n\tb: url(http://x/y.png)red // c\n\t;\n}",
                "a {\n\tb: url(http://x/y.png) red // c\n\t;\n}",
                "Expected whitespace after \")\"",
                (2, 24),
            ),
        ];
        Tester::new(SCSS_RULE_NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn stylelint_scss_never_a_call_spaced_from_group_behind_own() {
        let pass: &[&str] = &[
            "a { b: foo($a) - 2px; }",
            "a { b: foo($a) //c\n - 2px; }",
            "a { b: foo($a) -2px; }",
            "a { b: foo($a) -.5px; }",
            "a { b: foo($a) +2px; }",
            "a { b: foo($a) /* c */ -2px; }",
            "a { b: foo($a) //c\n-2px; }",
            "@import url(example.css) -1px;",
            "h1 { width: (1 + 2) px; }",
            "h1 { max-height: ((1) * (2)) em; }",
            "h1 { width: -(1 + 2) px; }",
        ];
        let fail: &[FailCase] = &[
            reject_start(
                "a { b: translate(1px) (1 + 2)px; }",
                "a { b: translate(1px)(1 + 2)px; }",
                "Unexpected whitespace after \")\"",
                (1, 22),
            ),
            reject_start(
                "a { b: foo($a) * 2px; }",
                "a { b: foo($a)* 2px; }",
                "Unexpected whitespace after \")\"",
                (1, 15),
            ),
        ];
        Tester::new(SCSS_RULE_NAME, json!(["never"]), pass, fail)
            .with_fix(true)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn stylelint_scss_never_a_page_holding_block_each_syntax_each() {
        let pass: &[&str] = &[];
        let fail: &[FailCase] = &[reject_start(
            "<style>a { b: url(x) -1px; }</style>\n<style lang=\"scss\">a { b: foo($a) -2px; }</style>",
            "<style>a { b: url(x)-1px; }</style>\n<style lang=\"scss\">a { b: foo($a) -2px; }</style>",
            "Unexpected whitespace after \")\"",
            (1, 21),
        )];
        Tester::new(SCSS_RULE_NAME, json!(["never"]), pass, fail)
            .with_fix(true)
            .with_custom_syntax("postcss-html")
            .test();
    }

    #[test]
    fn stylelint_less_always() {
        let pass: &[&str] = &[
            "a {\n\tb: 1px // c(1)x\n\t2px;\n}",
            "h1 { width: (@a * 2)px; }",
            "h1 { max-height: ((@line-height) * (@lines-to-show))em; }",
            "a { b: translate((@a * 2)px); }",
            "@import (reference)\"foo.less\";",
            "h1 { width: -(@a * 2)px; }",
            "h1 { width: 2-(@a)px; }",
        ];
        let fail: &[FailCase] = &[
            reject_start(
                "a { padding:\n  10px\n  // comment one\n  // comment two\n  var(--boo)orange}",
                "a { padding:\n  10px\n  // comment one\n  // comment two\n  var(--boo) orange}",
                "Expected whitespace after \")\"",
                (5, 13),
            ),
            reject_start(
                "a { b: url(http://x/y.png)red; }",
                "a { b: url(http://x/y.png) red; }",
                "Expected whitespace after \")\"",
                (1, 27),
            ),
            reject_start(
                "a { b: %(\"%dpx\", @a)red; }",
                "a { b: %(\"%dpx\", @a) red; }",
                "Expected whitespace after \")\"",
                (1, 21),
            ),
            reject_start(
                "a { b: e(%(\"%dpx\", @a)red); }",
                "a { b: e(%(\"%dpx\", @a) red); }",
                "Expected whitespace after \")\"",
                (1, 23),
            ),
        ];
        Tester::new(LESS_RULE_NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .with_custom_syntax("postcss-less")
            .test();
    }

    #[test]
    fn stylelint_less_never() {
        let pass: &[&str] = &[
            "a { b: foo(@a) + 2px; }",
            "a { b: foo(@a) -2px; }",
            "a { b: foo(@a) -.5px; }",
            "a { b: foo(@a) +2px; }",
            "a { b: foo(@a) /* c */ -2px; }",
            "a { b: foo(@a) //c\n-2px; }",
            "@import url(example.css) -1px;",
            "h1 { width: (@a * 2) px; }",
            "h1 { max-height: ((@line-height) * (@lines-to-show)) em; }",
            "@import (reference) \"foo.less\";",
            "h1 { width: -(@a * 2) px; }",
        ];
        let fail: &[FailCase] = &[
            reject_start(
                "a { b: translate(1px) (@a * 2)px; }",
                "a { b: translate(1px)(@a * 2)px; }",
                "Unexpected whitespace after \")\"",
                (1, 22),
            ),
            reject_start(
                "a { b: foo(@a) * 2px; }",
                "a { b: foo(@a)* 2px; }",
                "Unexpected whitespace after \")\"",
                (1, 15),
            ),
        ];
        Tester::new(LESS_RULE_NAME, json!(["never"]), pass, fail)
            .with_fix(true)
            .with_custom_syntax("postcss-less")
            .test();
    }
}
