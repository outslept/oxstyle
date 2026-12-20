//! Requires a newline or disallows whitespace after the closing brace of blocks
//! (`@stylistic/block-closing-brace-newline-after`).
//!
//! - Primary options: `"always"`, `"always-single-line"`, `"never-single-line"`,
//!   `"always-multi-line"` and `"never-multi-line"`.
//! - Secondary `ignoreAtRules` accepts names and `/regex/` patterns for the at-rule pass.
//! - An end-of-line comment separated from the brace by spaces belongs to the brace line,
//!   and a trailing semicolon after a closed block is skipped before the following run.
//! - Under the `never` options a run holding a stray semicolon is left unfixed, but the
//!   warning still stands.

use serde_json::Value;

use super::block_closing_brace_space_after::{child_position, raw_before_span};
use super::block_closing_brace_space_before::is_css_whitespace_char;
use super::block_opening_brace_space_before::is_css_whitespace_byte;
use super::common::{Expectation, file_line_break, point, report_charset_warning, span, tree};
use crate::{
    context::LintContext,
    diagnostic::Fix,
    rules::CssRule,
    utils::{OptionMatcher, options_matches, parse_option_matchers},
};

crate::define_oxstyle_rule! {
    /// Requires a newline or disallows whitespace after the closing brace of blocks.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/block-closing-brace-newline-after/README.md>
    ///
    /// ### Options
    ///
    /// `"always"` requires a newline after every closing brace; `"always-single-line"` and
    /// `"always-multi-line"` require one only for single-line or multi-line blocks;
    /// `"never-single-line"` and `"never-multi-line"` disallow whitespace there.
    ///
    /// Secondary `ignoreAtRules` accepts names and `/regex/` patterns and ignores matching
    /// at-rules.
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
    /// a { color: pink; }
    /// b { color: red; }
    /// ```
    ///
    /// Examples of **incorrect** code for `"never-multi-line"`:
    /// ```css
    /// a {
    ///   color: pink;
    /// } b { color: red; }
    /// ```
    ///
    /// Examples of **correct** code for `"never-multi-line"`:
    /// ```css
    /// a {
    ///   color: pink;
    /// }b { color: red; }
    /// ```
    "@stylistic/block-closing-brace-newline-after", style, fix = fix;
    #[derive(Debug, Clone)]
    pub struct StylisticBlockClosingBraceNewlineAfter {
        /// Primary option, including its single-line/multi-line qualifier.
        expectation: Expectation,
        /// Secondary `ignoreAtRules` matchers.
        ignore_at_rules: Vec<OptionMatcher>,
    }
}

impl CssRule for StylisticBlockClosingBraceNewlineAfter {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        let expectation = match primary?.as_str()? {
            "always" => Expectation::Always,
            "always-single-line" => Expectation::AlwaysSingleLine,
            "never-single-line" => Expectation::NeverSingleLine,
            "always-multi-line" => Expectation::AlwaysMultiLine,
            "never-multi-line" => Expectation::NeverMultiLine,
            _ => return None,
        };
        let mut ignore_at_rules = Vec::new();
        if let Some(secondary) = secondary {
            let obj = secondary.as_object()?;
            ignore_at_rules = parse_option_matchers(Some(obj), "ignoreAtRules");
        }
        Some(Self {
            expectation,
            ignore_at_rules,
        })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        report_charset_warning(ctx, Self::NAME);
        let tree = tree(ctx);
        let source = tree.source;
        let line_break = file_line_break(source);
        // Rules report before at-rules, matching Stylelint's walk order.
        for is_at_rule in [false, true] {
            for (id, node) in tree.nodes.iter().enumerate().skip(1) {
                if is_at_rule {
                    if !node.is_at_rule() {
                        continue;
                    }
                    if let Some(at_rule) = node.at_rule()
                        && options_matches(&self.ignore_at_rules, at_rule.name)
                    {
                        continue;
                    }
                } else if !node.is_rule() {
                    continue;
                }
                let (Some(open), Some(close)) = (node.open_brace, node.close_brace) else {
                    continue;
                };
                let Some((parent, pos)) = child_position(&tree, id) else {
                    continue;
                };
                let siblings = &tree.nodes[parent].children;
                // The whitespace after a brace is the raw before the next sibling; a last
                // child has no following node to inspect.
                let Some(&next_id) = siblings.get(pos + 1) else {
                    continue;
                };
                let next_node = &tree.nodes[next_id];
                let next_before_span = raw_before_span(&tree, parent, pos + 1);
                let next_before = source
                    .get(next_before_span.0..next_before_span.1)
                    .unwrap_or("");
                let next_is_comment = next_node.is_comment();
                let next_is_inline_comment = next_node.is_line_comment();
                let next_text = source
                    .get(next_node.start as usize..next_node.end as usize)
                    .unwrap_or("");
                // A comment preceded only by spaces and containing no newline stays on the
                // closing brace's line, so the run after the brace is the one before the
                // node behind that comment.
                let is_end_of_line_comment = next_is_comment
                    && next_before.bytes().all(|b| b == b' ')
                    && !next_text.contains('\n');
                let node_id = if is_end_of_line_comment {
                    match siblings.get(pos + 2) {
                        Some(&after) => after,
                        None => continue,
                    }
                } else {
                    next_id
                };
                let node_to_check = &tree.nodes[node_id];
                let always = self.expectation.is_always();
                // In SCSS/Less an inline comment after the brace ends the line by itself;
                // the next check owns the following line.
                if !always
                    && next_is_comment
                    && node_id != next_id
                    && next_is_inline_comment
                    && ctx.syntax != oxc_css_parser::Syntax::Css
                {
                    continue;
                }
                let (node_parent, node_pos) =
                    child_position(&tree, node_id).expect("checked node has a parent position");
                let before_span = raw_before_span(&tree, node_parent, node_pos);
                let before = source.get(before_span.0..before_span.1).unwrap_or("");
                let node_text = source
                    .get(node_to_check.start as usize..node_to_check.end as usize)
                    .unwrap_or("");
                let mut prefix = String::with_capacity(before.len() + node_text.len().min(8));
                prefix.push_str(before);
                prefix.push_str(node_text);
                // One trailing semicolon after a closed rule belongs to that rule and is not
                // part of the whitespace being judged.
                let skip_semicolon = prefix.starts_with(';');
                if skip_semicolon {
                    prefix.remove(0);
                }
                let first = prefix.chars().next();
                let second = prefix.chars().nth(1);
                let violation = if always {
                    !(first == Some('\n') || (first == Some('\r') && second == Some('\n')))
                } else {
                    first.is_some_and(is_css_whitespace_char)
                };
                if !violation {
                    continue;
                }
                let block = source.get(open as usize..=close as usize).unwrap_or("");
                if !self.expectation.asks_of(block) {
                    continue;
                }
                let semicolon_len = usize::from(before.starts_with(';'));
                let rest = &before[semicolon_len..];
                let run_len = rest
                    .as_bytes()
                    .iter()
                    .take_while(|&&b| is_css_whitespace_byte(b))
                    .count();
                let run = &rest[..run_len];
                let rest_after = &rest[run_len..];
                // A stray semicolon after the whitespace run is left to
                // `no-extra-semicolons`; under the `never` options, refuse to edit over it.
                let holds_a_semicolon = !rest_after.is_empty();
                let fixable = always || !holds_a_semicolon;
                let mut new_before = String::new();
                if semicolon_len == 1 {
                    new_before.push(';');
                }
                if always {
                    // Keep an existing break and its indentation; otherwise insert the file's
                    // break in front of the run.
                    if let Some(idx) = find_line_break_start(run) {
                        new_before.push_str(&run[idx..]);
                    } else {
                        new_before.push_str(line_break);
                        new_before.push_str(run);
                    }
                }
                new_before.push_str(rest_after);
                let message = super::block_closing_brace_space_after::closing_after_message(
                    "newline",
                    self.expectation,
                );
                let close = close as usize;
                // For a rule, the first semicolon in the gap belongs to the closed block, so
                // the warning is placed after it.
                let own_len = if node.is_rule() {
                    let gap_start = close + 1;
                    let gap_end = next_node.start as usize;
                    let gap = source.get(gap_start..gap_end).unwrap_or("");
                    gap.find(';').map_or(0, |pos| pos + 1)
                } else {
                    0
                };
                let offset = (close + 1 + own_len + usize::from(skip_semicolon)).min(source.len());
                let fix = if fixable {
                    Some(Fix::single(span(before_span.0, before_span.1), new_before))
                } else {
                    None
                };
                let _ = open;
                let _ = tree;
                ctx.report_with_fix(Self::NAME, point(offset), message, fix);
            }
        }
    }
}

crate::impl_rule_runner!(StylisticBlockClosingBraceNewlineAfter, run_once);

/// Byte offset where the first line break in `text` starts, including the `\r` of `\r\n`.
fn find_line_break_start(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\n' {
            return Some(if i > 0 && bytes[i - 1] == b'\r' {
                i - 1
            } else {
                i
            });
        }
        i += 1;
    }
    None
}

// ---- Upstream testRule conformance tests ----

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::StylisticBlockClosingBraceNewlineAfter;
    use crate::rules::stylistic::block_closing_brace_space_before::test_support::unchanged;
    use crate::tester::{Tester, reject_start};

    const NAME: &str = StylisticBlockClosingBraceNewlineAfter::NAME;

    #[test]
    fn css_always() {
        let pass: &[&str] = &[
            "a { color: pink; }",
            "a { color: pink; }\nb { color: red; }",
            "a { color: pink; }\r\nb { color: red; }",
            "a { color: pink; }\n\nb { color: red; }",
            "a { color: pink; }\r\n\r\nb { color: red; }",
            "a { color: pink;}\n\t\tb { color: red;}",
            "a { color: pink;}\r\n\t\tb { color: red;}",
            "a { @extend foo; color: pink; }",
            "a { @extend foo; /* comment */\ncolor: pink;  }",
            "@media print { a { color: pink; }\nb { color: red; }}",
            "@media print { a { color: pink; }}\n@media screen { b { color: red; }}",
            ".a {} /* comment */",
            ".a {} /* comment */\n b {}",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a { color: pink; }  \u{c}b { color: red; }",
                Some("a { color: pink; }\n  \u{c}b { color: red; }"),
                "Expected newline after \"}\"",
                (1, 19),
            ),
            reject_start(
                "a { color: pink; }b { color: red; }",
                Some("a { color: pink; }\nb { color: red; }"),
                "Expected newline after \"}\"",
                (1, 19),
            ),
            reject_start(
                "a { color: pink; } b { color: red; }",
                Some("a { color: pink; }\n b { color: red; }"),
                "Expected newline after \"}\"",
                (1, 19),
            ),
            reject_start(
                "a { color: pink; }  b { color: red; }",
                Some("a { color: pink; }\n  b { color: red; }"),
                "Expected newline after \"}\"",
                (1, 19),
            ),
            reject_start(
                "a { color: pink; }\tb { color: red; }",
                Some("a { color: pink; }\n\tb { color: red; }"),
                "Expected newline after \"}\"",
                (1, 19),
            ),
            reject_start(
                "@media print { a { color: pink; } b { color: red; }}",
                Some("@media print { a { color: pink; }\n b { color: red; }}"),
                "Expected newline after \"}\"",
                (1, 34),
            ),
            reject_start(
                "@media print { a { color: pink; }} @media screen { b { color: red; }}",
                Some("@media print { a { color: pink; }}\n @media screen { b { color: red; }}"),
                "Expected newline after \"}\"",
                (1, 35),
            ),
            reject_start(
                ".a {} /* comment */ b {}",
                Some(".a {} /* comment */\n b {}"),
                "Expected newline after \"}\"",
                (1, 6),
            ),
            reject_start(
                "@media print { a {} }; b {}",
                Some("@media print { a {} };\n b {}"),
                "Expected newline after \"}\"",
                (1, 23),
            ),
            reject_start(
                "@media print { a {} } ;\nb {}",
                Some("@media print { a {} }\n ;\nb {}"),
                "Expected newline after \"}\"",
                (1, 22),
            ),
            reject_start(
                "@media print { a {} } ;b {}",
                Some("@media print { a {} }\n ;b {}"),
                "Expected newline after \"}\"",
                (1, 22),
            ),
            reject_start(
                "@media print { a {} };;\nb {}",
                Some("@media print { a {} };\n;\nb {}"),
                "Expected newline after \"}\"",
                (1, 23),
            ),
        ];
        Tester::new(NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn css_always_ignore_at_rules_if_else() {
        let pass: &[&str] = &[
            "a { color: pink; }\nb {}",
            "@if ... { color: pink; } @else {}",
            "@if ... { color: pink; } @else if {} else {}",
            "@if ... {\r\n  color: pink; \n} @else if {\n  color: pink;\n} else {}",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[reject_start(
            "a { color: pink; }b{}",
            Some("a { color: pink; }\nb{}"),
            "Expected newline after \"}\"",
            (1, 19),
        )];
        Tester::new(
            NAME,
            json!(["always",{"ignoreAtRules":["if","else"]}]),
            pass,
            fail,
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn css_always_ignore_at_rules_if() {
        let pass: &[&str] = &[
            "a { color: pink; }\nb {}",
            "@if ... { color: pink; } @else {}",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[reject_start(
            "a { color: pink; }b{}",
            Some("a { color: pink; }\nb{}"),
            "Expected newline after \"}\"",
            (1, 19),
        )];
        Tester::new(NAME, json!(["always",{"ignoreAtRules":"/if/"}]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn css_always_single_line() {
        let pass: &[&str] = &[
            "a { color: pink; }",
            "a { color: pink; }\nb { color: red; }",
            "a { color: pink; }\r\nb { color: red; }",
            "a { color: pink;}\n\t\tb { color: red;}",
            "a { color: pink;}\r\n\t\tb { color: red;}",
            "@media print { a { color: pink; }\nb { color: red; }}",
            "@media print { a { color: pink; }}\n@media screen { b { color: red; }}",
            "a { color: pink;\ntop: 0; }b { color: red; }",
            "a { color: pink;\ntop: 0;}b { color: red;}",
            "a { color: pink;\r\ntop: 0;}b { color: red;}",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a { color: pink; }b { color: red; }",
                Some("a { color: pink; }\nb { color: red; }"),
                "Expected newline after \"}\" of a single-line block",
                (1, 19),
            ),
            reject_start(
                "a { color: pink; } b { color: red; }",
                Some("a { color: pink; }\n b { color: red; }"),
                "Expected newline after \"}\" of a single-line block",
                (1, 19),
            ),
            reject_start(
                "a { color: pink; }  b { color: red; }",
                Some("a { color: pink; }\n  b { color: red; }"),
                "Expected newline after \"}\" of a single-line block",
                (1, 19),
            ),
            reject_start(
                "a { color: pink; }\tb { color: red; }",
                Some("a { color: pink; }\n\tb { color: red; }"),
                "Expected newline after \"}\" of a single-line block",
                (1, 19),
            ),
            reject_start(
                "@media print { a { color: pink; } b { color: red; }}",
                Some("@media print { a { color: pink; }\n b { color: red; }}"),
                "Expected newline after \"}\" of a single-line block",
                (1, 34),
            ),
            reject_start(
                "@media print { a { color: pink; }} @media screen { b { color: red; }}",
                Some("@media print { a { color: pink; }}\n @media screen { b { color: red; }}"),
                "Expected newline after \"}\" of a single-line block",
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
            "a { color: pink; }",
            "a { color: pink; }b { color: red; }",
            "a { color: pink;}b { color: red;}",
            "@media print { a { color: pink; }b { color: red; }}",
            "@media print { a { color: pink; }}@media screen { b { color: red; }}",
            "a { color: pink;\ntop: 0; }\nb { color: red; }",
            "a { color: pink;\ntop: 0;} b { color: red;}",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a { color: pink; }\nb { color: red; }",
                Some("a { color: pink; }b { color: red; }"),
                "Unexpected whitespace after \"}\" of a single-line block",
                (1, 19),
            ),
            reject_start(
                "a { color: pink; } b { color: red; }",
                Some("a { color: pink; }b { color: red; }"),
                "Unexpected whitespace after \"}\" of a single-line block",
                (1, 19),
            ),
            reject_start(
                "a { color: pink; }  b { color: red; }",
                Some("a { color: pink; }b { color: red; }"),
                "Unexpected whitespace after \"}\" of a single-line block",
                (1, 19),
            ),
            reject_start(
                "a { color: pink; }\tb { color: red; }",
                Some("a { color: pink; }b { color: red; }"),
                "Unexpected whitespace after \"}\" of a single-line block",
                (1, 19),
            ),
            reject_start(
                "@media print { a { color: pink; }\nb { color: red; }}",
                Some("@media print { a { color: pink; }b { color: red; }}"),
                "Unexpected whitespace after \"}\" of a single-line block",
                (1, 34),
            ),
            reject_start(
                "@media print { a { color: pink; }}\n @media screen { b { color: red; }}",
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
            "a { color: pink;\ntop: 0; }",
            "a { color: pink;\ntop: 0; }\nb { color: red; }",
            "a { color: pink;\r\ntop: 0; }\r\nb { color: red; }",
            "a { color: pink;\ntop: 0;}\n\t\tb { color: red;}",
            "@media print { a {\ncolor: pink; }\nb { color: red; }}",
            "@media print { a {\ncolor: pink; }}\n@media screen { b { color: red; }}",
            "a { color: pink; }\nb { color: red; }",
            "a { color: pink; }b { color: red;}",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a { color: pink;\ntop: 0; }b { color: red; }",
                Some("a { color: pink;\ntop: 0; }\nb { color: red; }"),
                "Expected newline after \"}\" of a multi-line block",
                (2, 10),
            ),
            reject_start(
                "a { color: pink;\r\ntop: 0; }b { color: red; }",
                Some("a { color: pink;\r\ntop: 0; }\r\nb { color: red; }"),
                "Expected newline after \"}\" of a multi-line block",
                (2, 10),
            ),
            reject_start(
                "a { color: pink;\ntop: 0; } b { color: red; }",
                Some("a { color: pink;\ntop: 0; }\n b { color: red; }"),
                "Expected newline after \"}\" of a multi-line block",
                (2, 10),
            ),
            reject_start(
                "a { color: pink;\ntop: 0; }  b { color: red; }",
                Some("a { color: pink;\ntop: 0; }\n  b { color: red; }"),
                "Expected newline after \"}\" of a multi-line block",
                (2, 10),
            ),
            reject_start(
                "a { color: pink;\ntop: 0; }\tb { color: red; }",
                Some("a { color: pink;\ntop: 0; }\n\tb { color: red; }"),
                "Expected newline after \"}\" of a multi-line block",
                (2, 10),
            ),
            reject_start(
                "@media print { a {\ncolor: pink; } b { color: red; }}",
                Some("@media print { a {\ncolor: pink; }\n b { color: red; }}"),
                "Expected newline after \"}\" of a multi-line block",
                (2, 15),
            ),
            reject_start(
                "@media print { a {\ncolor: pink; }} @media screen { b {\ncolor: red; }}",
                Some("@media print { a {\ncolor: pink; }}\n @media screen { b {\ncolor: red; }}"),
                "Expected newline after \"}\" of a multi-line block",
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
            "a { color: pink;\ntop: 0; }",
            "a { color: pink;\ntop: 0; }b { color: red; }",
            "a { color: pink;\ntop: 0;}b { color: red;}",
            "a { color: pink;\r\ntop: 0;}b { color: red;}",
            "@media print { a {\ncolor: pink; }b { color: red; }}",
            "@media print { a {\ncolor: pink; }}@media screen { b { color: red; }}",
            "@media print { a {\r\ncolor: pink; }}@media screen { b { color: red; }}",
            "a { color: pink; }\nb { color: red; }",
            "a { color: pink; }\r\nb { color: red; }",
            "a { color: pink;} b { color: red;}",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a { color: pink;\ntop: 0; }\nb { color: red; }",
                Some("a { color: pink;\ntop: 0; }b { color: red; }"),
                "Unexpected whitespace after \"}\" of a multi-line block",
                (2, 10),
            ),
            reject_start(
                "a { color: pink;\r\ntop: 0; }\r\nb { color: red; }",
                Some("a { color: pink;\r\ntop: 0; }b { color: red; }"),
                "Unexpected whitespace after \"}\" of a multi-line block",
                (2, 10),
            ),
            reject_start(
                "a { color: pink;\ntop: 0; } b { color: red; }",
                Some("a { color: pink;\ntop: 0; }b { color: red; }"),
                "Unexpected whitespace after \"}\" of a multi-line block",
                (2, 10),
            ),
            reject_start(
                "a { color: pink;\ntop: 0; }  b { color: red; }",
                Some("a { color: pink;\ntop: 0; }b { color: red; }"),
                "Unexpected whitespace after \"}\" of a multi-line block",
                (2, 10),
            ),
            reject_start(
                "a { color: pink;\ntop: 0; }\tb { color: red; }",
                Some("a { color: pink;\ntop: 0; }b { color: red; }"),
                "Unexpected whitespace after \"}\" of a multi-line block",
                (2, 10),
            ),
            reject_start(
                "@media print { a {\ncolor: pink; }\nb { color: red; }}",
                Some("@media print { a {\ncolor: pink; }b { color: red; }}"),
                "Unexpected whitespace after \"}\" of a multi-line block",
                (2, 15),
            ),
            reject_start(
                "@media print { a {\ncolor: pink; }}\n@media screen { b {\ncolor: red; }}",
                Some("@media print { a {\ncolor: pink; }}@media screen { b {\ncolor: red; }}"),
                "Unexpected whitespace after \"}\" of a multi-line block",
                (2, 16),
            ),
            reject_start(
                "@media print { a {\ncolor: pink; }};\nb {}",
                Some("@media print { a {\ncolor: pink; }};b {}"),
                "Unexpected whitespace after \"}\" of a multi-line block",
                (2, 17),
            ),
            reject_start(
                "a {\ncolor: pink; };;\nb {}",
                Some("a {\ncolor: pink; };;b {}"),
                "Unexpected whitespace after \"}\" of a multi-line block",
                (2, 17),
            ),
            unchanged(
                reject_start(
                    "@media print { a {\ncolor: pink; }} ;\nb {}",
                    Some("@media print { a {\ncolor: pink; }} ;\nb {}"),
                    "Unexpected whitespace after \"}\" of a multi-line block",
                    (2, 16),
                ),
                "@media print { a {\ncolor: pink; }} ;\nb {}",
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
            Some("@media (min-width: 100px // c\n\t) { a { color: red; } }\nb { color: red; }"),
            "Expected newline after \"}\"",
            (2, 25),
        )];
        Tester::new(
            "@stylistic/scss/block-closing-brace-newline-after",
            json!(["always"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }

    #[test]
    fn scss_never_multi_line() {
        let pass: &[&str] = &[
            "a {\n\tcolor: pink;\n}// c\nb {\n\tcolor: pink;\n}",
            "a {\n\tcolor: pink;\n} // c\n\tb {\n\tcolor: pink;\n}",
            "a {\n\tcolor: pink;\n}// c\r\nb {\n\tcolor: pink;\n}",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[reject_start(
            "a {\n\tcolor: pink;\n}\n// c\n b {\n\tcolor: pink;\n}",
            Some("a {\n\tcolor: pink;\n}// c\n b {\n\tcolor: pink;\n}"),
            "Unexpected whitespace after \"}\" of a multi-line block",
            (3, 2),
        )];
        Tester::new(
            "@stylistic/scss/block-closing-brace-newline-after",
            json!(["never-multi-line"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }

    #[test]
    fn scss_never_single_line() {
        let pass: &[&str] = &["a { color: pink; }// c\nb { color: pink; }"];
        let fail: &[crate::tester::FailCase<'_>] = &[];
        Tester::new(
            "@stylistic/scss/block-closing-brace-newline-after",
            json!(["never-single-line"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }

    #[test]
    fn less_never_multi_line() {
        let pass: &[&str] = &[
            "a {\n\tcolor: pink;\n}// c\nb {\n\tcolor: pink;\n}",
            "a {\n\tcolor: pink;\n} // c\n\tb {\n\tcolor: pink;\n}",
            "a {\n\tcolor: pink;\n}// c\r\nb {\n\tcolor: pink;\n}",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[reject_start(
            "a {\n\tcolor: pink;\n}\n// c\n b {\n\tcolor: pink;\n}",
            Some("a {\n\tcolor: pink;\n}// c\n b {\n\tcolor: pink;\n}"),
            "Unexpected whitespace after \"}\" of a multi-line block",
            (3, 2),
        )];
        Tester::new(
            "@stylistic/less/block-closing-brace-newline-after",
            json!(["never-multi-line"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-less")
        .with_fix(true)
        .test();
    }

    #[test]
    fn less_never_single_line() {
        let pass: &[&str] = &["a { color: pink; }// c\nb { color: pink; }"];
        let fail: &[crate::tester::FailCase<'_>] = &[];
        Tester::new(
            "@stylistic/less/block-closing-brace-newline-after",
            json!(["never-single-line"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-less")
        .with_fix(true)
        .test();
    }
}
