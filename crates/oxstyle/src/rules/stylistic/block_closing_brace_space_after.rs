//! Requires a single space or disallows whitespace after the closing brace of blocks
//! (`@stylistic/block-closing-brace-space-after`).
//!
//! - Primary options: `"always"`, `"never"`, `"always-single-line"`, `"never-single-line"`,
//!   `"always-multi-line"` and `"never-multi-line"`.
//! - The whitespace is the raw before the next sibling; a single trailing semicolon after
//!   a closed rule is skipped, while a second stray semicolon leaves the run unfixable and
//!   the warning stands.
//! - Rules report before at-rules; empty blocks are skipped and the block text decides
//!   whether a single-line or multi-line option applies.

use serde_json::Value;

use super::block_closing_brace_space_before::is_css_whitespace_char;
use super::block_opening_brace_space_before::is_css_whitespace_byte;
use super::common::{Expectation, Tree, point, report_charset_warning, span, tree};
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Requires a single space or disallows whitespace after the closing brace of blocks.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/block-closing-brace-space-after/README.md>
    ///
    /// ### Options
    ///
    /// `"always"` requires one space after every closing brace; `"never"` disallows
    /// whitespace there. The `-single-line` and `-multi-line` forms apply only to blocks of
    /// that shape.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for `"always"`:
    /// ```css
    /// a { color: pink; }b { color: red; }
    /// ```
    ///
    /// Examples of **correct** code for `"always"`:
    /// ```css
    /// a { color: pink; } b { color: red; }
    /// ```
    ///
    /// Examples of **incorrect** code for `"never"`:
    /// ```css
    /// a { color: pink; } b { color: red; }
    /// ```
    ///
    /// Examples of **correct** code for `"never"`:
    /// ```css
    /// a { color: pink; }b { color: red; }
    /// ```
    "@stylistic/block-closing-brace-space-after", style, fix = fix;
    #[derive(Debug, Clone, Copy)]
    pub struct StylisticBlockClosingBraceSpaceAfter {
        /// Primary option, including its single-line/multi-line qualifier.
        expectation: Expectation,
    }
}

impl CssRule for StylisticBlockClosingBraceSpaceAfter {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let expectation = Expectation::parse(primary?.as_str()?)?;
        Some(Self { expectation })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        report_charset_warning(ctx, Self::NAME);
        let tree = tree(ctx);
        let source = tree.source;
        // Rules report before at-rules, matching Stylelint's walk order.
        for is_at_rule in [false, true] {
            for (id, node) in tree.nodes.iter().enumerate().skip(1) {
                if is_at_rule {
                    if !node.is_at_rule() {
                        continue;
                    }
                } else if !node.is_rule() {
                    continue;
                }
                let (Some(open), Some(close)) = (node.open_brace, node.close_brace) else {
                    continue;
                };
                let parent = node.parent;
                let Some(parent) = parent else {
                    continue;
                };
                let siblings = &tree.nodes[parent].children;
                let Some(pos) = siblings.iter().position(|&c| c == id) else {
                    continue;
                };
                // The gap after a brace is the raw before the next sibling; the last child
                // has no following gap to judge.
                let Some(&next_id) = siblings.get(pos + 1) else {
                    continue;
                };
                let next_node = &tree.nodes[next_id];
                let block = source.get(open as usize..=close as usize).unwrap_or("");
                if !self.expectation.asks_of(block) {
                    continue;
                }
                let before_span = raw_before_span(&tree, parent, pos + 1);
                let before = source.get(before_span.0..before_span.1).unwrap_or("");
                let mut prefix = String::with_capacity(before.len() + 4);
                prefix.push_str(before);
                let next_text = source
                    .get(next_node.start as usize..next_node.end as usize)
                    .unwrap_or("");
                prefix.push_str(next_text);
                // One semicolon directly after the closing brace belongs to the closed rule.
                let skip_semicolon = prefix.starts_with(';');
                if skip_semicolon {
                    prefix.remove(0);
                }
                let mut chars = prefix.chars();
                let c0 = chars.next();
                let c1 = chars.next();
                let always = self.expectation.is_always();
                // `always` wants exactly one space followed by a non-whitespace character.
                let violation = if always {
                    !(c0 == Some(' ') && !c1.is_some_and(is_css_whitespace_char))
                } else {
                    c0.is_some_and(is_css_whitespace_char)
                };
                if !violation {
                    continue;
                }
                let semicolon_len = usize::from(before.starts_with(';'));
                let rest = &before[semicolon_len..];
                let run_len = rest
                    .as_bytes()
                    .iter()
                    .take_while(|&&b| is_css_whitespace_byte(b))
                    .count();
                // Anything beyond the whitespace run is a stray semicolon; leave that run to
                // `no-extra-semicolons` instead of editing over it.
                let holds_a_semicolon = run_len < rest.len();
                let fixable = !holds_a_semicolon;
                let mut new_before = String::new();
                if semicolon_len == 1 {
                    new_before.push(';');
                }
                if always {
                    new_before.push(' ');
                }
                let message = closing_after_message("space", self.expectation);
                let close = close as usize;
                // Gap through the first semicolon belongs to the rule.
                let own_len = if node.is_rule() {
                    let gap_start = close + 1;
                    let gap_end = next_node.start as usize;
                    let gap = source.get(gap_start..gap_end).unwrap_or("");
                    gap.find(';').map_or(0, |pos| pos + 1)
                } else {
                    0
                };
                let offset = (close + 1 + own_len + usize::from(skip_semicolon)).min(source.len());
                let _ = open;
                let fix = if fixable {
                    Some(Fix::single(span(before_span.0, before_span.1), new_before))
                } else {
                    None
                };
                let _ = tree;
                ctx.report_with_fix(Self::NAME, point(offset), message, fix);
            }
        }
    }
}

/// Formats the closing-brace message after `}`, appending the single/multi-line suffix
/// when the primary option asks about one.
pub(super) fn closing_after_message(whitespace: &str, expectation: Expectation) -> String {
    let expected = expectation.is_always();
    let base = match (whitespace, expected) {
        ("space", true) => "Expected single space after \"}\"".to_owned(),
        ("newline", true) => "Expected newline after \"}\"".to_owned(),
        _ => "Unexpected whitespace after \"}\"".to_owned(),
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

crate::impl_rule_runner!(StylisticBlockClosingBraceSpaceAfter, run_once);

/// Returns the byte span of the PostCSS `raws.before` text for `parent`'s child at
/// `child_pos`: from the opening brace or previous sibling's end (skipping one trailing
/// semicolon after a closed rule) up to the child's start.
pub(super) fn raw_before_span(
    tree: &Tree<'_>,
    parent_id: usize,
    child_pos: usize,
) -> (usize, usize) {
    let source = tree.source;
    let parent = &tree.nodes[parent_id];
    let child_id = parent.children[child_pos];
    let child = &tree.nodes[child_id];
    let child_start = child.start as usize;
    if child_pos == 0 {
        let front = parent.open_brace.map_or(0, |open| open as usize + 1);
        return (front.min(child_start), child_start);
    }
    let prev_id = parent.children[child_pos - 1];
    let prev = &tree.nodes[prev_id];
    let mut base = if prev.is_comment() {
        prev.end as usize
    } else if let (Some(_open), Some(close)) = (prev.open_brace, prev.close_brace) {
        close as usize + 1
    } else {
        prev.range.end as usize
    };
    if prev.is_rule() && prev.close_brace.is_some() {
        let gap_end = child_start.min(source.len());
        let gap_start = base.min(gap_end);
        if let Some(pos) = source.get(gap_start..gap_end).unwrap_or("").find(';') {
            base = gap_start + pos + 1;
        }
    }
    (base.min(child_start), child_start)
}

/// Returns the parent node ID and child index of `id`, or `None` when it is detached.
pub(super) fn child_position(tree: &Tree<'_>, id: usize) -> Option<(usize, usize)> {
    let node = &tree.nodes[id];
    let parent = node.parent?;
    let pos = tree.nodes[parent]
        .children
        .iter()
        .position(|&child| child == id)?;
    Some((parent, pos))
}

// ---- Upstream testRule conformance tests ----

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::StylisticBlockClosingBraceSpaceAfter;
    use crate::rules::stylistic::block_closing_brace_space_before::test_support::unchanged;
    use crate::tester::{Tester, reject_start};

    const NAME: &str = StylisticBlockClosingBraceSpaceAfter::NAME;

    #[test]
    fn css_always() {
        let pass: &[&str] = &[
            "a { color: pink; }",
            "a { color: pink; } b { color: red; }",
            "a { color: pink;} b { color: red;}",
            "@media print { a { color: pink; } b { color: red; } }",
            "@media print { a { color: pink; } } @media screen { b { color: red; } }",
            "@import 'foo.css';\n@import 'bar.css';",
            "@media print { a { color: pink; } b { color: red; }}",
            "@media print { a { color: pink; }} @media screen { b { color: red; }}",
            ".a {} /* stylelint-disable-line block-no-empty */",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a { color: pink; }b { color: red; }",
                Some("a { color: pink; } b { color: red; }"),
                "Expected single space after \"}\"",
                (1, 19),
            ),
            reject_start(
                "a { color: pink; }  b { color: red; }",
                Some("a { color: pink; } b { color: red; }"),
                "Expected single space after \"}\"",
                (1, 19),
            ),
            reject_start(
                "a { color: pink; }\nb { color: red; }",
                Some("a { color: pink; } b { color: red; }"),
                "Expected single space after \"}\"",
                (1, 19),
            ),
            reject_start(
                "a { color: pink; }\r\nb { color: red; }",
                Some("a { color: pink; } b { color: red; }"),
                "Expected single space after \"}\"",
                (1, 19),
            ),
            reject_start(
                "a { color: pink; }\tb { color: red; }",
                Some("a { color: pink; } b { color: red; }"),
                "Expected single space after \"}\"",
                (1, 19),
            ),
            reject_start(
                "@media print { a { color: pink; }b { color: red; }}",
                Some("@media print { a { color: pink; } b { color: red; }}"),
                "Expected single space after \"}\"",
                (1, 34),
            ),
            reject_start(
                "@media print { a { color: pink; }}@media screen { b { color: red; }}",
                Some("@media print { a { color: pink; }} @media screen { b { color: red; }}"),
                "Expected single space after \"}\"",
                (1, 35),
            ),
            reject_start(
                "a {};b {}",
                Some("a {}; b {}"),
                "Expected single space after \"}\"",
                (1, 6),
            ),
            reject_start(
                "a {} ;b {}",
                Some("a {} ; b {}"),
                "Expected single space after \"}\"",
                (1, 7),
            ),
            reject_start(
                "a{};;b{}",
                Some("a{};; b{}"),
                "Expected single space after \"}\"",
                (1, 6),
            ),
            unchanged(
                reject_start(
                    "a{};;;b{}",
                    Some("a{};;;b{}"),
                    "Expected single space after \"}\"",
                    (1, 6),
                ),
                "a{};;;b{}",
            ),
            reject_start(
                "a {}/* c */b {}",
                Some("a {} /* c */b {}"),
                "Expected single space after \"}\"",
                (1, 5),
            ),
        ];
        Tester::new(NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn css_never() {
        let pass: &[&str] = &[
            "a { color: pink; }",
            "a { color: pink; }b { color: red; }",
            "a { color: pink;}b { color: red;}",
            "@media print { a { color: pink; }b { color: red; } }",
            "@media print { a { color: pink; } }@media screen { b { color: red; } }",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a { color: pink; } b { color: red; }",
                Some("a { color: pink; }b { color: red; }"),
                "Unexpected whitespace after \"}\"",
                (1, 19),
            ),
            reject_start(
                "a { color: pink; }  b { color: red; }",
                Some("a { color: pink; }b { color: red; }"),
                "Unexpected whitespace after \"}\"",
                (1, 19),
            ),
            reject_start(
                "a { color: pink; }\nb { color: red; }",
                Some("a { color: pink; }b { color: red; }"),
                "Unexpected whitespace after \"}\"",
                (1, 19),
            ),
            reject_start(
                "a { color: pink; }\r\nb { color: red; }",
                Some("a { color: pink; }b { color: red; }"),
                "Unexpected whitespace after \"}\"",
                (1, 19),
            ),
            reject_start(
                "a { color: pink; }\tb { color: red; }",
                Some("a { color: pink; }b { color: red; }"),
                "Unexpected whitespace after \"}\"",
                (1, 19),
            ),
            reject_start(
                "@media print { a { color: pink; } b { color: red; }}",
                Some("@media print { a { color: pink; }b { color: red; }}"),
                "Unexpected whitespace after \"}\"",
                (1, 34),
            ),
            reject_start(
                "@media print { a { color: pink; }} @media screen { b { color: red; }}",
                Some("@media print { a { color: pink; }}@media screen { b { color: red; }}"),
                "Unexpected whitespace after \"}\"",
                (1, 35),
            ),
            reject_start(
                "a {}; b {}",
                Some("a {};b {}"),
                "Unexpected whitespace after \"}\"",
                (1, 6),
            ),
            reject_start(
                "a {} ; b {}",
                Some("a {} ;b {}"),
                "Unexpected whitespace after \"}\"",
                (1, 7),
            ),
            reject_start(
                "a {} /* c */ b {}",
                Some("a {}/* c */ b {}"),
                "Unexpected whitespace after \"}\"",
                (1, 5),
            ),
        ];
        Tester::new(NAME, json!(["never"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn css_always_single_line() {
        let pass: &[&str] = &[
            "a { color: pink; background: orange; }",
            "a { color: pink; background: orange; } b { color: red; }",
            "a { color: pink; background: orange;} b { color: red;}",
            "a { color:\npink;}",
            "a { color:\r\npink;}",
            "a { color:\npink;}b { color: red; }",
            "a { color:\npink;}b { color:\nred;}",
            "@media print { a {\ncolor: pink; } b { color: red;}}",
            "@media print { a {\ncolor: pink; }} @media screen { b { color: red;}}",
            "@media print { a {\r\ncolor: pink; }} @media screen { b { color: red;}}",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a { color: pink; background: orange;}b { color: red; }",
                Some("a { color: pink; background: orange;} b { color: red; }"),
                "Expected single space after \"}\" of a single-line block",
                (1, 38),
            ),
            reject_start(
                "a { color: pink; background: orange;}  b { color: red; }",
                Some("a { color: pink; background: orange;} b { color: red; }"),
                "Expected single space after \"}\" of a single-line block",
                (1, 38),
            ),
            reject_start(
                "a { color: pink; background: orange;}\tb { color: red; }",
                Some("a { color: pink; background: orange;} b { color: red; }"),
                "Expected single space after \"}\" of a single-line block",
                (1, 38),
            ),
            reject_start(
                "@media print { a { color: pink; }b { color: red; }}",
                Some("@media print { a { color: pink; } b { color: red; }}"),
                "Expected single space after \"}\" of a single-line block",
                (1, 34),
            ),
            reject_start(
                "@media print { a { color: pink; }}@media screen { b { color: red; }}",
                Some("@media print { a { color: pink; }} @media screen { b { color: red; }}"),
                "Expected single space after \"}\" of a single-line block",
                (1, 35),
            ),
        ];
        Tester::new(NAME, json!(["always-single-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn css_never_single_line() {
        let pass: &[&str] = &[
            "a { color: pink; background: orange; }",
            "a { color: pink; background: orange; }b { color: red; }",
            "a { color: pink; background: orange;}b { color: red;}",
            "a { color:\npink;}",
            "a { color:\r\npink;}",
            "a { color:\npink;} b { color: red; }",
            "a { color:\npink;} b { color:\nred;}",
            "@media print { a {\ncolor: pink;} b { color: red;} }",
            "@media print { a {\r\ncolor: pink;} b { color: red;} }",
            "@media print { a {\ncolor: pink;} } @media screen { b { color: red;} }",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a { color: pink; background: orange;} b { color: red; }",
                Some("a { color: pink; background: orange;}b { color: red; }"),
                "Unexpected whitespace after \"}\" of a single-line block",
                (1, 38),
            ),
            reject_start(
                "a { color: pink; background: orange;}  b { color: red; }",
                Some("a { color: pink; background: orange;}b { color: red; }"),
                "Unexpected whitespace after \"}\" of a single-line block",
                (1, 38),
            ),
            reject_start(
                "a { color: pink; background: orange;}\tb { color: red; }",
                Some("a { color: pink; background: orange;}b { color: red; }"),
                "Unexpected whitespace after \"}\" of a single-line block",
                (1, 38),
            ),
            reject_start(
                "@media print { a { color: pink; } b { color: red; }}",
                Some("@media print { a { color: pink; }b { color: red; }}"),
                "Unexpected whitespace after \"}\" of a single-line block",
                (1, 34),
            ),
            reject_start(
                "@media print { a { color: pink; }} @media screen { b { color: red; }}",
                Some("@media print { a { color: pink; }}@media screen { b { color: red; }}"),
                "Unexpected whitespace after \"}\" of a single-line block",
                (1, 35),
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
            "a { color: pink;\r\nbackground: orange; }",
            "a { color: pink;\nbackground: orange; } b { color: red; }",
            "a { color: pink;\nbackground: orange;} b { color: red;}",
            "a { color: pink; }",
            "a { color: pink; }b { color: red; }",
            "a { color: pink;}b { color: red;}",
            "@media print { a {\ncolor: pink; } b { color: red; }}",
            "@media print { a {\r\ncolor: pink; } b { color: red; }}",
            "@media print { a {\ncolor: pink; }} @media screen { b { color: red; }}",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a { color: pink;\nbackground: orange;}b { color: red; }",
                Some("a { color: pink;\nbackground: orange;} b { color: red; }"),
                "Expected single space after \"}\" of a multi-line block",
                (2, 21),
            ),
            reject_start(
                "a { color: pink;\nbackground: orange;}  b { color: red; }",
                Some("a { color: pink;\nbackground: orange;} b { color: red; }"),
                "Expected single space after \"}\" of a multi-line block",
                (2, 21),
            ),
            reject_start(
                "a { color: pink;\nbackground: orange;}\nb { color: red; }",
                Some("a { color: pink;\nbackground: orange;} b { color: red; }"),
                "Expected single space after \"}\" of a multi-line block",
                (2, 21),
            ),
            reject_start(
                "a { color: pink;\r\nbackground: orange;}\r\nb { color: red; }",
                Some("a { color: pink;\r\nbackground: orange;} b { color: red; }"),
                "Expected single space after \"}\" of a multi-line block",
                (2, 21),
            ),
            reject_start(
                "a { color: pink;\nbackground: orange;}\tb { color: red; }",
                Some("a { color: pink;\nbackground: orange;} b { color: red; }"),
                "Expected single space after \"}\" of a multi-line block",
                (2, 21),
            ),
            reject_start(
                "@media print { a {\ncolor: pink; }b { color: red; }}",
                Some("@media print { a {\ncolor: pink; } b { color: red; }}"),
                "Expected single space after \"}\" of a multi-line block",
                (2, 15),
            ),
            reject_start(
                "@media print { a {\ncolor: pink; }}@media screen { b {\ncolor: red; }}",
                Some("@media print { a {\ncolor: pink; }} @media screen { b {\ncolor: red; }}"),
                "Expected single space after \"}\" of a multi-line block",
                (2, 16),
            ),
        ];
        Tester::new(NAME, json!(["always-multi-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn css_never_multi_line() {
        let pass: &[&str] = &[
            "a { color: pink;\nbackground: orange; }",
            "a { color: pink;\r\nbackground: orange; }",
            "a { color: pink;\nbackground: orange; }b { color: red; }",
            "a { color: pink;\nbackground: orange;}b { color: red;}",
            "a { color: pink; }",
            "a { color: pink; } b { color: red; }",
            "a { color: pink;} b { color: red;}",
            "@media print { a {\ncolor: pink; }b { color: red; } }",
            "@media print { a {\r\ncolor: pink; }b { color: red; } }",
            "@media print { a {\ncolor: pink; }}@media screen { b { color: red; } }",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a { color: pink;\nbackground: orange;} b { color: red; }",
                Some("a { color: pink;\nbackground: orange;}b { color: red; }"),
                "Unexpected whitespace after \"}\" of a multi-line block",
                (2, 21),
            ),
            reject_start(
                "a { color: pink;\nbackground: orange;}  b { color: red; }",
                Some("a { color: pink;\nbackground: orange;}b { color: red; }"),
                "Unexpected whitespace after \"}\" of a multi-line block",
                (2, 21),
            ),
            reject_start(
                "a { color: pink;\nbackground: orange;}\nb { color: red; }",
                Some("a { color: pink;\nbackground: orange;}b { color: red; }"),
                "Unexpected whitespace after \"}\" of a multi-line block",
                (2, 21),
            ),
            reject_start(
                "a { color: pink;\nbackground: orange;}\tb { color: red; }",
                Some("a { color: pink;\nbackground: orange;}b { color: red; }"),
                "Unexpected whitespace after \"}\" of a multi-line block",
                (2, 21),
            ),
            reject_start(
                "@media print { a {\ncolor: pink; } b { color: red; }}",
                Some("@media print { a {\ncolor: pink; }b { color: red; }}"),
                "Unexpected whitespace after \"}\" of a multi-line block",
                (2, 15),
            ),
            reject_start(
                "@media print { a {\ncolor: pink; }} @media screen { b {\ncolor: red; }}",
                Some("@media print { a {\ncolor: pink; }}@media screen { b {\ncolor: red; }}"),
                "Unexpected whitespace after \"}\" of a multi-line block",
                (2, 16),
            ),
            reject_start(
                "@media print { a {\r\ncolor: pink; }} @media screen { b {\r\ncolor: red; }}",
                Some("@media print { a {\r\ncolor: pink; }}@media screen { b {\r\ncolor: red; }}"),
                "Unexpected whitespace after \"}\" of a multi-line block",
                (2, 16),
            ),
        ];
        Tester::new(NAME, json!(["never-multi-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn scss_always() {
        let pass: &[&str] = &[];
        let fail: &[crate::tester::FailCase<'_>] = &[reject_start(
            "@media (min-width: 100px // c\n\t) { a { color: red; } }b { color: red; }",
            Some("@media (min-width: 100px // c\n\t) { a { color: red; } } b { color: red; }"),
            "Expected single space after \"}\"",
            (2, 25),
        )];
        Tester::new(
            "@stylistic/scss/block-closing-brace-space-after",
            json!(["always"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }
}
