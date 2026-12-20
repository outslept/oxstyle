//! Requires or disallows whitespace inside the parentheses of pseudo-class arguments
//! (`@stylistic/selector-pseudo-class-parentheses-space-inside`).
//!
//! Ported from stylelint-stylistic. Checks every pseudo argument list with at least one
//! node, including nested pseudo-classes and pseudo-elements. Messages point at the first
//! character inside `(` or the last character inside `)`. Fixes replace the adjacent CSS
//! whitespace run with one space or nothing, leaving comments in place.
//!
//! Args whose whitespace is empty-argument trivia are skipped like upstream's unstable
//! pseudo-argument guard; a closing run that ends inside a `//` comment is left alone, and
//! `"never"` does not report a closing space in a multi-line argument list.

use serde_json::Value;

use super::common::{report_charset_warning, span, tree};
use super::selector_attribute_brackets_space_inside::{
    css_escape_end, edit_keeps_escaped_character, is_line_comment_syntax,
    is_standard_rule_selector, leading_css_whitespace_len, selector_search_copy,
    skip_block_comment, skip_line_comment, skip_string_end, trailing_css_whitespace_len,
};
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Require a single space or disallow whitespace inside the parentheses of pseudo-class selectors.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/selector-pseudo-class-parentheses-space-inside/README.md>
    ///
    /// ### What it does
    ///
    /// With `"always"`, requires a literal space after `(` and before `)`; two or more
    /// spaces also satisfy the check. With `"never"`, forbids whitespace after `(` and
    /// before `)` on single-line argument lists. Empty arguments have no inside to space
    /// out, and a trailing empty argument skips the closing check.
    ///
    /// ### Why is this bad?
    ///
    /// Inconsistent spacing inside pseudo-class parentheses makes selectors harder to read.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for `"always"`:
    ///
    /// ```css
    /// input:not([type="submit"]) {}
    /// input:not([type="submit"] ) {}
    /// ```
    ///
    /// Examples of **correct** code for `"always"`:
    ///
    /// ```css
    /// input:not( [type="submit"] ) {}
    /// ```
    ///
    /// Examples of **incorrect** code for `"never"`:
    ///
    /// ```css
    /// input:not( [type="submit"] ) {}
    /// ```
    ///
    /// Examples of **correct** code for `"never"`:
    ///
    /// ```css
    /// input:not([type="submit"]) {}
    /// ```
    "@stylistic/selector-pseudo-class-parentheses-space-inside", style, fix = fix;
    #[derive(Debug, Clone, Copy)]
    pub struct StylisticSelectorPseudoClassParenthesesSpaceInside {
        /// `true` for `"always"`, `false` for `"never"`.
        always: bool,
    }
}

impl CssRule for StylisticSelectorPseudoClassParenthesesSpaceInside {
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
            let selector_span = if let Some((_, selector_span)) = node.rule_selector() {
                selector_span
            } else {
                // The AST parser can classify a selector with a comment directly after `(` as
                // a nested declaration; recover the prelude so the rule still sees the rule.
                if node.is_at_rule() || node.is_comment() {
                    continue;
                }
                let Some(open) = node.open_brace else {
                    continue;
                };
                if open <= node.start {
                    continue;
                }
                let recovered = oxc_css_parser::Span {
                    start: node.start,
                    end: open,
                };
                let prelude = ctx.slice(recovered).trim();
                if prelude.is_empty() || prelude.ends_with(':') || prelude.starts_with('@') {
                    continue;
                }
                recovered
            };
            let raw = ctx.slice(selector_span);
            let trimmed = raw.trim();
            if trimmed.is_empty() || !is_standard_rule_selector(syntax, trimmed) {
                continue;
            }
            if !trimmed.contains('(') {
                continue;
            }
            let leading = raw.len() - raw.trim_start().len();
            let base = selector_span.start as usize + leading;
            let selector = trimmed;
            // Skip selectors whose whitespace sits at an empty comma argument; upstream's
            // UNSTABLE_PSEUDO_ARGUMENT regex treats that whitespace as parser-specific.
            if is_unstable_pseudo_argument(selector) {
                continue;
            }
            // Pseudo nodes are visited outer first, then their nested arguments.
            let pseudos = collect_pseudos(selector, syntax);
            for pseudo in pseudos {
                if pseudo.close_paren == 0 || pseudo.close_paren <= pseudo.open_paren {
                    continue;
                }
                let inner_start = pseudo.open_paren + 1;
                let inner_end = pseudo.close_paren;
                let param = &selector[inner_start..inner_end];
                let (_search_string, run_string) = selector_search_copy(param);
                // Only whitespace-only leading or trailing comma arguments have no node,
                // matching postcss-selector-parser's first/last node walk.
                let segments = split_top_level_commas(param, syntax);
                let first_node = segments
                    .first()
                    .is_some_and(|&(start, end)| segment_has_node(&param[start..end]));
                let last_node = segments
                    .last()
                    .is_some_and(|&(start, end)| segment_has_node(&param[start..end]));
                // PostCSS counts lines by line feed alone; form feeds stay single-line.
                let multiline = param.as_bytes().contains(&b'\n');

                if first_node {
                    // Parity: only a literal space counts as present; tabs and newlines do not.
                    let next_char_is_space = param.starts_with(' ');
                    let open_index = inner_start;
                    let run_len = leading_css_whitespace_len(&run_string);
                    let fix = Some(Fix::single(
                        span(base + open_index, base + open_index + run_len),
                        written,
                    ));
                    if next_char_is_space && !self.always {
                        ctx.report_with_fix(
                            Self::NAME,
                            span(base + open_index, base + open_index),
                            "Unexpected whitespace after \"(\"",
                            fix,
                        );
                    } else if !next_char_is_space && self.always {
                        ctx.report_with_fix(
                            Self::NAME,
                            span(base + open_index, base + open_index),
                            "Expected single space after \"(\"",
                            fix,
                        );
                    }
                }

                // A closing run ending a `//` comment is skipped: either option would write
                // the `)` into the comment.
                let closing_suppressed = last_node
                    && inline_comment_closes_argument(selector, syntax, inner_start, param);
                if last_node && !closing_suppressed {
                    let prev_char_is_space = run_string.ends_with(' ');
                    let close_index = inner_end.saturating_sub(1);
                    let run_len = trailing_css_whitespace_len(&run_string);
                    let edit_start = inner_end.saturating_sub(run_len);
                    let edit_end = inner_end;
                    // Withhold a closing fix behind an odd backslash run when it would change
                    // the escaped character (for example before a line break).
                    let keeps_escape =
                        edit_keeps_escaped_character(selector, edit_start, edit_end, written);
                    let fix = keeps_escape
                        .then(|| Fix::single(span(base + edit_start, base + edit_end), written));
                    // `never` spares a closing space when a line feed makes the arguments
                    // multi-line.
                    if prev_char_is_space && !self.always && !multiline {
                        ctx.report_with_fix(
                            Self::NAME,
                            span(base + close_index, base + close_index),
                            "Unexpected whitespace before \")\"",
                            fix,
                        );
                    } else if !prev_char_is_space && self.always {
                        ctx.report_with_fix(
                            Self::NAME,
                            span(base + close_index, base + close_index),
                            "Expected single space before \")\"",
                            fix,
                        );
                    }
                }
            }
        }
    }
}

/// Parentheses of one pseudo node that has an argument list.
#[derive(Debug, Clone, Copy)]
struct PseudoInfo {
    /// Byte index of `(`.
    open_paren: usize,
    /// Byte index of the matching `)`.
    close_paren: usize,
}

/// Collects pseudo argument lists in walk order: outer pseudo, then nested arguments.
fn collect_pseudos(selector: &str, syntax: oxc_css_parser::Syntax) -> Vec<PseudoInfo> {
    let mut out = Vec::new();
    collect_pseudos_range(selector, syntax, 0, selector.len(), &mut out);
    out
}

/// Walks `selector[start..end]` skipping strings, comments, escapes and attribute blocks.
fn collect_pseudos_range(
    selector: &str,
    syntax: oxc_css_parser::Syntax,
    start: usize,
    end: usize,
    out: &mut Vec<PseudoInfo>,
) {
    let bytes = selector.as_bytes();
    let limit = end.min(bytes.len());
    let mut cursor = start;
    while cursor < limit {
        match bytes[cursor] {
            b'\\' => cursor = css_escape_end(selector, cursor),
            b'/' if bytes.get(cursor + 1) == Some(&b'*') => {
                cursor = skip_block_comment(selector, cursor);
            }
            b'/' if bytes.get(cursor + 1) == Some(&b'/') && is_line_comment_syntax(syntax) => {
                cursor = skip_line_comment(selector, cursor);
            }
            b'"' | b'\'' => cursor = skip_string_end(selector, cursor),
            b'[' => cursor = skip_attribute_block(selector, cursor, syntax),
            b':' => {
                let mut name_start = cursor + 1;
                if bytes.get(name_start) == Some(&b':') {
                    name_start += 1;
                }
                let name_end = crate::utils::skip_ident_with_escapes(selector, name_start);
                if name_end == name_start {
                    cursor = name_start;
                    continue;
                }
                if bytes.get(name_end) == Some(&b'(')
                    && let Some(close) = find_matching_paren(selector, name_end, limit, syntax)
                {
                    out.push(PseudoInfo {
                        open_paren: name_end,
                        close_paren: close,
                    });
                    collect_pseudos_range(selector, syntax, name_end + 1, close, out);
                    cursor = close + 1;
                    continue;
                }
                cursor = name_end;
            }
            _ => cursor += 1,
        }
    }
}

/// Skips an attribute selector block starting at `[` so colons inside it are not pseudos.
fn skip_attribute_block(selector: &str, start: usize, syntax: oxc_css_parser::Syntax) -> usize {
    let bytes = selector.as_bytes();
    let mut cursor = start + 1;
    let mut depth = 1usize;
    while cursor < bytes.len() && depth > 0 {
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
    cursor
}

/// Finds the `)` balancing the `(` at `open`, skipping nested groups and inert text.
fn find_matching_paren(
    selector: &str,
    open: usize,
    limit: usize,
    syntax: oxc_css_parser::Syntax,
) -> Option<usize> {
    let bytes = selector.as_bytes();
    let mut cursor = open;
    let mut depth = 0usize;
    let end = limit.min(bytes.len());
    while cursor < end {
        match bytes[cursor] {
            b'\\' => cursor = css_escape_end(selector, cursor),
            b'/' if bytes.get(cursor + 1) == Some(&b'*') => {
                cursor = skip_block_comment(selector, cursor);
            }
            b'/' if bytes.get(cursor + 1) == Some(&b'/') && is_line_comment_syntax(syntax) => {
                cursor = skip_line_comment(selector, cursor);
            }
            b'"' | b'\'' => cursor = skip_string_end(selector, cursor),
            b'[' => cursor = skip_attribute_block(selector, cursor, syntax),
            b'(' => {
                depth += 1;
                cursor += 1;
            }
            b')' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(cursor);
                }
                cursor += 1;
            }
            _ => cursor += 1,
        }
    }
    None
}

/// Matches upstream `UNSTABLE_PSEUDO_ARGUMENT`: whitespace at an empty comma argument or
/// an empty parenthesis pair, where the parser keeps whitespace the rule used to skip.
fn is_unstable_pseudo_argument(selector: &str) -> bool {
    let bytes = selector.as_bytes();
    let mut cursor = 0usize;
    while cursor < bytes.len() {
        match bytes[cursor] {
            b'(' => {
                let after = skip_js_whitespace(selector, cursor + 1);
                if after > cursor + 1 && matches!(bytes.get(after), Some(b')') | Some(b',')) {
                    return true;
                }
                if let Some(close) = selector[cursor + 1..].find(')') {
                    let inner = &selector[cursor + 1..cursor + 1 + close];
                    if inner.contains(",,") {
                        return true;
                    }
                }
            }
            b',' => {
                let after = skip_js_whitespace(selector, cursor + 1);
                if after > cursor + 1 && matches!(bytes.get(after), Some(b')') | Some(b',')) {
                    return true;
                }
            }
            b')' => {
                let after = skip_js_whitespace(selector, cursor + 1);
                if after > cursor + 1 && bytes.get(after) == Some(&b',') {
                    let next = skip_js_whitespace(selector, after + 1);
                    if next > after + 1 && bytes.get(next) == Some(&b',') {
                        return true;
                    }
                }
            }
            _ => {}
        }
        cursor += 1;
    }
    false
}

/// Advances past JavaScript `\s` characters, as the upstream regex does.
fn skip_js_whitespace(text: &str, start: usize) -> usize {
    let mut cursor = start;
    while cursor < text.len() {
        let Some(ch) = text[cursor..].chars().next() else {
            break;
        };
        if !crate::utils::is_js_whitespace(ch) {
            break;
        }
        cursor += ch.len_utf8();
    }
    cursor
}

/// Splits a pseudo argument list on commas outside nested parentheses, brackets,
/// strings, comments and escapes.
fn split_top_level_commas(text: &str, syntax: oxc_css_parser::Syntax) -> Vec<(usize, usize)> {
    let bytes = text.as_bytes();
    let mut segments = Vec::new();
    let mut cursor = 0usize;
    let mut segment_start = 0usize;
    let mut paren_depth = 0usize;
    let mut bracket_depth = 0usize;
    while cursor < bytes.len() {
        match bytes[cursor] {
            b'\\' => cursor = css_escape_end(text, cursor),
            b'/' if bytes.get(cursor + 1) == Some(&b'*') => {
                cursor = skip_block_comment(text, cursor);
            }
            b'/' if bytes.get(cursor + 1) == Some(&b'/') && is_line_comment_syntax(syntax) => {
                cursor = skip_line_comment(text, cursor);
                continue;
            }
            b'"' | b'\'' => cursor = skip_string_end(text, cursor),
            b'[' => {
                bracket_depth += 1;
                cursor += 1;
            }
            b']' => {
                bracket_depth = bracket_depth.saturating_sub(1);
                cursor += 1;
            }
            b'(' => {
                paren_depth += 1;
                cursor += 1;
            }
            b')' => {
                paren_depth = paren_depth.saturating_sub(1);
                cursor += 1;
            }
            b',' if paren_depth == 0 && bracket_depth == 0 => {
                segments.push((segment_start, cursor));
                segment_start = cursor + 1;
                cursor += 1;
            }
            _ => cursor += 1,
        }
    }
    segments.push((segment_start, bytes.len()));
    segments
}

/// Whether a comma-separated argument contains anything beyond whitespace.
fn segment_has_node(segment: &str) -> bool {
    segment
        .chars()
        .any(|ch| !crate::utils::is_js_whitespace(ch))
}

/// Whether the last non-whitespace character of `param` lies in a `//` comment.
fn inline_comment_closes_argument(
    selector: &str,
    syntax: oxc_css_parser::Syntax,
    inner_start: usize,
    param: &str,
) -> bool {
    if !is_line_comment_syntax(syntax) {
        return false;
    }
    let trimmed_len = param.trim_end_matches(crate::utils::is_js_whitespace).len();
    if trimmed_len == 0 {
        return false;
    }
    let position = inner_start + trimmed_len;
    let bytes = selector.as_bytes();
    let mut cursor = 0usize;
    while cursor < bytes.len() {
        match bytes[cursor] {
            b'\\' => cursor = css_escape_end(selector, cursor),
            b'/' if bytes.get(cursor + 1) == Some(&b'*') => {
                cursor = skip_block_comment(selector, cursor);
            }
            b'"' | b'\'' => cursor = skip_string_end(selector, cursor),
            b'/' if bytes.get(cursor + 1) == Some(&b'/') => {
                let end = skip_line_comment(selector, cursor);
                if cursor < position && position <= end {
                    return true;
                }
                cursor = end;
            }
            _ => cursor += 1,
        }
    }
    false
}

crate::impl_rule_runner!(StylisticSelectorPseudoClassParenthesesSpaceInside, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::tester::{ExpectedWarning, FailCase, Tester, reject_start};

    const NAME: &str = "@stylistic/selector-pseudo-class-parentheses-space-inside";
    const SCSS_NAME: &str = "@stylistic/scss/selector-pseudo-class-parentheses-space-inside";

    const EXPECTED_OPENING: &str = "Expected single space after \"(\"";
    const REJECTED_OPENING: &str = "Unexpected whitespace after \"(\"";
    const EXPECTED_CLOSING: &str = "Expected single space before \")\"";
    const REJECTED_CLOSING: &str = "Unexpected whitespace before \")\"";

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
            "input:not( [type='submit'] ) { }",
            "input:not( [type='submit'], [type='text'] ) { }",
            "input:not(  [type='submit'], [type='text']  ) { }",
            "p:lang( it ) { }",
            "section:not( :has( h1, h2 ) ) { }",
            "input:not( [type='radio'] ):not( [type='checkbox'] ) { }",
            "a:hover:not( .active ) { }",
            ":root { --foo: 1px; }",
            "html { --foo: 1px; }",
            ":root { --custom-property-set: {} }",
            "html { --custom-property-set: {} }",
            "a[b=#{c}] { }",
            "a:not() { }",
            "a:not( ) { }",
            "a:is() { }",
            "a:nth-child() { }",
            "a:not( ,b ) { }",
            "a:not( ,b) { }",
            "a:not(b, ) { }",
            "a:not(b, ):is(c) { }",
            "a::part() { }",
            "a:not( /**/ ) { }",
            "a:not( /**/ /**/ ) { }",
            "a:not( /*c*/ ):is( b ) { }",
            "a:not(b, ,c) { }",
            "a:not(/*c*/ ,,d), e:not(f) { }",
        ];
        let fail = [
            reject_start(
                "a:not( b\\ ) {}",
                Some("a:not( b\\  ) {}"),
                EXPECTED_CLOSING,
                (1, 10),
            ),
            reject_start("a:not( b\\\n) {}", None, EXPECTED_CLOSING, (1, 10)),
            reject_starts(
                "a:not(b\\\t) {}",
                Some("a:not( b\\\t ) {}"),
                vec![(EXPECTED_OPENING, (1, 7)), (EXPECTED_CLOSING, (1, 9))],
            ),
            reject_start(
                "input:not([type='submit'] ) { }",
                Some("input:not( [type='submit'] ) { }"),
                EXPECTED_OPENING,
                (1, 11),
            ),
            reject_start(
                "input:not( [type='submit']) { }",
                Some("input:not( [type='submit'] ) { }"),
                EXPECTED_CLOSING,
                (1, 26),
            ),
            reject_start(
                "input:not([type='submit'], [type='text'] ) { }",
                Some("input:not( [type='submit'], [type='text'] ) { }"),
                EXPECTED_OPENING,
                (1, 11),
            ),
            reject_start(
                "input:not( [type='submit'], [type='text']) { }",
                Some("input:not( [type='submit'], [type='text'] ) { }"),
                EXPECTED_CLOSING,
                (1, 41),
            ),
            reject_start(
                "input:not(  [type='submit']) { }",
                Some("input:not(  [type='submit'] ) { }"),
                EXPECTED_CLOSING,
                (1, 27),
            ),
            reject_start(
                "section:not(:has( h1, h2 ) ) { }",
                Some("section:not( :has( h1, h2 ) ) { }"),
                EXPECTED_OPENING,
                (1, 13),
            ),
            reject_start(
                "section:not( :has( h1, h2 )) { }",
                Some("section:not( :has( h1, h2 ) ) { }"),
                EXPECTED_CLOSING,
                (1, 27),
            ),
            reject_start(
                "section:not( :has(h1, h2 ) ) { }",
                Some("section:not( :has( h1, h2 ) ) { }"),
                EXPECTED_OPENING,
                (1, 19),
            ),
            reject_start(
                ":matches( a, ul, :has(h1, h2 ) ) { }",
                Some(":matches( a, ul, :has( h1, h2 ) ) { }"),
                EXPECTED_OPENING,
                (1, 23),
            ),
            reject_start(
                "section:not( :has( h1, h2) ) { }",
                Some("section:not( :has( h1, h2 ) ) { }"),
                EXPECTED_CLOSING,
                (1, 25),
            ),
            reject_starts(
                "section:not(:has(h1, h2)) { }",
                Some("section:not( :has( h1, h2 ) ) { }"),
                vec![
                    (EXPECTED_OPENING, (1, 13)),
                    (EXPECTED_CLOSING, (1, 24)),
                    (EXPECTED_OPENING, (1, 18)),
                    (EXPECTED_CLOSING, (1, 23)),
                ],
            ),
            reject_start(
                "input:not([type='radio'] ):not( [type='checkbox'] ) { }",
                Some("input:not( [type='radio'] ):not( [type='checkbox'] ) { }"),
                EXPECTED_OPENING,
                (1, 11),
            ),
            reject_start(
                "input:not( [type='radio']):not( [type='checkbox'] ) { }",
                Some("input:not( [type='radio'] ):not( [type='checkbox'] ) { }"),
                EXPECTED_CLOSING,
                (1, 25),
            ),
            reject_start(
                "input:not( [type='radio'] ):not([type='checkbox'] ) { }",
                Some("input:not( [type='radio'] ):not( [type='checkbox'] ) { }"),
                EXPECTED_OPENING,
                (1, 33),
            ),
            reject_start(
                "input:not( [type='radio'] ):not( [type='checkbox']) { }",
                Some("input:not( [type='radio'] ):not( [type='checkbox'] ) { }"),
                EXPECTED_CLOSING,
                (1, 50),
            ),
            reject_start(
                "a:hover:not(.active ) { }",
                Some("a:hover:not( .active ) { }"),
                EXPECTED_OPENING,
                (1, 13),
            ),
            reject_start(
                "a:hover:not( .active) { }",
                Some("a:hover:not( .active ) { }"),
                EXPECTED_CLOSING,
                (1, 20),
            ),
            reject_starts(
                "a:not(b /**/) { }",
                Some("a:not( b /**/ ) { }"),
                vec![(EXPECTED_OPENING, (1, 7)), (EXPECTED_CLOSING, (1, 12))],
            ),
            reject_starts(
                "section:not(/**/:has(/**/h1, h2/**/)/**/) { }",
                Some("section:not( /**/:has( /**/h1, h2/**/ )/**/ ) { }"),
                vec![
                    (EXPECTED_OPENING, (1, 13)),
                    (EXPECTED_CLOSING, (1, 40)),
                    (EXPECTED_OPENING, (1, 22)),
                    (EXPECTED_CLOSING, (1, 35)),
                ],
            ),
            reject_start(
                "a:not(,b) { }",
                Some("a:not(,b ) { }"),
                EXPECTED_CLOSING,
                (1, 8),
            ),
            reject_start(
                "a:not(b,) { }",
                Some("a:not( b,) { }"),
                EXPECTED_OPENING,
                (1, 7),
            ),
            reject_starts(
                "a:not(), b:not(c) { }",
                Some("a:not(), b:not( c ) { }"),
                vec![(EXPECTED_OPENING, (1, 16)), (EXPECTED_CLOSING, (1, 16))],
            ),
            reject_starts(
                "a:not(/**/) { }",
                Some("a:not( /**/ ) { }"),
                vec![(EXPECTED_OPENING, (1, 7)), (EXPECTED_CLOSING, (1, 10))],
            ),
            reject_starts(
                "a:not(b, /**/) { }",
                Some("a:not( b, /**/ ) { }"),
                vec![(EXPECTED_OPENING, (1, 7)), (EXPECTED_CLOSING, (1, 13))],
            ),
            reject_starts(
                "a:not(b, /*c*/ , c) { }",
                Some("a:not( b, /*c*/ , c ) { }"),
                vec![(EXPECTED_OPENING, (1, 7)), (EXPECTED_CLOSING, (1, 18))],
            ),
            reject_start(
                "a:not(/*c*/,) { }",
                Some("a:not( /*c*/,) { }"),
                EXPECTED_OPENING,
                (1, 7),
            ),
            reject_starts(
                "a:not(b):not() { }",
                Some("a:not( b ):not() { }"),
                vec![(EXPECTED_OPENING, (1, 7)), (EXPECTED_CLOSING, (1, 7))],
            ),
        ];
        Tester::new(NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_never() {
        let pass = [
            "a:not(b\\ ) {}",
            "input:not([type='submit']) { }",
            "input:not([type='submit'], [type='text']) { }",
            "p:lang(it) { }",
            "section:not(:has(h1, h2)) { }",
            "input:not([type='radio']):not([type='checkbox']) { }",
            "a:hover:not(.active) { }",
            ":matches(a, ul, :has(h1, h2)) { }",
            "a:not(b\n, c ) {}",
            ".foo {\n\t&:has(\n\t\th1,\n\t\th2\n\t) {\n\t\tgap: 0;\n\t}\n}",
            ".foo {\n    &:has(\n        h1,\n        h2\n    ) {\n        gap: 0;\n    }\n}",
            "a:not() { }",
            "a:not( ) { }",
            "a:not(,b) { }",
            "a:not(b,) { }",
            "a:not( ,b ) { }",
            "a:not( b, ) { }",
            "a:not(/**/) { }",
            "a:not(b, /*c*/ , c) { }",
            "a:not( /*c*/ ) , , b { }",
            "a:not( ) , b:not( c ) { }",
            "a:not(b, ,c) { }",
        ];
        let fail = [
            reject_start(
                "a:not(b\\\u{b} ) {}",
                Some("a:not(b\\\u{b}) {}"),
                REJECTED_CLOSING,
                (1, 10),
            ),
            reject_start(
                "a:not(b\\\t ) {}",
                Some("a:not(b\\\t) {}"),
                REJECTED_CLOSING,
                (1, 10),
            ),
            reject_start(
                "a:not(b\u{c}, c ) {}",
                Some("a:not(b\u{c}, c) {}"),
                REJECTED_CLOSING,
                (1, 12),
            ),
            reject_starts(
                "a:not(  b  )/*one*//*two*/c { }",
                Some("a:not(b)/*one*//*two*/c { }"),
                vec![(REJECTED_OPENING, (1, 7)), (REJECTED_CLOSING, (1, 11))],
            ),
            reject_start(
                "input:not([type='submit'] ) { }",
                Some("input:not([type='submit']) { }"),
                REJECTED_CLOSING,
                (1, 26),
            ),
            reject_starts(
                "a:not(), b:is( /*c*/ ) { }",
                Some("a:not(), b:is(/*c*/) { }"),
                vec![(REJECTED_OPENING, (1, 15)), (REJECTED_CLOSING, (1, 21))],
            ),
            reject_starts(
                "a:not( /**/ ) { }",
                Some("a:not(/**/) { }"),
                vec![(REJECTED_OPENING, (1, 7)), (REJECTED_CLOSING, (1, 12))],
            ),
            reject_starts(
                "a:not( /**/ /**/ ) { }",
                Some("a:not(/**/ /**/) { }"),
                vec![(REJECTED_OPENING, (1, 7)), (REJECTED_CLOSING, (1, 17))],
            ),
            reject_starts(
                "a:not( /*c*/ ):is(b) { }",
                Some("a:not(/*c*/):is(b) { }"),
                vec![(REJECTED_OPENING, (1, 7)), (REJECTED_CLOSING, (1, 13))],
            ),
            reject_starts(
                "a:not( /*c*/ ).foo { }",
                Some("a:not(/*c*/).foo { }"),
                vec![(REJECTED_OPENING, (1, 7)), (REJECTED_CLOSING, (1, 13))],
            ),
            reject_starts(
                "a:not( /*c*/ )>b { }",
                Some("a:not(/*c*/)>b { }"),
                vec![(REJECTED_OPENING, (1, 7)), (REJECTED_CLOSING, (1, 13))],
            ),
            reject_starts(
                "a:not( /*c*/ ) /*d*/ b { }",
                Some("a:not(/*c*/) /*d*/ b { }"),
                vec![(REJECTED_OPENING, (1, 7)), (REJECTED_CLOSING, (1, 13))],
            ),
            reject_starts(
                "a:not( :is( /*c*/ ) ):is(x) { }",
                Some("a:not(:is(/*c*/)):is(x) { }"),
                vec![
                    (REJECTED_OPENING, (1, 7)),
                    (REJECTED_CLOSING, (1, 20)),
                    (REJECTED_OPENING, (1, 12)),
                    (REJECTED_CLOSING, (1, 18)),
                ],
            ),
            reject_starts(
                "a:not( /*c*/ ) /*d*/b { }",
                Some("a:not(/*c*/) /*d*/b { }"),
                vec![(REJECTED_OPENING, (1, 7)), (REJECTED_CLOSING, (1, 13))],
            ),
            reject_starts(
                "a:not( /*c*/ ) *|b { }",
                Some("a:not(/*c*/) *|b { }"),
                vec![(REJECTED_OPENING, (1, 7)), (REJECTED_CLOSING, (1, 13))],
            ),
            reject_starts(
                "a:not( /*c*/ ),,b { }",
                Some("a:not(/*c*/),,b { }"),
                vec![(REJECTED_OPENING, (1, 7)), (REJECTED_CLOSING, (1, 13))],
            ),
            reject_starts(
                "a:not( /*c*/ ),b:not( q ) { }",
                Some("a:not(/*c*/),b:not(q) { }"),
                vec![
                    (REJECTED_OPENING, (1, 7)),
                    (REJECTED_CLOSING, (1, 13)),
                    (REJECTED_OPENING, (1, 22)),
                    (REJECTED_CLOSING, (1, 24)),
                ],
            ),
            reject_start(
                "input:not( [type='submit']) { }",
                Some("input:not([type='submit']) { }"),
                REJECTED_OPENING,
                (1, 11),
            ),
            reject_start(
                "input:not([type='submit'], [type='text'] ) { }",
                Some("input:not([type='submit'], [type='text']) { }"),
                REJECTED_CLOSING,
                (1, 41),
            ),
            reject_start(
                "input:not( [type='submit'], [type='text']) { }",
                Some("input:not([type='submit'], [type='text']) { }"),
                REJECTED_OPENING,
                (1, 11),
            ),
            reject_start(
                "input:not(  [type='submit']) { }",
                Some("input:not([type='submit']) { }"),
                REJECTED_OPENING,
                (1, 11),
            ),
            reject_start(
                "section:not( :has(h1, h2)) { }",
                Some("section:not(:has(h1, h2)) { }"),
                REJECTED_OPENING,
                (1, 13),
            ),
            reject_start(
                "section:not(:has( h1, h2)) { }",
                Some("section:not(:has(h1, h2)) { }"),
                REJECTED_OPENING,
                (1, 18),
            ),
            reject_start(
                "section:not(:has(h1, h2) ) { }",
                Some("section:not(:has(h1, h2)) { }"),
                REJECTED_CLOSING,
                (1, 25),
            ),
            reject_start(
                "section:not(:has(h1, h2 )) { }",
                Some("section:not(:has(h1, h2)) { }"),
                REJECTED_CLOSING,
                (1, 24),
            ),
            reject_starts(
                "section:not( :has( h1, h2 ) ) { }",
                Some("section:not(:has(h1, h2)) { }"),
                vec![
                    (REJECTED_OPENING, (1, 13)),
                    (REJECTED_CLOSING, (1, 28)),
                    (REJECTED_OPENING, (1, 19)),
                    (REJECTED_CLOSING, (1, 26)),
                ],
            ),
            reject_start(
                "input:not( [type='radio']):not([type='checkbox']) { }",
                Some("input:not([type='radio']):not([type='checkbox']) { }"),
                REJECTED_OPENING,
                (1, 11),
            ),
            reject_start(
                "input:not([type='radio'] ):not([type='checkbox']) { }",
                Some("input:not([type='radio']):not([type='checkbox']) { }"),
                REJECTED_CLOSING,
                (1, 25),
            ),
            reject_start(
                "input:not([type='radio']):not( [type='checkbox']) { }",
                Some("input:not([type='radio']):not([type='checkbox']) { }"),
                REJECTED_OPENING,
                (1, 31),
            ),
            reject_start(
                "input:not([type='radio']):not([type='checkbox'] ) { }",
                Some("input:not([type='radio']):not([type='checkbox']) { }"),
                REJECTED_CLOSING,
                (1, 48),
            ),
            reject_start(
                "a:hover:not( .active) { }",
                Some("a:hover:not(.active) { }"),
                REJECTED_OPENING,
                (1, 13),
            ),
            reject_start(
                "a:hover:not(.active ) { }",
                Some("a:hover:not(.active) { }"),
                REJECTED_CLOSING,
                (1, 20),
            ),
            reject_starts(
                "a:not( b /**/ ) { }",
                Some("a:not(b /**/) { }"),
                vec![(REJECTED_OPENING, (1, 7)), (REJECTED_CLOSING, (1, 14))],
            ),
            reject_starts(
                "section:not( /**/ :has( /**/ h1, h2 /**/ ) /**/ ) { }",
                Some("section:not(/**/ :has(/**/ h1, h2 /**/) /**/) { }"),
                vec![
                    (REJECTED_OPENING, (1, 13)),
                    (REJECTED_CLOSING, (1, 48)),
                    (REJECTED_OPENING, (1, 24)),
                    (REJECTED_CLOSING, (1, 41)),
                ],
            ),
        ];
        Tester::new(NAME, json!(["never"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_scss_always() {
        let pass = ["a:not( // c\n) { }", "a:not( b // c\n) { }"];
        let fail = [
            reject_start(
                "a:not(// c\n) { }",
                Some("a:not( // c\n) { }"),
                EXPECTED_OPENING,
                (1, 7),
            ),
            reject_starts(
                "a:not(b, // c\n d) { }",
                Some("a:not( b, // c\n d ) { }"),
                vec![(EXPECTED_OPENING, (1, 7)), (EXPECTED_CLOSING, (2, 2))],
            ),
            reject_starts(
                "a:not(/* c */) { }",
                Some("a:not( /* c */ ) { }"),
                vec![(EXPECTED_OPENING, (1, 7)), (EXPECTED_CLOSING, (1, 13))],
            ),
        ];
        Tester::new(SCSS_NAME, json!(["always"]), pass, fail)
            .with_custom_syntax("postcss-scss")
            .with_fix(true)
            .test();
    }
}
