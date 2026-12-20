//! Requires or disallows whitespace inside attribute selector brackets
//! (`@stylistic/selector-attribute-brackets-space-inside`).
//!
//! Ported from stylelint-stylistic. Scans standard selectors for attribute blocks and
//! reports at the character after `[` or before `]`; fixes replace the adjacent CSS
//! whitespace run. Escaped and quoted brackets are ignored, and attributes whose
//! postcss-selector-parser print differs from the source are skipped.
//!
//! Also contains the selector scanning helpers shared by the stylistic attribute and
//! pseudo-parenthesis rules.

use oxc_css_parser::Syntax;
use serde_json::Value;

use super::common::{report_charset_warning, span, tree};
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Require a single space or disallow whitespace inside attribute selector brackets.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/selector-attribute-brackets-space-inside/README.md>
    ///
    /// ### What it does
    ///
    /// With `"always"`, requires a literal space after `[` and before `]`; two or more
    /// spaces also satisfy the check. With `"never"`, forbids whitespace after `[` and
    /// before `]`. Fixes replace the whole adjacent CSS whitespace run with one space or
    /// with nothing.
    ///
    /// ### Why is this bad?
    ///
    /// Mixing `[target=_blank]` and `[ target=_blank ]` makes attribute selectors
    /// inconsistent across a stylesheet.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for `"always"`:
    ///
    /// ```css
    /// [target=_blank] {}
    /// [ target] {}
    /// [target ] {}
    /// ```
    ///
    /// Examples of **correct** code for `"always"`:
    ///
    /// ```css
    /// [ target=_blank ] {}
    /// ```
    ///
    /// Examples of **incorrect** code for `"never"`:
    ///
    /// ```css
    /// [ target ] {}
    /// ```
    ///
    /// Examples of **correct** code for `"never"`:
    ///
    /// ```css
    /// [target=_blank] {}
    /// ```
    "@stylistic/selector-attribute-brackets-space-inside", style, fix = fix;
    #[derive(Debug, Clone, Copy)]
    pub struct StylisticSelectorAttributeBracketsSpaceInside {
        /// `true` for `"always"`, `false` for `"never"`.
        always: bool,
    }
}

impl CssRule for StylisticSelectorAttributeBracketsSpaceInside {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let always = match primary?.as_str()? {
            "always" => true,
            "never" => false,
            _ => return None,
        };
        Some(Self { always })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        // The plugin emits this hint before any rule's own warnings on plain CSS.
        report_charset_warning(ctx, Self::NAME);
        let tree = tree(ctx);
        let syntax = ctx.syntax;
        let written = if self.always { " " } else { "" };
        for node in tree.nodes.iter().skip(1) {
            let Some((_, selector_span)) = node.rule_selector() else {
                continue;
            };
            let raw = ctx.slice(selector_span);
            let trimmed = raw.trim();
            if trimmed.is_empty() || !is_standard_rule_selector(syntax, trimmed) {
                continue;
            }
            let leading = raw.len() - raw.trim_start().len();
            let base = selector_span.start as usize + leading;
            let selector = trimmed;
            if !selector.contains('[') {
                continue;
            }
            for range in scan_attribute_ranges(selector, syntax) {
                let (attr_start, attr_end) = (range.start, range.end);
                let attribute = &selector[attr_start..attr_end];
                // The selector parser reorders attributes holding two escaped tabs; upstream
                // skips any attribute whose printed form no longer spells the source.
                if has_reordered_escaped_tab(attribute) {
                    continue;
                }
                // The search copy masks strings and escapes so only real brackets match; the
                // run copy reads whitespace runs with escaped whitespace still masked.
                let (search_string, run_string) = selector_search_copy(attribute);
                let search_bytes = search_string.as_bytes();
                let attr_bytes = attribute.as_bytes();

                for (index, byte) in search_bytes.iter().enumerate() {
                    if *byte != b'[' {
                        continue;
                    }
                    // Parity: only a literal space counts as present; tabs and newlines do not.
                    let next_char_is_space = attr_bytes.get(index + 1) == Some(&b' ');
                    let open_rel = attr_start + index + 1;
                    let open_abs = base + open_rel;
                    let run_len = run_behind_len(&run_string, index);
                    let fix = Some(Fix::single(
                        span(base + open_rel, base + open_rel + run_len),
                        written,
                    ));

                    if next_char_is_space && !self.always {
                        ctx.report_with_fix(
                            Self::NAME,
                            span(open_abs, open_abs),
                            "Unexpected whitespace after \"[\"",
                            fix,
                        );
                    } else if !next_char_is_space && self.always {
                        ctx.report_with_fix(
                            Self::NAME,
                            span(open_abs, open_abs),
                            "Expected single space after \"[\"",
                            fix,
                        );
                    }
                }

                for (index, byte) in search_bytes.iter().enumerate() {
                    if *byte != b']' {
                        continue;
                    }
                    let prev_char_is_space =
                        index > 0 && run_string.as_bytes().get(index - 1) == Some(&b' ');
                    let close_rel = attr_start + index;
                    let close_abs = base + close_rel;
                    let warning_index = close_abs.saturating_sub(1);
                    let run_len = run_in_front_len(&run_string, index);
                    let edit_start = close_rel.saturating_sub(run_len);
                    let edit_end = close_rel;
                    // A fix behind an odd backslash run is withheld when it would change the
                    // character that backslash escapes (for example before a line break).
                    let keeps_escape =
                        edit_keeps_escaped_character(selector, edit_start, edit_end, written);
                    let fix = keeps_escape
                        .then(|| Fix::single(span(base + edit_start, base + edit_end), written));

                    if prev_char_is_space && !self.always {
                        ctx.report_with_fix(
                            Self::NAME,
                            span(warning_index, warning_index),
                            "Unexpected whitespace before \"]\"",
                            fix,
                        );
                    } else if !prev_char_is_space && self.always {
                        ctx.report_with_fix(
                            Self::NAME,
                            span(warning_index, warning_index),
                            "Expected single space before \"]\"",
                            fix,
                        );
                    }
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Shared selector helpers for the stylistic attribute/pseudo parenthesis rules.
// ---------------------------------------------------------------------------

/// Byte range of an attribute selector, from `[` through `]`.
#[derive(Debug, Clone, Copy)]
pub(super) struct SpanRange {
    /// Index of `[`.
    pub start: usize,
    /// Index just past `]`.
    pub end: usize,
}

/// Tokenizer whitespace: space, tab, line feed, carriage return or form feed.
pub(super) fn is_css_whitespace_byte(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | b'\r' | 0x0c)
}

/// Length of the leading run of CSS whitespace in `text`.
pub(super) fn leading_css_whitespace_len(text: &str) -> usize {
    text.bytes()
        .take_while(|byte| is_css_whitespace_byte(*byte))
        .count()
}

/// Length of the trailing run of CSS whitespace in `text`.
pub(super) fn trailing_css_whitespace_len(text: &str) -> usize {
    text.bytes()
        .rev()
        .take_while(|byte| is_css_whitespace_byte(*byte))
        .count()
}

/// `runBehind`: length of the whitespace run immediately after `index`.
pub(super) fn run_behind_len(text: &str, index: usize) -> usize {
    let start = index.saturating_add(1);
    text.get(start..).map_or(0, leading_css_whitespace_len)
}

/// `runInFront`: length of the whitespace run immediately before `index`.
pub(super) fn run_in_front_len(text: &str, index: usize) -> usize {
    text.get(..index).map_or(0, trailing_css_whitespace_len)
}

/// Advances past a CSS escape starting at the backslash at `index`.
pub(super) fn css_escape_end(text: &str, index: usize) -> usize {
    let bytes = text.as_bytes();
    let Some(&b'\\') = bytes.get(index) else {
        return index.saturating_add(1).min(text.len());
    };
    let next_index = index + 1;
    let Some(&next) = bytes.get(next_index) else {
        return next_index;
    };
    if matches!(next, b'\n' | b'\r' | 0x0c) {
        return next_index;
    }
    let mut cursor = next_index;
    let mut digits = 0;
    while cursor < bytes.len() && digits < 6 && bytes[cursor].is_ascii_hexdigit() {
        cursor += 1;
        digits += 1;
    }
    if digits > 0 {
        if cursor < bytes.len() {
            if bytes[cursor] == b'\r' && bytes.get(cursor + 1) == Some(&b'\n') {
                cursor += 2;
            } else if is_css_whitespace_byte(bytes[cursor]) {
                cursor += 1;
            }
        }
        return cursor;
    }
    let character = text[next_index..].chars().next();
    character.map_or(bytes.len(), |ch| next_index + ch.len_utf8())
}

/// Skips a block comment opening at `index`, or advances one byte when there is none.
pub(super) fn skip_block_comment(text: &str, index: usize) -> usize {
    let bytes = text.as_bytes();
    if bytes.get(index) != Some(&b'/') || bytes.get(index + 1) != Some(&b'*') {
        return index.saturating_add(1).min(bytes.len());
    }
    let start = index + 2;
    match text.get(start..).and_then(|rest| rest.find("*/")) {
        Some(offset) => start + offset + 2,
        None => bytes.len(),
    }
}

/// Skips a `//` comment to the next break (line feed, carriage return or form feed).
pub(super) fn skip_line_comment(text: &str, index: usize) -> usize {
    let bytes = text.as_bytes();
    let mut cursor = index.saturating_add(2).min(bytes.len());
    while cursor < bytes.len() {
        if matches!(bytes[cursor], b'\n' | b'\r' | 0x0c) {
            return cursor;
        }
        cursor += 1;
    }
    bytes.len()
}

/// Returns the index just past a quoted string opening at `index`.
pub(super) fn skip_string_end(text: &str, index: usize) -> usize {
    let bytes = text.as_bytes();
    let Some(&quote) = bytes.get(index) else {
        return index;
    };
    let mut cursor = index + 1;
    while cursor < bytes.len() {
        let byte = bytes[cursor];
        if byte == b'\\' {
            cursor = css_escape_end(text, cursor);
            continue;
        }
        cursor += 1;
        if byte == quote {
            return cursor;
        }
    }
    bytes.len()
}

/// Whether `//` starts a comment in the preprocessor syntax.
pub(super) fn is_line_comment_syntax(syntax: Syntax) -> bool {
    matches!(syntax, Syntax::Scss | Syntax::Sass)
}

/// Splits a selector into its attribute blocks `[...]`, skipping strings, comments and escapes.
pub(super) fn scan_attribute_ranges(selector: &str, syntax: Syntax) -> Vec<SpanRange> {
    let bytes = selector.as_bytes();
    let mut ranges = Vec::new();
    let mut cursor = 0usize;
    while cursor < bytes.len() {
        match bytes[cursor] {
            b'\\' => cursor = css_escape_end(selector, cursor),
            b'/' if bytes.get(cursor + 1) == Some(&b'*') => {
                cursor = skip_block_comment(selector, cursor);
            }
            b'/' if bytes.get(cursor + 1) == Some(&b'/') && is_line_comment_syntax(syntax) => {
                cursor = skip_line_comment(selector, cursor);
            }
            b'"' | b'\'' => cursor = skip_string_end(selector, cursor),
            b'[' => {
                let start = cursor;
                cursor += 1;
                let mut depth = 1usize;
                while cursor < bytes.len() && depth > 0 {
                    match bytes[cursor] {
                        b'\\' => cursor = css_escape_end(selector, cursor),
                        b'/' if bytes.get(cursor + 1) == Some(&b'*') => {
                            cursor = skip_block_comment(selector, cursor);
                        }
                        b'/' if bytes.get(cursor + 1) == Some(&b'/')
                            && is_line_comment_syntax(syntax) =>
                        {
                            cursor = skip_line_comment(selector, cursor);
                        }
                        b'"' | b'\'' => cursor = skip_string_end(selector, cursor),
                        b'[' => {
                            depth += 1;
                            cursor += 1;
                        }
                        b']' => {
                            depth -= 1;
                            cursor += 1;
                        }
                        _ => cursor += 1,
                    }
                }
                if depth == 0 {
                    ranges.push(SpanRange { start, end: cursor });
                }
            }
            _ => cursor += 1,
        }
    }
    ranges
}

/// The postcss-selector-parser reorder quirk: an attribute carrying two escaped tabs
/// is printed back in another order and is passed over by the rules.
pub(super) fn has_reordered_escaped_tab(attribute: &str) -> bool {
    let bytes = attribute.as_bytes();
    let mut count = 0usize;
    let mut cursor = 0usize;
    while cursor + 1 < bytes.len() {
        if bytes[cursor] == b'\\' && bytes[cursor + 1] == b'\t' {
            count += 1;
            if count >= 2 {
                return true;
            }
            cursor += 2;
        } else {
            cursor += 1;
        }
    }
    false
}

/// A copy of the text safe for delimiter scanning and a copy for reading whitespace runs.
///
/// Mirrors `selectorSearchCopy`: strings are masked with `?`, code escapes with `x`,
/// and the run copy keeps whitespace closing hexadecimal escapes.
pub(super) fn selector_search_copy(selector: &str) -> (String, String) {
    let bytes = selector.as_bytes();
    if !selector.contains('"') && !selector.contains('\'') && !selector.contains('\\') {
        return (selector.to_owned(), selector.to_owned());
    }
    let mut masked = bytes.to_vec();
    let mut escapes: Vec<(usize, usize)> = Vec::new();
    let mut cursor = 0usize;
    while cursor < bytes.len() {
        match bytes[cursor] {
            b'\\' => {
                let next = cursor + 1;
                if bytes.get(next) == Some(&b'/') && bytes.get(next + 1) == Some(&b'*') {
                    cursor += 1;
                    continue;
                }
                let end = css_escape_end(selector, cursor);
                let next_byte = bytes.get(next).copied();
                if next_byte.is_some_and(|b| !matches!(b, b'\n' | b'\r' | 0x0c)) && end > next {
                    escapes.push((cursor, end));
                    cursor = end;
                } else {
                    cursor += 1;
                }
            }
            b'/' if bytes.get(cursor + 1) == Some(&b'*') => {
                cursor = skip_block_comment(selector, cursor);
            }
            b'"' | b'\'' => {
                let end = skip_string_end(selector, cursor);
                let capped = end.min(masked.len());
                for byte in &mut masked[cursor..capped] {
                    *byte = b'?';
                }
                cursor = end;
            }
            _ => cursor += 1,
        }
    }
    let masked = String::from_utf8(masked).unwrap_or_else(|_| selector.to_owned());
    let search_string = mask_escapes(&masked, &escapes, false);
    let run_string = mask_escapes(&masked, &escapes, true);
    (search_string, run_string)
}

/// Replaces escapes with `x` at the same byte length; whitespace closing a hexadecimal
/// escape stays in the run copy unless the terminator is a line break.
fn mask_escapes(text: &str, escapes: &[(usize, usize)], terminator_stays: bool) -> String {
    if escapes.is_empty() {
        return text.to_owned();
    }
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut cursor = 0usize;
    for &(start, end) in escapes {
        if start < cursor || end > bytes.len() || start > end {
            continue;
        }
        out.extend_from_slice(&bytes[cursor..start]);
        let span = &text[start..end];
        let terminator = if span.len() > 2 {
            trailing_css_whitespace_len(span)
        } else {
            0
        };
        let kept = if terminator > 0
            && (terminator_stays || span[span.len() - terminator..].contains('\n'))
        {
            terminator
        } else {
            0
        };
        out.extend(std::iter::repeat_n(b'x', span.len() - kept));
        if kept > 0 {
            out.extend_from_slice(&bytes[end - kept..end]);
        }
        cursor = end;
    }
    out.extend_from_slice(&bytes[cursor..]);
    String::from_utf8(out).unwrap_or_else(|_| text.to_owned())
}

/// Stylelint-stylistic's `editKeepsEscapedCharacter`: an edit behind an odd backslash
/// run is refused when it changes the character that backslash escapes.
pub(super) fn edit_keeps_escaped_character(
    text: &str,
    start: usize,
    end: usize,
    written: &str,
) -> bool {
    let code = text.get(..start).unwrap_or("");
    let backslashes = code.bytes().rev().take_while(|byte| *byte == b'\\').count();
    if backslashes % 2 == 0 {
        return true;
    }
    let source = text.get(start..).and_then(|rest| rest.chars().next());
    let replacement = written
        .chars()
        .next()
        .or_else(|| text.get(end..).and_then(|rest| rest.chars().next()));
    source == replacement
}

/// Blank comments and quoted strings, preserving byte length.
pub(super) fn blank_comments_and_quotes(syntax: Syntax, text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = bytes.to_vec();
    let mut cursor = 0usize;
    while cursor < bytes.len() {
        match bytes[cursor] {
            b'\\' => {
                cursor = css_escape_end(text, cursor);
            }
            b'"' | b'\'' => {
                let start = cursor;
                let end = skip_string_end(text, cursor);
                let capped = end.min(out.len());
                for byte in &mut out[start..capped] {
                    *byte = b' ';
                }
                out[start] = bytes[start];
                if end > start + 1 && end <= out.len() {
                    out[end - 1] = bytes[end - 1];
                }
                cursor = end;
            }
            b'/' if bytes.get(cursor + 1) == Some(&b'*') => {
                let end = skip_block_comment(text, cursor);
                let capped = end.min(out.len());
                for byte in &mut out[cursor..capped] {
                    *byte = b' ';
                }
                cursor = end;
            }
            b'/' if bytes.get(cursor + 1) == Some(&b'/')
                && matches!(syntax, Syntax::Scss | Syntax::Sass) =>
            {
                let end = skip_line_comment(text, cursor);
                let capped = end.min(out.len());
                for byte in &mut out[cursor..capped] {
                    *byte = b' ';
                }
                cursor = end;
            }
            _ => cursor += 1,
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| text.to_owned())
}

/// Rejects selectors that are not plain CSS: interpolation, ERB, remaining `//` comments,
/// Less mixin definitions, and Sass placeholders or nested-property selectors.
pub(super) fn is_standard_rule_selector(syntax: Syntax, selector: &str) -> bool {
    let code = blank_comments_and_quotes(syntax, selector);
    if crate::utils::has_interpolation(&code) {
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
    if matches!(syntax, Syntax::Scss | Syntax::Sass) {
        let trimmed = code.trim();
        if trimmed.starts_with('%') || trimmed.ends_with(':') {
            return false;
        }
    }
    true
}

crate::impl_rule_runner!(StylisticSelectorAttributeBracketsSpaceInside, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::tester::{ExpectedWarning, FailCase, Tester, reject_start};

    const NAME: &str = "@stylistic/selector-attribute-brackets-space-inside";
    const SCSS_NAME: &str = "@stylistic/scss/selector-attribute-brackets-space-inside";

    const EXPECTED_OPENING: &str = "Expected single space after \"[\"";
    const REJECTED_OPENING: &str = "Unexpected whitespace after \"[\"";
    const EXPECTED_CLOSING: &str = "Expected single space before \"]\"";
    const REJECTED_CLOSING: &str = "Unexpected whitespace before \"]\"";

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
    fn stylelint_always() {
        let pass = [
            "[ a=b\\] ] {}",
            ".foo { }",
            "[ target ] { }",
            "[  target  ] { }",
            "[ target=_blank ] { }",
            "[  target=_blank  ] { }",
            "[ target='_blank' ] { }",
            "[ target=\"_blank\" ] { }",
            "[ title~=flower ] { }",
            "[ title|=flower ] { }",
            "[ title^=flower ] { }",
            "[ title$=flower ] { }",
            "a[ href*=w3schools ] { }",
            "img[ alt~=person ][ src*=lorem ] { }",
            "[ target=_blank ]:hover { }",
            "[ target=_blank ]::before { }",
            "option[ data-hidden=true ] { }",
            "option[ dataHidden ] { }",
            "@media screen and (max-width: 480px) { img[ align=right ] {} }",
            "[ target=_blank ] .foo { }",
            "li[ aria-hidden=false ]:nth-child(1) { }",
            "li[ aria-hidden=false ]:nth-child( 1) { }",
            "li[ aria-hidden=false ]:nth-child(1 ) { }",
            "li[ aria-hidden=false ]:nth-child( 1 ) { }",
            "ul li[ aria-hidden=false ] + li[ aria-hidden=false ] a { }",
            "[ target ] { content: \"[\" }",
            "[ target ] { content: \"]\" }",
            "[ foo=bar i ] { }",
            ":root { --foo: 1px; }",
            "html { --foo: 1px; }",
            ":root { --custom-property-set: {} }",
            "html { --custom-property-set: {} }",
            "a[b=#{c}] { }",
        ];
        let fail = [
            reject_starts(
                "a:not( [t='y'] ) {}",
                Some("a:not( [ t='y' ] ) {}"),
                vec![(EXPECTED_OPENING, (1, 9)), (EXPECTED_CLOSING, (1, 13))],
            ),
            reject_starts(
                "[a\\[b=c] {}",
                Some("[ a\\[b=c ] {}"),
                vec![(EXPECTED_OPENING, (1, 2)), (EXPECTED_CLOSING, (1, 7))],
            ),
            reject_start(
                "[ a=\"b\\\\\"] {}",
                Some("[ a=\"b\\\\\" ] {}"),
                EXPECTED_CLOSING,
                (1, 9),
            ),
            reject_start(
                "[ a=b\\ ] {}",
                Some("[ a=b\\  ] {}"),
                EXPECTED_CLOSING,
                (1, 7),
            ),
            reject_start("[ a=b\\\n] {}", None, EXPECTED_CLOSING, (1, 7)),
            reject_starts(
                "[a=\\\t\\\tb], [c=d] {}",
                Some("[a=\\\t\\\tb], [ c=d ] {}"),
                vec![(EXPECTED_OPENING, (1, 13)), (EXPECTED_CLOSING, (1, 15))],
            ),
            reject_starts(
                "[a=b\\\t] {}",
                Some("[ a=b\\\t ] {}"),
                vec![(EXPECTED_OPENING, (1, 2)), (EXPECTED_CLOSING, (1, 6))],
            ),
            reject_starts(
                "[a=\\\tb] {}",
                Some("[ a=\\\tb ] {}"),
                vec![(EXPECTED_OPENING, (1, 2)), (EXPECTED_CLOSING, (1, 6))],
            ),
            reject_starts(
                "[a=b s] {}",
                Some("[ a=b s ] {}"),
                vec![(EXPECTED_OPENING, (1, 2)), (EXPECTED_CLOSING, (1, 6))],
            ),
            reject_starts(
                "[a=b\ns] {}",
                Some("[ a=b\ns ] {}"),
                vec![(EXPECTED_OPENING, (1, 2)), (EXPECTED_CLOSING, (2, 1))],
            ),
            reject_start(
                "[target ] { }",
                Some("[ target ] { }"),
                EXPECTED_OPENING,
                (1, 2),
            ),
            reject_start(
                "[ target] { }",
                Some("[ target ] { }"),
                EXPECTED_CLOSING,
                (1, 8),
            ),
            reject_start(
                "[target  ] { }",
                Some("[ target  ] { }"),
                EXPECTED_OPENING,
                (1, 2),
            ),
            reject_start(
                "[  target] { }",
                Some("[  target ] { }"),
                EXPECTED_CLOSING,
                (1, 9),
            ),
            reject_start(
                "[target=_blank ] { }",
                Some("[ target=_blank ] { }"),
                EXPECTED_OPENING,
                (1, 2),
            ),
            reject_start(
                "[ target=_blank] { }",
                Some("[ target=_blank ] { }"),
                EXPECTED_CLOSING,
                (1, 15),
            ),
            reject_start(
                "[target=_blank  ] { }",
                Some("[ target=_blank  ] { }"),
                EXPECTED_OPENING,
                (1, 2),
            ),
            reject_start(
                "[  target=_blank] { }",
                Some("[  target=_blank ] { }"),
                EXPECTED_CLOSING,
                (1, 16),
            ),
            reject_start(
                "[target='_blank' ] { }",
                Some("[ target='_blank' ] { }"),
                EXPECTED_OPENING,
                (1, 2),
            ),
            reject_start(
                "[ target='_blank'] { }",
                Some("[ target='_blank' ] { }"),
                EXPECTED_CLOSING,
                (1, 17),
            ),
            reject_start(
                "[target=\"_blank\" ] { }",
                Some("[ target=\"_blank\" ] { }"),
                EXPECTED_OPENING,
                (1, 2),
            ),
            reject_start(
                "[ target=\"_blank\"] { }",
                Some("[ target=\"_blank\" ] { }"),
                EXPECTED_CLOSING,
                (1, 17),
            ),
            reject_start(
                "a[href*=w3schools ] { }",
                Some("a[ href*=w3schools ] { }"),
                EXPECTED_OPENING,
                (1, 3),
            ),
            reject_start(
                "a[ href*=w3schools] { }",
                Some("a[ href*=w3schools ] { }"),
                EXPECTED_CLOSING,
                (1, 18),
            ),
            reject_start(
                "img[alt~=person ][ src*=lorem ] { }",
                Some("img[ alt~=person ][ src*=lorem ] { }"),
                EXPECTED_OPENING,
                (1, 5),
            ),
            reject_start(
                "img[ alt~=person][ src*=lorem ] { }",
                Some("img[ alt~=person ][ src*=lorem ] { }"),
                EXPECTED_CLOSING,
                (1, 16),
            ),
            reject_start(
                "img[ alt~=person ][src*=lorem ] { }",
                Some("img[ alt~=person ][ src*=lorem ] { }"),
                EXPECTED_OPENING,
                (1, 20),
            ),
            reject_start(
                "img[ alt~=person ][ src*=lorem] { }",
                Some("img[ alt~=person ][ src*=lorem ] { }"),
                EXPECTED_CLOSING,
                (1, 30),
            ),
            reject_start(
                "[target=_blank ]:hover { }",
                Some("[ target=_blank ]:hover { }"),
                EXPECTED_OPENING,
                (1, 2),
            ),
            reject_start(
                "[ target=_blank]:hover { }",
                Some("[ target=_blank ]:hover { }"),
                EXPECTED_CLOSING,
                (1, 15),
            ),
            reject_start(
                "[target=_blank ]::before { }",
                Some("[ target=_blank ]::before { }"),
                EXPECTED_OPENING,
                (1, 2),
            ),
            reject_start(
                "[ target=_blank]::before { }",
                Some("[ target=_blank ]::before { }"),
                EXPECTED_CLOSING,
                (1, 15),
            ),
            reject_start(
                "option[data-hidden=true ] { }",
                Some("option[ data-hidden=true ] { }"),
                EXPECTED_OPENING,
                (1, 8),
            ),
            reject_start(
                "option[ data-hidden=true] { }",
                Some("option[ data-hidden=true ] { }"),
                EXPECTED_CLOSING,
                (1, 24),
            ),
            reject_start(
                "option[dataHidden ] { }",
                Some("option[ dataHidden ] { }"),
                EXPECTED_OPENING,
                (1, 8),
            ),
            reject_start(
                "option[ dataHidden] { }",
                Some("option[ dataHidden ] { }"),
                EXPECTED_CLOSING,
                (1, 18),
            ),
            reject_start(
                "@media screen and (max-width: 480px) { img[align=right ] {} }",
                Some("@media screen and (max-width: 480px) { img[ align=right ] {} }"),
                EXPECTED_OPENING,
                (1, 44),
            ),
            reject_start(
                "@media screen and (max-width: 480px) { img[ align=right] {} }",
                Some("@media screen and (max-width: 480px) { img[ align=right ] {} }"),
                EXPECTED_CLOSING,
                (1, 55),
            ),
            reject_start(
                "[target=_blank ] .foo { }",
                Some("[ target=_blank ] .foo { }"),
                EXPECTED_OPENING,
                (1, 2),
            ),
            reject_start(
                "[ target=_blank] .foo { }",
                Some("[ target=_blank ] .foo { }"),
                EXPECTED_CLOSING,
                (1, 15),
            ),
            reject_start(
                "li[aria-hidden=false ]:nth-child(1) { }",
                Some("li[ aria-hidden=false ]:nth-child(1) { }"),
                EXPECTED_OPENING,
                (1, 4),
            ),
            reject_start(
                "li[ aria-hidden=false]:nth-child(1) { }",
                Some("li[ aria-hidden=false ]:nth-child(1) { }"),
                EXPECTED_CLOSING,
                (1, 21),
            ),
            reject_start(
                "li[aria-hidden=false ]:nth-child( 1 ) { }",
                Some("li[ aria-hidden=false ]:nth-child( 1 ) { }"),
                EXPECTED_OPENING,
                (1, 4),
            ),
            reject_start(
                "li[ aria-hidden=false]:nth-child( 1 ) { }",
                Some("li[ aria-hidden=false ]:nth-child( 1 ) { }"),
                EXPECTED_CLOSING,
                (1, 21),
            ),
            reject_start(
                "ul li[aria-hidden=false ] + li[ aria-hidden=false ] a { }",
                Some("ul li[ aria-hidden=false ] + li[ aria-hidden=false ] a { }"),
                EXPECTED_OPENING,
                (1, 7),
            ),
            reject_start(
                "ul li[ aria-hidden=false] + li[ aria-hidden=false ] a { }",
                Some("ul li[ aria-hidden=false ] + li[ aria-hidden=false ] a { }"),
                EXPECTED_CLOSING,
                (1, 24),
            ),
            reject_start(
                "ul li[ aria-hidden=false ] + li[aria-hidden=false ] a { }",
                Some("ul li[ aria-hidden=false ] + li[ aria-hidden=false ] a { }"),
                EXPECTED_OPENING,
                (1, 33),
            ),
            reject_start(
                "ul li[ aria-hidden=false ] + li[ aria-hidden=false] a { }",
                Some("ul li[ aria-hidden=false ] + li[ aria-hidden=false ] a { }"),
                EXPECTED_CLOSING,
                (1, 50),
            ),
            reject_start(
                "[target ] { content: \"[\" }",
                Some("[ target ] { content: \"[\" }"),
                EXPECTED_OPENING,
                (1, 2),
            ),
            reject_start(
                "[ target] { content: \"[\" }",
                Some("[ target ] { content: \"[\" }"),
                EXPECTED_CLOSING,
                (1, 8),
            ),
            reject_start(
                "[target ] { content: \"]\" }",
                Some("[ target ] { content: \"]\" }"),
                EXPECTED_OPENING,
                (1, 2),
            ),
            reject_start(
                "[ target] { content: \"]\" }",
                Some("[ target ] { content: \"]\" }"),
                EXPECTED_CLOSING,
                (1, 8),
            ),
            reject_start(
                "[ foo=bar i] { }",
                Some("[ foo=bar i ] { }"),
                EXPECTED_CLOSING,
                (1, 11),
            ),
            reject_start(
                "[foo=bar i ] { }",
                Some("[ foo=bar i ] { }"),
                EXPECTED_OPENING,
                (1, 2),
            ),
            reject_starts(
                "img[alt~=person][src*=lorem] { }",
                Some("img[ alt~=person ][ src*=lorem ] { }"),
                vec![
                    (EXPECTED_OPENING, (1, 5)),
                    (EXPECTED_CLOSING, (1, 15)),
                    (EXPECTED_OPENING, (1, 18)),
                    (EXPECTED_CLOSING, (1, 27)),
                ],
            ),
            reject_starts(
                "[/**/foo=bar i] { }",
                Some("[ /**/foo=bar i ] { }"),
                vec![(EXPECTED_OPENING, (1, 2)), (EXPECTED_CLOSING, (1, 14))],
            ),
            reject_starts(
                "[foo=bar i /**/] { }",
                Some("[ foo=bar i /**/ ] { }"),
                vec![(EXPECTED_OPENING, (1, 2)), (EXPECTED_CLOSING, (1, 15))],
            ),
            reject_starts(
                "[foo=bar i/**/] { }",
                Some("[ foo=bar i/**/ ] { }"),
                vec![(EXPECTED_OPENING, (1, 2)), (EXPECTED_CLOSING, (1, 14))],
            ),
            reject_starts(
                "[foo=bar/**/] { }",
                Some("[ foo=bar/**/ ] { }"),
                vec![(EXPECTED_OPENING, (1, 2)), (EXPECTED_CLOSING, (1, 12))],
            ),
            reject_starts(
                "[foo/**/] { }",
                Some("[ foo/**/ ] { }"),
                vec![(EXPECTED_OPENING, (1, 2)), (EXPECTED_CLOSING, (1, 8))],
            ),
        ];
        Tester::new(NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_never() {
        let pass = [
            "[a=b\\ ] {}",
            ".foo { }",
            "[target] { }",
            "[target=_blank] { }",
            "[target='_blank'] { }",
            "[target=\"_blank\"] { }",
            "[title~=flower] { }",
            "[title|=flower] { }",
            "[title^=flower] { }",
            "[title$=flower] { }",
            "a[href*=w3schools] { }",
            "img[alt~=person][src*=lorem] { }",
            "[target=_blank]:hover { }",
            "[target=_blank]::before { }",
            "option[data-hidden=true] { }",
            "option[dataHidden] { }",
            "@media screen and (max-width: 480px) { img[align=right] {} }",
            "[target=_blank] .foo { }",
            "li[aria-hidden=false]:nth-child(1) { }",
            "li[aria-hidden=false]:nth-child( 1) { }",
            "li[aria-hidden=false]:nth-child(1 ) { }",
            "li[aria-hidden=false]:nth-child( 1 ) { }",
            "ul li[aria-hidden=false] + li[aria-hidden=false] a { }",
            "[target] { content: \"[\" }",
            "[target] { content: \"]\" }",
            "[foo=bar i] { }",
        ];
        let fail = [
            reject_starts(
                "a:not(\n\t[ t='y' ]\n) {}",
                Some("a:not(\n\t[t='y']\n) {}"),
                vec![(REJECTED_OPENING, (2, 3)), (REJECTED_CLOSING, (2, 9))],
            ),
            reject_starts(
                "[ a=b\\[ ] {}",
                Some("[a=b\\[] {}"),
                vec![(REJECTED_OPENING, (1, 2)), (REJECTED_CLOSING, (1, 8))],
            ),
            reject_starts(
                "[ a=\"b\\\\\" ] {}",
                Some("[a=\"b\\\\\"] {}"),
                vec![(REJECTED_OPENING, (1, 2)), (REJECTED_CLOSING, (1, 10))],
            ),
            reject_start(
                "[a=b\\\u{b} ] {}",
                Some("[a=b\\\u{b}] {}"),
                REJECTED_CLOSING,
                (1, 7),
            ),
            reject_start("[a=b\\\n ] {}", None, REJECTED_CLOSING, (2, 1)),
            reject_start(
                "[a=b\\\t ] {}",
                Some("[a=b\\\t] {}"),
                REJECTED_CLOSING,
                (1, 7),
            ),
            reject_start("[a=b s ] {}", Some("[a=b s] {}"), REJECTED_CLOSING, (1, 7)),
            reject_start(
                "[ target] { }",
                Some("[target] { }"),
                REJECTED_OPENING,
                (1, 2),
            ),
            reject_start(
                "[target ] { }",
                Some("[target] { }"),
                REJECTED_CLOSING,
                (1, 8),
            ),
            reject_start(
                "[  target] { }",
                Some("[target] { }"),
                REJECTED_OPENING,
                (1, 2),
            ),
            reject_start(
                "[target  ] { }",
                Some("[target] { }"),
                REJECTED_CLOSING,
                (1, 9),
            ),
            reject_start(
                "[ target=_blank] { }",
                Some("[target=_blank] { }"),
                REJECTED_OPENING,
                (1, 2),
            ),
            reject_start(
                "[target=_blank ] { }",
                Some("[target=_blank] { }"),
                REJECTED_CLOSING,
                (1, 15),
            ),
            reject_start(
                "[  target=_blank] { }",
                Some("[target=_blank] { }"),
                REJECTED_OPENING,
                (1, 2),
            ),
            reject_start(
                "[target=_blank  ] { }",
                Some("[target=_blank] { }"),
                REJECTED_CLOSING,
                (1, 16),
            ),
            reject_start(
                "[ target='_blank'] { }",
                Some("[target='_blank'] { }"),
                REJECTED_OPENING,
                (1, 2),
            ),
            reject_start(
                "[target='_blank' ] { }",
                Some("[target='_blank'] { }"),
                REJECTED_CLOSING,
                (1, 17),
            ),
            reject_start(
                "[ target=\"_blank\"] { }",
                Some("[target=\"_blank\"] { }"),
                REJECTED_OPENING,
                (1, 2),
            ),
            reject_start(
                "[target=\"_blank\" ] { }",
                Some("[target=\"_blank\"] { }"),
                REJECTED_CLOSING,
                (1, 17),
            ),
            reject_start(
                "a[ href*=w3schools] { }",
                Some("a[href*=w3schools] { }"),
                REJECTED_OPENING,
                (1, 3),
            ),
            reject_start(
                "a[href*=w3schools ] { }",
                Some("a[href*=w3schools] { }"),
                REJECTED_CLOSING,
                (1, 18),
            ),
            reject_start(
                "img[ alt~=person][src*=lorem] { }",
                Some("img[alt~=person][src*=lorem] { }"),
                REJECTED_OPENING,
                (1, 5),
            ),
            reject_start(
                "img[alt~=person ][src*=lorem] { }",
                Some("img[alt~=person][src*=lorem] { }"),
                REJECTED_CLOSING,
                (1, 16),
            ),
            reject_start(
                "img[alt~=person][ src*=lorem] { }",
                Some("img[alt~=person][src*=lorem] { }"),
                REJECTED_OPENING,
                (1, 18),
            ),
            reject_start(
                "img[alt~=person][src*=lorem ] { }",
                Some("img[alt~=person][src*=lorem] { }"),
                REJECTED_CLOSING,
                (1, 28),
            ),
            reject_start(
                "[ target=_blank]:hover { }",
                Some("[target=_blank]:hover { }"),
                REJECTED_OPENING,
                (1, 2),
            ),
            reject_start(
                "[target=_blank ]:hover { }",
                Some("[target=_blank]:hover { }"),
                REJECTED_CLOSING,
                (1, 15),
            ),
            reject_start(
                "[ target=_blank]::before { }",
                Some("[target=_blank]::before { }"),
                REJECTED_OPENING,
                (1, 2),
            ),
            reject_start(
                "[target=_blank ]::before { }",
                Some("[target=_blank]::before { }"),
                REJECTED_CLOSING,
                (1, 15),
            ),
            reject_start(
                "option[ data-hidden=true] { }",
                Some("option[data-hidden=true] { }"),
                REJECTED_OPENING,
                (1, 8),
            ),
            reject_start(
                "option[data-hidden=true ] { }",
                Some("option[data-hidden=true] { }"),
                REJECTED_CLOSING,
                (1, 24),
            ),
            reject_start(
                "option[ dataHidden] { }",
                Some("option[dataHidden] { }"),
                REJECTED_OPENING,
                (1, 8),
            ),
            reject_start(
                "option[dataHidden ] { }",
                Some("option[dataHidden] { }"),
                REJECTED_CLOSING,
                (1, 18),
            ),
            reject_start(
                "@media screen and (max-width: 480px) { img[ align=right] {} }",
                Some("@media screen and (max-width: 480px) { img[align=right] {} }"),
                REJECTED_OPENING,
                (1, 44),
            ),
            reject_start(
                "@media screen and (max-width: 480px) { img[align=right ] {} }",
                Some("@media screen and (max-width: 480px) { img[align=right] {} }"),
                REJECTED_CLOSING,
                (1, 55),
            ),
            reject_start(
                "[ target=_blank] .foo { }",
                Some("[target=_blank] .foo { }"),
                REJECTED_OPENING,
                (1, 2),
            ),
            reject_start(
                "[target=_blank ] .foo { }",
                Some("[target=_blank] .foo { }"),
                REJECTED_CLOSING,
                (1, 15),
            ),
            reject_start(
                "li[ aria-hidden=false]:nth-child(1) { }",
                Some("li[aria-hidden=false]:nth-child(1) { }"),
                REJECTED_OPENING,
                (1, 4),
            ),
            reject_start(
                "li[aria-hidden=false ]:nth-child(1) { }",
                Some("li[aria-hidden=false]:nth-child(1) { }"),
                REJECTED_CLOSING,
                (1, 21),
            ),
            reject_start(
                "li[ aria-hidden=false]:nth-child( 1 ) { }",
                Some("li[aria-hidden=false]:nth-child( 1 ) { }"),
                REJECTED_OPENING,
                (1, 4),
            ),
            reject_start(
                "li[aria-hidden=false ]:nth-child( 1 ) { }",
                Some("li[aria-hidden=false]:nth-child( 1 ) { }"),
                REJECTED_CLOSING,
                (1, 21),
            ),
            reject_start(
                "ul li[ aria-hidden=false] + li[aria-hidden=false] a { }",
                Some("ul li[aria-hidden=false] + li[aria-hidden=false] a { }"),
                REJECTED_OPENING,
                (1, 7),
            ),
            reject_start(
                "ul li[aria-hidden=false ] + li[aria-hidden=false] a { }",
                Some("ul li[aria-hidden=false] + li[aria-hidden=false] a { }"),
                REJECTED_CLOSING,
                (1, 24),
            ),
            reject_start(
                "ul li[aria-hidden=false] + li[ aria-hidden=false] a { }",
                Some("ul li[aria-hidden=false] + li[aria-hidden=false] a { }"),
                REJECTED_OPENING,
                (1, 31),
            ),
            reject_start(
                "ul li[aria-hidden=false] + li[aria-hidden=false ] a { }",
                Some("ul li[aria-hidden=false] + li[aria-hidden=false] a { }"),
                REJECTED_CLOSING,
                (1, 48),
            ),
            reject_start(
                "[ target] { content: \"[\" }",
                Some("[target] { content: \"[\" }"),
                REJECTED_OPENING,
                (1, 2),
            ),
            reject_start(
                "[target ] { content: \"[\" }",
                Some("[target] { content: \"[\" }"),
                REJECTED_CLOSING,
                (1, 8),
            ),
            reject_start(
                "[ target] { content: \"]\" }",
                Some("[target] { content: \"]\" }"),
                REJECTED_OPENING,
                (1, 2),
            ),
            reject_start(
                "[target ] { content: \"]\" }",
                Some("[target] { content: \"]\" }"),
                REJECTED_CLOSING,
                (1, 8),
            ),
            reject_start(
                "[ foo=bar i] { }",
                Some("[foo=bar i] { }"),
                REJECTED_OPENING,
                (1, 2),
            ),
            reject_start(
                "[foo=bar i ] { }",
                Some("[foo=bar i] { }"),
                REJECTED_CLOSING,
                (1, 11),
            ),
            reject_starts(
                "img[ alt~=person ][ src*=lorem ] { }",
                Some("img[alt~=person][src*=lorem] { }"),
                vec![
                    (REJECTED_OPENING, (1, 5)),
                    (REJECTED_CLOSING, (1, 17)),
                    (REJECTED_OPENING, (1, 20)),
                    (REJECTED_CLOSING, (1, 31)),
                ],
            ),
            reject_starts(
                "[ /**/foo=bar i ] { }",
                Some("[/**/foo=bar i] { }"),
                vec![(REJECTED_OPENING, (1, 2)), (REJECTED_CLOSING, (1, 16))],
            ),
            reject_starts(
                "[ foo=bar i /**/ ] { }",
                Some("[foo=bar i /**/] { }"),
                vec![(REJECTED_OPENING, (1, 2)), (REJECTED_CLOSING, (1, 17))],
            ),
            reject_starts(
                "[ foo=bar i/**/ ] { }",
                Some("[foo=bar i/**/] { }"),
                vec![(REJECTED_OPENING, (1, 2)), (REJECTED_CLOSING, (1, 16))],
            ),
            reject_starts(
                "[ foo=bar/**/ ] { }",
                Some("[foo=bar/**/] { }"),
                vec![(REJECTED_OPENING, (1, 2)), (REJECTED_CLOSING, (1, 14))],
            ),
            reject_starts(
                "[ foo/**/ ] { }",
                Some("[foo/**/] { }"),
                vec![(REJECTED_OPENING, (1, 2)), (REJECTED_CLOSING, (1, 10))],
            ),
        ];
        Tester::new(NAME, json!(["never"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_scss_never() {
        let pass = [];
        let fail = [
            reject_starts(
                ".a // c\n:not( [ t='y' ] ) {}",
                Some(".a // c\n:not( [t='y'] ) {}"),
                vec![(REJECTED_OPENING, (2, 8)), (REJECTED_CLOSING, (2, 14))],
            ),
            reject_starts(
                "[ t='y' ] // c\n{}",
                Some("[t='y'] // c\n{}"),
                vec![(REJECTED_OPENING, (1, 2)), (REJECTED_CLOSING, (1, 8))],
            ),
        ];
        Tester::new(SCSS_NAME, json!(["never"]), pass, fail)
            .with_custom_syntax("postcss-scss")
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_scss_always() {
        let pass = [];
        let fail = [reject_starts(
            ".a // c\n[t='y'] {}",
            Some(".a // c\n[ t='y' ] {}"),
            vec![(EXPECTED_OPENING, (2, 2)), (EXPECTED_CLOSING, (2, 6))],
        )];
        Tester::new(SCSS_NAME, json!(["always"]), pass, fail)
            .with_custom_syntax("postcss-scss")
            .with_fix(true)
            .test();
    }
}
