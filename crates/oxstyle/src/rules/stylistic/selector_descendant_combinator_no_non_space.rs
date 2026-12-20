//! `@stylistic/selector-descendant-combinator-no-non-space` - disallow non-space characters for descendant combinators.
//!
//! The selector is tokenized over comments, strings, escapes and bare `url()`
//! addresses. Whitespace runs are checked as descendant combinators only between
//! selector tokens and away from explicit combinators; comments split runs and are
//! kept, while runs following inline comments are skipped because the line break
//! closes the comment. Illegal parenthesized groups are reported with their source
//! spelling and left unfixed. Fixes preserve escaped characters.

use serde_json::Value;

use super::common::{point, report_charset_warning, span, tree};
use super::selector_list_comma_space_after::rule_selectors;
use super::selector_list_comma_space_after::{
    CommentSpan, ScanResult, edit_keeps_escaped_character, is_standard_rule_selector, scan_selector,
};
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Disallow non-space characters for descendant combinators of selectors.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/selector-descendant-combinator-no-non-space/README.md>
    ///
    /// ### Options
    ///
    /// `true`. Descendant combinators must be a single space: tabs, newlines, multiple spaces and illegal parenthesized group combinators are reported. Each whitespace stretch beside a comment is measured separately and the comment is kept; whitespace next to another kind of combinator is not a descendant combinator. An inline comment ending a line makes its following run unfixable, and a line break directly after a backslash is left unfixed so the write does not change what the backslash escapes.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for `true`:
    ///
    /// ```css
    /// .foo  .bar {}
    /// .foo
    /// .bar {}
    /// ```
    ///
    /// Examples of **correct** code for `true`:
    ///
    /// ```css
    /// .foo .bar {}
    /// .foo /*comment*/ .bar {}
    /// ```
    "@stylistic/selector-descendant-combinator-no-non-space", style, fix = fix;
    #[derive(Debug, Clone, Copy)]
    pub struct StylisticSelectorDescendantCombinatorNoNonSpace {}
}

#[derive(Debug, Clone, Copy)]
struct SpecialSpan {
    start: usize,
    end: usize,
    is_inline_comment: bool,
    is_comment: bool,
}

/// Collects sortable comment/inert spans for the selector tokenizer.
fn special_spans(selector: &str, scan: &ScanResult) -> Vec<SpecialSpan> {
    let mut spans: Vec<SpecialSpan> = scan
        .comments
        .iter()
        .map(|c: &CommentSpan| SpecialSpan {
            start: c.start,
            end: c.end,
            is_inline_comment: c.is_inline,
            is_comment: true,
        })
        .collect();
    for r in scan
        .strings
        .iter()
        .chain(scan.escapes.iter())
        .chain(scan.addresses.iter())
    {
        spans.push(SpecialSpan {
            start: r.start,
            end: r.end.min(selector.len()),
            is_inline_comment: false,
            is_comment: false,
        });
    }
    spans.retain(|s| s.start < s.end && s.start < selector.len());
    spans.sort_by_key(|s| (s.start, s.end));
    spans
}

fn special_at(spans: &[SpecialSpan], index: usize) -> Option<SpecialSpan> {
    let pos = spans.partition_point(|s| s.start < index);
    spans.get(pos).copied().filter(|s| s.start == index)
}

fn js_ws(c: char) -> bool {
    crate::utils::is_js_whitespace(c)
}

/// Consumes an attribute selector bracket group, skipping strings/comments.
fn consume_bracket(selector: &str, open: usize, spans: &[SpecialSpan]) -> usize {
    let bytes = selector.as_bytes();
    let mut depth = 0usize;
    let mut i = open;
    while i < bytes.len() {
        if let Some(s) = special_at(spans, i) {
            i = s.end.max(i + 1);
            continue;
        }
        match bytes[i] {
            b'[' => {
                depth += 1;
                i += 1;
            }
            b']' => {
                depth = depth.saturating_sub(1);
                i += 1;
                if depth == 0 {
                    return i;
                }
            }
            _ => {
                let ch_len = selector[i..].chars().next().map_or(1, char::len_utf8);
                i += ch_len;
            }
        }
    }
    bytes.len()
}

/// Consumes a balanced parenthesized group for an illegal combinator token.
fn consume_paren(selector: &str, open: usize, spans: &[SpecialSpan]) -> usize {
    let bytes = selector.as_bytes();
    let mut depth = 0usize;
    let mut i = open;
    while i < bytes.len() {
        if let Some(s) = special_at(spans, i) {
            i = s.end.max(i + 1);
            continue;
        }
        match bytes[i] {
            b'(' => {
                depth += 1;
                i += 1;
            }
            b')' => {
                depth = depth.saturating_sub(1);
                i += 1;
                if depth == 0 {
                    return i;
                }
            }
            _ => {
                let ch_len = selector[i..].chars().next().map_or(1, char::len_utf8);
                i += ch_len;
            }
        }
    }
    bytes.len()
}

#[derive(Debug, Clone, Copy)]
enum TokenKind {
    Whitespace { closes_inline_comment: bool },
    Comment { is_inline: bool },
    Atom,
    Combinator,
    Illegal,
    Separator,
}

#[derive(Debug, Clone, Copy)]
struct Token {
    start: usize,
    end: usize,
    kind: TokenKind,
}

/// Splits the selector into tokens. Whitespace beside comments is split into
/// separate runs; inline comments mark the following run as closing the comment
/// so it is skipped. A `(` not following a name is an illegal parenthesized
/// combinator absorbing the preceding whitespace/comments up to `)`.
fn tokenize(selector: &str, _syntax: oxc_css_parser::Syntax, scan: &ScanResult) -> Vec<Token> {
    let spans = special_spans(selector, scan);
    let bytes = selector.as_bytes();
    let len = bytes.len();
    let mut tokens: Vec<Token> = Vec::new();
    let mut i = 0usize;
    while i < len {
        if let Some(s) = special_at(&spans, i) {
            if s.is_comment {
                tokens.push(Token {
                    start: s.start,
                    end: s.end,
                    kind: TokenKind::Comment {
                        is_inline: s.is_inline_comment,
                    },
                });
            } else {
                tokens.push(Token {
                    start: s.start,
                    end: s.end,
                    kind: TokenKind::Atom,
                });
            }
            i = s.end.max(i + 1);
            continue;
        }
        let b = bytes[i];
        let ch = selector[i..].chars().next().unwrap_or('\0');
        if js_ws(ch) {
            let start = i;
            i += ch.len_utf8();
            while i < len {
                if special_at(&spans, i).is_some() {
                    break;
                }
                let next = selector[i..].chars().next().unwrap_or('\0');
                if !js_ws(next) {
                    break;
                }
                i += next.len_utf8();
            }
            let closes_inline_comment = matches!(
                tokens.last().map(|t| t.kind),
                Some(TokenKind::Comment { is_inline: true })
            );
            tokens.push(Token {
                start,
                end: i,
                kind: TokenKind::Whitespace {
                    closes_inline_comment,
                },
            });
            continue;
        }
        if b == b'[' {
            let end = consume_bracket(selector, i, &spans);
            tokens.push(Token {
                start: i,
                end,
                kind: TokenKind::Atom,
            });
            i = end;
            continue;
        }
        if b == b',' {
            tokens.push(Token {
                start: i,
                end: i + 1,
                kind: TokenKind::Separator,
            });
            i += 1;
            continue;
        }
        if b == b'>' || b == b'+' || b == b'~' || b == b'|' {
            let op_len = if b == b'>' && bytes.get(i..i + 3).is_some_and(|s| s == b">>>") {
                3
            } else if b == b'|' && bytes.get(i + 1) == Some(&b'|') {
                2
            } else if b == b'|' {
                0
            } else {
                1
            };
            if op_len > 0 {
                tokens.push(Token {
                    start: i,
                    end: i + op_len,
                    kind: TokenKind::Combinator,
                });
                i += op_len;
                continue;
            }
        }
        if b == b'(' {
            let prev = selector[..i].chars().next_back();
            let is_function =
                prev.is_some_and(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '\\' | '%'));
            if is_function {
                tokens.push(Token {
                    start: i,
                    end: i + 1,
                    kind: TokenKind::Atom,
                });
                i += 1;
                continue;
            }
            while matches!(
                tokens.last().map(|t| t.kind),
                Some(TokenKind::Whitespace { .. } | TokenKind::Comment { .. })
            ) {
                tokens.pop();
            }
            let start = tokens.last().map_or(0, |t| t.end);
            let end = consume_paren(selector, i, &spans);
            tokens.push(Token {
                start,
                end,
                kind: TokenKind::Illegal,
            });
            i = end;
            continue;
        }
        // A regular atom character. Function parentheses and closing parentheses
        // are atoms too.
        tokens.push(Token {
            start: i,
            end: i + ch.len_utf8(),
            kind: TokenKind::Atom,
        });
        i += ch.len_utf8();
    }
    tokens
}

fn significant_before(tokens: &[Token], index: usize) -> Option<Token> {
    let mut i = index;
    while i > 0 {
        i -= 1;
        match tokens[i].kind {
            TokenKind::Whitespace { .. } | TokenKind::Comment { .. } => {}
            _ => return Some(tokens[i]),
        }
    }
    None
}

fn significant_after(tokens: &[Token], index: usize) -> Option<Token> {
    let mut i = index + 1;
    while i < tokens.len() {
        match tokens[i].kind {
            TokenKind::Whitespace { .. } | TokenKind::Comment { .. } => {}
            _ => return Some(tokens[i]),
        }
        i += 1;
    }
    None
}

impl CssRule for StylisticSelectorDescendantCombinatorNoNonSpace {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        if primary?.as_bool()? {
            Some(Self {})
        } else {
            None
        }
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        report_charset_warning(ctx, Self::NAME);
        let tree = tree(ctx);
        let source = tree.source;
        let syntax = ctx.syntax;
        for (base, selector_cow, raw_before_cow) in rule_selectors(source, &tree, syntax) {
            let selector = selector_cow.as_ref();
            let _raw_before = raw_before_cow.as_ref();
            if selector.is_empty() || !is_standard_rule_selector(syntax, selector) {
                continue;
            }
            let scan = scan_selector(selector, syntax);
            let tokens = tokenize(selector, syntax, &scan);
            for (index, token) in tokens.iter().enumerate() {
                match token.kind {
                    TokenKind::Whitespace {
                        closes_inline_comment,
                    } => {
                        if closes_inline_comment {
                            continue;
                        }
                        let Some(prev) = significant_before(&tokens, index) else {
                            continue;
                        };
                        let Some(next) = significant_after(&tokens, index) else {
                            continue;
                        };
                        // Whitespace next to an explicit combinator is that
                        // combinator's spacing, not a descendant combinator.
                        if matches!(prev.kind, TokenKind::Separator | TokenKind::Combinator)
                            || matches!(next.kind, TokenKind::Separator | TokenKind::Combinator)
                        {
                            continue;
                        }
                        let run = &selector[token.start..token.end];
                        if run == " " || run.is_empty() {
                            continue;
                        }
                        let fix = if edit_keeps_escaped_character(
                            selector,
                            token.start,
                            token.end,
                            " ",
                        ) {
                            Some(Fix::single(span(base + token.start, base + token.end), " "))
                        } else {
                            None
                        };
                        ctx.report_with_fix(
                            Self::NAME,
                            point(base + token.start),
                            format!("Unexpected \"{run}\""),
                            fix,
                        );
                    }
                    TokenKind::Illegal => {
                        // Parenthesized groups are never safely rewritable; report
                        // their exact source spelling without a fix.
                        let text = &selector[token.start..token.end];
                        ctx.report(
                            Self::NAME,
                            point(base + token.start),
                            format!("Unexpected \"{text}\""),
                        );
                    }
                    _ => {}
                }
            }
        }
    }
}

crate::impl_rule_runner!(StylisticSelectorDescendantCombinatorNoNonSpace, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::StylisticSelectorDescendantCombinatorNoNonSpace;
    use crate::tester::{FailCase, Tester, reject_messages, reject_start};

    fn reject_starts<'a>(
        code: &'a str,
        fixed: Option<&'a str>,
        warnings: &[(&str, (usize, usize))],
    ) -> FailCase<'a> {
        let messages = warnings.iter().map(|(m, _)| (*m).to_owned()).collect();
        let mut case = reject_messages(code, fixed, messages);
        for (warning, (_, (line, column))) in case.warnings.iter_mut().zip(warnings) {
            warning.span = Some(((*line, *column), None));
        }
        case
    }

    const NAME: &str = StylisticSelectorDescendantCombinatorNoNonSpace::NAME;

    #[test]
    fn css_true_selector_descendant_commas() {
        let pass = &[
            "a\\41\nb {}",
            "a\\41\n b {}",
            "a\\000041  b {}",
            "a\\\tb {}",
            ".foo.bar {}",
            ".foo .bar {}",
            ".foo>.bar {}",
            ".foo > .bar {}",
            ".foo  >  .bar {}",
            ".foo\n>\n.bar {}",
            ".foo\r\n>\r\n.bar {}",
            ".foo >>> .bar {}",
            ".foo  >>>  .bar {}",
            ":root { --foo: 1px; }",
            "html { --foo: 1px; }",
            ":root { --custom-property-set: {} }",
            "html { --custom-property-set: {} }",
            "div > :nth-child(2n + 1) {}",
            ".foo  /*comment*/  >  .bar {}",
            ".foo >\n/*comment*/\n.bar {}",
            ".foo /*c*/ /*c*/ > /*c*/ /*c*/ .bar {}",
            "button,\nhtml [type=\"button\"], /* 1 */\n[type=\"reset\"],\n[type=\"submit\"] {\n  -webkit-appearance: button; /* 2 */\n}",
            "a[b=#{c}] { }",
            ".foo >    /*comment*/    .bar {}",
            ".foo >\n\n/**/\n.bar {}",
            ".foo /*comment*/ .bar {}",
            ".foo /*comment*/.bar {}",
            ".foo/*comment*/ .bar {}",
            ".foo /*a*//*b*/ .bar {}",
        ];
        let fail = vec![
            reject_start(
                "a\\41\n\nb {}",
                Some("a\\41\n b {}"),
                "Unexpected \"\n\" (@stylistic/selector-descendant-combinator-no-non-space)",
                (2, 1),
            ),
            reject_start(
                "a\\41\t\tb {}",
                Some("a\\41\t b {}"),
                "Unexpected \"\t\" (@stylistic/selector-descendant-combinator-no-non-space)",
                (1, 6),
            ),
            reject_start(
                "a\\41\r\n\r\nb {}",
                Some("a\\41\r\n b {}"),
                "Unexpected \"\r\n\" (@stylistic/selector-descendant-combinator-no-non-space)",
                (2, 1),
            ),
            reject_start(
                "a\\000041   b {}",
                Some("a\\000041  b {}"),
                "Unexpected \"  \" (@stylistic/selector-descendant-combinator-no-non-space)",
                (1, 10),
            ),
            {
                let mut case = reject_start(
                    "a>\\\nb {}",
                    Some("a>\\\nb {}"),
                    "Unexpected \"\n\" (@stylistic/selector-descendant-combinator-no-non-space)",
                    (1, 4),
                );
                case.unfixable = true;
                case
            },
            {
                let mut case = reject_start(
                    "a\\\nb {}",
                    Some("a\\\nb {}"),
                    "Unexpected \"\n\" (@stylistic/selector-descendant-combinator-no-non-space)",
                    (1, 3),
                );
                case.unfixable = true;
                case
            },
            reject_start(
                "a\\\\\nb {}",
                Some("a\\\\ b {}"),
                "Unexpected \"\n\" (@stylistic/selector-descendant-combinator-no-non-space)",
                (1, 4),
            ),
            reject_start(
                "a\\\t\tb {}",
                Some("a\\\t b {}"),
                "Unexpected \"\t\" (@stylistic/selector-descendant-combinator-no-non-space)",
                (1, 4),
            ),
            reject_start(
                ".foo  .bar {}",
                Some(".foo .bar {}"),
                "Unexpected \"  \" (@stylistic/selector-descendant-combinator-no-non-space)",
                (1, 5),
            ),
            reject_start(
                ".foo\t.bar {}",
                Some(".foo .bar {}"),
                "Unexpected \"\t\" (@stylistic/selector-descendant-combinator-no-non-space)",
                (1, 5),
            ),
            reject_start(
                ".foo\n.bar {}",
                Some(".foo .bar {}"),
                "Unexpected \"\n\" (@stylistic/selector-descendant-combinator-no-non-space)",
                (1, 5),
            ),
            reject_start(
                ".foo\r\n.bar {}",
                Some(".foo .bar {}"),
                "Unexpected \"\r\n\" (@stylistic/selector-descendant-combinator-no-non-space)",
                (1, 5),
            ),
            reject_start(
                ".foo /*comment*/  /*comment*/ .bar > /*comment*/   .buz {}",
                Some(".foo /*comment*/ /*comment*/ .bar > /*comment*/   .buz {}"),
                "Unexpected \"  \" (@stylistic/selector-descendant-combinator-no-non-space)",
                (1, 17),
            ),
            reject_starts(
                ".foo  /*comment*/  .bar {}",
                Some(".foo /*comment*/ .bar {}"),
                &[
                    (
                        "Unexpected \"  \" (@stylistic/selector-descendant-combinator-no-non-space)",
                        (1, 5),
                    ),
                    (
                        "Unexpected \"  \" (@stylistic/selector-descendant-combinator-no-non-space)",
                        (1, 18),
                    ),
                ],
            ),
            reject_starts(
                ".foo\n/*comment*/\n.bar {}",
                Some(".foo /*comment*/ .bar {}"),
                &[
                    (
                        "Unexpected \"\n\" (@stylistic/selector-descendant-combinator-no-non-space)",
                        (1, 5),
                    ),
                    (
                        "Unexpected \"\n\" (@stylistic/selector-descendant-combinator-no-non-space)",
                        (2, 12),
                    ),
                ],
            ),
            reject_start(
                ".foo  /*comment*/.bar {}",
                Some(".foo /*comment*/.bar {}"),
                "Unexpected \"  \" (@stylistic/selector-descendant-combinator-no-non-space)",
                (1, 5),
            ),
            reject_start(
                ".foo/*comment*/  .bar {}",
                Some(".foo/*comment*/ .bar {}"),
                "Unexpected \"  \" (@stylistic/selector-descendant-combinator-no-non-space)",
                (1, 16),
            ),
            reject_start(
                ".foo  .bar, .baz /*comment*/ .qux {}",
                Some(".foo .bar, .baz /*comment*/ .qux {}"),
                "Unexpected \"  \" (@stylistic/selector-descendant-combinator-no-non-space)",
                (1, 5),
            ),
            {
                let mut case = reject_start(
                    ".foo /*comment*/ (  ) .bar {}",
                    Some(".foo /*comment*/ (  ) .bar {}"),
                    "Unexpected \" /*comment*/ (  )\" (@stylistic/selector-descendant-combinator-no-non-space)",
                    (1, 5),
                );
                case.unfixable = true;
                case
            },
            {
                let mut case = reject_start(
                    ".foo (  ) .bar {}",
                    Some(".foo (  ) .bar {}"),
                    "Unexpected \" (  )\" (@stylistic/selector-descendant-combinator-no-non-space)",
                    (1, 5),
                );
                case.unfixable = true;
                case
            },
            {
                let mut case = reject_start(
                    ".foo ( ) .bar {}",
                    Some(".foo ( ) .bar {}"),
                    "Unexpected \" ( )\" (@stylistic/selector-descendant-combinator-no-non-space)",
                    (1, 5),
                );
                case.unfixable = true;
                case
            },
            {
                let mut case = reject_start(
                    ".foo () .bar {}",
                    Some(".foo () .bar {}"),
                    "Unexpected \" ()\" (@stylistic/selector-descendant-combinator-no-non-space)",
                    (1, 5),
                );
                case.unfixable = true;
                case
            },
            reject_starts(
                ".foo /*comment*/\t( )\t.bar {}",
                Some(".foo /*comment*/\t( ) .bar {}"),
                &[
                    (
                        "Unexpected \" /*comment*/\t( )\" (@stylistic/selector-descendant-combinator-no-non-space)",
                        (1, 5),
                    ),
                    (
                        "Unexpected \"\t\" (@stylistic/selector-descendant-combinator-no-non-space)",
                        (1, 21),
                    ),
                ],
            ),
            reject_starts(
                ".foo /*comment*/\n( )\n.bar {}",
                Some(".foo /*comment*/\n( ) .bar {}"),
                &[
                    (
                        "Unexpected \" /*comment*/\n( )\" (@stylistic/selector-descendant-combinator-no-non-space)",
                        (1, 5),
                    ),
                    (
                        "Unexpected \"\n\" (@stylistic/selector-descendant-combinator-no-non-space)",
                        (2, 4),
                    ),
                ],
            ),
            reject_starts(
                ".baz /*comment*/\t( )\t.qux, .foo  .bar {}",
                Some(".baz /*comment*/\t( ) .qux, .foo .bar {}"),
                &[
                    (
                        "Unexpected \" /*comment*/\t( )\" (@stylistic/selector-descendant-combinator-no-non-space)",
                        (1, 5),
                    ),
                    (
                        "Unexpected \"\t\" (@stylistic/selector-descendant-combinator-no-non-space)",
                        (1, 21),
                    ),
                    (
                        "Unexpected \"  \" (@stylistic/selector-descendant-combinator-no-non-space)",
                        (1, 32),
                    ),
                ],
            ),
            reject_starts(
                "a:not(.b /*comment*/\t( )\t.c) {}",
                Some("a:not(.b /*comment*/\t( ) .c) {}"),
                &[
                    (
                        "Unexpected \" /*comment*/\t( )\" (@stylistic/selector-descendant-combinator-no-non-space)",
                        (1, 9),
                    ),
                    (
                        "Unexpected \"\t\" (@stylistic/selector-descendant-combinator-no-non-space)",
                        (1, 25),
                    ),
                ],
            ),
            reject_starts(
                ".foo  /*comment*/\t( )\t.bar {}",
                Some(".foo  /*comment*/\t( ) .bar {}"),
                &[
                    (
                        "Unexpected \"  /*comment*/\t( )\" (@stylistic/selector-descendant-combinator-no-non-space)",
                        (1, 5),
                    ),
                    (
                        "Unexpected \"\t\" (@stylistic/selector-descendant-combinator-no-non-space)",
                        (1, 22),
                    ),
                ],
            ),
            reject_starts(
                ".foo /*comment*/\r\n( )\r\n.bar {}",
                Some(".foo /*comment*/\r\n( ) .bar {}"),
                &[
                    (
                        "Unexpected \" /*comment*/\r\n( )\" (@stylistic/selector-descendant-combinator-no-non-space)",
                        (1, 5),
                    ),
                    (
                        "Unexpected \"\r\n\" (@stylistic/selector-descendant-combinator-no-non-space)",
                        (2, 4),
                    ),
                ],
            ),
            reject_starts(
                ".foo /*comment*/\t( ) ( )\t.bar {}",
                Some(".foo /*comment*/\t( ) ( ) .bar {}"),
                &[
                    (
                        "Unexpected \" /*comment*/\t( )\" (@stylistic/selector-descendant-combinator-no-non-space)",
                        (1, 5),
                    ),
                    (
                        "Unexpected \" ( )\" (@stylistic/selector-descendant-combinator-no-non-space)",
                        (1, 21),
                    ),
                    (
                        "Unexpected \"\t\" (@stylistic/selector-descendant-combinator-no-non-space)",
                        (1, 25),
                    ),
                ],
            ),
            reject_starts(
                ".foo (  )  .bar {}",
                Some(".foo (  ) .bar {}"),
                &[
                    (
                        "Unexpected \" (  )\" (@stylistic/selector-descendant-combinator-no-non-space)",
                        (1, 5),
                    ),
                    (
                        "Unexpected \"  \" (@stylistic/selector-descendant-combinator-no-non-space)",
                        (1, 10),
                    ),
                ],
            ),
            reject_starts(
                ".foo ()  ()  .bar {}",
                Some(".foo ()  () .bar {}"),
                &[
                    (
                        "Unexpected \" ()\" (@stylistic/selector-descendant-combinator-no-non-space)",
                        (1, 5),
                    ),
                    (
                        "Unexpected \"  ()\" (@stylistic/selector-descendant-combinator-no-non-space)",
                        (1, 8),
                    ),
                    (
                        "Unexpected \"  \" (@stylistic/selector-descendant-combinator-no-non-space)",
                        (1, 12),
                    ),
                ],
            ),
        ];
        Tester::new(NAME, json!([true]), pass, &fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn less_true_guard_selectors() {
        let pass = &[
            ":hover when (@variable = true) { color: red; }",
            "a:hover when (@variable = true) { color: red; }",
            ".a:hover when (1 = 1) { color: red; }",
            ".a:hover when not (1 = 1) { color: red; }",
            ".a::before when (default()) { color: red; }",
            ".a:hover when(1 = 1) { color: red; }",
            ".a:hover when not(1 = 1) { color: red; }",
            ".x\\'y:hover when ('z' = 'w') { color: red; }",
        ];
        let fail = Vec::<FailCase>::new();
        Tester::new(
            "@stylistic/less/selector-descendant-combinator-no-non-space",
            json!([true]),
            pass,
            &fail,
        )
        .with_custom_syntax("postcss-less")
        .with_fix(true)
        .test();
    }

    #[test]
    fn scss_true_inline_comments() {
        let pass = &[
            "div > :nth-child(#{$i + ($column - 1)}) {}",
            ".foo // comment\n.bar {}",
            ".foo // comment\n\t\t.bar {}",
        ];
        let fail = vec![
            reject_starts(
                ".foo // comment\n( )\n.bar {}",
                Some(".foo // comment\n( ) .bar {}"),
                &[
                    (
                        "Unexpected \" // comment\n( )\" (@stylistic/scss/selector-descendant-combinator-no-non-space)",
                        (1, 5),
                    ),
                    (
                        "Unexpected \"\n\" (@stylistic/scss/selector-descendant-combinator-no-non-space)",
                        (2, 4),
                    ),
                ],
            ),
            reject_starts(
                ".foo\t// comment\n( )\t.bar {}",
                Some(".foo\t// comment\n( ) .bar {}"),
                &[
                    (
                        "Unexpected \"\t// comment\n( )\" (@stylistic/scss/selector-descendant-combinator-no-non-space)",
                        (1, 5),
                    ),
                    (
                        "Unexpected \"\t\" (@stylistic/scss/selector-descendant-combinator-no-non-space)",
                        (2, 4),
                    ),
                ],
            ),
            reject_start(
                ".foo  // comment\n  .bar {}",
                Some(".foo // comment\n  .bar {}"),
                "Unexpected \"  \" (@stylistic/scss/selector-descendant-combinator-no-non-space)",
                (1, 5),
            ),
            reject_start(
                ".foo[x=\"/*\"]  // comment\n  .bar {}",
                Some(".foo[x=\"/*\"] // comment\n  .bar {}"),
                "Unexpected \"  \" (@stylistic/scss/selector-descendant-combinator-no-non-space)",
                (1, 13),
            ),
            reject_starts(
                ".foo  // comment\n  .bar, .baz  .qux {}",
                Some(".foo // comment\n  .bar, .baz .qux {}"),
                &[
                    (
                        "Unexpected \"  \" (@stylistic/scss/selector-descendant-combinator-no-non-space)",
                        (1, 5),
                    ),
                    (
                        "Unexpected \"  \" (@stylistic/scss/selector-descendant-combinator-no-non-space)",
                        (2, 13),
                    ),
                ],
            ),
            reject_starts(
                ".foo  /* comment */  .bar {}",
                Some(".foo /* comment */ .bar {}"),
                &[
                    (
                        "Unexpected \"  \" (@stylistic/scss/selector-descendant-combinator-no-non-space)",
                        (1, 5),
                    ),
                    (
                        "Unexpected \"  \" (@stylistic/scss/selector-descendant-combinator-no-non-space)",
                        (1, 20),
                    ),
                ],
            ),
        ];
        Tester::new(
            "@stylistic/scss/selector-descendant-combinator-no-non-space",
            json!([true]),
            pass,
            &fail,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }
}
