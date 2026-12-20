//! `@stylistic/selector-list-comma-newline-after` - require or disallow newline after selector list commas.
//!
//! Selector text is scanned from the original source so comments, escapes and
//! SCSS/Less aliases behave as in stylelint-stylistic. The options mirror the
//! upstream whitespace checker, including comment-anchored checks, single-line
//! list detection for a comma opening the selector, and parser-address fix guards.
//! When the parser leaves no rule nodes, rules fall back to raw selector scanning.

use serde_json::Value;

use super::common::{line_break, point, report_charset_warning, span, tree};
use super::selector_list_comma_space_after::rule_selectors;
use super::selector_list_comma_space_after::{
    break_at_rereads_parentheses, build_copies, comma_indices, edits_reread_address_refuse,
    has_inline_comment_break, inline_comments_end_on_form_feed, inline_comments_for,
    is_single_line_lf, is_standard_rule_selector, run_behind_len, scan_selector,
    selector_line_check,
};
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule, utils::is_whitespace};

crate::define_oxstyle_rule! {
    /// Require a newline or disallow whitespace after the commas of selector lists.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/selector-list-comma-newline-after/README.md>
    ///
    /// ### Options
    ///
    /// `"always" | "always-multi-line" | "never-multi-line"`. `"always"` requires a line break after every list comma; the `-multi-line` forms apply only when the list itself is multi-line. A block comment after the comma is looked past: the break is checked behind the comment. End-of-line comments are allowed one space after the comma, since the newline closing the inline comment satisfies `"always"`.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for `"always"`:
    ///
    /// ```css
    /// a, b { color: pink; }
    /// ```
    ///
    /// Examples of **correct** code for `"always"`:
    ///
    /// ```css
    /// a,
    /// b { color: pink; }
    /// ```
    ///
    /// The fix uses the file's line break spelling (defaulting to `\n`); a refused fix remains a warning.
    "@stylistic/selector-list-comma-newline-after", style, fix = fix;
    #[derive(Debug, Clone, Copy)]
    pub struct StylisticSelectorListCommaNewlineAfter {
        /// Configured whitespace expectation.
        expectation: Expectation,
    }
}

/// Options this rule accepts; `-multi-line` forms are evaluated against the
/// whole selector list line check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Expectation {
    Always,
    AlwaysMultiLine,
    NeverMultiLine,
}

impl Expectation {
    fn parse(value: &str) -> Option<Self> {
        match value {
            "always" => Some(Self::Always),
            "always-multi-line" => Some(Self::AlwaysMultiLine),
            "never-multi-line" => Some(Self::NeverMultiLine),
            _ => None,
        }
    }

    fn is_always(self) -> bool {
        matches!(self, Self::Always | Self::AlwaysMultiLine)
    }

    fn asks_of_multi_line(self, multi_line: bool) -> bool {
        match self {
            Self::Always => true,
            Self::AlwaysMultiLine | Self::NeverMultiLine => multi_line,
        }
    }

    fn message(self) -> &'static str {
        match self {
            Self::Always => "Expected newline after \",\"",
            Self::AlwaysMultiLine => "Expected newline after \",\" in a multi-line list",
            Self::NeverMultiLine => "Unexpected whitespace after \",\" in a multi-line list",
        }
    }
}

fn js_whitespace_prefix_len(text: &str) -> usize {
    let mut len = 0usize;
    for c in text.chars() {
        if is_js_whitespace_char(c) {
            len += c.len_utf8();
        } else {
            break;
        }
    }
    len
}

fn is_js_whitespace_char(c: char) -> bool {
    matches!(
        c,
        '\u{9}'..='\u{d}'
            | ' '
            | '\u{a0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200a}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202f}'
            | '\u{205f}'
            | '\u{3000}'
            | '\u{feff}'
    )
}

fn opens_with_line_break_past_css_ws(suffix: &str) -> Option<usize> {
    let bytes = suffix.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b' ' | b'\t' | 0x0c => i += 1,
            b'\r' if bytes.get(i + 1) == Some(&b'\n') => return Some(i),
            b'\r' => i += 1,
            b'\n' => return Some(i),
            _ => return None,
        }
    }
    None
}

impl CssRule for StylisticSelectorListCommaNewlineAfter {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let expectation = Expectation::parse(primary?.as_str()?)?;
        Some(Self { expectation })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        report_charset_warning(ctx, Self::NAME);
        let tree = tree(ctx);
        let source = tree.source;
        let syntax = ctx.syntax;
        let line_break = line_break(ctx, source);
        let tokenizes = syntax != oxc_css_parser::Syntax::Css;
        let has_inline_comments = inline_comments_for(syntax);
        let ends_on_form_feed = inline_comments_end_on_form_feed(syntax);
        for (base, selector_cow, raw_before_cow) in rule_selectors(source, &tree, syntax) {
            let selector = selector_cow.as_ref();
            let raw_before = raw_before_cow.as_ref();
            if selector.is_empty() || !is_standard_rule_selector(syntax, selector) {
                continue;
            }
            let scan = scan_selector(selector, syntax);
            let copies = build_copies(selector, &scan, syntax);
            let commas = comma_indices(&copies.search);
            if commas.is_empty() {
                continue;
            }
            let line_check = selector_line_check(selector, raw_before, commas[0]);
            let multi_line = !is_single_line_lf(&line_check);
            if !self.expectation.asks_of_multi_line(multi_line) {
                continue;
            }
            for comma in commas {
                // A block comment or SCSS/Less inline comment after the comma is
                // looked past: the break is checked behind the comment.
                let mut check_index = comma;
                let after_comma = &selector[comma + 1..];
                let leading_len = js_whitespace_prefix_len(after_comma);
                if leading_len <= after_comma.len() {
                    let after_ws = &after_comma[leading_len..];
                    let comment_start = comma + 1 + leading_len;
                    if after_ws.starts_with("/*") {
                        let end = selector[comment_start + 2..]
                            .find("*/")
                            .map_or(selector.len(), |off| comment_start + 2 + off + 2);
                        check_index = end.saturating_sub(1);
                    } else if has_inline_comments && after_ws.starts_with("//") {
                        let bytes = selector.as_bytes();
                        let mut end = comment_start + 2;
                        while end < bytes.len() {
                            let b = bytes[end];
                            if b == b'\n' || b == b'\r' || (b == 0x0c && ends_on_form_feed) {
                                break;
                            }
                            end += 1;
                        }
                        check_index = end.saturating_sub(1);
                    }
                }
                let after_idx = check_index + 1;
                let after_char = selector.as_bytes().get(after_idx).copied();
                let violates = if self.expectation.is_always() {
                    match after_char {
                        None => false,
                        Some(b'\n') => false,
                        Some(b'\r') => selector.as_bytes().get(after_idx + 1) != Some(&b'\n'),
                        Some(_) => true,
                    }
                } else {
                    after_char.is_some_and(|b| is_whitespace(char::from(b)))
                };
                if !violates {
                    continue;
                }
                // `always` trims whitespace in front of an existing break instead
                // of doubling it, and writes the file's line break where none stands.
                let replacement_or_edit: Option<(usize, usize, String)> =
                    if self.expectation.is_always() {
                        let fix_index = after_idx;
                        let suffix = &selector[fix_index..];
                        if let Some(prefix_len) = opens_with_line_break_past_css_ws(suffix) {
                            Some((fix_index, fix_index + prefix_len, String::new()))
                        } else {
                            Some((fix_index, fix_index, line_break.to_owned()))
                        }
                    } else {
                        let start = after_idx;
                        let end = start + run_behind_len(selector, check_index);
                        Some((start, end, String::new()))
                    };
                let mut fix = None;
                if let Some((edit_start, edit_end, edit_text)) = replacement_or_edit {
                    let mut fixable = true;
                    if self.expectation.is_always() {
                        // A break inside tokenizer-held parentheses can turn a
                        // bracket into an unclosed parser group; leave the warning.
                        if break_at_rereads_parentheses(selector, comma, tokenizes) {
                            fixable = false;
                        }
                    } else {
                        // Removing the run closing an inline comment would absorb
                        // the following selector into the comment text.
                        if has_inline_comment_break(&scan, syntax, edit_start, edit_end) {
                            fixable = false;
                        }
                    }
                    if fixable
                        && edits_reread_address_refuse(
                            selector,
                            &[(edit_start, edit_end, edit_text.clone())],
                            tokenizes,
                        )
                    {
                        fixable = false;
                    }
                    if fixable {
                        let global_start = base + edit_start.min(selector.len());
                        let global_end = base + edit_end.min(selector.len());
                        fix = Some(Fix::single(span(global_start, global_end), edit_text));
                    }
                }
                ctx.report_with_fix(
                    Self::NAME,
                    point(base + comma),
                    self.expectation.message(),
                    fix,
                );
            }
        }
    }
}

crate::impl_rule_runner!(StylisticSelectorListCommaNewlineAfter, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::StylisticSelectorListCommaNewlineAfter;
    use crate::tester::{FailCase, Tester, reject_messages, reject_start, reject_warnings};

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

    const NAME: &str = StylisticSelectorListCommaNewlineAfter::NAME;

    #[test]
    fn css_always() {
        let pass = &[
            "a,\nb {}",
            "a,\n\nb {}",
            "a,\r\nb {}",
            "a,\r\n\r\nb {}",
            "a,\nb,\nc {}",
            "a ,\nb {}",
            "a\n,\nb {}",
            "a\r\n,\r\nb {}",
            "a,\nb[data-foo=\"tr,tr\"] {}",
            "a {\n  &:hover,\n  &:focus {\n    color: pink; }\n}",
            "@media (min-width: 10px) {\n  a,\n  b {}\n}",
            "@media (min-width: 10px) {\r\n  a,\r\n  b {}\r\n}",
            "\ta,\n\tb {}",
            "a, /* comment */\nb {}",
            "a,   /* comment */\nb {}",
            "a,\t/* comment */\nb {}",
            "a,\t\t/* comment */\nb {}",
            "a, \t \t /* comment */\nb {}",
            "a, /* comment\n       commentline2 */\nb {}",
            "a,   /* comment\n       commentline2 */\nb {}",
            "a,\t/* comment\n       commentline2 */\nb {}",
            "a,\t\t/* comment\n       commentline2 */\nb {}",
            "a, \t \t /* comment\n       commentline2 */\nb {}",
            "a,/* comment */\nb {}",
            "a:matches(:hover, :focus) {}",
            ":not(:hover, :focus) {}",
            ":root { --foo: 1px; }",
            "html { --foo: 1px; }",
            ":root { --custom-property-set: {} }",
            "html { --custom-property-set: {} }",
        ];
        let fail = vec![
            reject_start(
                "a, \t\nb {}",
                Some("a,\nb {}"),
                "Expected newline after \",\" (@stylistic/selector-list-comma-newline-after)",
                (1, 2),
            ),
            reject_start(
                "a,\u{c}b {}",
                Some("a,\n\u{c}b {}"),
                "Expected newline after \",\" (@stylistic/selector-list-comma-newline-after)",
                (1, 2),
            ),
            reject_start(
                "a,b {}",
                Some("a,\nb {}"),
                "Expected newline after \",\" (@stylistic/selector-list-comma-newline-after)",
                (1, 2),
            ),
            reject_start(
                "a, b {}",
                Some("a,\n b {}"),
                "Expected newline after \",\" (@stylistic/selector-list-comma-newline-after)",
                (1, 2),
            ),
            reject_start(
                "a,  b {}",
                Some("a,\n  b {}"),
                "Expected newline after \",\" (@stylistic/selector-list-comma-newline-after)",
                (1, 2),
            ),
            reject_start(
                "a,\tb {}",
                Some("a,\n\tb {}"),
                "Expected newline after \",\" (@stylistic/selector-list-comma-newline-after)",
                (1, 2),
            ),
            reject_start(
                "a,\nb,c {}",
                Some("a,\nb,\nc {}"),
                "Expected newline after \",\" (@stylistic/selector-list-comma-newline-after)",
                (2, 2),
            ),
            reject_start(
                "a,\r\nb,c {}",
                Some("a,\r\nb,\r\nc {}"),
                "Expected newline after \",\" (@stylistic/selector-list-comma-newline-after)",
                (2, 2),
            ),
            reject_start(
                "a, /* comment */ b {}",
                Some("a, /* comment */\n b {}"),
                "Expected newline after \",\" (@stylistic/selector-list-comma-newline-after)",
                (1, 2),
            ),
            reject_start(
                "a, /* comment\n       commentline2 */b {}",
                Some("a, /* comment\n       commentline2 */\nb {}"),
                "Expected newline after \",\" (@stylistic/selector-list-comma-newline-after)",
                (1, 2),
            ),
            reject_start(
                "a,/* comment */b {}",
                Some("a,/* comment */\nb {}"),
                "Expected newline after \",\" (@stylistic/selector-list-comma-newline-after)",
                (1, 2),
            ),
            reject_start(
                "a,/* comment */\t\nb {}",
                Some("a,/* comment */\nb {}"),
                "Expected newline after \",\" (@stylistic/selector-list-comma-newline-after)",
                (1, 2),
            ),
            reject_starts(
                "a,b,c,d,e,f,g,h,i,j,k,l,m,n,o,p,q,r,s,t,u,v,w,x,y,z {\n}",
                Some(
                    "a,\nb,\nc,\nd,\ne,\nf,\ng,\nh,\ni,\nj,\nk,\nl,\nm,\nn,\no,\np,\nq,\nr,\ns,\nt,\nu,\nv,\nw,\nx,\ny,\nz {\n}",
                ),
                &[
                    (
                        "Expected newline after \",\" (@stylistic/selector-list-comma-newline-after)",
                        (1, 2),
                    ),
                    (
                        "Expected newline after \",\" (@stylistic/selector-list-comma-newline-after)",
                        (1, 4),
                    ),
                    (
                        "Expected newline after \",\" (@stylistic/selector-list-comma-newline-after)",
                        (1, 6),
                    ),
                    (
                        "Expected newline after \",\" (@stylistic/selector-list-comma-newline-after)",
                        (1, 8),
                    ),
                    (
                        "Expected newline after \",\" (@stylistic/selector-list-comma-newline-after)",
                        (1, 10),
                    ),
                    (
                        "Expected newline after \",\" (@stylistic/selector-list-comma-newline-after)",
                        (1, 12),
                    ),
                    (
                        "Expected newline after \",\" (@stylistic/selector-list-comma-newline-after)",
                        (1, 14),
                    ),
                    (
                        "Expected newline after \",\" (@stylistic/selector-list-comma-newline-after)",
                        (1, 16),
                    ),
                    (
                        "Expected newline after \",\" (@stylistic/selector-list-comma-newline-after)",
                        (1, 18),
                    ),
                    (
                        "Expected newline after \",\" (@stylistic/selector-list-comma-newline-after)",
                        (1, 20),
                    ),
                    (
                        "Expected newline after \",\" (@stylistic/selector-list-comma-newline-after)",
                        (1, 22),
                    ),
                    (
                        "Expected newline after \",\" (@stylistic/selector-list-comma-newline-after)",
                        (1, 24),
                    ),
                    (
                        "Expected newline after \",\" (@stylistic/selector-list-comma-newline-after)",
                        (1, 26),
                    ),
                    (
                        "Expected newline after \",\" (@stylistic/selector-list-comma-newline-after)",
                        (1, 28),
                    ),
                    (
                        "Expected newline after \",\" (@stylistic/selector-list-comma-newline-after)",
                        (1, 30),
                    ),
                    (
                        "Expected newline after \",\" (@stylistic/selector-list-comma-newline-after)",
                        (1, 32),
                    ),
                    (
                        "Expected newline after \",\" (@stylistic/selector-list-comma-newline-after)",
                        (1, 34),
                    ),
                    (
                        "Expected newline after \",\" (@stylistic/selector-list-comma-newline-after)",
                        (1, 36),
                    ),
                    (
                        "Expected newline after \",\" (@stylistic/selector-list-comma-newline-after)",
                        (1, 38),
                    ),
                    (
                        "Expected newline after \",\" (@stylistic/selector-list-comma-newline-after)",
                        (1, 40),
                    ),
                    (
                        "Expected newline after \",\" (@stylistic/selector-list-comma-newline-after)",
                        (1, 42),
                    ),
                    (
                        "Expected newline after \",\" (@stylistic/selector-list-comma-newline-after)",
                        (1, 44),
                    ),
                    (
                        "Expected newline after \",\" (@stylistic/selector-list-comma-newline-after)",
                        (1, 46),
                    ),
                    (
                        "Expected newline after \",\" (@stylistic/selector-list-comma-newline-after)",
                        (1, 48),
                    ),
                    (
                        "Expected newline after \",\" (@stylistic/selector-list-comma-newline-after)",
                        (1, 50),
                    ),
                ],
            ),
            reject_start(
                "[a=\"b\\\\\"],c {}",
                Some("[a=\"b\\\\\"],\nc {}"),
                "Expected newline after \",\" (@stylistic/selector-list-comma-newline-after)",
                (1, 10),
            ),
            {
                let mut case = reject_start(
                    "[a,\n(b[c,d)] {}",
                    Some("[a,\n(b[c,d)] {}"),
                    "Expected newline after \",\" (@stylistic/selector-list-comma-newline-after)",
                    (2, 5),
                );
                case.unfixable = true;
                case
            },
            {
                let mut case = reject_start(
                    "a,\nURL (b[c,d)(b\"c\") d {}",
                    Some("a,\nURL (b[c,d)(b\"c\") d {}"),
                    "Expected newline after \",\" (@stylistic/selector-list-comma-newline-after)",
                    (2, 9),
                );
                case.unfixable = true;
                case
            },
            reject_start(
                "[a,\n(b[c],d)] {}",
                Some("[a,\n(b[c],\nd)] {}"),
                "Expected newline after \",\" (@stylistic/selector-list-comma-newline-after)",
                (2, 6),
            ),
        ];
        Tester::new(NAME, json!(["always"]), pass, &fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn css_always_multi_line() {
        let pass = &[
            "a,\nb {}",
            "a,\r\nb {}",
            "a, b {}",
            "a,/* comment */\nb,\nc {}",
            "a, b {\n}",
            "a, b {\r\n}",
            "\ta,\n\tb {\n}",
        ];
        let fail = vec![
            reject_starts(
                "x {}\n,b, c {}",
                Some("x {}\n,\nb,\n c {}"),
                &[
                    (
                        "Expected newline after \",\" in a multi-line list (@stylistic/selector-list-comma-newline-after)",
                        (2, 1),
                    ),
                    (
                        "Expected newline after \",\" in a multi-line list (@stylistic/selector-list-comma-newline-after)",
                        (2, 3),
                    ),
                ],
            ),
            reject_start(
                "a,/* comment */ b,\nc {}",
                Some("a,/* comment */\n b,\nc {}"),
                "Expected newline after \",\" in a multi-line list (@stylistic/selector-list-comma-newline-after)",
                (1, 2),
            ),
            reject_start(
                "a,\nb, c {}",
                Some("a,\nb,\n c {}"),
                "Expected newline after \",\" in a multi-line list (@stylistic/selector-list-comma-newline-after)",
                (2, 2),
            ),
            reject_start(
                "a,\nb, c {\n}",
                Some("a,\nb,\n c {\n}"),
                "Expected newline after \",\" in a multi-line list (@stylistic/selector-list-comma-newline-after)",
                (2, 2),
            ),
            reject_start(
                "a,\r\nb, c {\r\n}",
                Some("a,\r\nb,\r\n c {\r\n}"),
                "Expected newline after \",\" in a multi-line list (@stylistic/selector-list-comma-newline-after)",
                (2, 2),
            ),
            {
                let mut case = reject_start(
                    "[a,\n(b[c,d)] {}",
                    Some("[a,\n(b[c,d)] {}"),
                    "Expected newline after \",\" in a multi-line list (@stylistic/selector-list-comma-newline-after)",
                    (2, 5),
                );
                case.unfixable = true;
                case
            },
        ];
        Tester::new(NAME, json!(["always-multi-line"]), pass, &fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn css_never_multi_line() {
        let pass = &[
            "a\n,b {}",
            "a ,b {}",
            "a ,b {\n}",
            "a:matches(:hover, :focus) {}",
            ":not(:hover, :focus) {}",
        ];
        let fail = vec![
            reject_starts(
                "a,/* comment */ b,\nc {}",
                Some("a,/* comment */b,c {}"),
                &[
                    (
                        "Unexpected whitespace after \",\" in a multi-line list (@stylistic/selector-list-comma-newline-after)",
                        (1, 2),
                    ),
                    (
                        "Unexpected whitespace after \",\" in a multi-line list (@stylistic/selector-list-comma-newline-after)",
                        (1, 18),
                    ),
                ],
            ),
            reject_start(
                "a,\nb ,c {}",
                Some("a,b ,c {}"),
                "Unexpected whitespace after \",\" in a multi-line list (@stylistic/selector-list-comma-newline-after)",
                (1, 2),
            ),
            reject_start(
                "a,\r\nb ,c {}",
                Some("a,b ,c {}"),
                "Unexpected whitespace after \",\" in a multi-line list (@stylistic/selector-list-comma-newline-after)",
                (1, 2),
            ),
            reject_start(
                "a,\nb ,c {\n}",
                Some("a,b ,c {\n}"),
                "Unexpected whitespace after \",\" in a multi-line list (@stylistic/selector-list-comma-newline-after)",
                (1, 2),
            ),
            reject_start(
                "a,\n\n   \t b ,c {\n}",
                Some("a,b ,c {\n}"),
                "Unexpected whitespace after \",\" in a multi-line list (@stylistic/selector-list-comma-newline-after)",
                (1, 2),
            ),
            reject_starts(
                "a,\n/*comment*/\nb ,\nc {\n}",
                Some("a,\n/*comment*/b ,c {\n}"),
                &[
                    (
                        "Unexpected whitespace after \",\" in a multi-line list (@stylistic/selector-list-comma-newline-after)",
                        (1, 2),
                    ),
                    (
                        "Unexpected whitespace after \",\" in a multi-line list (@stylistic/selector-list-comma-newline-after)",
                        (3, 3),
                    ),
                ],
            ),
            reject_starts(
                "a,\nb,\nc,\nd,\ne,\nf,\ng,\nh,\ni,\nj,\nk,\nl,\nm,\nn,\no,\np,\nq,\nr,\ns,\nt,\nu,\nv,\nw,\nx,\ny,\nz {\n}",
                Some("a,b,c,d,e,f,g,h,i,j,k,l,m,n,o,p,q,r,s,t,u,v,w,x,y,z {\n}"),
                &[
                    (
                        "Unexpected whitespace after \",\" in a multi-line list (@stylistic/selector-list-comma-newline-after)",
                        (1, 2),
                    ),
                    (
                        "Unexpected whitespace after \",\" in a multi-line list (@stylistic/selector-list-comma-newline-after)",
                        (2, 2),
                    ),
                    (
                        "Unexpected whitespace after \",\" in a multi-line list (@stylistic/selector-list-comma-newline-after)",
                        (3, 2),
                    ),
                    (
                        "Unexpected whitespace after \",\" in a multi-line list (@stylistic/selector-list-comma-newline-after)",
                        (4, 2),
                    ),
                    (
                        "Unexpected whitespace after \",\" in a multi-line list (@stylistic/selector-list-comma-newline-after)",
                        (5, 2),
                    ),
                    (
                        "Unexpected whitespace after \",\" in a multi-line list (@stylistic/selector-list-comma-newline-after)",
                        (6, 2),
                    ),
                    (
                        "Unexpected whitespace after \",\" in a multi-line list (@stylistic/selector-list-comma-newline-after)",
                        (7, 2),
                    ),
                    (
                        "Unexpected whitespace after \",\" in a multi-line list (@stylistic/selector-list-comma-newline-after)",
                        (8, 2),
                    ),
                    (
                        "Unexpected whitespace after \",\" in a multi-line list (@stylistic/selector-list-comma-newline-after)",
                        (9, 2),
                    ),
                    (
                        "Unexpected whitespace after \",\" in a multi-line list (@stylistic/selector-list-comma-newline-after)",
                        (10, 2),
                    ),
                    (
                        "Unexpected whitespace after \",\" in a multi-line list (@stylistic/selector-list-comma-newline-after)",
                        (11, 2),
                    ),
                    (
                        "Unexpected whitespace after \",\" in a multi-line list (@stylistic/selector-list-comma-newline-after)",
                        (12, 2),
                    ),
                    (
                        "Unexpected whitespace after \",\" in a multi-line list (@stylistic/selector-list-comma-newline-after)",
                        (13, 2),
                    ),
                    (
                        "Unexpected whitespace after \",\" in a multi-line list (@stylistic/selector-list-comma-newline-after)",
                        (14, 2),
                    ),
                    (
                        "Unexpected whitespace after \",\" in a multi-line list (@stylistic/selector-list-comma-newline-after)",
                        (15, 2),
                    ),
                    (
                        "Unexpected whitespace after \",\" in a multi-line list (@stylistic/selector-list-comma-newline-after)",
                        (16, 2),
                    ),
                    (
                        "Unexpected whitespace after \",\" in a multi-line list (@stylistic/selector-list-comma-newline-after)",
                        (17, 2),
                    ),
                    (
                        "Unexpected whitespace after \",\" in a multi-line list (@stylistic/selector-list-comma-newline-after)",
                        (18, 2),
                    ),
                    (
                        "Unexpected whitespace after \",\" in a multi-line list (@stylistic/selector-list-comma-newline-after)",
                        (19, 2),
                    ),
                    (
                        "Unexpected whitespace after \",\" in a multi-line list (@stylistic/selector-list-comma-newline-after)",
                        (20, 2),
                    ),
                    (
                        "Unexpected whitespace after \",\" in a multi-line list (@stylistic/selector-list-comma-newline-after)",
                        (21, 2),
                    ),
                    (
                        "Unexpected whitespace after \",\" in a multi-line list (@stylistic/selector-list-comma-newline-after)",
                        (22, 2),
                    ),
                    (
                        "Unexpected whitespace after \",\" in a multi-line list (@stylistic/selector-list-comma-newline-after)",
                        (23, 2),
                    ),
                    (
                        "Unexpected whitespace after \",\" in a multi-line list (@stylistic/selector-list-comma-newline-after)",
                        (24, 2),
                    ),
                    (
                        "Unexpected whitespace after \",\" in a multi-line list (@stylistic/selector-list-comma-newline-after)",
                        (25, 2),
                    ),
                ],
            ),
            {
                let mut case = reject_start(
                    "[a,\nurl(a\"b)] {}",
                    Some("[a,\nurl(a\"b)] {}"),
                    "Unexpected whitespace after \",\" in a multi-line list (@stylistic/selector-list-comma-newline-after)",
                    (1, 3),
                );
                case.unfixable = true;
                case
            },
        ];
        Tester::new(NAME, json!(["never-multi-line"]), pass, &fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn css_never_multi_line_vertical_tab() {
        let pass: &[&str] = &[];
        let fail = vec![reject_warnings(
            "a, \u{b}b,\nc {}",
            Some("a,\u{b}b,c {}"),
            vec![
                (
                    "Unexpected whitespace after \",\" in a multi-line list (@stylistic/selector-list-comma-newline-after)".to_string(),
                    (1, 2, 1, 3),
                ),
                (
                    "Unexpected whitespace after \",\" in a multi-line list (@stylistic/selector-list-comma-newline-after)".to_string(),
                    (1, 6, 1, 7),
                ),
            ],
        )];
        Tester::new(NAME, json!(["never-multi-line"]), pass, &fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn less_always() {
        let pass = &[
            ".a:hover when(1 = 1), .b { color: red; }",
            ".a:hover when(1 = 1), (2 = 2) { color: red; }",
            "a, // comment\nb {}",
            "a,   // comment\nb {}",
            "a,\t// comment\nb {}",
            "a,\t\t// comment\nb {}",
            "a, \t \t // comment\nb {}",
            ".col( @a, @b ) {}",
            ".col3( @a, @b ) {}",
            ".a:hover when (1 = 1), .b { color: red; }",
        ];
        let fail = vec![reject_start(
            ".a:hover WHEN (1 = 1), .b { color: red; }",
            Some(".a:hover WHEN (1 = 1),\n .b { color: red; }"),
            "Expected newline after \",\" (@stylistic/less/selector-list-comma-newline-after)",
            (1, 22),
        )];
        Tester::new(
            "@stylistic/less/selector-list-comma-newline-after",
            json!(["always"]),
            pass,
            &fail,
        )
        .with_custom_syntax("postcss-less")
        .with_fix(true)
        .test();
    }

    #[test]
    fn scss_always_inline_comment_accepts() {
        let pass = &[
            "a, // comment\nb {}",
            "a,   // comment\nb {}",
            "a,\t// comment\nb {}",
            "a,\t\t// comment\nb {}",
            "a, \t \t // comment\nb {}",
            "a, // c */ d\nb {}",
            "a, // c /* d\nb {}",
            "a, // c */\nb {}",
        ];
        let fail = Vec::<FailCase>::new();
        Tester::new(
            "@stylistic/scss/selector-list-comma-newline-after",
            json!(["always"]),
            pass,
            &fail,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }

    #[test]
    fn scss_always_inline_comment_fixes() {
        let pass: &[&str] = &[];
        let fail = vec![
            reject_start(
                ".a // c\n.b, .c {}",
                Some(".a // c\n.b,\n .c {}"),
                "Expected newline after \",\" (@stylistic/scss/selector-list-comma-newline-after)",
                (2, 3),
            ),
            reject_start(
                "a, // c\r b {}",
                Some("a, // c\n\r b {}"),
                "Expected newline after \",\" (@stylistic/scss/selector-list-comma-newline-after)",
                (1, 2),
            ),
            reject_start(
                "a, // c\u{c} b {}",
                Some("a, // c\n\u{c} b {}"),
                "Expected newline after \",\" (@stylistic/scss/selector-list-comma-newline-after)",
                (1, 2),
            ),
        ];
        Tester::new(
            "@stylistic/scss/selector-list-comma-newline-after",
            json!(["always"]),
            pass,
            &fail,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }

    #[test]
    fn scss_never_multi_line_inline_comment_unfixable() {
        let pass: &[&str] = &[];
        let fail = vec![{
            let mut case = reject_start(
                ".a, // c\n.b {}",
                Some(".a, // c\n.b {}"),
                "Unexpected whitespace after \",\" in a multi-line list (@stylistic/scss/selector-list-comma-newline-after)",
                (1, 3),
            );
            case.unfixable = true;
            case
        }];
        Tester::new(
            "@stylistic/scss/selector-list-comma-newline-after",
            json!(["never-multi-line"]),
            pass,
            &fail,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }
}
