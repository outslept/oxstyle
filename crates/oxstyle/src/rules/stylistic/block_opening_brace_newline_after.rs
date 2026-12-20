//! Requires a newline or disallows whitespace after the opening brace of non-empty blocks
//! (`@stylistic/block-opening-brace-newline-after`).
//!
//! - Primary options: `"always"`, `"always-multi-line"` and `"never-multi-line"`.
//! - Secondary `ignore: ["rules"]` skips rule blocks and still checks at-rules.
//! - Uses PostCSS-style raw runs before block children; a line break owned by a leading
//!   comment is carried to the next non-comment node for `"always"`.
//! - Fixes keep stray semicolons where they are and refuse to delete a line break when an
//!   SCSS/Less inline comment would swallow the following code.

use serde_json::Value;

use super::block_opening_brace_space_before::opening_brace_message;
use super::common::{Expectation, file_line_break, point, report_charset_warning, span, tree};
use super::common::{Node, Tree};
use crate::{
    context::LintContext,
    diagnostic::{Edit, Fix},
    rules::CssRule,
    utils::secondary_has_flag,
};

crate::define_oxstyle_rule! {
    /// Requires a newline or disallows whitespace after the opening brace of blocks.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/block-opening-brace-newline-after/README.md>
    ///
    /// ### Options
    ///
    /// `"always"` requires a line break after every opening brace; `"always-multi-line"`
    /// requires one only in multi-line blocks; `"never-multi-line"` removes whitespace after
    /// the brace of a multi-line block.
    ///
    /// Secondary `ignore: ["rules"]` skips rule blocks while still checking at-rules.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for `"always"`:
    /// ```css
    /// a { color: pink; }
    /// ```
    ///
    /// Examples of **correct** code for `"always"`:
    /// ```css
    /// a {
    ///   color: pink; }
    /// ```
    ///
    /// Examples of **incorrect** code for `"never-multi-line"`:
    /// ```css
    /// a { color: pink;
    /// }
    /// ```
    ///
    /// Examples of **correct** code for `"never-multi-line"`:
    /// ```css
    /// a {color: pink;
    /// }
    /// ```
    "@stylistic/block-opening-brace-newline-after", style, fix = fix;
    #[derive(Debug, Clone, Copy)]
    pub struct StylisticBlockOpeningBraceNewlineAfter {
        /// Primary option, including its single-line/multi-line qualifier.
        expectation: Expectation,
        /// Secondary `ignore: ["rules"]`.
        ignore_rules: bool,
    }
}

impl CssRule for StylisticBlockOpeningBraceNewlineAfter {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        let expectation = match primary?.as_str()? {
            "always" => Expectation::Always,
            "always-multi-line" => Expectation::AlwaysMultiLine,
            "never-multi-line" => Expectation::NeverMultiLine,
            _ => return None,
        };
        let mut ignore_rules = false;
        if let Some(secondary) = secondary {
            let obj = secondary.as_object()?;
            ignore_rules = secondary_has_flag(Some(obj), "ignore", "rules");
        }
        Some(Self {
            expectation,
            ignore_rules,
        })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        report_charset_warning(ctx, Self::NAME);
        let tree = tree(ctx);
        let source = tree.source;
        let line_break = file_line_break(source);
        // Rules report before at-rules, matching Stylelint's walk order.
        for is_at_rule in [false, true] {
            if !is_at_rule && self.ignore_rules {
                continue;
            }
            for node in tree.nodes.iter().skip(1) {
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
                if node.children.is_empty() {
                    continue;
                }
                check_block(
                    Self::NAME,
                    self.expectation,
                    ctx,
                    &tree,
                    node,
                    open as usize,
                    close as usize,
                    line_break,
                );
            }
        }
    }
}

crate::impl_rule_runner!(StylisticBlockOpeningBraceNewlineAfter, run_once);

struct BlockChildren {
    ids: Vec<usize>,
    originals: Vec<String>,
    spans: Vec<(usize, usize)>,
    tail_span: (usize, usize),
    tail_original: String,
}

/// End offset of a child's printed text: comments use their full span, other nodes their
/// range end.
fn printed_end(node: &Node<'_>) -> usize {
    if node.is_comment() {
        node.end as usize
    } else {
        node.range.end as usize
    }
}

/// Byte length of the leading CSS-whitespace run in `text`.
fn leading_css_ws_len(text: &str) -> usize {
    text.as_bytes()
        .iter()
        .take_while(|&&b| is_css_ws(b))
        .count()
}

fn is_css_ws(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0c)
}

/// Byte offset where the first line break in `text` starts, including the `\r` of `\r\n`.
fn find_line_break_start(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut i = 0usize;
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

fn contains_line_break(text: &str) -> bool {
    text.contains('\n')
}

/// Whether the leading whitespace of `text` contains a line break.
fn opens_with_line_break(text: &str) -> bool {
    let leading = &text[..leading_css_ws_len(text)];
    leading.contains('\n')
}

/// Removes every line break from `text` without touching other characters.
fn remove_line_breaks(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\r' && i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
            i += 2;
            continue;
        }
        if bytes[i] == b'\n' {
            i += 1;
            continue;
        }
        out.push(bytes[i] as char);
        i += 1;
    }
    out
}

/// Rewrites a raw run after `{`: `always` keeps a line break (or inserts the file's break)
/// before any existing indentation/non-whitespace prefix; `never` drops the leading
/// whitespace run.
fn opening_newline_write(always: bool, run: &str, line_break: &str) -> String {
    let leading = leading_css_ws_len(run);
    let kept = &run[leading..];
    if !always {
        return kept.to_owned();
    }
    let opening = &run[..leading];
    match find_line_break_start(opening) {
        Some(pos) => format!("{}{kept}", &opening[pos..]),
        None => format!("{line_break}{opening}{kept}"),
    }
}

/// Combines a break carried from a leading comment with the next node's own raw indentation.
fn spell_carried_run(carried: &str, own: Option<&str>) -> String {
    let Some(break_pos) = find_line_break_start(carried) else {
        return own.unwrap_or("").to_owned();
    };
    let from_break = &carried[break_pos..];
    let leading = leading_css_ws_len(from_break);
    let mut out = String::new();
    out.push_str(&from_break[..leading]);
    if let Some(own) = own {
        let own_leading = leading_css_ws_len(own);
        out.push_str(&own[own_leading..]);
    }
    out
}

/// Collects each child's raw run from the opening brace or previous printed end up to the
/// child start, plus the raw tail in front of the closing brace.
fn collect_children<'a>(
    tree: &Tree<'a>,
    node: &Node<'a>,
    open: usize,
    close: usize,
) -> BlockChildren {
    let source = tree.source;
    let ids = node.children.clone();
    let mut originals = Vec::with_capacity(ids.len());
    let mut spans = Vec::with_capacity(ids.len());
    let mut prev_end = open + 1;
    for &id in &ids {
        let child = &tree.nodes[id];
        let start = (child.start as usize).max(prev_end);
        let raw = source.get(prev_end..start).unwrap_or("").to_owned();
        originals.push(raw);
        spans.push((prev_end, start));
        prev_end = printed_end(child).max(start);
    }
    let tail_start = prev_end.min(close);
    let tail_original = source.get(tail_start..close).unwrap_or("").to_owned();
    BlockChildren {
        ids,
        originals,
        spans,
        tail_span: (tail_start, close),
        tail_original,
    }
}

fn check_block(
    rule_name: &'static str,
    expectation: Expectation,
    ctx: &mut LintContext<'_>,
    tree: &Tree<'_>,
    node: &Node<'_>,
    open: usize,
    close: usize,
    line_break: &str,
) {
    let source = tree.source;
    let block = source.get(open..=close).unwrap_or("");
    if !expectation.asks_of(block) {
        return;
    }
    let children = collect_children(tree, node, open, close);
    let primary_never = expectation == Expectation::NeverMultiLine;
    let always = expectation.is_always();
    let syntax = ctx.syntax;

    let child_node = |idx: usize| -> &Node<'_> { &tree.nodes[children.ids[idx]] };
    let is_comment = |idx: usize| -> bool { child_node(idx).is_comment() };
    let is_standard_comment = |idx: usize| -> bool { !child_node(idx).is_line_comment() };

    // First-node selection, including the carry of comment breaks.
    let mut effective = children.originals.clone();
    let mut backed_up = vec![false; children.ids.len()];
    let mut node_to_check: Option<usize> = None;
    if children.ids.is_empty() {
        return;
    }

    // Under `never-multi-line`, a standard block comment at the head with a later
    // non-comment node is judged on its own raw only; its trailing break stays untouched.
    let mut special_first_comment = false;
    if primary_never {
        let first = 0usize;
        if is_comment(first) && is_standard_comment(first) {
            let mut j = first + 1;
            while j < children.ids.len() && is_comment(j) {
                j += 1;
            }
            if j < children.ids.len() {
                special_first_comment = true;
            }
        }
    }

    if special_first_comment {
        node_to_check = Some(0);
    } else {
        let mut i = 0usize;
        while i < children.ids.len() {
            if !is_comment(i) {
                node_to_check = Some(i);
                break;
            }
            if i + 1 < children.ids.len() {
                let carried = effective[i].clone();
                let next_effective = effective[i + 1].clone();
                // A comment's saved break carries to the next node only when that node's own
                // raw does not already open with a break.
                if contains_line_break(&carried) && !opens_with_line_break(&next_effective) {
                    if !backed_up[i + 1] {
                        backed_up[i + 1] = true;
                    }
                    effective[i + 1] = carried;
                }
            }
            i += 1;
        }
    }

    let violation;
    let fix: Option<Fix>;
    let message: String;

    if let Some(idx) = node_to_check {
        let eff_run = effective[idx].clone();
        let child = child_node(idx);
        let child_text = source
            .get(child.start as usize..child.end as usize)
            .unwrap_or("");
        // The raw run plus the child's opening text decides whether the brace is followed by
        // a line break or by whitespace.
        let mut prefix = eff_run.clone();
        prefix.push_str(child_text);
        let first_char = prefix.chars().next();
        violation = if always {
            !prefix_starts_newline(&prefix)
        } else {
            !first_char.is_none()
                && first_char.is_some_and(|c| matches!(c, ' ' | '\n' | '\t' | '\r' | '\u{000c}'))
        };
        if !violation {
            return;
        }
        message = opening_brace_message("newline", "after", expectation);
        fix = if !always {
            // Deleting breaks in SCSS/Less must not turn an inline comment into one that
            // swallows the rest of the block.
            let mut blocked = false;
            for j in 0..idx {
                if child_node(j).is_comment()
                    && child_node(j).is_line_comment()
                    && syntax != oxc_css_parser::Syntax::Css
                {
                    blocked = true;
                    break;
                }
            }
            if blocked {
                None
            } else {
                // Remove line breaks from raw runs before preceding comments and the judged
                // child, emitting separate edits so original spans stay valid.
                let mut edits = Vec::new();
                for j in 0..idx {
                    if is_comment(j) {
                        let new = remove_line_breaks(&children.originals[j]);
                        let (s, e) = children.spans[j];
                        if new != children.originals[j] {
                            edits.push(Edit::new(span(s, e), new));
                        }
                    }
                }
                let (s, e) = children.spans[idx];
                let new = opening_newline_write(false, &children.originals[idx], line_break);
                if new != children.originals[idx] {
                    edits.push(Edit::new(span(s, e), new));
                }
                Some(Fix::from_edits(edits))
            }
        } else {
            let (s, e) = children.spans[idx];
            // A carried break keeps the leading comment's break and the child's own
            // indentation; otherwise add the file's break before the child's raw.
            let new = if backed_up[idx] {
                spell_carried_run(&eff_run, Some(&children.originals[idx]))
            } else {
                opening_newline_write(true, &children.originals[idx], line_break)
            };
            Some(Fix::single(span(s, e), new))
        };
    } else {
        // A block holding only comments has no non-comment child; judge the head comment
        // under `never-multi-line`, or the run in front of `}` otherwise.
        let judged_behind = if primary_never { Some(0usize) } else { None };
        let judged_prefix = if let Some(idx) = judged_behind {
            let mut p = children.originals[idx].clone();
            let child = child_node(idx);
            p.push_str(
                source
                    .get(child.start as usize..child.end as usize)
                    .unwrap_or(""),
            );
            p
        } else {
            let first = children.originals.first().cloned().unwrap_or_default();
            let last_before = children.originals.last().cloned().unwrap_or_default();
            let after = &children.tail_original;
            let run = if !opens_with_line_break(after) && contains_line_break(&last_before) {
                last_before
            } else {
                after.clone()
            };
            let _ = first;
            run
        };
        let mut judge_text = judged_prefix;
        if judged_behind.is_none() {
            // Appending `}` makes an empty tail start with the brace character.
            judge_text.push('}');
        }
        let first_char = judge_text.chars().next();
        violation = if always {
            !prefix_starts_newline(&judge_text)
        } else {
            first_char.is_some_and(|c| matches!(c, ' ' | '\n' | '\t' | '\r' | '\u{000c}'))
        };
        if !violation {
            return;
        }
        let unresolvable = expectation == Expectation::Always
            && children.ids.len() == 1
            && is_comment(0)
            && !contains_line_break(&children.originals[0])
            && children
                .tail_original
                .bytes()
                .all(|byte| is_css_ws(byte) || byte == b';')
            && closing_space_prevents_writing_after_comment(ctx);
        message = if unresolvable {
            "No whitespace can satisfy both rules here; put the comment on a new line after \"{\""
                .to_owned()
        } else {
            opening_brace_message("newline", "after", expectation)
        };
        fix = if unresolvable {
            None
        } else if !always {
            let mut blocked = false;
            for j in 0..children.ids.len() {
                if child_node(j).is_comment()
                    && child_node(j).is_line_comment()
                    && syntax != oxc_css_parser::Syntax::Css
                {
                    blocked = true;
                    break;
                }
            }
            if blocked {
                None
            } else if let Some(idx) = judged_behind {
                let (s, e) = children.spans[idx];
                let new = opening_newline_write(false, &children.originals[idx], line_break);
                Some(Fix::single(span(s, e), new))
            } else {
                let mut edits = Vec::new();
                for j in 0..children.ids.len() {
                    if is_comment(j) {
                        let new = remove_line_breaks(&children.originals[j]);
                        let (s, e) = children.spans[j];
                        if new != children.originals[j] {
                            edits.push(Edit::new(span(s, e), new));
                        }
                    }
                }
                let (s, e) = children.tail_span;
                let new = opening_newline_write(false, &children.tail_original, line_break);
                if new != children.tail_original {
                    edits.push(Edit::new(span(s, e), new));
                }
                Some(Fix::from_edits(edits))
            }
        } else if let Some(idx) = judged_behind {
            let (s, e) = children.spans[idx];
            let new = opening_newline_write(true, &children.originals[idx], line_break);
            Some(Fix::single(span(s, e), new))
        } else {
            let (s, e) = children.tail_span;
            let new = opening_newline_write(true, &children.tail_original, line_break);
            Some(Fix::single(span(s, e), new))
        };
    }

    // The warning sits immediately after `{`.
    let offset = (open + 1).min(source.len());
    ctx.report_with_fix(rule_name, point(offset), message, fix);
}

/// Whether `text` starts with `\n` or `\r\n` (a lone `\r` is not a break here).
fn prefix_starts_newline(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.first() == Some(&b'\n') || (bytes.first() == Some(&b'\r') && bytes.get(1) == Some(&b'\n'))
}

/// Whether a live `block-closing-brace-space-before` copy accepts no break in front of
/// the closing brace, so the two rules cannot share a spelling there.
fn closing_space_prevents_writing_after_comment(ctx: &LintContext<'_>) -> bool {
    ctx.configured_rules().iter().any(|rule| {
        rule.name == "@stylistic/block-closing-brace-space-before"
            && !rule.fix_disabled
            && rule.option.as_deref().is_some_and(|option| {
                matches!(
                    option,
                    "always" | "never" | "always-multi-line" | "never-multi-line"
                )
            })
    })
}

// ---- Upstream testRule conformance tests ----

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::StylisticBlockOpeningBraceNewlineAfter;
    use crate::rules::stylistic::block_closing_brace_space_before::test_support::{
        reject_partial_warnings, test_with_extra_rules, unchanged,
    };
    use crate::tester::{Tester, reject_start};

    const NAME: &str = StylisticBlockOpeningBraceNewlineAfter::NAME;

    #[test]
    fn css_always() {
        let pass: &[&str] = &[
            "@import url(x.css)",
            "a {\ncolor: pink; }",
            "a {\r\ncolor: pink; }",
            "a {\n\ncolor: pink; }",
            "a {\r\n\r\ncolor: pink; }",
            "a{\ncolor: pink; }",
            "a{\n\tcolor: pink; }",
            "a{\n  color: pink; }",
            "a{\r\n  color: pink; }",
            "@media print {\na {\ncolor: pink; } }",
            "@media print{\na{\ncolor: pink; } }",
            "@media print{\r\na{\r\ncolor: pink; } }",
            "@media print{\n\ta{\n  color: pink; } }",
            "a { /* 1 */\n  color: pink;\n}",
            "a {    /* 1 */\n  color: pink;\n}",
            "a {\n  /* 1 */\n  color: pink;\n}",
            "a {\r\n  /* 1 */\r\n  color: pink;\r\n}",
            "a {\n  /* 1 */ /* 2 */ color: pink;\n}",
            ".a {\n/*.b*/.c {\n color: pink; }\n }",
            ".a {\r\n/*.b*/.c {\r\n color: pink; }\r\n }",
            "@media print {\n /*.test2*/.a {\n color: pink;\n }\n }",
            "@media print {\r\n /*.test2*/.a {\r\n color: pink;\r\n }\r\n }",
            "@media print {\n /*.test2*/\n .a {\n color: pink;\n }\n }",
            "@media print {\r\n /*.test2*/\r\n .a {\r\n color: pink;\r\n }\r\n }",
            "@media print {\r\n      /*.test2*/\r\n .a {\r\n color: pink;\r\n }\r\n }",
            "a {\n/*c*/}",
            "a {/*c*/\n}",
            "a { /*c*/\n}",
            "a {/*1*/\n/*2*/}",
            "a {\n/* c */;\n}",
            "a {\n/* c */;\nb: c; }",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a { color: pink; }",
                Some("a {\n color: pink; }"),
                "Expected newline after \"{\"",
                (1, 4),
            ),
            reject_start(
                "a { ;\n color: pink; }",
                Some("a {\n ;\n color: pink; }"),
                "Expected newline after \"{\"",
                (1, 4),
            ),
            reject_start(
                "a { \n/* c */;b: c;}",
                Some("a { \n/* c */\n;b: c;}"),
                "Expected newline after \"{\"",
                (1, 4),
            ),
            reject_start(
                "a { \n;/* c */b: c;}",
                Some("a { \n;/* c */\nb: c;}"),
                "Expected newline after \"{\"",
                (1, 4),
            ),
            reject_start(
                "a {color: pink; }",
                Some("a {\ncolor: pink; }"),
                "Expected newline after \"{\"",
                (1, 4),
            ),
            reject_start(
                "a {  color: pink; }",
                Some("a {\n  color: pink; }"),
                "Expected newline after \"{\"",
                (1, 4),
            ),
            reject_start(
                "a {\tcolor: pink; }",
                Some("a {\n\tcolor: pink; }"),
                "Expected newline after \"{\"",
                (1, 4),
            ),
            reject_start(
                "@media print { a {\ncolor: pink; } }",
                Some("@media print {\n a {\ncolor: pink; } }"),
                "Expected newline after \"{\"",
                (1, 15),
            ),
            reject_start(
                "@media print {\na { color: pink; } }",
                Some("@media print {\na {\n color: pink; } }"),
                "Expected newline after \"{\"",
                (2, 4),
            ),
            reject_start(
                "@media print {\r\na { color: pink; } }",
                Some("@media print {\r\na {\r\n color: pink; } }"),
                "Expected newline after \"{\"",
                (2, 4),
            ),
            reject_start(
                "a { /* 1 */ color: pink; }",
                Some("a { /* 1 */\n color: pink; }"),
                "Expected newline after \"{\"",
                (1, 4),
            ),
            reject_partial_warnings(
                ".a {/*.b*/.c { color: pink; } }",
                Some(".a {/*.b*/\n.c {\n color: pink; } }"),
                vec![
                    ("Expected newline after \"{\"", (1, 5)),
                    ("Expected newline after \"{\"", (1, 15)),
                ],
            ),
            reject_start(
                ".a {/*.b*/\n.c { color: pink; } }",
                Some(".a {/*.b*/\n.c {\n color: pink; } }"),
                "Expected newline after \"{\"",
                (2, 5),
            ),
            reject_start(
                ".a {/*.b*/\r\n.c { color: pink; } }",
                Some(".a {/*.b*/\r\n.c {\r\n color: pink; } }"),
                "Expected newline after \"{\"",
                (2, 5),
            ),
            reject_start(
                "a { \ncolor: pink; }",
                Some("a {\ncolor: pink; }"),
                "Expected newline after \"{\"",
                (1, 4),
            ),
            reject_start(
                "a { \r\ncolor: pink; }",
                Some("a {\r\ncolor: pink; }"),
                "Expected newline after \"{\"",
                (1, 4),
            ),
            reject_start(
                "a { \n/* 1 */ color: pink; }",
                Some("a { \n/* 1 */\ncolor: pink; }"),
                "Expected newline after \"{\"",
                (1, 4),
            ),
            reject_start(
                "a { \r\n/* 1 */ color: pink; }",
                Some("a { \r\n/* 1 */\r\ncolor: pink; }"),
                "Expected newline after \"{\"",
                (1, 4),
            ),
            reject_start(
                "a {/*c*/}",
                Some("a {/*c*/\n}"),
                "Expected newline after \"{\"",
                (1, 4),
            ),
            reject_start(
                "a {/*1*/ /*2*/}",
                Some("a {/*1*/ /*2*/\n}"),
                "Expected newline after \"{\"",
                (1, 4),
            ),
            reject_start(
                "a { \n/*c*/}",
                Some("a { \n/*c*/\n}"),
                "Expected newline after \"{\"",
                (1, 4),
            ),
            reject_start(
                "@media print {/*c*/}",
                Some("@media print {/*c*/\n}"),
                "Expected newline after \"{\"",
                (1, 15),
            ),
            reject_start(
                "a {/*c*/;}",
                Some("a {/*c*/\n;}"),
                "Expected newline after \"{\"",
                (1, 4),
            ),
            reject_start(
                "a {/*c*/ ;\n}",
                Some("a {/*c*/\n ;\n}"),
                "Expected newline after \"{\"",
                (1, 4),
            ),
            reject_start(
                "a {/*1*/\n/*2*/ \n}",
                Some("a {/*1*/\n/*2*/\n}"),
                "Expected newline after \"{\"",
                (1, 4),
            ),
        ];
        Tester::new(NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn css_always_multi_line() {
        let pass: &[&str] = &[
            "a {color: pink;\u{c}top: 0;}",
            "a {\ncolor: pink; }",
            "a {\n  color: pink;\n  background: orange; }",
            "a {\r\n  color: pink;\r\n  background: orange; }",
            "a{\ncolor: pink; }",
            "a{\n\tcolor: pink; }",
            "a{\n  color: pink; }",
            "@media print {\na {\ncolor: pink; } }",
            "@media print {\r\na {\r\ncolor: pink; } }",
            "@media print{\na{\ncolor: pink; } }",
            "@media print{\n\ta{\n  color: pink; } }",
            "@media print{\r\n\ta{\r\n  color: pink; } }",
            "a { color: pink; }",
            "a {\tcolor: pink; }",
            "a {  color: pink;  background: orange; }",
            "a { /* 1 */ color: pink; }",
            ".a {/*.b*/.c { color: pink; } }",
            "a {/*c*/}",
            "a {/*1*/ /*2*/}",
            "a {\n/* c */;\nb: c; }",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a { color: pink;\nbackground: orange; }",
                Some("a {\n color: pink;\nbackground: orange; }"),
                "Expected newline after \"{\" of a multi-line block",
                (1, 4),
            ),
            reject_start(
                "a {;\ncolor: pink;\n}",
                Some("a {\n;\ncolor: pink;\n}"),
                "Expected newline after \"{\" of a multi-line block",
                (1, 4),
            ),
            reject_start(
                "a {color: pink;\nbackground: orange; }",
                Some("a {\ncolor: pink;\nbackground: orange; }"),
                "Expected newline after \"{\" of a multi-line block",
                (1, 4),
            ),
            reject_start(
                "a {  color: pink;\nbackground: orange; }",
                Some("a {\n  color: pink;\nbackground: orange; }"),
                "Expected newline after \"{\" of a multi-line block",
                (1, 4),
            ),
            reject_start(
                "a {\tcolor: pink;\nbackground: orange; }",
                Some("a {\n\tcolor: pink;\nbackground: orange; }"),
                "Expected newline after \"{\" of a multi-line block",
                (1, 4),
            ),
            reject_start(
                "a {\tcolor: pink;\r\nbackground: orange; }",
                Some("a {\r\n\tcolor: pink;\r\nbackground: orange; }"),
                "Expected newline after \"{\" of a multi-line block",
                (1, 4),
            ),
            reject_start(
                "@media print { a {\ncolor:\npink; } }",
                Some("@media print {\n a {\ncolor:\npink; } }"),
                "Expected newline after \"{\" of a multi-line block",
                (1, 15),
            ),
            reject_start(
                "@media print {\na { color:\npink; } }",
                Some("@media print {\na {\n color:\npink; } }"),
                "Expected newline after \"{\" of a multi-line block",
                (2, 4),
            ),
            reject_start(
                "@media print {\r\na { color:\r\npink; } }",
                Some("@media print {\r\na {\r\n color:\r\npink; } }"),
                "Expected newline after \"{\" of a multi-line block",
                (2, 4),
            ),
            reject_start(
                "a { \n/*c*/}",
                Some("a { \n/*c*/\n}"),
                "Expected newline after \"{\" of a multi-line block",
                (1, 4),
            ),
            reject_start(
                "a {/*c*/ \n}",
                Some("a {/*c*/\n}"),
                "Expected newline after \"{\" of a multi-line block",
                (1, 4),
            ),
        ];
        Tester::new(NAME, json!(["always-multi-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn css_never_multi_line() {
        let pass: &[&str] = &[
            "a {color: pink;\nbackground: orange; }",
            "a {color: pink;\r\nbackground: orange; }",
            "a{color: pink;\nbackground: orange; }",
            "@media print {a {color: pink;\nbackground: orange; } }",
            "@media print{a{color: pink;\nbackground: orange; } }",
            "a { color: pink; }",
            "a {  color: pink; }",
            "a {\tcolor: pink; }",
            "@media print { a { color: pink; } }",
            "@media print {\ta {\tcolor: pink; } }",
            "a {/*c*/}",
            "a {/*1*/ /*2*/}",
            "a {/*c*/\n}",
            "a {/*a\nb*/ }",
            "a {/*a\nb*/}",
            "a {/*c*/\ncolor: pink;\n}",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a { color: pink;\nbackground: orange; }",
                Some("a {color: pink;\nbackground: orange; }"),
                "Unexpected whitespace after \"{\" of a multi-line block",
                (1, 4),
            ),
            reject_start(
                "a {\n/* c */;\n}",
                Some("a {/* c */;\n}"),
                "Unexpected whitespace after \"{\" of a multi-line block",
                (1, 4),
            ),
            reject_start(
                "a {\n/* c */;\nb: c; }",
                Some("a {/* c */;\nb: c; }"),
                "Unexpected whitespace after \"{\" of a multi-line block",
                (1, 4),
            ),
            reject_start(
                "a {\n;color: pink;\n}",
                Some("a {;color: pink;\n}"),
                "Unexpected whitespace after \"{\" of a multi-line block",
                (1, 4),
            ),
            reject_start(
                "a {\n;\ncolor: pink;\n}",
                Some("a {;\ncolor: pink;\n}"),
                "Unexpected whitespace after \"{\" of a multi-line block",
                (1, 4),
            ),
            reject_start(
                "a {\ncolor: pink;\nbackground: orange; }",
                Some("a {color: pink;\nbackground: orange; }"),
                "Unexpected whitespace after \"{\" of a multi-line block",
                (1, 4),
            ),
            reject_start(
                "a {\r\ncolor: pink;\r\nbackground: orange; }",
                Some("a {color: pink;\r\nbackground: orange; }"),
                "Unexpected whitespace after \"{\" of a multi-line block",
                (1, 4),
            ),
            reject_start(
                "a {  color: pink;\nbackground: orange; }",
                Some("a {color: pink;\nbackground: orange; }"),
                "Unexpected whitespace after \"{\" of a multi-line block",
                (1, 4),
            ),
            reject_start(
                "a {\tcolor: pink;\nbackground: orange; }",
                Some("a {color: pink;\nbackground: orange; }"),
                "Unexpected whitespace after \"{\" of a multi-line block",
                (1, 4),
            ),
            reject_start(
                "@media print {\na {color: pink;\nbackground: orange; } }",
                Some("@media print {a {color: pink;\nbackground: orange; } }"),
                "Unexpected whitespace after \"{\" of a multi-line block",
                (1, 15),
            ),
            reject_start(
                "@media print {a {\ncolor: pink;\nbackground: orange; } }",
                Some("@media print {a {color: pink;\nbackground: orange; } }"),
                "Unexpected whitespace after \"{\" of a multi-line block",
                (1, 18),
            ),
            reject_start(
                "a {\n/*comment*/ color: pink;\nbackground: orange; }",
                Some("a {/*comment*/ color: pink;\nbackground: orange; }"),
                "Unexpected whitespace after \"{\" of a multi-line block",
                (1, 4),
            ),
            reject_start(
                "a { /*c*/color: pink;\n}",
                Some("a {/*c*/color: pink;\n}"),
                "Unexpected whitespace after \"{\" of a multi-line block",
                (1, 4),
            ),
            reject_start(
                "a { /*c*/ \ncolor: pink;\n}",
                Some("a {/*c*/ \ncolor: pink;\n}"),
                "Unexpected whitespace after \"{\" of a multi-line block",
                (1, 4),
            ),
            reject_start(
                "a { /*c*/;\ncolor: pink;\n}",
                Some("a {/*c*/;\ncolor: pink;\n}"),
                "Unexpected whitespace after \"{\" of a multi-line block",
                (1, 4),
            ),
            reject_start(
                "a {\n /*c1*/ /*c2*/ \n\n /*c3*/ color: pink;\nbackground: orange; }",
                Some("a {/*c1*/ /*c2*/ \n\n /*c3*/ color: pink;\nbackground: orange; }"),
                "Unexpected whitespace after \"{\" of a multi-line block",
                (1, 4),
            ),
            reject_start(
                "a {\n/*c*/}",
                Some("a {/*c*/}"),
                "Unexpected whitespace after \"{\" of a multi-line block",
                (1, 4),
            ),
            reject_start(
                "a {\n/*c*/\n}",
                Some("a {/*c*/\n}"),
                "Unexpected whitespace after \"{\" of a multi-line block",
                (1, 4),
            ),
            reject_start(
                "a {\n/*c*/ ; \n}",
                Some("a {/*c*/ ; \n}"),
                "Unexpected whitespace after \"{\" of a multi-line block",
                (1, 4),
            ),
        ];
        Tester::new(NAME, json!(["never-multi-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn css_never_multi_line_extra_block_closing_brace_newline_before() {
        let pass: &[&str] = &["a {/*c*/\n}", "a {/*c*/\n\n}"];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a {\n\n/*c*/\n}",
                Some("a {/*c*/\n}"),
                "Unexpected whitespace after \"{\" of a multi-line block (@stylistic/block-opening-brace-newline-after)",
                (1, 4),
            ),
            reject_start(
                "a {\n/*c*/\n}",
                Some("a {/*c*/\n}"),
                "Unexpected whitespace after \"{\" of a multi-line block (@stylistic/block-opening-brace-newline-after)",
                (1, 4),
            ),
            reject_start(
                "a {\t/*c*/\n\t/*d*/\n}",
                Some("a {/*c*/\n\t/*d*/\n}"),
                "Unexpected whitespace after \"{\" of a multi-line block (@stylistic/block-opening-brace-newline-after)",
                (1, 4),
            ),
        ];
        let rules = json!({
            "@stylistic/block-opening-brace-newline-after": ["never-multi-line"],
            "@stylistic/block-closing-brace-newline-before": "always"
        });
        test_with_extra_rules(rules, None, pass, fail);
    }

    #[test]
    fn css_always_ignore_rules() {
        let pass: &[&str] = &[
            "a { color: pink; }",
            "a {\ncolor: pink; }",
            "@media print {\na {\ncolor: pink; } }",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[reject_start(
            "@media print { a { color: pink; } }",
            Some("@media print {\n a { color: pink; } }"),
            "Expected newline after \"{\"",
            (1, 15),
        )];
        Tester::new(NAME, json!(["always",{"ignore":["rules"]}]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn css_always_extra_block_closing_brace_space_before() {
        let pass: &[&str] = &[];
        let fail: &[crate::tester::FailCase<'_>] = &[unchanged(
            reject_start(
                "a {/*c*/ }",
                Some("a {/*c*/ }"),
                "No whitespace can satisfy both rules here; put the comment on a new line after \"{\" (@stylistic/block-opening-brace-newline-after)",
                (1, 4),
            ),
            "a {/*c*/ }",
        )];
        let rules = json!({
            "@stylistic/block-opening-brace-newline-after": ["always"],
            "@stylistic/block-closing-brace-space-before": "always"
        });
        test_with_extra_rules(rules, None, pass, fail);
    }

    #[test]
    fn scss_never_multi_line() {
        let pass: &[&str] = &["a {// c\n\t\t\t}"];
        let fail: &[crate::tester::FailCase<'_>] = &[
            unchanged(
                reject_start(
                    "a {// c\ncolor: pink;\n}",
                    Some("a {// c\ncolor: pink;\n}"),
                    "Unexpected whitespace after \"{\" of a multi-line block",
                    (1, 4),
                ),
                "a {// c\ncolor: pink;\n}",
            ),
            unchanged(
                reject_start(
                    "a {\n// c\ncolor: pink;\n}",
                    Some("a {\n// c\ncolor: pink;\n}"),
                    "Unexpected whitespace after \"{\" of a multi-line block",
                    (1, 4),
                ),
                "a {\n// c\ncolor: pink;\n}",
            ),
            unchanged(
                reject_start(
                    "a {\n// c\n/* b */\ncolor: pink;\n}",
                    Some("a {\n// c\n/* b */\ncolor: pink;\n}"),
                    "Unexpected whitespace after \"{\" of a multi-line block",
                    (1, 4),
                ),
                "a {\n// c\n/* b */\ncolor: pink;\n}",
            ),
            reject_start(
                "a {\n/* b */\ncolor: pink;\n}",
                Some("a {/* b */\ncolor: pink;\n}"),
                "Unexpected whitespace after \"{\" of a multi-line block",
                (1, 4),
            ),
        ];
        Tester::new(
            "@stylistic/scss/block-opening-brace-newline-after",
            json!(["never-multi-line"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }

    #[test]
    fn scss_always_multi_line() {
        let pass: &[&str] = &["@media (min-width: 100px // c\n\t) { a { color: red; } }"];
        let fail: &[crate::tester::FailCase<'_>] = &[];
        Tester::new(
            "@stylistic/scss/block-opening-brace-newline-after",
            json!(["always-multi-line"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }

    #[test]
    fn less_never_multi_line() {
        let pass: &[&str] = &["a {// c\n\t\t\t}"];
        let fail: &[crate::tester::FailCase<'_>] = &[
            unchanged(
                reject_start(
                    "a {// c\ncolor: pink;\n}",
                    Some("a {// c\ncolor: pink;\n}"),
                    "Unexpected whitespace after \"{\" of a multi-line block",
                    (1, 4),
                ),
                "a {// c\ncolor: pink;\n}",
            ),
            unchanged(
                reject_start(
                    "a {\n// c\ncolor: pink;\n}",
                    Some("a {\n// c\ncolor: pink;\n}"),
                    "Unexpected whitespace after \"{\" of a multi-line block",
                    (1, 4),
                ),
                "a {\n// c\ncolor: pink;\n}",
            ),
            unchanged(
                reject_start(
                    "a {\n// c\n/* b */\ncolor: pink;\n}",
                    Some("a {\n// c\n/* b */\ncolor: pink;\n}"),
                    "Unexpected whitespace after \"{\" of a multi-line block",
                    (1, 4),
                ),
                "a {\n// c\n/* b */\ncolor: pink;\n}",
            ),
            reject_start(
                "a {\n/* b */\ncolor: pink;\n}",
                Some("a {/* b */\ncolor: pink;\n}"),
                "Unexpected whitespace after \"{\" of a multi-line block",
                (1, 4),
            ),
        ];
        Tester::new(
            "@stylistic/less/block-opening-brace-newline-after",
            json!(["never-multi-line"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-less")
        .with_fix(true)
        .test();
    }

    #[test]
    fn less_always() {
        let pass: &[&str] = &["a {\n\tcolor: pink // ; .b { c: d }\n}"];
        let fail: &[crate::tester::FailCase<'_>] = &[];
        Tester::new(
            "@stylistic/less/block-opening-brace-newline-after",
            json!(["always"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-less")
        .with_fix(true)
        .test();
    }
}
