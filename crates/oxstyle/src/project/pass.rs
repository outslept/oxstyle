//! One stylesheet pass: parses the text, runs the configured rules and applies disable
//! comments. Fix passes reuse these entry points in `project::fix`.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;

use oxc_css_parser::{
    Allocator, ParserBuilder, Syntax,
    ast::Stylesheet,
    error::{Error as ParseError, ErrorKind},
    token::Comment,
};

use super::execute::execute_rules;
use crate::{
    diagnostic::{Diagnostic, Fix, RuleTiming, StylelintWarning},
    lint::{
        DisableScope, LintOptions, context::LintContext, diagnostic::LineIndex,
        disable::DisableDirectives, semantic::CssSemantic,
    },
    rules::RuleSet,
};

/// Result of one lint pass over one file.
#[derive(Default)]
pub(crate) struct LintPass {
    pub warnings: Vec<StylelintWarning>,
    pub fixes: Vec<Fix>,
    /// Fixable diagnostics per rule in this pass, in report order.
    pub fixers: Vec<(&'static str, usize)>,
    /// Fixes applied across all passes of a fix run, per rule, in first-application
    /// order. Empty unless the pass came from `fix_with`.
    pub applied_fixers: Vec<(String, usize)>,
    /// Fatal syntax error. When set, the rules ran over an empty tree (D10).
    pub parse_error: Option<StylelintWarning>,
    /// Number of recoverable syntax errors.
    pub syntax_errors: usize,
    /// Number of fatal parse errors masked in lax fix mode.
    pub masked_parse_errors: usize,
    /// A recoverable parser error that PostCSS treats as fatal in strict mode.
    pub strict_syntax_error: Option<StylelintWarning>,
    /// Per-rule execution timings, empty unless timings were requested.
    pub rule_timings: Vec<RuleTiming>,
}

impl LintPass {
    /// Warnings plus the fatal syntax error, ordered by position and then by rule name.
    pub fn into_warnings(self) -> Vec<StylelintWarning> {
        let mut warnings = self.warnings;
        warnings.extend(self.parse_error);
        warnings
    }
}

/// A warning for the byte range `start..end` of `source`.
fn warning_at(
    source: &str,
    index: &LineIndex,
    (start, end): (u32, u32),
    rule: &'static str,
    severity: &'static str,
    text: String,
) -> StylelintWarning {
    let (line, column) = index.line_col(source, start);
    let (end_line, end_column) = index.line_col(source, end);
    StylelintWarning {
        line,
        column,
        end_line,
        end_column,
        rule,
        severity,
        text,
        fix: None,
    }
}

/// Turns a disable-comment report (`reportDisables` and the `--report-*` rules) into a
/// public warning.
///
/// Unlike rule reports these carry no ` (rule)` suffix: Stylelint's
/// `reportCommentProblem` passes the message to `postcssResult.warn` as is. The warning
/// ends on the last character of the comment, inclusive, as PostCSS reports `source.end`.
fn disable_warning(d: Diagnostic, source: &str, index: &LineIndex) -> StylelintWarning {
    let last = source
        .get(..d.span.end as usize)
        .and_then(|text| text.char_indices().next_back())
        .map_or(d.span.start, |(at, _)| (at as u32).max(d.span.start));
    warning_at(
        source,
        index,
        (d.span.start, last),
        d.rule,
        d.severity.as_str(),
        d.message,
    )
}

/// The `CssSyntaxError` warning for a fatal parser error.
fn syntax_error_warning(input: &str, err: &ParseError) -> StylelintWarning {
    let source = input.strip_prefix('\u{feff}').unwrap_or(input);
    let index = LineIndex::new(source);
    warning_at(
        source,
        &index,
        (err.span.start, err.span.end),
        "CssSyntaxError",
        "error",
        format!("{} (CssSyntaxError)", err.kind),
    )
}

#[derive(Debug, Clone)]
enum ParseFailure {
    Parser(ParseError),
    Panicked,
}

impl ParseFailure {
    fn error(&self) -> Option<&ParseError> {
        match self {
            Self::Parser(error) => Some(error),
            Self::Panicked => None,
        }
    }

    fn warning(&self, input: &str) -> StylelintWarning {
        match self {
            Self::Parser(error) => syntax_error_warning(input, error),
            Self::Panicked => {
                let source = input.strip_prefix('\u{feff}').unwrap_or(input);
                let index = LineIndex::new(source);
                warning_at(
                    source,
                    &index,
                    (0, 0),
                    "CssSyntaxError",
                    "error",
                    "syntax error (CssSyntaxError)".to_owned(),
                )
            }
        }
    }
}

fn parser_attempt<T>(parse: impl FnOnce() -> Result<T, ParseError>) -> Result<T, ParseFailure> {
    match catch_unwind(AssertUnwindSafe(parse)) {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(error)) => Err(ParseFailure::Parser(error)),
        Err(_) => Err(ParseFailure::Panicked),
    }
}

/// Recoverable parser errors that PostCSS reports as fatal.
fn recoverable_syntax_error(
    source: &str,
    index: &LineIndex,
    errors: &[ParseError],
) -> Option<StylelintWarning> {
    let error = errors.iter().find(|error| {
        matches!(
            error.kind,
            ErrorKind::EofInBlock
                | ErrorKind::UnterminatedString
                | ErrorKind::BadString
                | ErrorKind::UnclosedParen
        )
    })?;
    let message = match error.kind {
        ErrorKind::EofInBlock => "Unclosed block",
        ErrorKind::UnterminatedString | ErrorKind::BadString => "Unclosed string",
        ErrorKind::UnclosedParen => "Unclosed bracket",
        _ => return None,
    };
    Some(warning_at(
        source,
        index,
        (error.span.start, error.span.end),
        "CssSyntaxError",
        "error",
        format!("{message} (CssSyntaxError)"),
    ))
}

/// `input` with every non-ASCII whitespace character replaced by ASCII spaces of the same
/// byte length, or `None` if there is none. Spans stay valid for the original text.
fn replace_unicode_whitespace(input: &str) -> Option<String> {
    let is_exotic = |c: char| !c.is_ascii() && c.is_whitespace();
    if !input.chars().any(is_exotic) {
        return None;
    }
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        if is_exotic(ch) {
            out.push_str(&"    "[..ch.len_utf8()]);
        } else {
            out.push(ch);
        }
    }
    Some(out)
}

/// `input` with every `@charset` rule replaced by ASCII spaces of the same byte length, or
/// `None` if there is none. Spans stay valid for the original text.
///
/// `oxc_css_parser` is stricter than PostCSS about the prelude of `@charset`
/// (`@charset utf-8;`, `@charset "utf-8" {}`), so such a file is fatal for the parser but fine
/// for Stylelint. This only runs after a fatal error. A rule that inspects `@charset` itself
/// reads the original text, so it still sees the rule.
///
/// A rule ends at the first top-level `;` (included), at the end of its `{ ... }` block
/// (included), at a `}` (excluded), or at the end of the text.
fn blank_charset_rules(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut blanked: Option<Vec<u8>> = None;
    let mut i = 0;
    while i < bytes.len() {
        if let Some(next) = skip_string_or_comment(bytes, i) {
            i = next;
        } else if bytes[i] == b'@' && is_charset_at_word(bytes, i) {
            let end = charset_rule_end(bytes, i + 8);
            blanked.get_or_insert_with(|| bytes.to_vec())[i..end].fill(b' ');
            i = end;
        } else {
            i += 1;
        }
    }
    blanked.and_then(|bytes| String::from_utf8(bytes).ok())
}

/// Whether the `(` at `open` is the opening parenthesis of a `url(...)` call,
/// possibly with whitespace before it.
fn is_url_open_paren(bytes: &[u8], open: usize) -> bool {
    if bytes.get(open) != Some(&b'(') {
        return false;
    }
    let mut word_end = open;
    while word_end > 0 && matches!(bytes[word_end - 1], b' ' | b'\t') {
        word_end -= 1;
    }
    let mut word_start = word_end;
    while word_start > 0 && bytes[word_start - 1].is_ascii_alphanumeric() {
        word_start -= 1;
    }
    word_end > word_start
        && bytes[word_start..word_end].eq_ignore_ascii_case(b"url")
        && (word_start == 0
            || !(bytes[word_start - 1].is_ascii_alphanumeric()
                || matches!(bytes[word_start - 1], b'-' | b'_')))
}

/// Whether `pos` lies inside the argument of an unclosed `url(...)` call.
fn is_inside_url_call(bytes: &[u8], pos: usize) -> bool {
    let mut i = pos.min(bytes.len());
    while i > 0 {
        i -= 1;
        match bytes[i] {
            b')' => return false,
            b'(' => return is_url_open_paren(bytes, i),
            _ => {}
        }
    }
    false
}

/// If a string or a `/* */` comment starts at `at`, the offset right after it.
fn skip_string_or_comment(bytes: &[u8], at: usize) -> Option<usize> {
    match bytes[at] {
        quote @ (b'"' | b'\'') => {
            let mut i = at + 1;
            while i < bytes.len() {
                match bytes[i] {
                    b'\\' => i += 2,
                    byte if byte == quote => return Some(i + 1),
                    _ => i += 1,
                }
            }
            Some(bytes.len())
        }
        b'/' if bytes.get(at + 1) == Some(&b'*') => {
            let close = bytes[at + 2..].windows(2).position(|pair| pair == b"*/");
            Some(close.map_or(bytes.len(), |offset| at + 2 + offset + 2))
        }
        _ => None,
    }
}

/// Is the `@` at `at` the start of the at-word `@charset` (ASCII case-insensitive)?
fn is_charset_at_word(bytes: &[u8], at: usize) -> bool {
    let name_matches = bytes
        .get(at + 1..at + 8)
        .is_some_and(|name| name.eq_ignore_ascii_case(b"charset"));
    let name_continues = bytes.get(at + 8).is_some_and(|&byte| {
        byte.is_ascii_alphanumeric() || !byte.is_ascii() || matches!(byte, b'-' | b'_' | b'\\')
    });
    name_matches && !name_continues
}

/// End offset of the `@charset` rule whose at-word ends at `from`.
fn charset_rule_end(bytes: &[u8], from: usize) -> usize {
    let mut i = from;
    while i < bytes.len() {
        if let Some(next) = skip_string_or_comment(bytes, i) {
            i = next;
            continue;
        }
        match bytes[i] {
            b';' => return i + 1,
            b'}' => return i,
            b'{' => return block_end(bytes, i + 1),
            _ => i += 1,
        }
    }
    bytes.len()
}

/// End offset of the block whose `{` ends right before `from`.
fn block_end(bytes: &[u8], from: usize) -> usize {
    let mut depth = 1usize;
    let mut i = from;
    while i < bytes.len() {
        if let Some(next) = skip_string_or_comment(bytes, i) {
            i = next;
            continue;
        }
        match bytes[i] {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return i + 1;
                }
            }
            _ => {}
        }
        i += 1;
    }
    bytes.len()
}

/// Does PostCSS parse `input` as a declaration whose property name is empty?
///
/// PostCSS treats a top-level `:...` sequence with no block or semicolon as a
/// declaration (`prop = ""`, `value = "...`), while the CSS parser requires a
/// selector block. Rules that inspect raw text still see the original source.
fn is_top_level_colon_declaration(input: &str) -> bool {
    if !input.trim_start().starts_with(':') {
        return false;
    }
    let bytes = input.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if let Some(next) = skip_string_or_comment(bytes, i) {
            i = next;
            continue;
        }
        if matches!(bytes[i], b'{' | b'}' | b';') {
            return false;
        }
        i += 1;
    }
    true
}

/// Same-length rewrites for constructs PostCSS accepts but `oxc_css_parser` rejects.
/// Spans stay valid for the original text; rules keep reading the original source.
struct SanitizeState<'a> {
    input: &'a str,
    syntax: Syntax,
    bytes: Vec<u8>,
}

type RejectTransform = fn(&mut SanitizeState<'_>) -> bool;

const REJECT_TRANSFORMS: &[(&str, RejectTransform)] = &[
    ("string-newlines", rewrite_string_newlines),
    ("css-interpolation", rewrite_css_interpolation),
    (
        "scss-shorthand-interpolation",
        rewrite_scss_shorthand_interpolation,
    ),
    ("unknown-at-rule-names", rewrite_unknown_at_rule_names),
    ("media-or-query", rewrite_media_or_query),
    ("inline-comments", rewrite_inline_comments),
    ("url-arguments", rewrite_url_arguments),
    ("value-brackets", rewrite_value_brackets),
    ("less-variables", rewrite_less_variables),
    ("less-values", rewrite_less_values),
    ("control-whitespace", rewrite_control_whitespace),
    ("bang-annotations", rewrite_bang_annotations),
];

fn sanitize_parser_rejects(input: &str, syntax: Syntax) -> Option<String> {
    let mut state = SanitizeState {
        input,
        syntax,
        bytes: input.as_bytes().to_vec(),
    };
    let mut changed = false;
    for &(_, rewrite) in REJECT_TRANSFORMS {
        changed |= rewrite(&mut state);
    }
    changed
        .then(|| String::from_utf8(state.bytes).ok())
        .flatten()
}

fn rewrite_string_newlines(state: &mut SanitizeState<'_>) -> bool {
    let bytes = state.bytes.as_mut_slice();
    let len = bytes.len();
    let mut changed = false;

    // CSS escapes a newline inside a string with a backslash; the parser keeps
    // reading after CR/LF even when escaped, so replace the escape with spaces.
    let mut i = 0usize;
    while i < len {
        if bytes[i] == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            i = skip_string_or_comment(bytes, i).unwrap_or(len);
            continue;
        }
        if matches!(bytes[i], b'"' | b'\'') {
            let quote = bytes[i];
            let mut j = i + 1;
            while j < len {
                if matches!(bytes[j], b'\r' | b'\n') {
                    bytes[j] = b' ';
                    changed = true;
                    j += 1;
                    continue;
                }
                if bytes[j] == b'\\' {
                    if j + 1 < len && matches!(bytes[j + 1], b'\r' | b'\n') {
                        bytes[j] = b' ';
                        j += 1;
                        while j < len && matches!(bytes[j], b'\r' | b'\n') {
                            bytes[j] = b' ';
                            j += 1;
                        }
                        changed = true;
                        continue;
                    }
                    j += 2;
                    continue;
                }
                if bytes[j] == quote {
                    j += 1;
                    break;
                }
                j += 1;
            }
            i = j;
            continue;
        }
        i += 1;
    }
    changed
}

fn rewrite_css_interpolation(state: &mut SanitizeState<'_>) -> bool {
    let syntax = state.syntax;
    let bytes = state.bytes.as_mut_slice();
    let len = bytes.len();
    let mut changed = false;

    // CSS/PostCSS accepts Sass-style `#{...}` interpolation in identifiers and
    // values. Replace it with an identifier of the same byte length in the parse
    // copy; rules read the original text through spans.
    if syntax == Syntax::Css {
        let mut i = 0usize;
        while i + 1 < len {
            if let Some(next) = skip_string_or_comment(bytes, i) {
                i = next;
                continue;
            }
            if bytes[i] == b'#' && bytes[i + 1] == b'{' {
                let end = skip_interpolation(bytes, i + 1);
                for byte in &mut bytes[i..end] {
                    *byte = b'x';
                }
                changed = true;
                i = end;
                continue;
            }
            i += 1;
        }
    }
    changed
}

fn rewrite_scss_shorthand_interpolation(state: &mut SanitizeState<'_>) -> bool {
    let bytes = state.bytes.as_mut_slice();
    let len = bytes.len();
    let mut changed = false;

    // SCSS `#$name` interpolation shorthand is rejected by the parser.
    let mut i = 0usize;
    while i + 1 < len {
        if let Some(next) = skip_string_or_comment(bytes, i) {
            i = next;
            continue;
        }
        if bytes[i] == b'#' && bytes[i + 1] == b'$' {
            bytes[i] = b'x';
            bytes[i + 1] = b'x';
            changed = true;
            i += 2;
            continue;
        }
        i += 1;
    }
    changed
}

fn rewrite_unknown_at_rule_names(state: &mut SanitizeState<'_>) -> bool {
    let input = state.input;
    let bytes = state.bytes.as_mut_slice();
    let len = bytes.len();
    let mut changed = false;

    let mut i = 0usize;
    while i < len {
        if let Some(next) = skip_string_or_comment(bytes, i) {
            i = next;
        } else if bytes[i] == b'@' {
            let name_start = i + 1;
            let mut name_end = name_start;
            while name_end < len
                && (bytes[name_end].is_ascii_alphanumeric()
                    || bytes[name_end] == b'-'
                    || bytes[name_end] == b'_'
                    || bytes[name_end] >= 0x80)
            {
                name_end += 1;
            }
            let name = &input[name_start..name_end];
            let after = bytes[name_end..]
                .iter()
                .position(|&b| !b.is_ascii_whitespace())
                .map_or(len, |offset| name_end + offset);
            let needs_unknown_name = [
                "else",
                "elseif",
                "import",
                "use",
                "forward",
                "supports",
                "property",
                "function",
                "mixin",
                "media",
                "container",
                "page",
                "layer",
                "scope",
                "font-feature-values",
                "custom-media",
                "custom-selector",
            ]
            .iter()
            .any(|keyword| name.eq_ignore_ascii_case(keyword));
            let _ = after;
            if needs_unknown_name && name_end > name_start {
                bytes[name_end - 1] = b'x';
                changed = true;
            }
            i = name_end;
        } else {
            i += 1;
        }
    }
    changed
}

fn rewrite_media_or_query(state: &mut SanitizeState<'_>) -> bool {
    let bytes = state.bytes.as_mut_slice();
    let len = bytes.len();
    let mut changed = false;

    // `, or (` inside a media query list: Stylelint's PostCSS parser tolerates
    // the stray `or` keyword, while this parser stops before the next query.
    let mut i = 0usize;
    while i < len {
        if let Some(next) = skip_string_or_comment(bytes, i) {
            i = next;
            continue;
        }
        if bytes[i] == b',' {
            let mut j = i + 1;
            while j < len && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            if bytes
                .get(j..j + 2)
                .is_some_and(|word| word.eq_ignore_ascii_case(b"or"))
                && bytes.get(j + 2).is_some_and(|b| b.is_ascii_whitespace())
            {
                bytes[j] = b' ';
                bytes[j + 1] = b' ';
                changed = true;
                i = j + 2;
                continue;
            }
        }
        i += 1;
    }
    changed
}

fn rewrite_inline_comments(state: &mut SanitizeState<'_>) -> bool {
    let syntax = state.syntax;
    let bytes = state.bytes.as_mut_slice();
    let len = bytes.len();
    let mut changed = false;

    // Blank inline `//` comments. The parser natively understands them for
    // preprocessor syntaxes, but a comment in a place it tokenizes unusually
    // (inside a value, after a stray backslash, with a CR/FF terminator) must
    // not leak comment text into the statement around it on a retry.
    let mut i = 0usize;
    while i + 1 < len {
        if let Some(next) = skip_string_or_comment(bytes, i) {
            i = next;
            continue;
        }
        if syntax != Syntax::Css && is_interpolation_start(bytes, i) {
            // `//` inside `#{...}` is expression text, not an inline comment.
            let end = skip_interpolation(bytes, i + 1);
            let mut j = i + 2;
            while j + 1 < end {
                if let Some(next) = skip_string_or_comment(bytes, j) {
                    j = next;
                    continue;
                }
                if bytes[j] == b'/' && bytes[j + 1] == b'/' {
                    bytes[j] = b' ';
                    bytes[j + 1] = b' ';
                    changed = true;
                    j += 2;
                    continue;
                }
                j += 1;
            }
            i = end;
            continue;
        }
        if bytes[i] == b'/' && bytes[i + 1] == b'/' {
            let previous = i.checked_sub(1).and_then(|at| bytes.get(at)).copied();
            let in_url = previous == Some(b':') || is_inside_url_call(bytes, i);
            // Sass reads `$//` as one word, not a comment opener.
            let welded_to_dollar = previous == Some(b'$');
            if syntax == Syntax::Css && !in_url {
                // CSS has no line comments: only blank the slashes so the rest
                // of the line still reaches the parser as ordinary tokens.
                bytes[i] = b' ';
                bytes[i + 1] = b' ';
                changed = true;
                i += 2;
                continue;
            }
            if syntax != Syntax::Css && !in_url && !welded_to_dollar {
                bytes[i] = b' ';
                bytes[i + 1] = b' ';
                i += 2;
                while i < len && !matches!(bytes[i], b'\n' | b'\r' | 0x0c) {
                    bytes[i] = b' ';
                    i += 1;
                }
                changed = true;
                continue;
            }
        }
        i += 1;
    }
    changed
}

fn rewrite_url_arguments(state: &mut SanitizeState<'_>) -> bool {
    let input = state.input;
    let bytes = state.bytes.as_mut_slice();
    let len = bytes.len();
    let mut changed = false;

    // Replace the argument of `url(...)` when it carries characters the URL
    // tokenizer rejects (escapes, quotes, brackets, comments, preprocessor
    // interpolation). The rule reads the original declaration text; the
    // sanitized copy only needs a valid function call of the same byte length.
    let mut i = 0usize;
    while i < len {
        if let Some(next) = skip_string_or_comment(bytes, i) {
            i = next;
            continue;
        }
        let ident_start = i;
        while i < len && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'-' || bytes[i] == b'_')
        {
            i += 1;
        }
        if i > ident_start && input[ident_start..i].eq_ignore_ascii_case("url") {
            let mut open = i;
            while open < len && matches!(bytes[open], b' ' | b'\t') {
                open += 1;
            }
            if bytes.get(open) == Some(&b'(') {
                // Prefer a balanced close, skipping comments/strings. If the
                // argument itself is malformed, fall back to the last `)` in
                // front of the statement terminator.
                let mut balanced = None;
                let mut depth = 0usize;
                let mut cursor = open;
                while cursor < len {
                    if let Some(next) = skip_string_or_comment(bytes, cursor) {
                        cursor = next;
                        continue;
                    }
                    match bytes[cursor] {
                        b'(' => depth += 1,
                        b')' => {
                            depth = depth.saturating_sub(1);
                            if depth == 0 {
                                balanced = Some(cursor);
                                break;
                            }
                        }
                        _ => {}
                    }
                    cursor += 1;
                }
                let close = balanced.or_else(|| {
                    let limit = bytes[open + 1..]
                        .iter()
                        .position(|&b| matches!(b, b';' | b'}'))
                        .map_or(len, |offset| open + 1 + offset);
                    bytes[open + 1..limit]
                        .iter()
                        .rposition(|&b| b == b')')
                        .map(|offset| open + 1 + offset)
                });
                if let Some(close) = close {
                    let content = &input[open + 1..close];
                    let suspicious = content.bytes().any(|b| {
                        matches!(
                            b,
                            b'\\'
                                | b'"'
                                | b'\''
                                | b'['
                                | b']'
                                | b'{'
                                | b'}'
                                | b','
                                | b'('
                                | b')'
                                | b';'
                                | b'/'
                                | b'\n'
                                | b'\r'
                                | b'\t'
                        )
                    }) || content.contains(['$', '+']);
                    if suspicious && !content.is_empty() {
                        for byte in &mut bytes[open + 1..close] {
                            if !matches!(*byte, b'\n' | b'\r') {
                                *byte = b'x';
                            }
                        }
                        changed = true;
                    }
                    i = close + 1;
                    continue;
                }
            }
        }
        if i == ident_start {
            i += 1;
        }
    }
    changed
}

fn rewrite_value_brackets(state: &mut SanitizeState<'_>) -> bool {
    let bytes = state.bytes.as_mut_slice();
    let len = bytes.len();
    let mut changed = false;

    // Balance brackets in declaration values enough for the parser to reach the
    // declaration terminator. Mismatched closers and unmatched openers are
    // blanked; rules read the original value through the declaration span.
    let mut seen_colon = false;
    let mut stack: Vec<(u8, usize)> = Vec::new();
    let mut i = 0usize;
    while i < len {
        if let Some(next) = skip_string_or_comment(bytes, i) {
            i = next;
            continue;
        }
        if seen_colon && is_interpolation_start(bytes, i) {
            i = skip_interpolation(bytes, i + 1);
            continue;
        }
        match bytes[i] {
            b'\\' if seen_colon => {
                // Malformed escapes inside a value (`10PX\*ns.$V`) make the
                // preprocessor parser treat the rest as a namespace/mixin
                // expression. Make the tail an identifier of the same length.
                let mut j = i;
                while j < len
                    && !bytes[j].is_ascii_whitespace()
                    && !matches!(bytes[j], b';' | b'}' | b'{' | b')' | b']')
                {
                    bytes[j] = b'x';
                    j += 1;
                }
                changed = true;
                i = j;
                continue;
            }
            b'(' if seen_colon => stack.push((b')', i)),
            b'[' if seen_colon => stack.push((b']', i)),
            b'{' if seen_colon && !stack.is_empty() => stack.push((b'}', i)),
            b')' | b']' | b'}' if seen_colon && !stack.is_empty() => {
                if stack
                    .last()
                    .is_some_and(|&(expected, _)| expected == bytes[i])
                {
                    stack.pop();
                } else if bytes[i] != b'}' {
                    bytes[i] = b'x';
                    changed = true;
                } else {
                    while let Some((_, open)) = stack.pop() {
                        bytes[open] = b'x';
                        changed = true;
                    }
                    seen_colon = false;
                }
            }
            b')' | b']' if seen_colon => {
                bytes[i] = b'x';
                changed = true;
            }
            b':' => seen_colon = true,
            b';' => {
                if !stack.is_empty() {
                    while let Some((_, open)) = stack.pop() {
                        bytes[open] = b'x';
                        changed = true;
                    }
                }
                seen_colon = false;
            }
            b'{' | b'}' => {
                if !stack.is_empty() {
                    while let Some((_, open)) = stack.pop() {
                        bytes[open] = b'x';
                        changed = true;
                    }
                }
                seen_colon = false;
            }
            _ => {}
        }
        i += 1;
    }
    changed
}

fn rewrite_less_variables(state: &mut SanitizeState<'_>) -> bool {
    let syntax = state.syntax;
    let bytes = state.bytes.as_mut_slice();
    let len = bytes.len();
    let mut changed = false;

    // Less interpolation in a value position (`@{name}`) is rejected by the
    // parser outside a few contexts. Replace it with an identifier of the same
    // length in the parse copy; the rules read the original text through spans.
    if syntax == Syntax::Less {
        let mut i = 0usize;
        while i + 1 < len {
            if let Some(next) = skip_string_or_comment(bytes, i) {
                i = next;
                continue;
            }
            if bytes[i] == b'@' && bytes[i + 1] == b'{' {
                let end = skip_interpolation(bytes, i + 1);
                for byte in &mut bytes[i..end] {
                    if !matches!(*byte, b'\n' | b'\r') {
                        *byte = b'x';
                    }
                }
                changed = true;
                i = end;
                continue;
            }
            i += 1;
        }

        // `@name: { ... }` is a detached ruleset variable. Replace its block
        // with an identifier token of the same length so the parser accepts the
        // declaration and keeps parsing the following rules.
        let mut i = 0usize;
        while i < len {
            if let Some(next) = skip_string_or_comment(bytes, i) {
                i = next;
                continue;
            }
            if bytes[i] == b'@' {
                let mut j = i + 1;
                while j < len
                    && (bytes[j].is_ascii_alphanumeric() || matches!(bytes[j], b'-' | b'_'))
                {
                    j += 1;
                }
                let name_end = j;
                while j < len && matches!(bytes[j], b' ' | b'\t') {
                    j += 1;
                }
                if name_end > i + 1 && bytes.get(j) == Some(&b':') {
                    j += 1;
                    while j < len && matches!(bytes[j], b' ' | b'\t') {
                        j += 1;
                    }
                    if bytes.get(j) == Some(&b'{') {
                        let close = block_end(bytes, j + 1).saturating_sub(1);
                        if close > j && close < len && bytes[close] == b'}' {
                            for byte in &mut bytes[j..=close] {
                                if !matches!(*byte, b'\n' | b'\r') {
                                    *byte = b'x';
                                }
                            }
                            // Without a trailing semicolon, the parser still expects the
                            // variable declaration to end; turn the next whitespace byte
                            // into one in place so spans keep their offsets.
                            let mut next = close + 1;
                            while next < len && bytes[next].is_ascii_whitespace() {
                                next += 1;
                            }
                            if bytes.get(next).is_some_and(|&byte| byte != b';')
                                && let Some(semi) = (close + 1..next)
                                    .find(|&at| bytes[at].is_ascii_whitespace() && at > close)
                            {
                                bytes[semi] = b';';
                            }
                            changed = true;
                            i = close + 1;
                            continue;
                        }
                    }
                }
            }
            i += 1;
        }

        // A detached ruleset call may carry a lookup (`@dr()[color]`). The parser
        // accepts the call itself but not the bracketed lookup, so blank the lookup
        // in the parse copy while the rules still read the original text.
        let mut i = 0usize;
        while i < len {
            if let Some(next) = skip_string_or_comment(bytes, i) {
                i = next;
                continue;
            }
            if bytes[i] == b'@' {
                let name_start = i + 1;
                let mut j = name_start;
                while j < len
                    && (bytes[j].is_ascii_alphanumeric() || matches!(bytes[j], b'-' | b'_'))
                {
                    j += 1;
                }
                if j > name_start && bytes.get(j) == Some(&b'(') {
                    let mut k = j + 1;
                    let mut depth = 1usize;
                    while k < len && depth > 0 {
                        if let Some(next) = skip_string_or_comment(bytes, k) {
                            k = next;
                            continue;
                        }
                        match bytes[k] {
                            b'\\' => k = (k + 2).min(len),
                            b'(' => depth += 1,
                            b')' => depth -= 1,
                            _ => {}
                        }
                        k += 1;
                    }
                    if depth == 0 {
                        while bytes.get(k) == Some(&b'[') {
                            let mut end = k + 1;
                            let mut brackets = 1usize;
                            while end < len && brackets > 0 {
                                if let Some(next) = skip_string_or_comment(bytes, end) {
                                    end = next;
                                    continue;
                                }
                                match bytes[end] {
                                    b'[' => brackets += 1,
                                    b']' => brackets -= 1,
                                    _ => {}
                                }
                                end += 1;
                            }
                            if brackets != 0 {
                                break;
                            }
                            for byte in &mut bytes[k..end] {
                                if !matches!(*byte, b'\n' | b'\r') {
                                    *byte = b' ';
                                }
                            }
                            changed = true;
                            k = end;
                        }
                        if k > j + 1 {
                            i = k;
                            continue;
                        }
                    }
                }
            }
            i += 1;
        }
    }
    changed
}

fn rewrite_less_values(state: &mut SanitizeState<'_>) -> bool {
    let syntax = state.syntax;
    let bytes = state.bytes.as_mut_slice();
    let len = bytes.len();
    let mut changed = false;

    if syntax == Syntax::Less {
        // `10PX!important` without a space trips a debug assertion in the Less
        // list parser (`separator == Unknown` with an important element).
        let word = b"important";
        let mut i = 0usize;
        while i + 1 + word.len() <= len {
            if let Some(next) = skip_string_or_comment(bytes, i) {
                i = next;
                continue;
            }
            if bytes[i] == b'!'
                && i > 0
                && !bytes[i - 1].is_ascii_whitespace()
                && bytes[i + 1..i + 1 + word.len()].eq_ignore_ascii_case(word)
            {
                let after = i + 1 + word.len();
                if after == len
                    || !(bytes[after].is_ascii_alphanumeric()
                        || matches!(bytes[after], b'-' | b'_'))
                {
                    bytes[i..after].fill(b' ');
                    changed = true;
                    i = after;
                    continue;
                }
            }
            i += 1;
        }

        // Less rejects custom flags (`!default`, `!global`, ...) while PostCSS
        // treats them as declaration value text. Rewrite a short flag as
        // `!important`, borrowing bytes from the same line in front of it so the
        // declaration keeps its original end offset and the rules still see the
        // original flag in the source span.
        let important = b"!important";
        let mut i = 0usize;
        while i < len {
            if let Some(next) = skip_string_or_comment(bytes, i) {
                i = next;
                continue;
            }
            if bytes[i] == b'!' {
                let word_end = i + 1;
                let mut j = word_end;
                while j < len && bytes[j].is_ascii_alphabetic() {
                    j += 1;
                }
                if j > word_end
                    && !bytes[word_end..j].eq_ignore_ascii_case(word)
                    && j - i <= important.len()
                {
                    let need = important.len() - (j - i);
                    if i >= need
                        && !bytes[i - need..i].contains(&b'\n')
                        && !bytes[i - need..i].contains(&b'\r')
                    {
                        let start = i - need;
                        bytes[start..j].copy_from_slice(important);
                        changed = true;
                        i = j;
                        continue;
                    }
                }
            }
            i += 1;
        }

        // A lone solidus in a Less value (division before a comment or the
        // closing parenthesis) makes the parser ask for a missing operand.
        // Blank the operator in the parse copy; the value span stays original.
        let mut i = 0usize;
        while i < len {
            if let Some(next) = skip_string_or_comment(bytes, i) {
                i = next;
                continue;
            }
            if bytes[i] == b'/' && !is_inside_url_call(bytes, i) {
                bytes[i] = b' ';
                changed = true;
            }
            i += 1;
        }

        // Less allows `$name` in a declaration where the parser expects a
        // standard property token.
        let mut i = 0usize;
        while i < len {
            if let Some(next) = skip_string_or_comment(bytes, i) {
                i = next;
                continue;
            }
            if bytes[i] == b'$' {
                bytes[i] = b'x';
                changed = true;
            }
            i += 1;
        }
        // `&:extend(%placeholder);` has no CSS equivalent; blank the statement.
        let mut i = 0usize;
        while i + 8 <= len {
            if let Some(next) = skip_string_or_comment(bytes, i) {
                i = next;
                continue;
            }
            if bytes[i] == b':' && bytes[i..i + 8].eq_ignore_ascii_case(b":extend(") {
                let mut depth = 1usize;
                let mut j = i + 8;
                while j < len && depth > 0 {
                    if let Some(next) = skip_string_or_comment(bytes, j) {
                        j = next;
                        continue;
                    }
                    match bytes[j] {
                        b'(' => depth += 1,
                        b')' => depth -= 1,
                        _ => {}
                    }
                    j += 1;
                }
                if depth == 0 {
                    let mut k = j;
                    while k < len && bytes[k].is_ascii_whitespace() {
                        k += 1;
                    }
                    if k < len && bytes[k] == b';' {
                        let mut start = i;
                        while start > 0 && !matches!(bytes[start - 1], b'{' | b'}' | b';') {
                            start -= 1;
                        }
                        for byte in &mut bytes[start..=k] {
                            if !matches!(*byte, b'\n' | b'\r') {
                                *byte = b' ';
                            }
                        }
                        changed = true;
                        i = k + 1;
                        continue;
                    }
                }
            }
            i += 1;
        }
    }
    changed
}

fn rewrite_control_whitespace(state: &mut SanitizeState<'_>) -> bool {
    let bytes = state.bytes.as_mut_slice();
    let mut changed = false;

    // Vertical tab and form feed are whitespace to PostCSS but not to every
    // tokenizer path here; replace them in the parse-only copy.
    for byte in bytes {
        if matches!(*byte, 0x0b | 0x0c) {
            *byte = b' ';
            changed = true;
        }
    }
    changed
}

fn rewrite_bang_annotations(state: &mut SanitizeState<'_>) -> bool {
    let input = state.input;
    let bytes = state.bytes.as_mut_slice();
    let len = bytes.len();
    let mut changed = false;

    // `!` followed by something other than a known annotation (SCSS tests use
    // `1!url(...)` and `1! url(...)`) makes the parser demand `!important`.
    // Blank the bang in the parse copy; the bang-spacing rules still scan it in
    // the original source.
    let mut i = 0usize;
    while i < len {
        if let Some(next) = skip_string_or_comment(bytes, i) {
            i = next;
            continue;
        }
        if bytes[i] == b'!' {
            let mut j = i + 1;
            while j < len && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            // `!=` is a comparison operator, not a bang annotation.
            if bytes.get(j) == Some(&b'=') {
                i += 1;
                continue;
            }
            let word_start = j;
            while j < len && bytes[j].is_ascii_alphabetic() {
                j += 1;
            }
            let word = &input[word_start..j];
            let annotation = ["important", "default", "global"]
                .iter()
                .any(|keyword| word.eq_ignore_ascii_case(keyword));
            if !annotation {
                bytes[i] = b' ';
                changed = true;
            }
        }
        i += 1;
    }
    changed
}

/// Writes a valid CSS identifier of exactly `slice.len()` bytes into `slice`.
/// Returns `false` when no replacement was written.
fn fill_placeholder_ident(slice: &mut [u8]) -> bool {
    let len = slice.len();
    if len == 0 {
        return false;
    }
    let original = slice.to_vec();
    if len == 1 {
        slice[0] = if original[0] == b'a' { b'b' } else { b'a' };
    } else if len.is_multiple_of(2) {
        for pair in slice.as_chunks_mut::<2>().0 {
            pair[0] = b'\\';
            pair[1] = b'x';
        }
        if slice == original.as_slice() {
            for pair in slice.as_chunks_mut::<2>().0 {
                pair[1] = b'y';
            }
        }
    } else {
        slice[0] = b'a';
        for pair in slice[1..].as_chunks_mut::<2>().0 {
            pair[0] = b'\\';
            pair[1] = b'x';
        }
        if slice == original.as_slice() {
            for pair in slice[1..].as_chunks_mut::<2>().0 {
                pair[1] = b'y';
            }
        }
    }
    slice != original.as_slice()
}

fn is_simple_ident(bytes: &[u8]) -> bool {
    !bytes.is_empty()
        && (bytes[0].is_ascii_alphabetic() || bytes[0] == b'_' || bytes[0] == b'-')
        && bytes[1..]
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(*byte, b'_' | b'-'))
}

fn first_significant_byte(bytes: &[u8], start: usize, end: usize) -> Option<usize> {
    let mut i = start;
    loop {
        while i < end && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= end {
            return None;
        }
        if bytes[i] == b'/' && i + 1 < end && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < end && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(end);
            continue;
        }
        if bytes[i] == b'/' && i + 1 < end && bytes[i + 1] == b'/' {
            i += 2;
            while i < end && !matches!(bytes[i], b'\n' | b'\r') {
                i += 1;
            }
            continue;
        }
        return Some(i);
    }
}

/// Skips a `#{...}`, `@{...}` or `${...}` interpolation starting at `open`.
fn skip_interpolation(bytes: &[u8], open: usize) -> usize {
    let len = bytes.len();
    let mut depth = 1usize;
    let mut i = open.saturating_add(1);
    while i < len && depth > 0 {
        if let Some(next) = skip_string_or_comment(bytes, i) {
            i = next;
            continue;
        }
        match bytes[i] {
            b'{' => depth += 1,
            b'}' => depth -= 1,
            _ => {}
        }
        i += 1;
    }
    i
}

fn is_interpolation_start(bytes: &[u8], at: usize) -> bool {
    bytes
        .get(at)
        .is_some_and(|byte| matches!(*byte, b'#' | b'@' | b'$'))
        && bytes.get(at + 1) == Some(&b'{')
}

/// Replaces template interpolation or `{{...}}` expressions in an inline
/// style attribute with a same-length word token, like postcss-html's template
/// tokenizer. CSS blocks (`a {}`) are left for the parser.
fn sanitize_inline_template(input: &str) -> Option<String> {
    if !input.contains('{') || !input.contains('}') {
        return None;
    }
    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut out: Option<Vec<u8>> = None;
    let mut i = 0usize;
    while i < len {
        if let Some(next) = skip_string_or_comment(bytes, i) {
            i = next;
            continue;
        }
        if bytes[i] != b'{' {
            i += 1;
            continue;
        }
        let starts_template = bytes.get(i + 1) == Some(&b'{')
            || (i > 0 && matches!(bytes[i - 1], b'#' | b'@' | b'$'));
        if !starts_template {
            i += 1;
            continue;
        }
        let open = i;
        let mut depth = 1usize;
        let mut j = i + 1;
        while j < len && depth > 0 {
            if let Some(next) = skip_string_or_comment(bytes, j) {
                j = next;
                continue;
            }
            match bytes[j] {
                b'{' => depth += 1,
                b'}' => depth -= 1,
                _ => {}
            }
            j += 1;
        }
        if depth == 0 {
            let out_bytes = out.get_or_insert_with(|| bytes.to_vec());
            for byte in &mut out_bytes[open..j] {
                *byte = b'x';
            }
            i = j;
        } else {
            i = open + 1;
        }
    }
    out.and_then(|bytes| String::from_utf8(bytes).ok())
}

#[derive(Clone, Copy)]
struct RewriteContext<'a> {
    source: &'a str,
    error: Option<&'a ParseError>,
    start: usize,
    end: usize,
}

impl<'a> RewriteContext<'a> {
    #[cfg(test)]
    fn at(source: &'a str, start: usize) -> Self {
        let start = start.min(source.len());
        Self {
            source,
            error: None,
            start,
            end: start,
        }
    }

    fn from_error(source: &'a str, error: &'a ParseError) -> Self {
        let len = source.len();
        Self {
            source,
            error: Some(error),
            start: (error.span.start as usize).min(len),
            end: (error.span.end as usize).min(len),
        }
    }

    fn kind(&self) -> Option<&ErrorKind> {
        self.error.map(|error| &error.kind)
    }
}

type FatalRewrite = fn(&RewriteContext<'_>) -> Option<String>;

struct NamedFatalRewrite {
    name: &'static str,
    apply: FatalRewrite,
}

/// Neutralizes a SCSS at-rule prelude where an interpolation is directly
/// followed by a parenthesized expression (`@at-root #{$sel}(...)`), which
/// PostCSS-SCSS accepts but the parser rejects as a missing block opener.
fn patch_interpolated_at_rule_call(context: &RewriteContext<'_>) -> Option<String> {
    let source = context.source;
    let error_start = context.start;
    let bytes = source.as_bytes();
    let len = bytes.len();
    if bytes.get(error_start) != Some(&b'(') {
        return None;
    }
    let Some(at_pos) = source[..error_start].rfind('@') else {
        return None;
    };
    let mut j = error_start;
    while j > 0 && bytes[j - 1].is_ascii_whitespace() {
        j -= 1;
    }
    if j == 0 || bytes[j - 1] != b'}' {
        return None;
    }
    let mut depth = 0usize;
    let mut open_brace = j;
    while open_brace > at_pos {
        open_brace -= 1;
        match bytes[open_brace] {
            b'}' => depth += 1,
            b'{' => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            _ => {}
        }
    }
    if depth != 0 || open_brace < at_pos + 2 || !matches!(bytes[open_brace - 1], b'#' | b'@' | b'$')
    {
        return None;
    }
    let interp_start = open_brace - 1;
    let mut paren_depth = 1usize;
    let mut end = error_start + 1;
    while end < len && paren_depth > 0 {
        match bytes[end] {
            b'(' => paren_depth += 1,
            b')' => paren_depth -= 1,
            _ => {}
        }
        end += 1;
    }
    if paren_depth != 0 {
        return None;
    }
    let mut out = bytes.to_vec();
    for byte in &mut out[interp_start..end] {
        *byte = b' ';
    }
    out[interp_start] = b'x';
    String::from_utf8(out).ok()
}

/// Replaces the selector around a parser error with a same-length placeholder
/// identifier. The AST spans still match the original selector text, which rules
/// read with `ctx.slice`; the original text stays untouched for diagnostics.
fn patch_selector_placeholder(context: &RewriteContext<'_>) -> Option<String> {
    let source = context.source;
    let error_start = context.start;
    let bytes = source.as_bytes();
    let len = bytes.len();
    let mut i = error_start.min(len);
    let mut brace = None;
    while i < len {
        if let Some(next) = skip_string_or_comment(bytes, i) {
            i = next;
            continue;
        }
        if is_interpolation_start(bytes, i) {
            i = skip_interpolation(bytes, i + 1);
            continue;
        }
        match bytes[i] {
            b'{' => {
                brace = Some(i);
                break;
            }
            b'}' | b';' => return None,
            _ => i += 1,
        }
    }
    let brace = brace?;
    let mut end = brace;
    while end > 0 && bytes[end - 1].is_ascii_whitespace() {
        end -= 1;
    }
    // Find the start of the statement holding `brace`.
    let mut statement_start = 0usize;
    let mut i = 0usize;
    while i < brace {
        if let Some(next) = skip_string_or_comment(bytes, i) {
            i = next;
            continue;
        }
        if is_interpolation_start(bytes, i) {
            i = skip_interpolation(bytes, i + 1);
            continue;
        }
        match bytes[i] {
            b'{' | b'}' | b';' => statement_start = i + 1,
            _ => {}
        }
        i += 1;
    }
    let start = first_significant_byte(bytes, statement_start, end)?;
    if start >= end || is_simple_ident(&bytes[start..end]) {
        return None;
    }
    if bytes[start] == b'@' {
        return None;
    }
    let mut out = bytes.to_vec();
    if !fill_placeholder_ident(&mut out[start..end]) {
        return None;
    }
    String::from_utf8(out).ok()
}

/// Blanks the balanced `{ ... }` block whose opening brace is at `start`.
fn blank_braced_block(bytes: &mut [u8], start: usize) -> bool {
    let len = bytes.len();
    if start >= len || bytes[start] != b'{' {
        return false;
    }
    let mut depth = 0usize;
    let mut i = start;
    while i < len {
        if let Some(next) = skip_string_or_comment(bytes, i) {
            i = next;
            continue;
        }
        match bytes[i] {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    for byte in &mut bytes[start..=i] {
                        if !matches!(*byte, b'\n' | b'\r') {
                            *byte = b' ';
                        }
                    }
                    return true;
                }
            }
            _ => {}
        }
        i += 1;
    }
    false
}

/// Blanks unexpected tokens between a declaration's leading property ident and
/// the colon that really ends it (`b "x:":pink`, `b (x:y):pink`, `b $//: red`).
/// The parser sees `b` then spaces before the colon; the original bytes stay
/// readable through the AST span between `decl.span.start` and `colon_span.start`.
fn patch_bad_property(context: &RewriteContext<'_>) -> Option<String> {
    let source = context.source;
    let error_start = context.start;
    let bytes = source.as_bytes();
    let len = bytes.len();
    let start = error_start.min(len);
    let stmt_start = bytes[..start]
        .iter()
        .rposition(|&b| matches!(b, b'{' | b'}' | b';'))
        .map_or(0, |pos| pos + 1);
    let mut prop_start = stmt_start;
    while prop_start < len && matches!(bytes[prop_start], b' ' | b'\t' | b'\n' | b'\r') {
        prop_start += 1;
    }
    if prop_start >= len || matches!(bytes[prop_start], b'@' | b'/' | b'$' | b'%' | b'.' | b'#') {
        return None;
    }
    let mut prop_end = prop_start;
    while prop_end < len
        && (bytes[prop_end].is_ascii_alphanumeric()
            || matches!(bytes[prop_end], b'-' | b'_')
            || bytes[prop_end] >= 0x80)
    {
        prop_end += 1;
    }
    if prop_end == prop_start {
        return None;
    }

    // Find the colon outside strings, comments, and parenthesized groups.
    let mut j = start.max(prop_end);
    let mut depth = 0usize;
    let mut colon = None;
    while j < len {
        match bytes[j] {
            b'"' | b'\'' => {
                let quote = bytes[j];
                j += 1;
                while j < len {
                    if bytes[j] == b'\\' {
                        j += 2;
                        continue;
                    }
                    if bytes[j] == quote {
                        j += 1;
                        break;
                    }
                    if matches!(bytes[j], b'\n' | b'\r') {
                        break;
                    }
                    j += 1;
                }
                continue;
            }
            b'/' if j + 1 < len && bytes[j + 1] == b'*' => {
                j = skip_string_or_comment(bytes, j).unwrap_or(len);
                continue;
            }
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth = depth.saturating_sub(1),
            b':' if depth == 0 => {
                colon = Some(j);
                break;
            }
            b';' | b'{' | b'}' if depth == 0 => break,
            _ => {}
        }
        j += 1;
    }
    let colon = colon?;
    if bytes[prop_end..colon]
        .iter()
        .all(|b| b.is_ascii_whitespace())
    {
        return None;
    }
    let mut out = bytes.to_vec();
    for byte in &mut out[prop_end..colon] {
        if !matches!(*byte, b'\n' | b'\r') {
            *byte = b' ';
        }
    }
    String::from_utf8(out).ok()
}

/// Replaces an unbalanced `@media` prelude with `all`, keeping the at-rule's
/// name, block span, and byte length. `PostCSS` keeps the raw unbalanced query;
/// the stylistic rules read the original prelude through the at-rule span.
fn patch_media_prelude(context: &RewriteContext<'_>) -> Option<String> {
    let source = context.source;
    let error_start = context.start;
    let bytes = source.as_bytes();
    let start = error_start.min(bytes.len());
    let at = bytes[..start]
        .iter()
        .rposition(|&b| b == b'@')
        .filter(|&pos| pos + 6 <= bytes.len())?;
    if !bytes[at + 1..at + 6].eq_ignore_ascii_case(b"media") {
        return None;
    }
    let name_end = at + 6;
    if bytes
        .get(name_end)
        .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'-' || *b == b'_')
    {
        return None;
    }
    let brace = bytes[name_end..]
        .iter()
        .position(|&b| b == b'{')
        .map(|offset| name_end + offset)?;
    if start >= brace || brace < name_end + 5 {
        return None;
    }
    let mut out = bytes.to_vec();
    for byte in &mut out[name_end..brace] {
        *byte = b' ';
    }
    out[name_end..name_end + 4].copy_from_slice(b" all");
    String::from_utf8(out).ok()
}

fn patch_bad_property_error(context: &RewriteContext<'_>) -> Option<String> {
    if !matches!(context.kind(), Some(ErrorKind::Unexpected(":", _))) {
        return None;
    }
    patch_bad_property(context)
}

fn patch_missing_semicolon(context: &RewriteContext<'_>) -> Option<String> {
    let kind = context.kind()?;
    if !matches!(
        kind,
        ErrorKind::Unexpected(";", _) | ErrorKind::ExpectComponentValue
    ) {
        return None;
    }
    let bytes = context.source.as_bytes();
    let start = context.start;
    if start == 0
        || (!matches!(kind, ErrorKind::Unexpected(";", _)) && bytes.get(start) != Some(&b'@'))
    {
        return None;
    }
    let mut position = start;
    while position > 0 && bytes[position - 1].is_ascii_whitespace() {
        position -= 1;
    }
    if position >= start {
        return None;
    }
    let mut out = bytes.to_vec();
    out[position] = b';';
    String::from_utf8(out).ok()
}

fn patch_trailing_comma_selector(context: &RewriteContext<'_>) -> Option<String> {
    if !matches!(context.kind(), Some(ErrorKind::ExpectSimpleSelector)) {
        return None;
    }
    let bytes = context.source.as_bytes();
    let start = context.start;
    if start >= bytes.len() || bytes[start] != b'{' {
        return None;
    }
    let mut comma = start;
    while comma > 0 && bytes[comma - 1].is_ascii_whitespace() {
        comma -= 1;
    }
    if comma == 0 || bytes[comma - 1] != b',' {
        return None;
    }
    let mut out = bytes.to_vec();
    out[comma - 1] = b' ';
    String::from_utf8(out).ok()
}

fn patch_important_annotation(context: &RewriteContext<'_>) -> Option<String> {
    let bytes = context.source.as_bytes();
    if !matches!(context.kind(), Some(ErrorKind::ExpectImportantAnnotation))
        || context.start >= bytes.len()
        || bytes[context.start] != b'!'
    {
        return None;
    }
    let mut out = bytes.to_vec();
    out[context.start] = b' ';
    String::from_utf8(out).ok()
}

fn patch_keyframe_block(context: &RewriteContext<'_>) -> Option<String> {
    let bytes = context.source.as_bytes();
    if !matches!(context.kind(), Some(ErrorKind::ExpectKeyframeBlock))
        || context.start >= bytes.len()
        || bytes[context.start] != b'.'
    {
        return None;
    }
    let mut out = bytes.to_vec();
    out[context.start] = b' ';
    String::from_utf8(out).ok()
}

fn patch_braced_rule_block(context: &RewriteContext<'_>) -> Option<String> {
    let bytes = context.source.as_bytes();
    if !matches!(context.kind(), Some(ErrorKind::ExpectRule))
        || context.start >= bytes.len()
        || bytes[context.start] != b'{'
    {
        return None;
    }
    let mut out = bytes.to_vec();
    blank_braced_block(&mut out, context.start)
        .then(|| String::from_utf8(out).ok())
        .flatten()
}

fn patch_one_of_variable(context: &RewriteContext<'_>) -> Option<String> {
    let Some(ErrorKind::ExpectOneOf(_, actual)) = context.kind() else {
        return None;
    };
    if !matches!(*actual, "$var" | "%") || context.start >= context.end {
        return None;
    }
    let bytes = context.source.as_bytes();
    if !matches!(bytes.get(context.start), Some(b'$' | b'%')) {
        return None;
    }
    let mut out = bytes.to_vec();
    out[context.start] = b'x';
    String::from_utf8(out).ok()
}

fn patch_whitespace_before_property(context: &RewriteContext<'_>) -> Option<String> {
    if !matches!(context.kind(), Some(ErrorKind::UnexpectedWhitespace)) || context.start == 0 {
        return None;
    }
    let bytes = context.source.as_bytes();
    let start = context.start;
    let mut colon = start;
    while colon > 0 && bytes[colon - 1].is_ascii_whitespace() {
        colon -= 1;
    }
    if colon == 0 || bytes[colon - 1] != b':' {
        return None;
    }
    let mut name_start = colon - 1;
    while name_start > 0
        && (bytes[name_start - 1].is_ascii_alphanumeric()
            || matches!(bytes[name_start - 1], b'-' | b'_'))
    {
        name_start -= 1;
    }
    if name_start == 0 || bytes[name_start - 1] != b'.' {
        return None;
    }
    let mut out = bytes.to_vec();
    out[name_start - 1] = b'x';
    String::from_utf8(out).ok()
}

const FATAL_PARSE_REWRITES: &[NamedFatalRewrite] = &[
    NamedFatalRewrite {
        name: "media-prelude",
        apply: patch_media_prelude,
    },
    NamedFatalRewrite {
        name: "bad-property",
        apply: patch_bad_property_error,
    },
    NamedFatalRewrite {
        name: "missing-semicolon",
        apply: patch_missing_semicolon,
    },
    NamedFatalRewrite {
        name: "trailing-comma-selector",
        apply: patch_trailing_comma_selector,
    },
    NamedFatalRewrite {
        name: "important-annotation",
        apply: patch_important_annotation,
    },
    NamedFatalRewrite {
        name: "keyframe-block",
        apply: patch_keyframe_block,
    },
    NamedFatalRewrite {
        name: "braced-rule-block",
        apply: patch_braced_rule_block,
    },
    NamedFatalRewrite {
        name: "one-of-variable",
        apply: patch_one_of_variable,
    },
    NamedFatalRewrite {
        name: "whitespace-before-property",
        apply: patch_whitespace_before_property,
    },
    NamedFatalRewrite {
        name: "interpolated-at-rule-call",
        apply: patch_interpolated_at_rule_call,
    },
    NamedFatalRewrite {
        name: "selector-placeholder",
        apply: patch_selector_placeholder,
    },
];

/// Patch a single fatal parse error in `source` without changing its byte length.
fn patch_parse_error(source: &str, error: &ParseError) -> Option<String> {
    let context = RewriteContext::from_error(source, error);
    FATAL_PARSE_REWRITES.iter().find_map(|rewrite| {
        debug_assert!(!rewrite.name.is_empty());
        (rewrite.apply)(&context)
    })
}

type LaxMaskTarget = fn(&str, &[u8], usize) -> Option<(usize, usize)>;

struct NamedLaxMask {
    name: &'static str,
    target: LaxMaskTarget,
}

fn lax_mask_trailing_char(source: &str, _bytes: &[u8], start: usize) -> Option<(usize, usize)> {
    if start != source.len() {
        return None;
    }
    let (at, _) = source
        .char_indices()
        .rev()
        .find(|(_, character)| !character.is_whitespace())?;
    let end = at + source[at..].chars().next()?.len_utf8();
    Some((at, end))
}

fn lax_mask_slash_comment(_source: &str, bytes: &[u8], start: usize) -> Option<(usize, usize)> {
    if bytes.get(start) != Some(&b'/')
        || (bytes.get(start + 1) != Some(&b'/')
            && !(start > 0 && bytes.get(start - 1) == Some(&b'/')))
    {
        return None;
    }
    let from = if start > 0 && bytes[start - 1] == b'/' {
        start - 1
    } else {
        start
    };
    let mut to = start;
    while to < bytes.len() && !matches!(bytes[to], b'\n' | b'\r') {
        to += 1;
    }
    Some((from, to))
}

fn lax_mask_at_rule(source: &str, bytes: &[u8], start: usize) -> Option<(usize, usize)> {
    if bytes.get(start) != Some(&b'@') {
        return None;
    }
    let mut to = start + 1;
    while let Some(character) = source[to..].chars().next() {
        if character.is_alphanumeric() || matches!(character, '-' | '_' | '\\' | '$' | '#') {
            to += character.len_utf8();
        } else {
            break;
        }
    }
    if to == start + 1 {
        to = start + source[start..].chars().next()?.len_utf8();
    }
    Some((start, to))
}

fn lax_mask_word_or_char(source: &str, bytes: &[u8], start: usize) -> Option<(usize, usize)> {
    if start >= bytes.len() {
        return None;
    }
    let character = source[start..].chars().next()?;
    if character.is_alphanumeric() || matches!(character, '-' | '_' | '\\' | '$' | '#') {
        let mut to = start;
        while let Some(next) = source[to..].chars().next() {
            if next.is_alphanumeric() || matches!(next, '-' | '_' | '\\' | '$' | '#') {
                to += next.len_utf8();
            } else {
                break;
            }
        }
        Some((start, to))
    } else {
        Some((start, start + character.len_utf8()))
    }
}

const LAX_MASK_CASES: &[NamedLaxMask] = &[
    NamedLaxMask {
        name: "trailing-char",
        target: lax_mask_trailing_char,
    },
    NamedLaxMask {
        name: "slash-comment",
        target: lax_mask_slash_comment,
    },
    NamedLaxMask {
        name: "at-rule",
        target: lax_mask_at_rule,
    },
    NamedLaxMask {
        name: "word-or-char",
        target: lax_mask_word_or_char,
    },
];

/// Same-length masking for constructs the parser still rejects in lax fix mode.
/// The output text stays unchanged; only the parse copy loses the offending token.
fn lax_mask_parse_error(source: &str, error: &ParseError) -> Option<String> {
    let bytes = source.as_bytes();
    if bytes.is_empty() {
        return None;
    }
    let mut start = (error.span.start as usize).min(bytes.len());
    while start > 0 && !source.is_char_boundary(start) {
        start -= 1;
    }
    let (from, to) = LAX_MASK_CASES.iter().find_map(|case| {
        debug_assert!(!case.name.is_empty());
        (case.target)(source, bytes, start)
    })?;
    let mut out = bytes.to_vec();
    for byte in &mut out[from..to] {
        if !matches!(*byte, b'\n' | b'\r') {
            *byte = b' ';
        }
    }
    let masked = String::from_utf8(out).ok()?;
    (masked != source).then_some(masked)
}

/// Everything one lint run needs besides the text.
struct Run<'r> {
    syntax: Syntax,
    rules: &'r RuleSet,
    quiet: bool,
    options: &'r LintOptions,
    scope: &'r DisableScope,
    collect_fixes: bool,
}

impl Run<'_> {
    /// Parses `parse_source` and lints the result against `input`.
    ///
    /// `parse_source` is `input` itself, or a same-length sanitized copy of it.
    fn parse_and_lint<'a>(
        &self,
        input: &'a str,
        parse_source: &str,
        path: Option<&'a Path>,
    ) -> Result<LintPass, ParseFailure> {
        let allocator = Allocator::default();
        let mut parser = ParserBuilder::new(&allocator, parse_source)
            .syntax(self.syntax)
            .comments()
            .build();
        let stylesheet = parser_attempt(|| parser.parse::<Stylesheet>())?;
        Ok(self.lint(
            input,
            &stylesheet,
            parser.comments(),
            parser.recoverable_errors(),
            path,
        ))
    }

    fn lint<'a>(
        &self,
        input: &'a str,
        stylesheet: &'a Stylesheet<'a>,
        comments: &'a [Comment<'a>],
        recoverable_errors: &'a [ParseError],
        path: Option<&'a Path>,
    ) -> LintPass {
        let source = input.strip_prefix('\u{feff}').unwrap_or(input);
        let bom_len = (input.len() - source.len()) as u32;

        let semantic = CssSemantic::build(source, stylesheet);
        let line_index = semantic.line_index();
        let strict_syntax_error = recoverable_syntax_error(source, line_index, recoverable_errors);
        let disables =
            match DisableDirectives::try_parse(comments, source, line_index, self.options) {
                Ok(disables) => disables,
                Err(error) => {
                    let offset = error.offset();
                    return LintPass {
                        parse_error: Some(warning_at(
                            source,
                            line_index,
                            (offset, offset),
                            "CssSyntaxError",
                            "error",
                            format!("{error} (CssSyntaxError)"),
                        )),
                        ..LintPass::default()
                    };
                }
            };
        let mut ctx = LintContext::new(
            source,
            stylesheet,
            comments,
            line_index,
            &disables,
            bom_len != 0,
            self.syntax,
        )
        .with_quiet(self.quiet)
        .with_compute_edit_info(self.options.compute_edit_info)
        .with_language(&self.options.language)
        .with_reference_roots(self.options.reference_roots.as_deref())
        .with_embedded(self.options.embedded.as_ref())
        .with_path(path)
        .with_configured_rules(std::sync::Arc::clone(self.rules.configured_rules()))
        .with_nodes(semantic.nodes())
        .with_timings(self.options.collect_timings);
        execute_rules(&self.rules.active, &semantic, &mut ctx);
        let rule_timings = ctx.take_rule_timings();

        let (fixes, fixers) = if self.collect_fixes {
            (ctx.fixes(), ctx.fixer_counts())
        } else {
            (Vec::new(), Vec::new())
        };
        let mut warnings = ctx.into_warnings(self.quiet);
        // `ctx` is gone, so every `is_suppressed` call has already recorded its
        // `(rule, line)` pair.
        if disables.has_directives() {
            for diagnostic in disables.collect_disable_diagnostics(self.options, self.scope) {
                if self.quiet && diagnostic.severity.as_str() == "warning" {
                    continue;
                }
                warnings.push(disable_warning(diagnostic, source, line_index));
            }
        }

        let mut pass = LintPass {
            warnings,
            fixes,
            fixers,
            applied_fixers: Vec::new(),
            parse_error: None,
            syntax_errors: recoverable_errors.len(),
            masked_parse_errors: 0,
            strict_syntax_error,
            rule_timings,
        };

        // Rules saw offsets into the BOM-less text; fix consumers apply them to `input`.
        // A zero-width deletion at offset 0 asks to remove the leading BOM itself
        // (`@stylistic/unicode-bom`): it must cover the stripped prefix rather than
        // shift past it.
        if bom_len != 0 {
            for fix in pass
                .fixes
                .iter_mut()
                .chain(pass.warnings.iter_mut().filter_map(|w| w.fix.as_mut()))
            {
                for edit in &mut fix.edits {
                    if edit.span.start == 0 && edit.span.end == 0 && edit.replacement.is_empty() {
                        edit.span.start = 0;
                        edit.span.end = bom_len;
                    } else {
                        edit.span.start += bom_len;
                        edit.span.end += bom_len;
                    }
                }
            }
        }
        pass
    }
}

/// Lints with default run options: no `ignoreDisables`, no `report*Disables`.
#[cfg(test)]
pub(crate) fn lint_once(input: &str, syntax: Syntax, rules: &RuleSet, quiet: bool) -> LintPass {
    lint_once_with(
        input,
        syntax,
        rules,
        quiet,
        &LintOptions::default(),
        &DisableScope::default(),
    )
}

/// Lints with resolved run options (`ignoreDisables`, `configurationComment`,
/// `report*Disables`, `languageOptions`).
///
/// A fatal syntax error yields a pass with `parse_error` set. Before giving up, the text is
/// retried with constructs `oxc_css_parser` rejects but PostCSS accepts neutralized (exotic
/// Unicode whitespace, `@charset` rules); the rules still read the original text.
///
/// If every retry fails, the rules run over an empty tree and the full text, so rules that
/// scan the raw text still report next to the `CssSyntaxError` (deviation D10).
#[cfg(test)]
pub(crate) fn lint_once_with(
    input: &str,
    syntax: Syntax,
    rules: &RuleSet,
    quiet: bool,
    options: &LintOptions,
    scope: &DisableScope,
) -> LintPass {
    lint_once_with_path(input, syntax, rules, quiet, options, scope, None, true)
}

pub(crate) fn lint_once_with_path<'a>(
    input: &'a str,
    syntax: Syntax,
    rules: &RuleSet,
    quiet: bool,
    options: &LintOptions,
    scope: &DisableScope,
    path: Option<&'a Path>,
    collect_fixes: bool,
) -> LintPass {
    lint_once_with_path_mode(
        input,
        syntax,
        rules,
        quiet,
        options,
        scope,
        path,
        collect_fixes,
        false,
    )
}

/// Lax fix passes also mask remaining fatal parse errors so Stylelint's
/// `postcss-safe-parser` behavior can continue instead of reporting a parse error.
pub(crate) fn lint_once_with_path_lax<'a>(
    input: &'a str,
    syntax: Syntax,
    rules: &RuleSet,
    quiet: bool,
    options: &LintOptions,
    scope: &DisableScope,
    path: Option<&'a Path>,
    collect_fixes: bool,
) -> LintPass {
    lint_once_with_path_mode(
        input,
        syntax,
        rules,
        quiet,
        options,
        scope,
        path,
        collect_fixes,
        true,
    )
}

fn lint_once_with_path_mode<'a>(
    input: &'a str,
    syntax: Syntax,
    rules: &RuleSet,
    quiet: bool,
    options: &LintOptions,
    scope: &DisableScope,
    path: Option<&'a Path>,
    collect_fixes: bool,
    allow_lax_fallback: bool,
) -> LintPass {
    let run = Run {
        syntax,
        rules,
        quiet,
        options,
        scope,
        collect_fixes,
    };
    let template_source = if options.embedded.as_ref().is_some_and(|info| info.inline) {
        sanitize_inline_template(input)
    } else {
        None
    };
    let err = match run.parse_and_lint(input, template_source.as_deref().unwrap_or(input), path) {
        Ok(pass) => return pass,
        Err(err) => err,
    };
    // Repair SCSS interpolation calls in at-rule preludes on the original text
    // so `//` comments and disable directives remain visible to the parser.
    let mut raw_candidate = input.to_owned();
    let mut raw_error = err.clone();
    for _ in 0..32 {
        let patched = {
            let Some(error) = raw_error.error() else {
                break;
            };
            let context = RewriteContext::from_error(&raw_candidate, error);
            patch_interpolated_at_rule_call(&context)
        };
        let Some(patched) = patched else {
            break;
        };
        match run.parse_and_lint(input, &patched, path) {
            Ok(pass) => return pass,
            Err(error) => {
                raw_candidate = patched;
                raw_error = error;
            }
        }
    }
    // Retry direct repairs for malformed at-rule preludes and declaration
    // properties before the broader sanitizer renames known at-rules.
    let direct_patch = err.error().and_then(|error| {
        let context = RewriteContext::from_error(input, error);
        patch_media_prelude(&context).or_else(|| patch_bad_property(&context))
    });
    if let Some(patched) = direct_patch
        && let Ok(pass) = run.parse_and_lint(input, &patched, path)
    {
        return pass;
    }
    // Retry top-level `:...` input as the empty stylesheet PostCSS's empty-name
    // declaration represents; rules scanning raw text still read `input`.
    if is_top_level_colon_declaration(input) {
        let blanked = " ".repeat(input.len());
        if let Ok(pass) = run.parse_and_lint(input, &blanked, path) {
            return pass;
        }
    }
    // Retry with exotic Unicode whitespace replaced by ASCII spaces of the same byte length.
    let sanitized = replace_unicode_whitespace(input);
    if let Some(sanitized) = &sanitized
        && let Ok(pass) = run.parse_and_lint(input, sanitized, path)
    {
        return pass;
    }
    // Retry with `@charset` rules blanked out: the parser is stricter than PostCSS about them.
    let base = sanitized.as_deref().unwrap_or(input);
    if let Some(blanked) = blank_charset_rules(base)
        && let Ok(pass) = run.parse_and_lint(input, &blanked, path)
    {
        return pass;
    }
    // Retry with constructs PostCSS accepts but the parser rejects neutralized in place.
    let (mut candidate, mut current_error) = match sanitize_parser_rejects(base, syntax) {
        Some(sanitized) => match run.parse_and_lint(input, &sanitized, path) {
            Ok(pass) => return pass,
            Err(error) => (sanitized, error),
        },
        None => (base.to_owned(), err.clone()),
    };
    // Keep patching the next fatal error (such as a missing semicolon before the
    // statement the parser stopped at) until the file parses or no patch applies.
    for _ in 0..32 {
        let Some(error) = current_error.error() else {
            break;
        };
        let Some(patched) = patch_parse_error(&candidate, error) else {
            break;
        };
        match run.parse_and_lint(input, &patched, path) {
            Ok(pass) => return pass,
            Err(error) => {
                candidate = patched;
                current_error = error;
            }
        }
    }
    if allow_lax_fallback {
        let mut masked = candidate;
        let mut fallback_error = current_error;
        let max_attempts = input.len().saturating_add(1).min(4096);
        for attempt in 1..=max_attempts {
            let Some(error) = fallback_error.error() else {
                break;
            };
            let Some(next) = lax_mask_parse_error(&masked, error) else {
                break;
            };
            match run.parse_and_lint(input, &next, path) {
                Ok(mut pass) => {
                    pass.masked_parse_errors = attempt;
                    return pass;
                }
                Err(error) => {
                    masked = next;
                    fallback_error = error;
                }
            }
        }
    }
    // No retry helped: run the rules over an empty tree and the full text, so that rules
    // scanning the raw text still report, then attach the syntax error (D10).
    let mut pass = run.parse_and_lint(input, "", path).unwrap_or_default();
    pass.parse_error = Some(err.warning(input));
    pass
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Config, ConfigStore};
    use crate::lint::LintPatch;

    const BOM: char = '\u{feff}';
    const RULES: &str = r#""rules":{"block-no-empty":true}"#;

    /// One lint pass for `source` under the given JSON config.
    fn lint_with(source: &str, config: &str, quiet: bool) -> LintPass {
        let store = ConfigStore::new(Config::from_json_str(config).unwrap(), LintPatch::default());
        let resolved = store.resolve(None);
        lint_once_with(
            source,
            Syntax::Css,
            resolved.rule_set(),
            quiet,
            &resolved.options,
            &resolved.disable_scope,
        )
    }

    fn lint(source: &str, config: &str) -> LintPass {
        lint_with(source, config, false)
    }

    /// Warnings for `source` under the given JSON config.
    fn warnings(source: &str, config: &str) -> Vec<StylelintWarning> {
        lint(source, config).into_warnings()
    }

    /// Names of the rules that fired for `source` under the given JSON config.
    fn fired(source: &str, config: &str) -> Vec<&'static str> {
        warnings(source, config)
            .into_iter()
            .map(|w| w.rule)
            .collect()
    }

    fn positions(warnings: &[StylelintWarning]) -> Vec<(usize, usize, usize, usize, &'static str)> {
        warnings
            .iter()
            .map(|w| (w.line, w.column, w.end_line, w.end_column, w.rule))
            .collect()
    }

    #[test]
    fn parser_panics_are_explicit_failures_with_the_stable_syntax_warning() {
        let failure = parser_attempt::<()>(|| panic!("parser debug assertion")).unwrap_err();
        assert!(matches!(failure, ParseFailure::Panicked));
        assert!(failure.error().is_none());
        let warning = failure.warning("a {}");
        assert_eq!(warning.rule, "CssSyntaxError");
        assert_eq!(warning.text, "syntax error (CssSyntaxError)");
        assert_eq!(
            (
                warning.line,
                warning.column,
                warning.end_line,
                warning.end_column
            ),
            (1, 1, 1, 1)
        );
    }

    // ---- disable comments ------------------------------------------------------------

    #[test]
    fn an_out_of_order_disable_comment_is_a_syntax_error() {
        let config = format!("{{{RULES}}}");
        let pass = lint("/* stylelint-enable */\na {}\n", &config);
        let error = pass.parse_error.expect("syntax error");
        assert_eq!(error.rule, "CssSyntaxError");
        assert_eq!(error.text, "No rules have been disabled (CssSyntaxError)");
        assert_eq!((error.line, error.column), (1, 1));
    }

    #[test]
    fn disable_next_line_suppresses_and_counts_as_used() {
        let config = format!(r#"{{{RULES},"reportNeedlessDisables":true}}"#);
        let rules = fired(
            "/* stylelint-disable-next-line block-no-empty */\na {}\n",
            &config,
        );
        assert!(!rules.contains(&"block-no-empty"));
        assert!(!rules.contains(&"--report-needless-disables"));
    }

    #[test]
    fn needless_disable_is_reported() {
        let config = format!(r#"{{{RULES},"reportNeedlessDisables":true}}"#);
        let rules = fired(
            "/* stylelint-disable block-no-empty */\na { color: red; }\n",
            &config,
        );
        assert!(rules.contains(&"--report-needless-disables"));
    }

    #[test]
    fn needless_disable_warning_points_at_the_directive() {
        let config = format!(r#"{{{RULES},"reportNeedlessDisables":true}}"#);
        let found = warnings(
            "/* stylelint-disable block-no-empty */\na { color: red; }\n",
            &config,
        );
        let needless = found
            .iter()
            .find(|w| w.rule == "--report-needless-disables")
            .expect("the needless disable must be reported");
        assert_eq!(needless.line, 1);
        assert_eq!(needless.text, "Needless disable for \"block-no-empty\"");
    }

    #[test]
    fn reports_are_off_by_default() {
        let config = format!("{{{RULES}}}");
        let rules = fired(
            "/* stylelint-disable block-no-empty */\na { color: red; }\n",
            &config,
        );
        assert!(rules.iter().all(|rule| !rule.starts_with("--")));
    }

    #[test]
    fn ignore_disables_still_counts_the_directive_as_used() {
        let config = format!(r#"{{{RULES},"ignoreDisables":true,"reportNeedlessDisables":true}}"#);
        let rules = fired(
            "/* stylelint-disable-next-line block-no-empty */\na {}\n",
            &config,
        );
        assert!(rules.contains(&"block-no-empty"));
        assert!(!rules.contains(&"--report-needless-disables"));
    }

    #[test]
    fn a_quiet_warning_does_not_make_a_directive_useful() {
        let config = r#"{"rules":{"block-no-empty":[true,{"severity":"warning"}]},"reportNeedlessDisables":true}"#;
        let source = "/* stylelint-disable-next-line block-no-empty */\na {}\n";
        let rules: Vec<_> = lint_with(source, config, true)
            .into_warnings()
            .into_iter()
            .map(|w| w.rule)
            .collect();
        assert_eq!(rules, ["--report-needless-disables"]);
    }

    #[test]
    fn ignore_disables_keeps_suppressed_warnings() {
        let config = format!(r#"{{{RULES},"ignoreDisables":true}}"#);
        let rules = fired(
            "/* stylelint-disable-next-line block-no-empty */\na {}\n",
            &config,
        );
        assert!(rules.contains(&"block-no-empty"));
    }

    #[test]
    fn invalid_scope_disable_is_reported() {
        let config = format!(r#"{{{RULES},"reportInvalidScopeDisables":true}}"#);
        let rules = fired(
            "/* stylelint-disable foo-bar */\na { color: red; }\n",
            &config,
        );
        assert!(rules.contains(&"--report-invalid-scope-disables"));
    }

    #[test]
    fn descriptionless_and_unscoped_disables_are_reported() {
        let config = format!(
            r#"{{{RULES},"reportDescriptionlessDisables":true,"reportUnscopedDisables":true}}"#
        );
        let rules = fired("/* stylelint-disable */\na {}\n", &config);
        assert!(rules.contains(&"--report-descriptionless-disables"));
        assert!(rules.contains(&"--report-unscoped-disables"));

        let rules = fired("/* stylelint-disable -- why */\na {}\n", &config);
        assert!(!rules.contains(&"--report-descriptionless-disables"));
    }

    #[test]
    fn per_rule_report_disables_flags_the_directive() {
        let config = r#"{"rules":{"block-no-empty":[true,{"reportDisables":true}]}}"#;
        let rules = fired(
            "/* stylelint-disable-next-line block-no-empty */\na {}\n",
            config,
        );
        assert!(rules.contains(&"reportDisables"));
    }

    #[test]
    fn a_file_without_rules_still_reports_needless_disables() {
        let config = r#"{"rules":{},"reportNeedlessDisables":true}"#;
        let rules = fired("/* stylelint-disable */\na { color: red; }\n", config);
        assert!(rules.contains(&"--report-needless-disables"));
    }

    // ---- rule engines ----------------------------------------------------------------

    #[test]
    fn rule_runs_through_the_engine() {
        let rules = fired(
            "/**/\na { color: red; }\n",
            r#"{"rules":{"comment-no-empty":true}}"#,
        );
        assert_eq!(rules, ["comment-no-empty"]);
    }

    #[test]
    fn disabled_rule_does_not_run() {
        let rules = fired("/**/\n", r#"{"rules":{"comment-no-empty":null}}"#);
        assert!(rules.is_empty());
    }

    #[test]
    fn rule_respects_disable_directives() {
        let rules = fired(
            "/* stylelint-disable-next-line comment-no-empty */\n/**/\n",
            r#"{"rules":{"comment-no-empty":true}}"#,
        );
        assert!(rules.is_empty());
    }

    #[test]
    fn multiple_rules_run_together() {
        let rules = fired(
            "/**/\na {}\n",
            r#"{"rules":{"comment-no-empty":true,"block-no-empty":true}}"#,
        );
        assert_eq!(rules, ["comment-no-empty", "block-no-empty"]);
    }

    /// Severity and custom message must reach every rule.
    #[test]
    fn severity_and_custom_message_apply_to_rules() {
        for rule in ["comment-no-empty", "block-no-empty"] {
            let config = format!(
                r#"{{"rules":{{"{rule}":[true,{{"severity":"warning","message":"custom"}}]}}}}"#
            );
            let found = warnings("/**/\na {}\n", &config);
            assert_eq!(found.len(), 1, "{rule}");
            assert_eq!(found[0].severity, "warning", "{rule}");
            assert_eq!(found[0].text, format!("custom ({rule})"), "{rule}");
        }
    }

    #[test]
    fn quiet_mode_drops_warnings_but_keeps_errors() {
        let config =
            r#"{"rules":{"block-no-empty":[true,{"severity":"warning"}],"comment-no-empty":true}}"#;
        let source = "/**/\na {}\n";
        let loud: Vec<_> = lint_with(source, config, false)
            .into_warnings()
            .into_iter()
            .map(|w| w.rule)
            .collect();
        assert!(loud.contains(&"block-no-empty"));
        assert!(loud.contains(&"comment-no-empty"));

        let quiet: Vec<_> = lint_with(source, config, true)
            .into_warnings()
            .into_iter()
            .map(|w| w.rule)
            .collect();
        assert_eq!(quiet, ["comment-no-empty"]);
    }

    // ---- syntax errors ---------------------------------------------------------------

    /// Inputs that are likely to be fatal for the parser.
    /// If the test below reports that none is fatal, copy an input from the runner tests.
    const BROKEN: [&str; 6] = ["a { color: red", "}", "@media", "a {", "{", "a { b: ( }"];

    #[test]
    fn a_fatal_syntax_error_leaves_tree_based_rules_silent() {
        let configs = [
            r#"{"rules":{"block-no-empty":true,"comment-no-empty":true}}"#,
            r#"{"rules":{}}"#,
        ];
        let mut fatal = 0;
        for config in configs {
            for source in BROKEN {
                let pass = lint(source, config);
                let Some(error) = &pass.parse_error else {
                    continue;
                };
                fatal += 1;
                assert_eq!(error.rule, "CssSyntaxError", "{source:?}");
                assert!(error.text.ends_with("(CssSyntaxError)"), "{source:?}");
                assert!(pass.warnings.is_empty(), "{source:?}");
                assert!(pass.fixes.is_empty(), "{source:?}");
                let all = pass.into_warnings();
                assert_eq!(all.len(), 1, "{source:?}");
                assert_eq!(all[0].rule, "CssSyntaxError", "{source:?}");
            }
        }
        assert!(
            fatal > 0,
            "none of the samples is a fatal syntax error; use an input from the runner tests"
        );
    }

    #[test]
    fn unmatched_closing_parentheses_in_values_do_not_make_the_file_fatal() {
        let config = r#"{"rules":{"length-zero-no-unit":true}}"#;
        let source = "a { right: clamp(50rem, 50vw, 0rem))); }\nb { color: ); }\n";
        let pass = lint(source, config);
        assert!(pass.parse_error.is_none(), "{:?}", pass.parse_error);
        assert!(
            pass.warnings.iter().all(|w| w.rule != "CssSyntaxError"),
            "{:?}",
            pass.warnings
        );
    }

    #[test]
    fn a_trailing_comma_in_a_selector_list_is_tolerated_like_postcss() {
        let config = r#"{"rules":{"no-descending-specificity":true}}"#;
        let source = "b a, { color: red; } a, { color: red; }";
        let pass = lint(source, config);
        assert!(pass.parse_error.is_none(), "{:?}", pass.parse_error);
        assert_eq!(pass.warnings.len(), 1, "{:?}", pass.warnings);
        assert_eq!(pass.warnings[0].line, 1);
        assert_eq!(pass.warnings[0].column, 22);
    }

    #[test]
    fn a_top_level_colon_declaration_is_not_a_fatal_error() {
        let config =
            r#"{"rules":{"selector-no-qualifying-type":true,"no-irregular-whitespace":true}}"#;
        for source in [":lang(a.bar)", ":lang(\"en\u{a0}us \")"] {
            let pass = lint(source, config);
            assert!(
                pass.parse_error.is_none(),
                "{source:?}: {:?}",
                pass.parse_error
            );
            assert!(pass.warnings.is_empty(), "{source:?}: {:?}", pass.warnings);
        }
    }

    // ---- BOM -------------------------------------------------------------------------

    const BOM_CONFIG: &str = r#"{"rules":{"block-no-empty":true,"length-zero-no-unit":true}}"#;
    const BOM_SOURCE: &str = "a {}\nb { margin: 0px; }\n";

    #[test]
    fn a_bom_does_not_shift_reported_positions() {
        let plain = lint(BOM_SOURCE, BOM_CONFIG);
        let with_bom = lint(&format!("{BOM}{BOM_SOURCE}"), BOM_CONFIG);
        assert!(!plain.warnings.is_empty());
        assert_eq!(positions(&plain.warnings), positions(&with_bom.warnings));
    }

    #[test]
    fn fix_spans_account_for_a_leading_bom() {
        let plain = lint(BOM_SOURCE, BOM_CONFIG);
        let with_bom = lint(&format!("{BOM}{BOM_SOURCE}"), BOM_CONFIG);
        let spans = |pass: &LintPass| -> Vec<(u32, u32)> {
            pass.fixes
                .iter()
                .flat_map(|fix| &fix.edits)
                .map(|edit| (edit.span.start, edit.span.end))
                .collect()
        };
        assert!(
            !plain.fixes.is_empty(),
            "length-zero-no-unit should offer a fix; pick another fixable rule"
        );
        let shift = BOM.len_utf8() as u32;
        let expected: Vec<_> = spans(&plain)
            .into_iter()
            .map(|(start, end)| (start + shift, end + shift))
            .collect();
        assert_eq!(spans(&with_bom), expected);
    }

    // ---- LintPass --------------------------------------------------------------------

    #[test]
    fn into_warnings_keeps_report_order_and_appends_the_parse_error() {
        let at = |line, column, rule| StylelintWarning {
            line,
            column,
            end_line: line,
            end_column: column,
            rule,
            severity: "error",
            text: String::new(),
            fix: None,
        };
        let pass = LintPass {
            warnings: vec![at(2, 1, "b"), at(1, 5, "z"), at(1, 5, "a"), at(1, 1, "m")],
            parse_error: Some(at(1, 3, "CssSyntaxError")),
            ..LintPass::default()
        };
        let order: Vec<&str> = pass.into_warnings().iter().map(|w| w.rule).collect();
        assert_eq!(order, ["b", "z", "a", "m", "CssSyntaxError"]);
    }

    // ---- @charset retry --------------------------------------------------------------

    #[test]
    fn blanking_keeps_the_byte_length_and_hides_only_charset_rules() {
        let input = "@charset utf-8;\na { content: \"@charset x;\"; } /* @charset y; */\n@CHARSET \"é\" {}\nb {}";
        let blanked = blank_charset_rules(input).unwrap();
        assert_eq!(blanked.len(), input.len());
        assert!(blanked.starts_with(&format!("{}\n", " ".repeat(15))));
        assert!(blanked.contains("content: \"@charset x;\""));
        assert!(blanked.contains("/* @charset y; */"));
        assert!(!blanked.contains("CHARSET"));
        assert!(blanked.ends_with("\nb {}"));
    }

    #[test]
    fn blanking_stops_at_the_semicolon_the_block_a_brace_or_the_end() {
        let spaces = |count| " ".repeat(count);
        assert_eq!(
            blank_charset_rules("@charset \"a\";b{}").unwrap(),
            format!("{}b{{}}", spaces(13))
        );
        assert_eq!(
            blank_charset_rules("@charset \"a\" {x{}}b{}").unwrap(),
            format!("{}b{{}}", spaces(18))
        );
        assert_eq!(
            blank_charset_rules("a{@charset \"a\"}").unwrap(),
            format!("a{{{}}}", spaces(12))
        );
        assert_eq!(blank_charset_rules("@charset \"a\"").unwrap(), spaces(12));
    }

    #[test]
    fn blanking_ignores_text_that_is_not_a_charset_rule() {
        for input in [
            "a{}",
            "@charsets x;",
            "@charse",
            "a { content: \"@charset x\" }",
        ] {
            assert_eq!(blank_charset_rules(input), None, "{input:?}");
        }
    }

    #[test]
    fn a_charset_prelude_the_parser_rejects_does_not_hide_the_rest_of_the_file() {
        let config = r#"{"rules":{"at-charset-rule-no-invalid":true,"block-no-empty":true}}"#;
        let pass = lint("@charset utf-8;\na {}\n", config);
        assert!(pass.parse_error.is_none(), "{:?}", pass.parse_error);
        assert_eq!(
            fired("@charset utf-8;\na {}\n", config),
            ["at-charset-rule-no-invalid", "block-no-empty"]
        );
    }

    #[test]
    fn a_broken_file_stays_fatal_when_it_also_has_a_charset_rule() {
        let config = r#"{"rules":{"at-charset-rule-no-invalid":true}}"#;
        let mut checked = 0;
        for source in BROKEN {
            if lint(source, config).parse_error.is_none() {
                continue;
            }
            checked += 1;
            let pass = lint(&format!("@charset utf-8;\n{source}"), config);
            assert!(pass.parse_error.is_some(), "{source:?}");
        }
        assert!(checked > 0, "none of the samples is a fatal syntax error");
    }

    #[test]
    fn a_fatal_syntax_error_still_runs_text_scanning_rules_differs_from_stylelint() {
        // Stylelint reports only the `CssSyntaxError` here (D10); the fallback also
        // runs raw-text rules over the original source.
        let config = r#"{"rules":{"string-no-newline":true}}"#;
        let pass = lint("}\na { content: 'one\ntwo'; }", config);
        assert!(pass.parse_error.is_some());
        assert_eq!(pass.warnings.len(), 1, "{:?}", pass.warnings);
        assert_eq!(pass.warnings[0].rule, "string-no-newline");
    }

    #[test]
    fn a_string_with_a_raw_newline_reports_without_a_fatal_error() {
        // PostCSS accepts a newline inside a string; the rule reports it and no
        // `CssSyntaxError` is produced.
        let config = r#"{"rules":{"string-no-newline":true}}"#;
        let pass = lint("a[href^='one\ntwo'] { display: block; }", config);
        assert!(pass.parse_error.is_none(), "{:?}", pass.parse_error);
        assert_eq!(pass.warnings.len(), 1, "{:?}", pass.warnings);
        assert_eq!(pass.warnings[0].rule, "string-no-newline");
    }

    // ---- exotic whitespace -----------------------------------------------------------

    #[test]
    fn exotic_whitespace_is_replaced_by_spaces_of_the_same_byte_length() {
        for ch in ['\u{a0}', '\u{2003}', '\u{3000}'] {
            let input = format!("a{ch}{{}}");
            let sanitized = replace_unicode_whitespace(&input).unwrap();
            assert_eq!(sanitized.len(), input.len(), "{ch:?}");
            assert_eq!(
                sanitized,
                format!("a{}{{}}", " ".repeat(ch.len_utf8())),
                "{ch:?}"
            );
        }
    }

    #[test]
    fn text_without_exotic_whitespace_is_left_alone() {
        for input in ["a { color: red; }", "é { content: \"日本\"; }", "a\tb\r\n"] {
            assert_eq!(replace_unicode_whitespace(input), None, "{input:?}");
        }
    }

    #[test]
    fn exotic_whitespace_never_causes_a_fatal_error() {
        for ch in ['\u{a0}', '\u{2003}', '\u{3000}'] {
            let source = format!("a {{{ch}color: red;{ch}}}\n");
            let pass = lint(&source, r#"{"rules":{"block-no-empty":true}}"#);
            assert!(pass.parse_error.is_none(), "{ch:?}: {:?}", pass.parse_error);
        }
    }

    #[test]
    fn inline_template_expressions_are_masked_without_changing_length() {
        let source = "color: {{ color }}; background: url({{ image }})";
        let masked = sanitize_inline_template(source).expect("template detected");
        assert_eq!(masked.len(), source.len());
        assert!(!masked.contains('{'));
        assert!(!masked.contains('}'));
        assert_eq!(sanitize_inline_template("color: red;"), None);
        assert_eq!(sanitize_inline_template("content: '{' \"}\""), None);
        assert_eq!(sanitize_inline_template("a { color: red; }"), None);
        let interpolated =
            sanitize_inline_template("color: #{ $side }; top: 0").expect("interpolation masked");
        assert!(!interpolated.contains('{'));
        assert!(!interpolated.contains('}'));
    }

    #[test]
    fn interpolated_at_rule_calls_are_neutralized_in_place() {
        let source = "@at-root #{$sel}(foo) { a { color: red; } }";
        let error_start = source.find('(').unwrap();
        let context = RewriteContext::at(source, error_start);
        let patched =
            patch_interpolated_at_rule_call(&context).expect("interpolated call detected");
        assert_eq!(patched.len(), source.len());
        assert!(!patched.contains("$sel"));
    }

    fn rewrite_once(rewrite: RejectTransform, source: &str, syntax: Syntax) -> (bool, String) {
        let mut state = SanitizeState {
            input: source,
            syntax,
            bytes: source.as_bytes().to_vec(),
        };
        let changed = rewrite(&mut state);
        let out = String::from_utf8(state.bytes).expect("rewrites preserve UTF-8");
        assert_eq!(out.len(), source.len());
        (changed, out)
    }

    #[test]
    fn each_named_parser_reject_rewrite_changes_only_its_construct() {
        let (changed, out) = rewrite_once(
            rewrite_string_newlines,
            "a { content: \"one\\\ntwo\"; }",
            Syntax::Css,
        );
        assert!(changed);
        assert_eq!(out, "a { content: \"one  two\"; }");

        let (changed, out) =
            rewrite_once(rewrite_css_interpolation, "a { #{sel}: red; }", Syntax::Css);
        assert!(changed);
        assert_eq!(out, "a { xxxxxx: red; }");

        let (changed, out) = rewrite_once(
            rewrite_scss_shorthand_interpolation,
            "a { color: #$var; }",
            Syntax::Scss,
        );
        assert!(changed);
        assert_eq!(out, "a { color: xxvar; }");

        let (changed, out) = rewrite_once(
            rewrite_unknown_at_rule_names,
            "@media screen { a {} }\n@layer x { a {} }",
            Syntax::Css,
        );
        assert!(changed);
        assert!(out.contains("@medix"));
        assert!(out.contains("@layex"));

        let (changed, out) =
            rewrite_once(rewrite_media_or_query, "@media (a), or (b) {}", Syntax::Css);
        assert!(changed);
        assert!(!out.contains("or"));
        assert_eq!(out, "@media (a),    (b) {}");

        let (changed, out) = rewrite_once(
            rewrite_inline_comments,
            "a { color: red; // bad\n}",
            Syntax::Css,
        );
        assert!(changed);
        assert_eq!(out, "a { color: red;    bad\n}");

        let (changed, out) = rewrite_once(
            rewrite_inline_comments,
            "a { color: red; // bad\n}",
            Syntax::Scss,
        );
        assert!(changed);
        assert!(!out.contains("bad"));

        let (changed, out) = rewrite_once(
            rewrite_url_arguments,
            "a { background: url(\"x y\"); }",
            Syntax::Css,
        );
        assert!(changed);
        assert_eq!(out, "a { background: url(xxxxx); }");

        let (changed, out) = rewrite_once(
            rewrite_value_brackets,
            "a { width: calc(1px; }",
            Syntax::Css,
        );
        assert!(changed);
        assert_eq!(out, "a { width: calcx1px; }");

        let (changed, out) = rewrite_once(
            rewrite_less_variables,
            "a { width: @{size}; }",
            Syntax::Less,
        );
        assert!(changed);
        assert_eq!(out, "a { width: xxxxxxx; }");

        let (changed, out) = rewrite_once(
            rewrite_less_values,
            "a { color: red !default; }",
            Syntax::Less,
        );
        assert!(changed);
        assert_eq!(out, "a { color: re!important; }");

        let (changed, out) = rewrite_once(
            rewrite_control_whitespace,
            "a {\u{0b}color: red;\u{0c}}",
            Syntax::Css,
        );
        assert!(changed);
        assert_eq!(out, "a { color: red; }");

        let (changed, out) = rewrite_once(
            rewrite_bang_annotations,
            "a { width: 1!url(x); }",
            Syntax::Css,
        );
        assert!(changed);
        assert_eq!(out, "a { width: 1 url(x); }");
    }

    #[test]
    fn parser_reject_transforms_are_named_and_ordered() {
        let names: Vec<_> = REJECT_TRANSFORMS.iter().map(|&(name, _)| name).collect();
        assert_eq!(
            names,
            [
                "string-newlines",
                "css-interpolation",
                "scss-shorthand-interpolation",
                "unknown-at-rule-names",
                "media-or-query",
                "inline-comments",
                "url-arguments",
                "value-brackets",
                "less-variables",
                "less-values",
                "control-whitespace",
                "bang-annotations",
            ]
        );
    }

    fn parse_error(kind: ErrorKind, start: u32, end: u32) -> ParseError {
        ParseError {
            kind,
            span: oxc_css_parser::Span { start, end },
        }
    }

    fn apply_fatal(rewrite: FatalRewrite, source: &str, error: &ParseError) -> Option<String> {
        let context = RewriteContext::from_error(source, error);
        let patched = rewrite(&context)?;
        assert_eq!(patched.len(), source.len());
        Some(patched)
    }

    #[test]
    fn each_named_fatal_rewrite_handles_its_error_kind() {
        let source = "@media (x: 1px { a {} }";
        let start = source.find('(').unwrap() as u32;
        let error = parse_error(ErrorKind::Unexpected("<ident>", "("), start, start);
        let patched = apply_fatal(patch_media_prelude, source, &error).unwrap();
        assert!(patched.starts_with("@media all"));

        let source = "a{b x: 1;}";
        let start = source.find(':').unwrap() as u32;
        let error = parse_error(ErrorKind::Unexpected(":", "x"), start, start);
        let patched = apply_fatal(patch_bad_property_error, source, &error).unwrap();
        assert_eq!(patched, "a{b  : 1;}");

        let source = "a { color: red }";
        let start = source.rfind('}').unwrap() as u32;
        let error = parse_error(ErrorKind::Unexpected(";", "x"), start, start);
        let patched = apply_fatal(patch_missing_semicolon, source, &error).unwrap();
        assert_eq!(patched, "a { color: red;}");

        let source = "a, { color: red; }";
        let start = source.find('{').unwrap() as u32;
        let error = parse_error(ErrorKind::ExpectSimpleSelector, start, start);
        let patched = apply_fatal(patch_trailing_comma_selector, source, &error).unwrap();
        assert_eq!(patched, "a  { color: red; }");

        let source = "a { width: 1!x; }";
        let start = source.find('!').unwrap() as u32;
        let error = parse_error(ErrorKind::ExpectImportantAnnotation, start, start);
        let patched = apply_fatal(patch_important_annotation, source, &error).unwrap();
        assert_eq!(&patched[start as usize..=start as usize], " ");

        let source = "@keyframes x { .5% {} }";
        let start = source.find(".5%").unwrap() as u32;
        let error = parse_error(ErrorKind::ExpectKeyframeBlock, start, start);
        let patched = apply_fatal(patch_keyframe_block, source, &error).unwrap();
        assert_eq!(&patched[start as usize..=start as usize], " ");

        let source = "a { { } }";
        let start = source[3..].find('{').unwrap() as u32 + 3;
        let error = parse_error(ErrorKind::ExpectRule, start, start);
        let patched = apply_fatal(patch_braced_rule_block, source, &error).unwrap();
        assert_eq!(patched.trim_end(), "a {     }");

        let source = "a { color: $x; }";
        let start = source.find('$').unwrap() as u32;
        let error = parse_error(
            ErrorKind::ExpectOneOf(vec!["$var"], "$var"),
            start,
            start + 2,
        );
        let patched = apply_fatal(patch_one_of_variable, source, &error).unwrap();
        assert_eq!(&patched[start as usize..=start as usize], "x");

        let source = "a { .x: 1; }";
        let start = source.find('1').unwrap() as u32;
        let error = parse_error(ErrorKind::UnexpectedWhitespace, start, start);
        let patched = apply_fatal(patch_whitespace_before_property, source, &error).unwrap();
        assert_eq!(patched, "a { xx: 1; }");

        let source = "@at-root #{$sel}(foo) { a { color: red; } }";
        let start = source.find('(').unwrap() as u32;
        let error = parse_error(ErrorKind::Unexpected("<ident>", "("), start, start);
        let patched = apply_fatal(patch_interpolated_at_rule_call, source, &error).unwrap();
        assert!(!patched.contains("$sel"));

        let source = "a, b { color: red; }";
        let error = parse_error(ErrorKind::ExpectSimpleSelector, 0, 5);
        let patched = apply_fatal(patch_selector_placeholder, source, &error).unwrap();
        assert_ne!(patched, source);
        assert!(!patched.starts_with("a, b"));
    }

    #[test]
    fn fatal_and_lax_pipelines_have_named_rewrite_tables() {
        let fatal: Vec<_> = FATAL_PARSE_REWRITES
            .iter()
            .map(|rewrite| rewrite.name)
            .collect();
        assert_eq!(
            fatal,
            [
                "media-prelude",
                "bad-property",
                "missing-semicolon",
                "trailing-comma-selector",
                "important-annotation",
                "keyframe-block",
                "braced-rule-block",
                "one-of-variable",
                "whitespace-before-property",
                "interpolated-at-rule-call",
                "selector-placeholder",
            ]
        );
        let lax: Vec<_> = LAX_MASK_CASES.iter().map(|case| case.name).collect();
        assert_eq!(
            lax,
            ["trailing-char", "slash-comment", "at-rule", "word-or-char"]
        );
    }

    #[test]
    fn each_lax_mask_case_blanks_only_its_token() {
        let masked = |source: &str, start: usize| {
            let error = parse_error(ErrorKind::TryParseError, start as u32, start as u32);
            let out = lax_mask_parse_error(source, &error).unwrap();
            assert_eq!(out.len(), source.len());
            out
        };

        let source = "a {}   ";
        let out = masked(source, source.len());
        assert_eq!(out, "a {    ");

        let source = "a { //x\n}";
        let start = source.find("//").unwrap();
        let out = masked(source, start);
        assert_eq!(out, "a {    \n}");

        let source = "@media x {}";
        let out = masked(source, 0);
        assert_eq!(out, "       x {}");

        let source = "a { width: foo; }";
        let start = source.find("foo").unwrap();
        let out = masked(source, start);
        assert_eq!(out, "a { width:    ; }");

        let source = "a;";
        let out = masked(source, 1);
        assert_eq!(out, "a ");
    }
}
