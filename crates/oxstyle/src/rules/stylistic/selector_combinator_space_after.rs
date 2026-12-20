//! `@stylistic/selector-combinator-space-after` - require or disallow space after selector combinators.
//!
//! Combinators are found outside comments, strings, escapes, attribute selectors
//! and parenthesized pseudo arguments; leading and trailing combinators of a complex
//! selector are ignored like stylelint-stylistic. Whitespace is checked over the
//! escape-masked selector copy, with fix guards for inline-comment breaks and
//! escaped characters. This module also provides combinator scanning to the
//! matching `-before` rule.

use serde_json::Value;

use super::common::{
    Expectation, Whitespace, point, report_charset_warning, span, tree, whitespace_after_violates,
};
use super::selector_list_comma_space_after::rule_selectors;
use super::selector_list_comma_space_after::{
    build_copies, edit_keeps_escaped_character, has_inline_comment_break,
    is_standard_rule_selector, run_behind_len, scan_selector,
};
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Require a single space or disallow whitespace after the combinators of selectors.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/selector-combinator-space-after/README.md>
    ///
    /// ### Options
    ///
    /// `"always" | "never"`. Checks `>`, `+`, `~`, `>>>` and `||` combinators following a selector component and before another one. The descendant combinator is not checked, and neither are combinators inside parenthesized pseudo arguments such as `:nth-child(2n + 1)`. Whitespace runs are read over a selector copy with escapes masked, so an escaped space or tab remains part of the adjacent name.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for `"always"`:
    ///
    /// ```css
    /// a +b { color: pink; }
    /// a>b { color: pink; }
    /// ```
    ///
    /// Examples of **correct** code for `"always"`:
    ///
    /// ```css
    /// a + b { color: pink; }
    /// a> b { color: pink; }
    /// ```
    "@stylistic/selector-combinator-space-after", style, fix = fix;
    #[derive(Debug, Clone, Copy)]
    pub struct StylisticSelectorCombinatorSpaceAfter {
        /// `true` for `"always"`, `false` for `"never"`.
        always: bool,
    }
}

/// Byte range of one combinator operator in the selector text.
#[derive(Debug, Clone, Copy)]
pub(super) struct CombinatorHit {
    pub start: usize,
    pub end: usize,
}

/// Builds selector copies where comments and inert spans are masked: `plain`
/// also hides comments as whitespace for leading-token checks, `comments` keeps
/// them as non-whitespace tokens for first/last sibling checks.
fn masked_buffers(selector: &str, syntax: oxc_css_parser::Syntax) -> (String, String) {
    let scan = scan_selector(selector, syntax);
    let mut plain = selector.as_bytes().to_vec();
    let mut comments = selector.as_bytes().to_vec();
    let len = plain.len();
    for c in &scan.comments {
        let start = c.start.min(len);
        let end = c.end.min(len);
        for b in &mut plain[start..end] {
            *b = b' ';
        }
        for b in &mut comments[start..end] {
            *b = b'x';
        }
    }
    for span in scan
        .strings
        .iter()
        .chain(scan.escapes.iter())
        .chain(scan.addresses.iter())
    {
        let start = span.start.min(len);
        let end = span.end.min(len);
        for b in &mut plain[start..end] {
            *b = b'x';
        }
        for b in &mut comments[start..end] {
            *b = b'x';
        }
    }
    (
        String::from_utf8(plain).unwrap_or_else(|_| selector.to_owned()),
        String::from_utf8(comments).unwrap_or_else(|_| selector.to_owned()),
    )
}

/// Splits a selector list at top-level commas outside parentheses and brackets.
fn top_level_segments(plain: &[u8]) -> Vec<(usize, usize)> {
    let mut segments = Vec::new();
    let mut paren_depth = 0usize;
    let mut bracket_depth = 0usize;
    let mut start = 0usize;
    for (i, &b) in plain.iter().enumerate() {
        match b {
            b'(' => paren_depth += 1,
            b')' => paren_depth = paren_depth.saturating_sub(1),
            b'[' => bracket_depth += 1,
            b']' => bracket_depth = bracket_depth.saturating_sub(1),
            b',' if paren_depth == 0 && bracket_depth == 0 => {
                segments.push((start, i));
                start = i + 1;
            }
            _ => {}
        }
    }
    segments.push((start, plain.len()));
    segments
}

fn is_js_whitespace(c: char) -> bool {
    c.is_whitespace()
}

/// Finds standard combinators outside comments, strings, escapes, attribute
/// blocks and parenthesized pseudo arguments. Leading/trailing combinators of a
/// complex selector are ignored; `-before` additionally ignores a combinator
/// preceded only by comments so a comment-leading nested selector is accepted.
pub(super) fn find_combinators(
    selector: &str,
    syntax: oxc_css_parser::Syntax,
    location_before: bool,
) -> Vec<CombinatorHit> {
    let (plain, comments) = masked_buffers(selector, syntax);
    let plain_bytes = plain.as_bytes();
    let segments = top_level_segments(plain_bytes);
    let mut hits = Vec::new();
    for (seg_start, seg_end) in segments {
        let mut paren_depth = 0usize;
        let mut bracket_depth = 0usize;
        let mut i = seg_start;
        while i < seg_end {
            let b = plain_bytes[i];
            match b {
                b'(' => {
                    paren_depth += 1;
                    i += 1;
                    continue;
                }
                b')' => {
                    paren_depth = paren_depth.saturating_sub(1);
                    i += 1;
                    continue;
                }
                b'[' => {
                    bracket_depth += 1;
                    i += 1;
                    continue;
                }
                b']' => {
                    bracket_depth = bracket_depth.saturating_sub(1);
                    i += 1;
                    continue;
                }
                _ => {}
            }
            if paren_depth > 0 || bracket_depth > 0 {
                i += 1;
                continue;
            }
            let op_len = if b == b'>' {
                if plain_bytes.get(i..i + 3).is_some_and(|s| s == b">>>") {
                    3
                } else {
                    1
                }
            } else if b == b'+' || b == b'~' {
                1
            } else if b == b'|' && plain_bytes.get(i + 1) == Some(&b'|') {
                2
            } else {
                0
            };
            if op_len == 0 {
                i += 1;
                continue;
            }
            let start = i;
            let end = i + op_len;
            let before_all = comments.get(seg_start..start).unwrap_or("");
            let after_all = comments.get(end..seg_end).unwrap_or("");
            let is_first = before_all.trim_matches(is_js_whitespace).is_empty();
            let is_last = after_all.trim_matches(is_js_whitespace).is_empty();
            if !is_first && !is_last {
                let skip_before = if location_before {
                    plain
                        .get(seg_start..start)
                        .unwrap_or("")
                        .trim_matches(is_js_whitespace)
                        .is_empty()
                } else {
                    false
                };
                if !skip_before {
                    hits.push(CombinatorHit { start, end });
                }
            }
            i = end;
        }
    }
    hits
}

impl CssRule for StylisticSelectorCombinatorSpaceAfter {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let always = match primary?.as_str()? {
            "always" => true,
            "never" => false,
            _ => return None,
        };
        Some(Self { always })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        report_charset_warning(ctx, Self::NAME);
        let tree = tree(ctx);
        let source = tree.source;
        let syntax = ctx.syntax;
        let expectation = if self.always {
            Expectation::Always
        } else {
            Expectation::Never
        };
        for (base, selector_cow, raw_before_cow) in rule_selectors(source, &tree, syntax) {
            let selector = selector_cow.as_ref();
            let _raw_before = raw_before_cow.as_ref();
            if selector.is_empty() || !is_standard_rule_selector(syntax, selector) {
                continue;
            }
            let scan = scan_selector(selector, syntax);
            let copies = build_copies(selector, &scan, syntax);
            let hits = find_combinators(selector, syntax, false);
            for hit in hits {
                let combinator = &selector[hit.start..hit.end];
                // `>>>` is reported at its first `>` but space is checked behind
                // its last character.
                let check_index = hit.end - 1;
                if !whitespace_after_violates(
                    Whitespace::Space,
                    expectation,
                    &copies.run,
                    check_index,
                    None,
                    false,
                ) {
                    continue;
                }
                let edit_start = check_index + 1;
                let edit_end = edit_start + run_behind_len(&copies.run, check_index);
                let replacement = if self.always { " " } else { "" };
                // A run crossing an inline-comment break or changing a character
                // escaped by a preceding odd backslash is left unfixed.
                let mut fixable = true;
                if has_inline_comment_break(&scan, syntax, edit_start, edit_end) {
                    fixable = false;
                }
                if fixable
                    && !edit_keeps_escaped_character(selector, edit_start, edit_end, replacement)
                {
                    fixable = false;
                }
                let fix = if fixable {
                    Some(Fix::single(
                        span(base + edit_start, base + edit_end),
                        replacement,
                    ))
                } else {
                    None
                };
                let message = if self.always {
                    format!("Expected single space after \"{combinator}\"")
                } else {
                    format!("Unexpected whitespace after \"{combinator}\"")
                };
                ctx.report_with_fix(Self::NAME, point(base + hit.start), message, fix);
            }
        }
    }
}

crate::impl_rule_runner!(StylisticSelectorCombinatorSpaceAfter, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::StylisticSelectorCombinatorSpaceAfter;
    use crate::tester::{FailCase, Tester, reject_message, reject_messages, reject_start};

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

    const NAME: &str = StylisticSelectorCombinatorSpaceAfter::NAME;

    #[test]
    fn css_always() {
        let pass = &[
            "a + a {}",
            "a > a {}",
            "a ~ a {}",
            "a >>> a {}",
            ".foo ~ a + bar {}",
            "a+ a {}",
            "a> a {}",
            "a~ a {}",
            "a>>> a {}",
            "a\n+ a {}",
            "a\r\n+ a {}",
            "a\n> a {}",
            "a\r\n> a {}",
            "a\n~ a {}",
            "a\n>>> a {}",
            "a\r\n>>> a {}",
            "a~ a+ bar {}",
            ".foo:nth-child(2n+1) {}",
            ".foo:nth-child(2n-1) {}",
            "a[rel~='copyright'] {}",
            ".foo\\+bar {}",
            "a [type='button'] {}",
            "a  a {}",
            "a\na {}",
            "a\r\na {}",
            "a\n\na {}",
            "a\r\n\r\na {}",
            ":root { --foo: 1px; }",
            "html { --foo: 1px; }",
            ":root { --custom-property-set: {} }",
            "html { --custom-property-set: {} }",
            "namespace|type#id > .foo {}",
            ".a { &.b {} }",
            ".a { & .b {} }",
            ".a { &:first-child {} }",
            "a[b=#{c}] { }",
        ];
        let fail = vec![
            reject_start(
                "a>\\\tb {}",
                Some("a> \\\tb {}"),
                "Expected single space after \">\" (@stylistic/selector-combinator-space-after)",
                (1, 2),
            ),
            reject_start(
                "a+  a {}",
                Some("a+ a {}"),
                "Expected single space after \"+\" (@stylistic/selector-combinator-space-after)",
                (1, 2),
            ),
            reject_start(
                "a+\na {}",
                Some("a+ a {}"),
                "Expected single space after \"+\" (@stylistic/selector-combinator-space-after)",
                (1, 2),
            ),
            reject_start(
                "a+a {}",
                Some("a+ a {}"),
                "Expected single space after \"+\" (@stylistic/selector-combinator-space-after)",
                (1, 2),
            ),
            reject_start(
                "a>a {}",
                Some("a> a {}"),
                "Expected single space after \">\" (@stylistic/selector-combinator-space-after)",
                (1, 2),
            ),
            reject_start(
                "a~a {}",
                Some("a~ a {}"),
                "Expected single space after \"~\" (@stylistic/selector-combinator-space-after)",
                (1, 2),
            ),
            reject_start(
                "a + .foo.bar ~a {}",
                Some("a + .foo.bar ~ a {}"),
                "Expected single space after \"~\" (@stylistic/selector-combinator-space-after)",
                (1, 14),
            ),
            reject_start(
                "#foo +.foo.bar ~ a {}",
                Some("#foo + .foo.bar ~ a {}"),
                "Expected single space after \"+\" (@stylistic/selector-combinator-space-after)",
                (1, 6),
            ),
            reject_start(
                "a >>>a {}",
                Some("a >>> a {}"),
                "Expected single space after \">>>\" (@stylistic/selector-combinator-space-after)",
                (1, 3),
            ),
            reject_start(
                "namespace|type#id >.foo {}",
                Some("namespace|type#id > .foo {}"),
                "Expected single space after \">\" (@stylistic/selector-combinator-space-after)",
                (1, 19),
            ),
            reject_starts(
                "a >a >a {}",
                Some("a > a > a {}"),
                &[
                    (
                        "Expected single space after \">\" (@stylistic/selector-combinator-space-after)",
                        (1, 3),
                    ),
                    (
                        "Expected single space after \">\" (@stylistic/selector-combinator-space-after)",
                        (1, 6),
                    ),
                ],
            ),
            reject_start(
                ".a { &>.b {} }",
                Some(".a { &> .b {} }"),
                "Expected single space after \">\" (@stylistic/selector-combinator-space-after)",
                (1, 7),
            ),
            reject_start(
                ".a { &+.b {} }",
                Some(".a { &+ .b {} }"),
                "Expected single space after \"+\" (@stylistic/selector-combinator-space-after)",
                (1, 7),
            ),
            reject_start(
                "a/*comment*/>/*comment*/a {}",
                Some("a/*comment*/> /*comment*/a {}"),
                "Expected single space after \">\" (@stylistic/selector-combinator-space-after)",
                (1, 13),
            ),
            reject_starts(
                "a/*comment*/>/*comment*/a, b/*comment*/>/*comment*/b {}",
                Some("a/*comment*/> /*comment*/a, b/*comment*/> /*comment*/b {}"),
                &[
                    (
                        "Expected single space after \">\" (@stylistic/selector-combinator-space-after)",
                        (1, 13),
                    ),
                    (
                        "Expected single space after \">\" (@stylistic/selector-combinator-space-after)",
                        (1, 40),
                    ),
                ],
            ),
        ];
        Tester::new(NAME, json!(["always"]), pass, &fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn css_never() {
        let pass = &[
            "a +a {}",
            "a >a {}",
            "a ~a {}",
            "a >>>a {}",
            ".foo ~a +bar {}",
            "a+a {}",
            "a>a {}",
            "a~a {}",
            "a\n+a {}",
            "a\r\n+a {}",
            "a\n>a {}",
            "a\n~a {}",
            "a\r\n~a {}",
            "a\n>>>a {}",
            "a\r\n>>>a {}",
            ".foo:nth-child(2n + 1) {}",
            ".foo:nth-child(2n - 1) {}",
            "a[rel~='copyright'] {}",
            "a [type='button'] {}",
            "a  a {}",
            "a\na {}",
            "a\r\na {}",
            "a\n\na {}",
            "a\r\n\r\na {}",
            "namespace|type#id >.foo {}",
        ];
        let fail = vec![
            reject_start(
                "a> \\\tb {}",
                Some("a>\\\tb {}"),
                "Unexpected whitespace after \">\" (@stylistic/selector-combinator-space-after)",
                (1, 2),
            ),
            reject_start(
                "a+ a {}",
                Some("a+a {}"),
                "Unexpected whitespace after \"+\" (@stylistic/selector-combinator-space-after)",
                (1, 2),
            ),
            reject_start(
                "a> a {}",
                Some("a>a {}"),
                "Unexpected whitespace after \">\" (@stylistic/selector-combinator-space-after)",
                (1, 2),
            ),
            reject_start(
                "a~ a {}",
                Some("a~a {}"),
                "Unexpected whitespace after \"~\" (@stylistic/selector-combinator-space-after)",
                (1, 2),
            ),
            reject_start(
                "a+\na{}",
                Some("a+a{}"),
                "Unexpected whitespace after \"+\" (@stylistic/selector-combinator-space-after)",
                (1, 2),
            ),
            reject_start(
                "a+\r\na{}",
                Some("a+a{}"),
                "Unexpected whitespace after \"+\" (@stylistic/selector-combinator-space-after)",
                (1, 2),
            ),
            reject_start(
                "a>\na{}",
                Some("a>a{}"),
                "Unexpected whitespace after \">\" (@stylistic/selector-combinator-space-after)",
                (1, 2),
            ),
            reject_start(
                "a>\r\na{}",
                Some("a>a{}"),
                "Unexpected whitespace after \">\" (@stylistic/selector-combinator-space-after)",
                (1, 2),
            ),
            reject_start(
                "a~\na{}",
                Some("a~a{}"),
                "Unexpected whitespace after \"~\" (@stylistic/selector-combinator-space-after)",
                (1, 2),
            ),
            reject_start(
                "a~\r\na{}",
                Some("a~a{}"),
                "Unexpected whitespace after \"~\" (@stylistic/selector-combinator-space-after)",
                (1, 2),
            ),
            reject_start(
                "a + .foo.bar ~a {}",
                Some("a +.foo.bar ~a {}"),
                "Unexpected whitespace after \"+\" (@stylistic/selector-combinator-space-after)",
                (1, 3),
            ),
            reject_start(
                "#foo +.foo.bar ~ a {}",
                Some("#foo +.foo.bar ~a {}"),
                "Unexpected whitespace after \"~\" (@stylistic/selector-combinator-space-after)",
                (1, 16),
            ),
            reject_start(
                "a >>> a {}",
                Some("a >>>a {}"),
                "Unexpected whitespace after \">>>\" (@stylistic/selector-combinator-space-after)",
                (1, 3),
            ),
            reject_start(
                "a/*comment*/ > /*comment*/a {}",
                Some("a/*comment*/ >/*comment*/a {}"),
                "Unexpected whitespace after \">\" (@stylistic/selector-combinator-space-after)",
                (1, 14),
            ),
            reject_starts(
                "a/*comment*/ > /*comment*/a, b/*comment*/ > /*comment*/b {}",
                Some("a/*comment*/ >/*comment*/a, b/*comment*/ >/*comment*/b {}"),
                &[
                    (
                        "Unexpected whitespace after \">\" (@stylistic/selector-combinator-space-after)",
                        (1, 14),
                    ),
                    (
                        "Unexpected whitespace after \">\" (@stylistic/selector-combinator-space-after)",
                        (1, 43),
                    ),
                ],
            ),
        ];
        Tester::new(NAME, json!(["never"]), pass, &fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn less_always() {
        let pass = &[".a when (@size>=60) and (@size<102) {}"];
        let fail = vec![reject_message(
            "a+  a {}",
            Some("a+ a {}"),
            "Expected single space after \"+\" (@stylistic/less/selector-combinator-space-after)",
        )];
        Tester::new(
            "@stylistic/less/selector-combinator-space-after",
            json!(["always"]),
            pass,
            &fail,
        )
        .with_custom_syntax("postcss-less")
        .with_fix(true)
        .test();
    }

    #[test]
    fn scss_always() {
        let pass = &["a { > /*comment*/a, > /*comment*/.b{} }", "a ~, b {}"];
        let fail = vec![
            reject_start(
                ".a,\n// A comment.\n.b >.c {\n\tcolor: green;\n}",
                Some(".a,\n// A comment.\n.b > .c {\n\tcolor: green;\n}"),
                "Expected single space after \">\" (@stylistic/scss/selector-combinator-space-after)",
                (3, 4),
            ),
            reject_start(
                "a>// c\nb { c: d }",
                Some("a> // c\nb { c: d }"),
                "Expected single space after \">\" (@stylistic/scss/selector-combinator-space-after)",
                (1, 2),
            ),
        ];
        Tester::new(
            "@stylistic/scss/selector-combinator-space-after",
            json!(["always"]),
            pass,
            &fail,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }

    #[test]
    fn scss_never() {
        let pass = &["a { >/*comment*/a, >/*comment*/.b {} }", "a ~, b {}"];
        let fail = Vec::<FailCase>::new();
        Tester::new(
            "@stylistic/scss/selector-combinator-space-after",
            json!(["never"]),
            pass,
            &fail,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }
}
