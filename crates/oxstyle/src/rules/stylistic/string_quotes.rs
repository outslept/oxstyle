//! Specifies single or double quotes around strings (`@stylistic/string-quotes`).
//!
//! # Checked constructs
//!
//! 1. Quoted strings in declaration values, at-rule parameters (except `@charset`),
//!    and quoted values in attribute selectors of standard rules.
//! 2. Quotes in comments are ignored. Bare `url(...)` addresses are passed over in
//!    plain CSS and Less because their quotes are address characters; SCSS and Sass
//!    read those parentheses as code and check their paired strings.
//! 3. `avoidEscape` defaults to `true`: a string or attribute value may keep the
//!    other quote when switching would require escaping an inner quote. Fixes are
//!    only attached when the replacement does not need escapes.
//! 4. Plain CSS files holding `@charset` get the shared warning asking for the core
//!    `at-charset-rule-no-invalid` rule, and `@charset` parameters are skipped.
//! 5. SCSS/Sass attribute/address tokens use the tokenizer's carried word stack so a
//!    quote whose pair leaves a `url` token is masked like `postcss-scss` does.

use serde_json::Value;

use super::common::{NodeKind, is_charset_at_rule, point, report_charset_warning, span, tree};
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Specify single or double quotes around strings.
    ///
    /// Primary option: `"single"` or `"double"`. Secondary option: `avoidEscape`
    /// (boolean, default `true`) lets a string keep the other quote when changing it
    /// would require an escape.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/string-quotes/README.md>
    ///
    /// ### What it does
    ///
    /// Enforces the configured quote around declaration-value strings, at-rule parameters
    /// (excluding `@charset`) and quoted attribute values in selectors. Quotes inside
    /// comments are ignored.
    ///
    /// ### Why is this bad?
    ///
    /// Mixed quote styles make stylesheets inconsistent. This rule enforces one convention.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for `"single"`:
    ///
    /// ```css
    /// a[id="foo"] { content: "x"; }
    /// ```
    ///
    /// Examples of **correct** code for `"single"`:
    ///
    /// ```css
    /// a[id='foo'] { content: 'x'; }
    /// ```
    "@stylistic/string-quotes", style, fix = fix;
    #[derive(Debug, Clone, Copy)]
    pub struct StylisticStringQuotes {
        /// `true` for `"single"`, `false` for `"double"`.
        single: bool,
        /// Whether a string holding the configured quote may keep the other quote.
        avoid_escape: bool,
    }
}

impl CssRule for StylisticStringQuotes {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        let single = match primary?.as_str()? {
            "single" => true,
            "double" => false,
            _ => return None,
        };
        let mut avoid_escape = true;
        if let Some(secondary) = secondary {
            let obj = secondary.as_object()?;
            if !obj.is_empty() {
                if obj.keys().any(|k| k != "avoidEscape") {
                    return None;
                }
                if let Some(value) = obj.get("avoidEscape") {
                    avoid_escape = value.as_bool()?;
                }
            }
        }
        Some(Self {
            single,
            avoid_escape,
        })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        report_charset_warning(ctx, Self::NAME);
        let tree = tree(ctx);
        let syntax = ctx.syntax;
        // postcss-scss keeps a stack of words across the file and treats parentheses
        // that pop `url` as an address token even across node boundaries. Quotes in
        // such a token that pair outside it are masked before the walk.
        let address_tokens = if matches!(
            syntax,
            oxc_css_parser::Syntax::Scss | oxc_css_parser::Syntax::Sass
        ) {
            scss_address_token_spans(ctx.source)
        } else {
            Vec::new()
        };
        for node in tree.nodes.iter().skip(1) {
            match node.kind {
                NodeKind::Declaration { value_span, .. } => {
                    check_text(ctx, self, syntax, value_span, true, &address_tokens);
                }
                NodeKind::AtRule { .. } => {
                    let Some(at_rule) = node.at_rule() else {
                        continue;
                    };
                    // `@charset` quotes declare an encoding and are left to the core
                    // `at-charset-rule-no-invalid` rule.
                    if is_charset_at_rule(at_rule.name) {
                        continue;
                    }
                    check_text(
                        ctx,
                        self,
                        syntax,
                        at_rule.params_span,
                        true,
                        &address_tokens,
                    );
                }
                NodeKind::Rule {
                    selector_span,
                    selector,
                } => {
                    if !is_standard_rule_selector(syntax, selector) {
                        continue;
                    }
                    let raw = ctx.slice(selector_span);
                    if raw.contains('[') && raw.contains('=') {
                        check_selector(ctx, self, syntax, raw, selector_span.start as usize);
                    }
                }
                _ => {}
            }
        }
    }
}

impl StylisticStringQuotes {
    /// The configured quote byte (`'` or `"`).
    fn correct_quote(self) -> u8 {
        if self.single { b'\'' } else { b'"' }
    }

    /// The quote byte rejected by the configured option.
    fn erroneous_quote(self) -> u8 {
        if self.single { b'"' } else { b'\'' }
    }

    /// The primary option name used in messages.
    fn primary_name(self) -> &'static str {
        if self.single { "single" } else { "double" }
    }
}

/// `isStandardRule` for selectors: quoted runs and comments are blanked so text such
/// as `[title="#{a}"]` stays standard, while unquoted interpolation and preprocessor
/// selector constructs are skipped.
fn is_standard_rule_selector(syntax: oxc_css_parser::Syntax, selector: &str) -> bool {
    let bytes = selector.as_bytes();
    let len = bytes.len();
    let mut out = bytes.to_vec();
    let mut i = 0usize;
    while i < len {
        match bytes[i] {
            b'\\' => i = crate::utils::skip_escape(selector, i),
            b'"' | b'\'' => {
                let quote = bytes[i];
                let mut j = i + 1;
                while j < len {
                    if bytes[j] == b'\\' {
                        j = (j + 2).min(len);
                    } else if bytes[j] == quote {
                        j += 1;
                        break;
                    } else {
                        j += 1;
                    }
                }
                for b in &mut out[i + 1..j.saturating_sub(1).max(i + 1)] {
                    *b = b' ';
                }
                i = j;
            }
            b'/' if i + 1 < len && bytes[i + 1] == b'*' => {
                let end = crate::utils::skip_block_comment_bounded(bytes, i, len);
                for b in &mut out[i..end] {
                    *b = b' ';
                }
                i = end;
            }
            b'/' if i + 1 < len
                && bytes[i + 1] == b'/'
                && matches!(
                    syntax,
                    oxc_css_parser::Syntax::Scss
                        | oxc_css_parser::Syntax::Sass
                        | oxc_css_parser::Syntax::Less
                ) =>
            {
                let end = crate::utils::skip_line_comment_bounded(bytes, i, len);
                for b in &mut out[i..end] {
                    *b = b' ';
                }
                i = end;
            }
            _ => i += 1,
        }
    }
    let code = String::from_utf8(out).unwrap_or_else(|_| selector.to_owned());
    if crate::utils::has_interpolation(&code) {
        return false;
    }
    let trimmed = code.trim();
    if trimmed.starts_with('%')
        || trimmed.ends_with(':')
        || trimmed.contains(":extend")
        || trimmed.contains("<%")
        || trimmed.contains("%>")
    {
        return false;
    }
    if matches!(
        syntax,
        oxc_css_parser::Syntax::Scss | oxc_css_parser::Syntax::Sass
    ) {
        let raw = selector.trim();
        if raw.starts_with('%') || raw.ends_with(':') {
            return false;
        }
    }
    true
}

fn check_text(
    ctx: &mut LintContext<'_>,
    rule: &StylisticStringQuotes,
    syntax: oxc_css_parser::Syntax,
    value_span: oxc_css_parser::Span,
    allow_comments: bool,
    address_tokens: &[AddressToken],
) {
    let base = value_span.start as usize;
    let end = (value_span.end as usize).min(ctx.source.len());
    if base >= end {
        return;
    }
    let text = &ctx.source[base..end];
    let mut found = Vec::new();
    scan_code(
        text,
        0,
        text.len(),
        rule,
        syntax,
        allow_comments,
        0,
        base,
        address_tokens,
        &mut found,
    );
    for item in found {
        let open = base + item.open;
        let close = base + item.close;
        let mut fix = None;
        if item.can_fix {
            let target = if rule.single { b'\'' } else { b'"' } as char;
            fix = Some(Fix::from_edits(vec![
                crate::diagnostic::Edit::new(span(open, open + 1), target.to_string()),
                crate::diagnostic::Edit::new(span(close, close + 1), target.to_string()),
            ]));
        }
        let message = match item.message_primary {
            Some(primary) => format!("Expected {primary} quotes"),
            None => format!("Expected {} quotes", rule.primary_name()),
        };
        ctx.report_with_fix(StylisticStringQuotes::NAME, point(open), message, fix);
    }
}

struct FoundQuote {
    open: usize,
    close: usize,
    can_fix: bool,
    message_primary: Option<&'static str>,
}

#[derive(Clone, Copy)]
struct AddressToken {
    start: usize,
    end: usize,
}

fn read_escape_bytes(bytes: &[u8], start: usize, len: usize) -> Option<(usize, bool)> {
    if start >= len || bytes[start] != b'\\' || start + 1 >= len {
        return None;
    }
    let next = bytes[start + 1];
    if matches!(next, b'\n' | b'\r' | 0x0c) {
        return None;
    }
    if is_hex(next) {
        let mut j = start + 1;
        let mut digits = 0usize;
        while j < len && digits < 6 && is_hex(bytes[j]) {
            j += 1;
            digits += 1;
        }
        let mut terminated = false;
        if j < len {
            if bytes[j] == b'\r' && j + 1 < len && bytes[j + 1] == b'\n' {
                j += 2;
                terminated = true;
            } else if matches!(bytes[j], b' ' | b'\t' | b'\n' | b'\r' | 0x0c) {
                j += 1;
                terminated = true;
            }
        }
        return Some((j, terminated));
    }
    let ch_len = std::str::from_utf8(&bytes[start + 1..len])
        .ok()
        .and_then(|s| s.chars().next())
        .map_or(1, char::len_utf8);
    Some(((start + 1 + ch_len).min(len), false))
}

fn is_token_word_char(b: u8) -> bool {
    !matches!(
        b,
        b' ' | b'\t'
            | b'\n'
            | b'\r'
            | 0x0c
            | b'('
            | b')'
            | b'['
            | b']'
            | b'{'
            | b'}'
            | b';'
            | b':'
            | b','
            | b'"'
            | b'\''
            | b'/'
    )
}

fn scss_address_token_spans(source: &str) -> Vec<AddressToken> {
    let bytes = source.as_bytes();
    let len = bytes.len();
    let mut stack: Vec<String> = Vec::new();
    let mut spans = Vec::new();
    let mut i = 0usize;
    while i < len {
        let b = bytes[i];
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            i = skip_block_comment(bytes, i, len);
            continue;
        }
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'/' {
            i = skip_line_comment(bytes, i, len);
            continue;
        }
        if b == b'"' || b == b'\'' {
            if let Some(close) = find_string_end(bytes, i, len) {
                i = close + 1;
            } else {
                break;
            }
            continue;
        }
        if b == b'@' {
            let mut j = i + 1;
            while j < len {
                if bytes[j] == b'\\' {
                    if let Some((end, _)) = read_escape_bytes(bytes, j, len) {
                        j = end;
                        continue;
                    }
                    break;
                }
                if is_token_word_char(bytes[j]) {
                    j += 1;
                } else {
                    break;
                }
            }
            i = j.max(i + 1);
            continue;
        }
        if b == b'\\' || is_token_word_char(b) {
            let start = i;
            while i < len {
                if bytes[i] == b'\\' {
                    if let Some((end, _)) = read_escape_bytes(bytes, i, len) {
                        i = end;
                        continue;
                    }
                    break;
                }
                if is_token_word_char(bytes[i]) {
                    i += 1;
                } else {
                    break;
                }
            }
            if i > start {
                stack.push(source[start..i].to_owned());
                continue;
            }
        }
        if b == b'(' {
            let popped = stack.pop();
            if popped.as_deref() == Some("url") {
                let end = token_paren_end(bytes, i, len);
                spans.push(AddressToken { start: i, end });
                i = end.max(i + 1);
                continue;
            }
            i += 1;
            continue;
        }
        i += 1;
    }
    spans
}

fn token_paren_end(bytes: &[u8], open: usize, len: usize) -> usize {
    let mut depth = 1usize;
    let mut i = open + 1;
    while i < len {
        match bytes[i] {
            b'\\' => {
                i = (i + 2).min(len);
                continue;
            }
            b'(' => depth += 1,
            b')' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return i + 1;
                }
            }
            _ => {}
        }
        i += 1;
    }
    len
}

#[allow(clippy::too_many_arguments)]
fn scan_code(
    text: &str,
    from: usize,
    to: usize,
    rule: &StylisticStringQuotes,
    syntax: oxc_css_parser::Syntax,
    allow_comments: bool,
    depth: usize,
    base: usize,
    address_tokens: &[AddressToken],
    out: &mut Vec<FoundQuote>,
) {
    if depth > 64 {
        return;
    }
    let bytes = text.as_bytes();
    let to = to.min(bytes.len());
    let mut i = from;
    while i < to {
        let b = bytes[i];
        if allow_comments && b == b'/' && i + 1 < to && bytes[i + 1] == b'*' {
            i = skip_block_comment(bytes, i, to);
            continue;
        }
        if allow_comments
            && syntax != oxc_css_parser::Syntax::Css
            && b == b'/'
            && i + 1 < to
            && bytes[i + 1] == b'/'
        {
            i = skip_line_comment(bytes, i, to);
            continue;
        }
        // Interpolations are scanned as code, so a `//` inside one is no comment.
        if allow_comments
            && syntax != oxc_css_parser::Syntax::Css
            && i + 1 < to
            && (bytes[i] == b'#' || bytes[i] == b'@')
            && bytes[i + 1] == b'{'
            && let Some(end) = interpolation_end(bytes, i, to)
        {
            scan_code(
                text,
                i + 2,
                end.saturating_sub(1),
                rule,
                syntax,
                false,
                depth + 1,
                base,
                address_tokens,
                out,
            );
            i = end;
            continue;
        }
        if b == b'"' || b == b'\'' {
            let quote = b;
            if let Some(token) = address_tokens
                .iter()
                .find(|token| base + i >= token.start && base + i < token.end)
            {
                let close = find_string_end(bytes, i, to);
                let partner_inside = close.is_some_and(|partner| {
                    base + partner >= token.start && base + partner < token.end
                });
                if !partner_inside {
                    // The value parser misreads a mark inside an address token
                    // that pairs past its edge (or never closes): mask it away.
                    i += 1;
                    continue;
                }
            }
            if let Some(close) = find_string_end(bytes, i, to) {
                let content = &text[i + 1..close];
                if quote == rule.erroneous_quote() {
                    let needs_escape = content.contains(rule.correct_quote() as char);
                    if !(rule.avoid_escape && needs_escape) {
                        out.push(FoundQuote {
                            open: i,
                            close,
                            can_fix: !needs_escape,
                            message_primary: None,
                        });
                    }
                }
                i = close + 1;
            } else {
                break;
            }
            continue;
        }
        if b != b'-'
            && is_css_name_start(b)
            && !preceded_by_name(bytes, i)
            && let Some((name_end, resolved)) = read_css_ident(bytes, i, to)
        {
            if resolved.eq_ignore_ascii_case("url") && name_end < to && bytes[name_end] == b'(' {
                let quoted = is_quoted_address(bytes, name_end, to);
                if syntax == oxc_css_parser::Syntax::Scss || syntax == oxc_css_parser::Syntax::Sass
                {
                    if !quoted
                        && let Some(close) =
                            find_matching_paren_skipping_strings(bytes, name_end, to)
                    {
                        scan_code(
                            text,
                            name_end + 1,
                            close,
                            rule,
                            syntax,
                            false,
                            depth + 1,
                            base,
                            address_tokens,
                            out,
                        );
                        i = (close + 1).min(to);
                        continue;
                    }
                    // Quoted addresses are ordinary code; scan from the paren.
                    i = name_end;
                    continue;
                }
                if !quoted && let Some(close) = find_bare_url_end(bytes, name_end, to) {
                    i = close;
                    continue;
                }
                i = name_end;
                continue;
            }
            i = name_end;
            continue;
        }
        i += 1;
    }
}

fn find_string_end(bytes: &[u8], open: usize, to: usize) -> Option<usize> {
    let quote = bytes[open];
    let mut i = open + 1;
    while i < to {
        if bytes[i] == b'\\' {
            if i + 1 >= to {
                return None;
            }
            // Skip the escaped character (a CRLF continuation counts as one).
            if bytes[i + 1] == b'\r' && i + 2 < to && bytes[i + 2] == b'\n' {
                i += 3;
            } else {
                let ch_len = std::str::from_utf8(&bytes[i + 1..to])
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

fn skip_block_comment(bytes: &[u8], i: usize, to: usize) -> usize {
    let mut j = i + 2;
    while j + 1 < to {
        if bytes[j] == b'*' && bytes[j + 1] == b'/' {
            return j + 2;
        }
        j += 1;
    }
    to
}

fn skip_line_comment(bytes: &[u8], i: usize, to: usize) -> usize {
    let mut j = i + 2;
    while j < to {
        if bytes[j] == b'\n' || bytes[j] == b'\r' {
            return j;
        }
        j += 1;
    }
    to
}

fn interpolation_end(bytes: &[u8], open: usize, to: usize) -> Option<usize> {
    let mut depth = 0usize;
    let mut i = open + 1;
    while i < to {
        match bytes[i] {
            b'\\' => {
                i = (i + 2).min(to);
                continue;
            }
            b'"' | b'\'' => {
                let quote = bytes[i];
                i += 1;
                while i < to {
                    if bytes[i] == b'\\' {
                        i = (i + 2).min(to);
                    } else if bytes[i] == quote {
                        i += 1;
                        break;
                    } else {
                        i += 1;
                    }
                }
                continue;
            }
            b'{' => depth += 1,
            b'}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(i + 1);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

fn is_css_name_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || matches!(b, b'_' | b'-' | b'\\') || b >= 0x80
}

fn preceded_by_name(bytes: &[u8], i: usize) -> bool {
    if i == 0 {
        return false;
    }
    let prev = bytes[i - 1];
    prev.is_ascii_alphanumeric()
        || matches!(prev, b'_' | b'-' | b'#' | b'@' | b'\\')
        || prev >= 0x80
}

fn is_hex(b: u8) -> bool {
    b.is_ascii_hexdigit()
}

/// Reads a CSS identifier starting at `start`, resolving escapes, and returns
/// the resolved text and the index after it.
fn read_css_ident(bytes: &[u8], start: usize, to: usize) -> Option<(usize, String)> {
    let mut out = String::new();
    let mut i = start;
    let mut consumed = false;
    while i < to {
        let b = bytes[i];
        if b == b'\\' {
            if i + 1 >= to {
                break;
            }
            let next = bytes[i + 1];
            if matches!(next, b'\n' | b'\r' | 0x0c) {
                break;
            }
            consumed = true;
            if is_hex(next) {
                let mut j = i + 1;
                let mut digits = 0usize;
                while j < to && digits < 6 && is_hex(bytes[j]) {
                    j += 1;
                    digits += 1;
                }
                let point = u32::from_str_radix(
                    std::str::from_utf8(&bytes[i + 1..j]).ok().unwrap_or("0"),
                    16,
                )
                .unwrap_or(0);
                if let Some(ch) = char::from_u32(point) {
                    out.push(ch);
                }
                if j < to {
                    if bytes[j] == b'\r' && j + 1 < to && bytes[j + 1] == b'\n' {
                        j += 2;
                    } else if matches!(bytes[j], b' ' | b'\t' | b'\n' | b'\r' | 0x0c) {
                        j += 1;
                    }
                }
                i = j;
                continue;
            }
            let ch = std::str::from_utf8(&bytes[i + 1..to])
                .ok()
                .and_then(|s| s.chars().next());
            let ch = ch?;
            out.push(ch);
            i += 1 + ch.len_utf8();
            continue;
        }
        if b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-') || b >= 0x80 {
            consumed = true;
            let ch = std::str::from_utf8(&bytes[i..to])
                .ok()
                .and_then(|s| s.chars().next())?;
            out.push(ch);
            i += ch.len_utf8();
            continue;
        }
        break;
    }
    consumed.then_some((i, out))
}

fn is_quoted_address(bytes: &[u8], open: usize, to: usize) -> bool {
    let mut i = open + 1;
    while i < to && matches!(bytes[i], b' ' | b'\t' | b'\n' | b'\r' | 0x0c) {
        i += 1;
    }
    i < to && (bytes[i] == b'"' || bytes[i] == b'\'')
}

fn find_bare_url_end(bytes: &[u8], open: usize, to: usize) -> Option<usize> {
    let mut i = open + 1;
    while i < to {
        if bytes[i] == b')' {
            let mut count = 0usize;
            let mut k = i;
            while k > open + 1 && bytes[k - 1] == b'\\' {
                count += 1;
                k -= 1;
            }
            if count.is_multiple_of(2) {
                return Some((i + 1).min(to));
            }
        }
        i += 1;
    }
    Some(to)
}

fn find_matching_paren_skipping_strings(bytes: &[u8], open: usize, to: usize) -> Option<usize> {
    let mut depth = 0usize;
    let mut i = open;
    while i < to {
        match bytes[i] {
            b'\\' => {
                i = (i + 2).min(to);
                continue;
            }
            b'"' | b'\'' => {
                if let Some(end) = find_string_end(bytes, i, to) {
                    i = end + 1;
                } else {
                    return Some(to);
                }
                continue;
            }
            b'(' => depth += 1,
            b')' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

fn check_selector(
    ctx: &mut LintContext<'_>,
    rule: &StylisticStringQuotes,
    syntax: oxc_css_parser::Syntax,
    raw: &str,
    base: usize,
) {
    let bytes = raw.as_bytes();
    let len = bytes.len();
    let line_comments = matches!(
        syntax,
        oxc_css_parser::Syntax::Scss | oxc_css_parser::Syntax::Sass | oxc_css_parser::Syntax::Less
    );
    let mut i = 0usize;
    while i < len {
        let b = bytes[i];
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            i = skip_block_comment(bytes, i, len);
            continue;
        }
        if line_comments && b == b'/' && i + 1 < len && bytes[i + 1] == b'/' {
            i = skip_line_comment(bytes, i, len);
            continue;
        }
        if b == b'"' || b == b'\'' {
            // A quote outside an attribute value; skip it as a string.
            if let Some(close) = find_string_end(bytes, i, len) {
                i = close + 1;
            } else {
                break;
            }
            continue;
        }
        if b == b'[' {
            let mut j = i + 1;
            let mut depth = 1usize;
            while j < len && depth > 0 {
                let c = bytes[j];
                if c == b'/' && j + 1 < len && bytes[j + 1] == b'*' {
                    j = skip_block_comment(bytes, j, len);
                    continue;
                }
                if line_comments && c == b'/' && j + 1 < len && bytes[j + 1] == b'/' {
                    j = skip_line_comment(bytes, j, len);
                    continue;
                }
                if c == b'"' || c == b'\'' {
                    if let Some(close) = find_string_end(bytes, j, len) {
                        j = close + 1;
                    } else {
                        j = len;
                    }
                    continue;
                }
                if c == b'\\' {
                    j = (j + 2).min(len);
                    continue;
                }
                if c == b'[' {
                    depth += 1;
                } else if c == b']' {
                    depth -= 1;
                    if depth == 0 {
                        j += 1;
                        break;
                    }
                } else if c == b'=' {
                    // Value begins after the operator and optional whitespace.
                    let mut k = j + 1;
                    while k < len && matches!(bytes[k], b' ' | b'\t' | b'\n' | b'\r' | 0x0c) {
                        k += 1;
                    }
                    let quote = bytes.get(k).copied();
                    let Some(quote @ (b'"' | b'\'')) = quote else {
                        j += 1;
                        continue;
                    };
                    let Some(close) = find_string_end(bytes, k, len) else {
                        j = len;
                        break;
                    };
                    let content = &raw[k + 1..close];
                    handle_attribute_quote(ctx, rule, base + k, base + close, quote, content);
                    j = close + 1;
                    continue;
                }
                j += 1;
            }
            i = j;
            continue;
        }
        i += 1;
    }
}

fn handle_attribute_quote(
    ctx: &mut LintContext<'_>,
    rule: &StylisticStringQuotes,
    open: usize,
    close: usize,
    quote: u8,
    content: &str,
) {
    let correct = rule.correct_quote();
    let erroneous = rule.erroneous_quote();
    let mut report_as: Option<&'static str> = None;
    let mut report = false;

    if quote == correct && rule.avoid_escape {
        let needs_correct = content.contains(correct as char);
        let needs_other = content.contains(erroneous as char);
        if !needs_other && needs_correct {
            report = true;
            report_as = Some(if rule.single {
                "double"
            } else {
                rule.primary_name()
            });
        }
    }
    if !report && quote == erroneous {
        let mut skip = false;
        if rule.avoid_escape {
            let needs_correct = content.contains(correct as char);
            let needs_other = content.contains(erroneous as char);
            if needs_other {
                report = true;
            } else if needs_correct {
                skip = true;
            }
        }
        if !report && !skip {
            report = true;
        }
    }
    if !report {
        return;
    }
    let target = if quote == correct { erroneous } else { correct } as char;
    let needs_escape = content.contains(target);
    let fix = (!needs_escape).then(|| {
        Fix::from_edits(vec![
            crate::diagnostic::Edit::new(span(open, open + 1), target.to_string()),
            crate::diagnostic::Edit::new(span(close, close + 1), target.to_string()),
        ])
    });
    let message = format!(
        "Expected {} quotes",
        report_as.unwrap_or_else(|| rule.primary_name())
    );
    ctx.report_with_fix(StylisticStringQuotes::NAME, point(open), message, fix);
}

crate::impl_rule_runner!(StylisticStringQuotes, run_once);

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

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
    fn stylelint_css_single() {
        let pass = vec![
            "",
            "a {}",
            "@import url(foo.css);",
            "a { color: pink; }",
            "a::before { content: 'foo'; }",
            "a { background: url('foo'); }",
            "a[id='foo'] {}",
            "a::before { content: 'foo\"horse\"cow'; }",
            "@import 'foo\"horse\"cow.css'",
            "a[foo='foo\"horse\"cow'] {}",
            "a { /* \"horse\" */ }",
            "a[b=#{c}][d=\"e\"] { }",
        ];
        let fail = vec![
            reject_start(
                "a { b: URL(a\"b\"c); c: \"d\" }",
                Some("a { b: URL(a\"b\"c); c: 'd' }"),
                "Expected single quotes (@stylistic/string-quotes)",
                (1, 23),
            ),
            reject_start(
                "a { b: URL(/*c*/\"a\"); c: \"d\" }",
                Some("a { b: URL(/*c*/\"a\"); c: 'd' }"),
                "Expected single quotes (@stylistic/string-quotes)",
                (1, 26),
            ),
            reject_start(
                "a { b: url(\u{b}\"a\"); c: \"d\" }",
                Some("a { b: url(\u{b}\"a\"); c: 'd' }"),
                "Expected single quotes (@stylistic/string-quotes)",
                (1, 22),
            ),
            reject_start(
                "a { b: u\\rl(a\"b\"c); c: \"d\" }",
                Some("a { b: u\\rl(a\"b\"c); c: 'd' }"),
                "Expected single quotes (@stylistic/string-quotes)",
                (1, 24),
            ),
            reject_start(
                "a { b: \\75 rl(\"a\"); }",
                Some("a { b: \\75 rl('a'); }"),
                "Expected single quotes (@stylistic/string-quotes)",
                (1, 15),
            ),
            reject_start(
                "a { b: \\61 url(a\"b\"c); }",
                Some("a { b: \\61 url(a'b'c); }"),
                "Expected single quotes (@stylistic/string-quotes)",
                (1, 17),
            ),
            reject_start(
                "a { b: \\61\nurl(a\"b\"c); }",
                Some("a { b: \\61\nurl(a'b'c); }"),
                "Expected single quotes (@stylistic/string-quotes)",
                (2, 6),
            ),
            reject_start(
                "[title=\":extend(x)\"] {}",
                Some("[title=':extend(x)'] {}"),
                "Expected single quotes (@stylistic/string-quotes)",
                (1, 8),
            ),
            reject_start(
                "[title=\"#{a}\"] {}",
                Some("[title='#{a}'] {}"),
                "Expected single quotes (@stylistic/string-quotes)",
                (1, 8),
            ),
            reject_start(
                "a::before { content: \"foo\"; }",
                Some("a::before { content: 'foo'; }"),
                "Expected single quotes (@stylistic/string-quotes)",
                (1, 22),
            ),
            reject_start(
                "a::before\n{\n  content: \"foo\";\n}",
                Some("a::before\n{\n  content: 'foo';\n}"),
                "Expected single quotes (@stylistic/string-quotes)",
                (3, 12),
            ),
            reject_start(
                "a[id=\"foo\"] {}",
                Some("a[id='foo'] {}"),
                "Expected single quotes (@stylistic/string-quotes)",
                (1, 6),
            ),
            reject_start(
                ".foo /* x */ [title=\"y\"] {}",
                Some(".foo /* x */ [title='y'] {}"),
                "Expected single quotes (@stylistic/string-quotes)",
                (1, 21),
            ),
            reject_start(
                "[title=\"y\"] /* x */ {}",
                Some("[title='y'] /* x */ {}"),
                "Expected single quotes (@stylistic/string-quotes)",
                (1, 8),
            ),
            reject_starts(
                ".foo /* x */ [title=\"y\"], .bar /* z */ [id=\"w\"] {}",
                Some(".foo /* x */ [title='y'], .bar /* z */ [id='w'] {}"),
                vec![
                    ("Expected single quotes (@stylistic/string-quotes)", (1, 21)),
                    ("Expected single quotes (@stylistic/string-quotes)", (1, 44)),
                ],
            ),
            reject_start(
                "a[ id=\"foo\" ] {}",
                Some("a[ id='foo' ] {}"),
                "Expected single quotes (@stylistic/string-quotes)",
                (1, 7),
            ),
            reject_start(
                "a\n{ background: url(\"foo\"); }",
                Some("a\n{ background: url('foo'); }"),
                "Expected single quotes (@stylistic/string-quotes)",
                (2, 19),
            ),
            reject_start(
                "a { --config: //cdn.example.com/a.png \"fallback\"; }",
                Some("a { --config: //cdn.example.com/a.png 'fallback'; }"),
                "Expected single quotes (@stylistic/string-quotes)",
                (1, 39),
            ),
            reject_start(
                "@import \"base.css\"",
                Some("@import 'base.css'"),
                "Expected single quotes (@stylistic/string-quotes)",
                (1, 9),
            ),
            reject_start(
                "a { b: url (\"a\") }",
                Some("a { b: url ('a') }"),
                "Expected single quotes (@stylistic/string-quotes)",
                (1, 13),
            ),
            reject_start(
                "a { b: aurl (a\"b\"c); }",
                Some("a { b: aurl (a'b'c); }"),
                "Expected single quotes (@stylistic/string-quotes)",
                (1, 15),
            ),
            reject_start(
                "a { b: url (a\"b\"c); }",
                Some("a { b: url (a'b'c); }"),
                "Expected single quotes (@stylistic/string-quotes)",
                (1, 14),
            ),
            reject_start(
                "a { b: url } @media (c\"d\"e) { f: g }",
                Some("a { b: url } @media (c'd'e) { f: g }"),
                "Expected single quotes (@stylistic/string-quotes)",
                (1, 23),
            ),
            reject_start(
                "@charset \"utf-8\";\n@CHARSET 'utf-8';\n@charset  \"utf-8\" ;",
                Some("@charset \"utf-8\";\n@CHARSET 'utf-8';\n@charset  \"utf-8\" ;"),
                "The \"@stylistic/\" rules pass over \"@charset\"; enable the \"at-charset-rule-no-invalid\" rule to have its spelling checked (@stylistic/string-quotes)",
                (1, 1),
            ),
        ];
        Tester::new("@stylistic/string-quotes", json!(["single"]), pass, fail)
            .with_fix(true)
            .test();
    }
    #[test]
    fn stylelint_css_double() {
        let pass = vec![
            "",
            "a {}",
            "@import url(foo.css);",
            "a { color: pink; }",
            "a::before { content: \"foo\"; }",
            "a { background: url(\"foo\"); }",
            "a[id=\"foo\"] {}",
            "a::before { content: \"foo'horse'cow\"; }",
            "@import \"foo'horse'cow.css\"",
            "a[foo=\"foo'horse'cow\"] {}",
            "a { /* 'horse' */ }",
        ];
        let fail = vec![
            reject_start(
                "a::before { content: 'foo'; }",
                Some("a::before { content: \"foo\"; }"),
                "Expected double quotes (@stylistic/string-quotes)",
                (1, 22),
            ),
            reject_start(
                "a::before\n{\n  content: 'foo';\n}",
                Some("a::before\n{\n  content: \"foo\";\n}"),
                "Expected double quotes (@stylistic/string-quotes)",
                (3, 12),
            ),
            reject_start(
                "a[id='foo'] {}",
                Some("a[id=\"foo\"] {}"),
                "Expected double quotes (@stylistic/string-quotes)",
                (1, 6),
            ),
            reject_start(
                "a { background: url('foo'); }",
                Some("a { background: url(\"foo\"); }"),
                "Expected double quotes (@stylistic/string-quotes)",
                (1, 21),
            ),
            reject_start(
                "a { b: \\75 rl(a'b'c); c: 'd' }",
                Some("a { b: \\75 rl(a'b'c); c: \"d\" }"),
                "Expected double quotes (@stylistic/string-quotes)",
                (1, 26),
            ),
            reject_start(
                "@import 'base.css'",
                Some("@import \"base.css\""),
                "Expected double quotes (@stylistic/string-quotes)",
                (1, 9),
            ),
            reject_starts(
                "a {\n\tcontent: 'x' /* c */ 'y';\n}",
                Some("a {\n\tcontent: \"x\" /* c */ \"y\";\n}"),
                vec![
                    ("Expected double quotes (@stylistic/string-quotes)", (2, 11)),
                    ("Expected double quotes (@stylistic/string-quotes)", (2, 23)),
                ],
            ),
            reject_start(
                "@import 'x' /* c */ screen;",
                Some("@import \"x\" /* c */ screen;"),
                "Expected double quotes (@stylistic/string-quotes)",
                (1, 9),
            ),
            reject_start(
                "a { b: 'a' /*/ 'x' */ 3; }",
                Some("a { b: \"a\" /*/ 'x' */ 3; }"),
                "Expected double quotes (@stylistic/string-quotes)",
                (1, 8),
            ),
            reject_starts(
                "@import 'a' /*/ 'x' */ 'b';",
                Some("@import \"a\" /*/ 'x' */ \"b\";"),
                vec![
                    ("Expected double quotes (@stylistic/string-quotes)", (1, 9)),
                    ("Expected double quotes (@stylistic/string-quotes)", (1, 24)),
                ],
            ),
            reject_start(
                "a { b: url(\"a\" /*/ 'x' */) 'y'; }",
                Some("a { b: url(\"a\" /*/ 'x' */) \"y\"; }"),
                "Expected double quotes (@stylistic/string-quotes)",
                (1, 28),
            ),
        ];
        Tester::new("@stylistic/string-quotes", json!(["double"]), pass, fail)
            .with_fix(true)
            .test();
    }
    #[test]
    fn stylelint_css_single_without_avoid_escape() {
        let fail = vec![
            reject_start(
                "a::before { content: \"foo'horse'cow\"; }",
                None,
                "Expected single quotes (@stylistic/string-quotes)",
                (1, 22),
            ),
            reject_start(
                "@import \"foo'horse'cow.css\";",
                None,
                "Expected single quotes (@stylistic/string-quotes)",
                (1, 9),
            ),
            reject_start(
                "a[foo=\"foo'horse'cow\"] {}",
                None,
                "Expected single quotes (@stylistic/string-quotes)",
                (1, 7),
            ),
        ];
        Tester::new(
            "@stylistic/string-quotes",
            json!(["single", {"avoidEscape": false}]),
            [],
            fail,
        )
        .test();
    }
    #[test]
    fn stylelint_css_double_without_avoid_escape() {
        let fail = vec![
            reject_start(
                "a::before { content: 'foo\"horse\"cow'; }",
                None,
                "Expected double quotes (@stylistic/string-quotes)",
                (1, 22),
            ),
            reject_start(
                "@import 'foo\"horse\"cow.css';",
                None,
                "Expected double quotes (@stylistic/string-quotes)",
                (1, 9),
            ),
            reject_start(
                "a[foo='foo\"horse\"cow'] {}",
                None,
                "Expected double quotes (@stylistic/string-quotes)",
                (1, 7),
            ),
        ];
        Tester::new(
            "@stylistic/string-quotes",
            json!(["double", {"avoidEscape": false}]),
            [],
            fail,
        )
        .test();
    }
    #[test]
    fn stylelint_scss_double() {
        let pass = vec![
            "a {\n  // 'horse'\n}",
            "@charset 'utf-8';",
            "$m: (\n  \"a\": 1 // don't\n);",
        ];
        let fail = vec![
            reject_start(
                ".a // c\n[title='y'] {}",
                Some(".a // c\n[title=\"y\"] {}"),
                "Expected double quotes (@stylistic/scss/string-quotes)",
                (2, 8),
            ),
            reject_start(
                "[title='y'] // c\n{}",
                Some("[title=\"y\"] // c\n{}"),
                "Expected double quotes (@stylistic/scss/string-quotes)",
                (1, 8),
            ),
            reject_start(
                ".a // \"quoted\"\n[title='y'] {}",
                Some(".a // \"quoted\"\n[title=\"y\"] {}"),
                "Expected double quotes (@stylistic/scss/string-quotes)",
                (2, 8),
            ),
            reject_start(
                "a::before {\n  // 'horse'\n  content: 'thing'; }",
                Some("a::before {\n  // 'horse'\n  content: \"thing\"; }"),
                "Expected double quotes (@stylistic/scss/string-quotes)",
                (3, 12),
            ),
            reject_start(
                "a::before {\n// one\n// two\n// three\n  content: 'thing'; }",
                Some("a::before {\n// one\n// two\n// three\n  content: \"thing\"; }"),
                "Expected double quotes (@stylistic/scss/string-quotes)",
                (5, 12),
            ),
            reject_start(
                "@mixin foo(\n  /* Comment */\n  $bar: 'baz'\n) {}",
                Some("@mixin foo(\n  /* Comment */\n  $bar: \"baz\"\n) {}"),
                "Expected double quotes (@stylistic/scss/string-quotes)",
                (3, 9),
            ),
            reject_start(
                "$somevar: ( /* This is a comment */\n /* comment here */\n\t'a_property': 0 /* Don't forget this one! */\n)",
                Some(
                    "$somevar: ( /* This is a comment */\n /* comment here */\n\t\"a_property\": 0 /* Don't forget this one! */\n)",
                ),
                "Expected double quotes (@stylistic/scss/string-quotes)",
                (3, 2),
            ),
            reject_start(
                "$m: (\n  'a': 1 // c\n);",
                Some("$m: (\n  \"a\": 1 // c\n);"),
                "Expected double quotes (@stylistic/scss/string-quotes)",
                (2, 3),
            ),
            reject_start(
                "$m: (\n  // c\n  'a': 1\n);",
                Some("$m: (\n  // c\n  \"a\": 1\n);"),
                "Expected double quotes (@stylistic/scss/string-quotes)",
                (3, 3),
            ),
            reject_start(
                "@include foo(\n  'x' // c\n);",
                Some("@include foo(\n  \"x\" // c\n);"),
                "Expected double quotes (@stylistic/scss/string-quotes)",
                (2, 3),
            ),
            reject_start(
                "@include foo(\n  // c\n  'x'\n);",
                Some("@include foo(\n  // c\n  \"x\"\n);"),
                "Expected double quotes (@stylistic/scss/string-quotes)",
                (3, 3),
            ),
            reject_starts(
                "$m: (\n  'a': 1, // don't\n  'b': 2\n);",
                Some("$m: (\n  \"a\": 1, // don't\n  \"b\": 2\n);"),
                vec![
                    (
                        "Expected double quotes (@stylistic/scss/string-quotes)",
                        (2, 3),
                    ),
                    (
                        "Expected double quotes (@stylistic/scss/string-quotes)",
                        (3, 3),
                    ),
                ],
            ),
            reject_start(
                "$m: (\n  // a /* b\n  'c': 1\n);",
                Some("$m: (\n  // a /* b\n  \"c\": 1\n);"),
                "Expected double quotes (@stylistic/scss/string-quotes)",
                (3, 3),
            ),
            reject_start(
                "$m: (\n  // a */ b\n  'c': 1\n);",
                Some("$m: (\n  // a */ b\n  \"c\": 1\n);"),
                "Expected double quotes (@stylistic/scss/string-quotes)",
                (3, 3),
            ),
            reject_start(
                "a { b: URL(a '/*' b/c) 1px; }",
                Some("a { b: URL(a \"/*\" b/c) 1px; }"),
                "Expected double quotes (@stylistic/scss/string-quotes)",
                (1, 14),
            ),
            reject_start(
                "a { b: \\75 rl( a ')' b ) 1px; }",
                Some("a { b: \\75 rl( a \")\" b ) 1px; }"),
                "Expected double quotes (@stylistic/scss/string-quotes)",
                (1, 18),
            ),
            reject_start(
                "a { background: url(#{map-get($m, a)}//cdn/a.png), url('b.png'); }",
                Some("a { background: url(#{map-get($m, a)}//cdn/a.png), url(\"b.png\"); }"),
                "Expected double quotes (@stylistic/scss/string-quotes)",
                (1, 56),
            ),
            reject_start(
                "a { background: foo(1px//2) format('woff2')\n), url('b.png'); }",
                Some("a { background: foo(1px//2) format('woff2')\n), url(\"b.png\"); }"),
                "Expected double quotes (@stylistic/scss/string-quotes)",
                (2, 8),
            ),
            reject_start(
                "$m: (\n  'http://x': 1 // c\n);",
                Some("$m: (\n  \"http://x\": 1 // c\n);"),
                "Expected double quotes (@stylistic/scss/string-quotes)",
                (2, 3),
            ),
            reject_starts(
                "a {\n\tb: 'a' // 'y'\n\t\t/*/ 'x' */ 'c';\n}",
                Some("a {\n\tb: \"a\" // 'y'\n\t\t/*/ 'x' */ \"c\";\n}"),
                vec![
                    (
                        "Expected double quotes (@stylistic/scss/string-quotes)",
                        (2, 5),
                    ),
                    (
                        "Expected double quotes (@stylistic/scss/string-quotes)",
                        (3, 14),
                    ),
                ],
            ),
            reject_start(
                "a { b: url ( a '),b ) 1px; c: 'd' }",
                Some("a { b: url ( a '),b ) 1px; c: \"d\" }"),
                "Expected double quotes (@stylistic/scss/string-quotes)",
                (1, 31),
            ),
            reject_start(
                "a { b: url( 'a' ) 1px; }",
                Some("a { b: url( \"a\" ) 1px; }"),
                "Expected double quotes (@stylistic/scss/string-quotes)",
                (1, 13),
            ),
            reject_start(
                "a { b: url // c\n} @media (c 'd) 'e' { f: g }",
                Some("a { b: url // c\n} @media (c 'd) \"e\" { f: g }"),
                "Expected double quotes (@stylistic/scss/string-quotes)",
                (2, 17),
            ),
            reject_starts(
                "a { b: #{a // b} 'x' // c\n'e'; }",
                Some("a { b: #{a // b} \"x\" // c\n\"e\"; }"),
                vec![
                    (
                        "Expected double quotes (@stylistic/scss/string-quotes)",
                        (1, 18),
                    ),
                    (
                        "Expected double quotes (@stylistic/scss/string-quotes)",
                        (2, 1),
                    ),
                ],
            ),
        ];
        Tester::new(
            "@stylistic/scss/string-quotes",
            json!(["double"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }
    #[test]
    fn stylelint_less_double() {
        let pass = vec!["a {\n  // 'horse'\n}"];
        let fail = vec![
            reject_start(
                "a::before {\n  // 'horse'\n  content: 'thing'; }",
                Some("a::before {\n  // 'horse'\n  content: \"thing\"; }"),
                "Expected double quotes (@stylistic/less/string-quotes)",
                (3, 12),
            ),
            reject_start(
                "a::before {\n// one\n// two\n// three\n  content: 'thing'; }",
                Some("a::before {\n// one\n// two\n// three\n  content: \"thing\"; }"),
                "Expected double quotes (@stylistic/less/string-quotes)",
                (5, 12),
            ),
            reject_starts(
                "a {\n\tcontent: 'x' /* c */ 'y';\n}",
                Some("a {\n\tcontent: \"x\" /* c */ \"y\";\n}"),
                vec![
                    (
                        "Expected double quotes (@stylistic/less/string-quotes)",
                        (2, 11),
                    ),
                    (
                        "Expected double quotes (@stylistic/less/string-quotes)",
                        (2, 23),
                    ),
                ],
            ),
            reject_start(
                "@foo: 'bar';",
                Some("@foo: \"bar\";"),
                "Expected double quotes (@stylistic/less/string-quotes)",
                (1, 7),
            ),
            reject_start(
                "@foo: (\n\t/* c */\n\t'a'\n);",
                Some("@foo: (\n\t/* c */\n\t\"a\"\n);"),
                "Expected double quotes (@stylistic/less/string-quotes)",
                (3, 2),
            ),
        ];
        Tester::new(
            "@stylistic/less/string-quotes",
            json!(["double"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-less")
        .with_fix(true)
        .test();
    }
    #[test]
    fn stylelint_less_single() {
        let pass = vec![
            "@foo: 'bar', // Some \"comment\"\n  'baz';",
            "a {\n\tcolor: 'bar', // Some \"comment\"\n\t\t'baz';\n}",
            "a {\n\tbackground: image-url(a, // Some \"comment\"\n\t\t'baz');\n}",
            "a {\n\tbackground: @{p}url(x, // Some \"comment\"\n\t\t'baz');\n}",
            "a { background: URL(a\"b\"c); }",
        ];
        let fail = vec![
            reject_start(
                "[title=\":extend(x)\"] {}",
                Some("[title=':extend(x)'] {}"),
                "Expected single quotes (@stylistic/less/string-quotes)",
                (1, 8),
            ),
            reject_start(
                "a {\n\tcolor: \"bar\", // Some \"comment\"\n\t\t'baz';\n}",
                Some("a {\n\tcolor: 'bar', // Some \"comment\"\n\t\t'baz';\n}"),
                "Expected single quotes (@stylistic/less/string-quotes)",
                (2, 9),
            ),
            reject_start(
                "a {\n\tcolor: 'bar', // Some \"comment\"\n\t\t\"baz\";\n}",
                Some("a {\n\tcolor: 'bar', // Some \"comment\"\n\t\t'baz';\n}"),
                "Expected single quotes (@stylistic/less/string-quotes)",
                (3, 3),
            ),
            reject_starts(
                "a {\n\tbackground: url(\"//cdn.example.com/a.png\"), url(\"b.png\"), // Some \"comment\"\n\t\t'baz';\n}",
                Some(
                    "a {\n\tbackground: url('//cdn.example.com/a.png'), url('b.png'), // Some \"comment\"\n\t\t'baz';\n}",
                ),
                vec![
                    (
                        "Expected single quotes (@stylistic/less/string-quotes)",
                        (2, 18),
                    ),
                    (
                        "Expected single quotes (@stylistic/less/string-quotes)",
                        (2, 50),
                    ),
                ],
            ),
            reject_start(
                "a { background: url(//cdn.example.com/a.png), url(\"b.png\"); }",
                Some("a { background: url(//cdn.example.com/a.png), url('b.png'); }"),
                "Expected single quotes (@stylistic/less/string-quotes)",
                (1, 51),
            ),
            reject_start(
                "a { background: url(a.png) /* see //cdn */, url(\"b.png\"); }",
                Some("a { background: url(a.png) /* see //cdn */, url('b.png'); }"),
                "Expected single quotes (@stylistic/less/string-quotes)",
                (1, 49),
            ),
            reject_starts(
                "a { background: url(\"http://x/a)b//c\") \"z\"; }",
                Some("a { background: url('http://x/a)b//c') 'z'; }"),
                vec![
                    (
                        "Expected single quotes (@stylistic/less/string-quotes)",
                        (1, 21),
                    ),
                    (
                        "Expected single quotes (@stylistic/less/string-quotes)",
                        (1, 40),
                    ),
                ],
            ),
            reject_start(
                "a { background: url(a/* unclosed // b) \"z\"; }",
                Some("a { background: url(a/* unclosed // b) 'z'; }"),
                "Expected single quotes (@stylistic/less/string-quotes)",
                (1, 40),
            ),
            reject_start(
                "a { content: \"it's\" // c \"q\"\n  \"z\"; }",
                Some("a { content: \"it's\" // c \"q\"\n  'z'; }"),
                "Expected single quotes (@stylistic/less/string-quotes)",
                (2, 3),
            ),
            reject_start(
                "a { background: url(a\\)//b.png) \"c\"; }",
                Some("a { background: url(a\\)//b.png) 'c'; }"),
                "Expected single quotes (@stylistic/less/string-quotes)",
                (1, 33),
            ),
            reject_start(
                "a { background: url(a) /* ) */ \"c\"; }",
                Some("a { background: url(a) /* ) */ 'c'; }"),
                "Expected single quotes (@stylistic/less/string-quotes)",
                (1, 32),
            ),
            reject_starts(
                "a { content: \"x\\\"y\" \"//z\" \"w\"; }",
                Some("a { content: 'x\\\"y' '//z' 'w'; }"),
                vec![
                    (
                        "Expected single quotes (@stylistic/less/string-quotes)",
                        (1, 14),
                    ),
                    (
                        "Expected single quotes (@stylistic/less/string-quotes)",
                        (1, 21),
                    ),
                    (
                        "Expected single quotes (@stylistic/less/string-quotes)",
                        (1, 27),
                    ),
                ],
            ),
        ];
        Tester::new(
            "@stylistic/less/string-quotes",
            json!(["single"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-less")
        .with_fix(true)
        .test();
    }
    #[test]
    fn stylelint_less_double_comments() {
        let pass = vec!["a {\n\tcolor: \"bar\", // Some 'comment'\n\t\t\"baz\";\n}"];
        let fail = vec![
            reject_start(
                "a {\n\tcolor: 'bar', // Some 'comment'\n\t\t\"baz\";\n}",
                Some("a {\n\tcolor: \"bar\", // Some 'comment'\n\t\t\"baz\";\n}"),
                "Expected double quotes (@stylistic/less/string-quotes)",
                (2, 9),
            ),
            reject_starts(
                "a {\n\tcolor: 'x', // a ' b\n\t\t'y', // c ' d\n\t\t'z';\n}",
                Some("a {\n\tcolor: \"x\", // a ' b\n\t\t\"y\", // c ' d\n\t\t\"z\";\n}"),
                vec![
                    (
                        "Expected double quotes (@stylistic/less/string-quotes)",
                        (2, 9),
                    ),
                    (
                        "Expected double quotes (@stylistic/less/string-quotes)",
                        (3, 3),
                    ),
                    (
                        "Expected double quotes (@stylistic/less/string-quotes)",
                        (4, 3),
                    ),
                ],
            ),
        ];
        Tester::new(
            "@stylistic/less/string-quotes",
            json!(["double"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-less")
        .with_fix(true)
        .test();
    }
    #[test]
    fn stylelint_less_single_in_html() {
        let pass = vec![
            "<style lang=\"less\">\na {\n\tcolor: 'bar', // Some \"comment\"\n\t\t'baz';\n}\n</style>",
        ];
        let fail = vec![
            reject_start(
                "<style lang=\"less\">\na {\n\tcolor: \"bar\", // Some \"comment\"\n\t\t'baz';\n}\n</style>",
                Some(
                    "<style lang=\"less\">\na {\n\tcolor: 'bar', // Some \"comment\"\n\t\t'baz';\n}\n</style>",
                ),
                "Expected single quotes (@stylistic/less/string-quotes)",
                (3, 9),
            ),
            reject_start(
                "<style lang=\"less\">\na { color: 'x', // c \"q\"\n\t'y'; }\n</style>\n<style>\nb { --u: //cdn/x \"z\"; }\n</style>",
                Some(
                    "<style lang=\"less\">\na { color: 'x', // c \"q\"\n\t'y'; }\n</style>\n<style>\nb { --u: //cdn/x 'z'; }\n</style>",
                ),
                "Expected single quotes (@stylistic/less/string-quotes)",
                (6, 18),
            ),
        ];
        Tester::new(
            "@stylistic/less/string-quotes",
            json!(["single"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-html")
        .with_fix(true)
        .test();
    }

    /// Runs an SCSS fix with the rule under test beside another stylistic rule,
    /// mirroring upstream's `fix()` helper for the multi-rule cases.
    fn fix_with_rules(code: &str, rules: Value) -> String {
        use crate::{
            LintPatch,
            config::{Config, ConfigStore},
            lint::{DisableScope, LintOptions},
            project::fix::lint_and_fix_with,
        };

        let config_json = json!({ "rules": rules });
        let config = Config::from_json_str(&config_json.to_string()).expect("valid test config");
        let store = ConfigStore::new(config, LintPatch::default());
        let resolved = store.resolve(None);
        let (fixed, _) = lint_and_fix_with(
            code,
            oxc_css_parser::Syntax::Scss,
            resolved.rule_set(),
            false,
            &LintOptions::default(),
            &DisableScope::default(),
        );
        fixed
    }

    #[test]
    fn scss_fixes_value_another_rule_wrote_prefix_into() {
        let fixed = fix_with_rules(
            "a { --b:'x' // c\n  'y'; }\n",
            json!({
                "@stylistic/scss/declaration-colon-space-after": "always",
                "@stylistic/scss/string-quotes": "double",
            }),
        );
        assert_eq!(fixed, "a { --b: \"x\" // c\n  \"y\"; }\n");
    }

    #[test]
    fn scss_fixes_value_another_rule_was_asked_to_take_line_break_out_of() {
        let fixed = fix_with_rules(
            "a {\n  b: 'x', // c\n     'y';\n}\n",
            json!({
                "@stylistic/scss/value-list-comma-newline-after": "never-multi-line",
                "@stylistic/scss/string-quotes": "double",
            }),
        );
        assert_eq!(fixed, "a {\n  b: \"x\", // c\n     \"y\";\n}\n");
    }

    #[test]
    fn scss_fixes_value_another_rule_wrote_inside() {
        let fixed = fix_with_rules(
            "a {\n  b: #FFF 'x', // c\n     'y';\n}\n",
            json!({
                "@stylistic/scss/color-hex-case": "lower",
                "@stylistic/scss/string-quotes": "double",
            }),
        );
        assert_eq!(fixed, "a {\n  b: #fff \"x\", // c\n     \"y\";\n}\n");
    }
}
