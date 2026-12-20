//! Requires or disallows an empty line before the closing brace of blocks
//! (`@stylistic/block-closing-brace-empty-line-before`).
//!
//! - Primary options: `"always-multi-line"` and `"never"`.
//! - Secondary `except` flags `"after-closing-brace"` and `"last-nested"` invert the
//!   primary option for the blocks they name.
//! - An empty line matches `\r?\n[\t ]*\r?\n`; fixes add or remove it while keeping the
//!   file's line ending.
//! - Empty blocks are skipped; plain CSS reports the stylelint-stylistic `@charset` hint
//!   before this rule's warnings.

use serde_json::Value;

use super::block_closing_brace_space_before::{block_tail, find_first_js_whitespace};
use super::common::{
    Expectation, Tree, file_line_break, point, report_charset_warning, span, tree,
};
use crate::{
    context::LintContext,
    diagnostic::Fix,
    rules::CssRule,
    utils::{options_matches, parse_option_matchers},
};

crate::define_oxstyle_rule! {
    /// Requires or disallows an empty line before the closing brace of blocks.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/block-closing-brace-empty-line-before/README.md>
    ///
    /// ### Options
    ///
    /// `"always-multi-line"` requires an empty line before the closing brace of a multi-line
    /// block; `"never"` disallows one. Single-line blocks are left alone.
    ///
    /// Secondary `except` accepts:
    /// - `"after-closing-brace"`: invert the primary option when the block does not end in a
    ///   declaration, i.e. a nested block closes last before the brace.
    /// - `"last-nested"`: invert it for a nested block that holds no nested block of its own.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for `"always-multi-line"`:
    /// ```css
    /// a {
    ///   color: pink;
    /// }
    /// ```
    ///
    /// Examples of **correct** code for `"always-multi-line"`:
    /// ```css
    /// a {
    ///   color: pink;
    ///
    /// }
    /// ```
    ///
    /// Examples of **incorrect** code for `"never"`:
    /// ```css
    /// a {
    ///   color: pink;
    ///
    /// }
    /// ```
    ///
    /// Examples of **correct** code for `"never"`:
    /// ```css
    /// a {
    ///   color: pink;
    /// }
    /// ```
    "@stylistic/block-closing-brace-empty-line-before", style, fix = fix;
    #[derive(Debug, Clone)]
    pub struct StylisticBlockClosingBraceEmptyLineBefore {
        /// `true` for `"always-multi-line"`, `false` for `"never"`.
        always_multi_line: bool,
        /// `except: ["after-closing-brace"]`.
        after_closing_brace: bool,
        /// `except: ["last-nested"]`.
        last_nested: bool,
    }
}

impl CssRule for StylisticBlockClosingBraceEmptyLineBefore {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        let always_multi_line = match primary?.as_str()? {
            "always-multi-line" => true,
            "never" => false,
            _ => return None,
        };
        let mut after_closing_brace = false;
        let mut last_nested = false;
        if let Some(secondary) = secondary {
            let obj = secondary.as_object()?;
            let except = parse_option_matchers(Some(obj), "except");
            after_closing_brace = options_matches(&except, "after-closing-brace");
            last_nested = options_matches(&except, "last-nested");
        }
        Some(Self {
            always_multi_line,
            after_closing_brace,
            last_nested,
        })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        report_charset_warning(ctx, Self::NAME);
        let tree = tree(ctx);
        let source = tree.source;
        let line_break = file_line_break(source);
        for (id, node) in tree.nodes.iter().enumerate().skip(1) {
            let (Some(open), Some(close)) = (node.open_brace, node.close_brace) else {
                continue;
            };
            if node.children.is_empty() {
                continue;
            }
            let open = open as usize;
            let close = close as usize;
            if close <= open {
                continue;
            }
            let block_string = source.get(open..=close).unwrap_or("");
            // Any break between the braces, including one inside a comment, makes the block
            // multi-line for this rule's line check.
            let is_single_line = !block_string.contains('\n');
            let (tail_start, tail) = block_tail(&tree, node, close);
            let expect_empty = self.keeps_an_empty_line(&tree, id, node, is_single_line);
            let has_empty = has_empty_line(tail);
            if expect_empty == has_empty {
                continue;
            }
            let message = if expect_empty {
                "Expected empty line before closing brace"
            } else {
                "Unexpected empty line before closing brace"
            };
            let new_tail = if expect_empty {
                add_empty_line_after(tail, line_break)
            } else {
                remove_empty_lines_after(tail)
            };
            // Replace only the tail so declarations, comments and semicolons before it stay
            // byte-for-byte unchanged.
            let fix = Fix::single(span(tail_start, close), new_tail);
            ctx.report_with_fix(Self::NAME, point(close), message, Some(fix));
        }
    }
}

impl StylisticBlockClosingBraceEmptyLineBefore {
    /// Whether this block should end with an empty line before `}`, applying the primary
    /// option and any `except` reversal that applies to it.
    fn keeps_an_empty_line(
        &self,
        tree: &Tree<'_>,
        id: usize,
        node: &super::common::Node<'_>,
        is_single_line: bool,
    ) -> bool {
        let primary_is_never = !self.always_multi_line;
        let mut reversed = false;
        if self.last_nested && is_last_nested_block(tree, id, node) {
            reversed = true;
        }
        if self.after_closing_brace {
            // `after-closing-brace` reverses blocks whose last child is not a declaration.
            let last_is_decl = node
                .children
                .last()
                .is_some_and(|&child| tree.nodes[child].is_declaration());
            if !last_is_decl {
                reversed = true;
            }
        }
        if reversed {
            // Inverting `always-multi-line` means no empty line; inverting `never` means one.
            return primary_is_never;
        }
        self.always_multi_line && !is_single_line
    }
}

crate::impl_rule_runner!(StylisticBlockClosingBraceEmptyLineBefore, run_once);

/// Whether `node` is a nested block holding no block of its own, which ends a nesting chain
/// for `except: ["last-nested"]`.
fn is_last_nested_block(tree: &Tree<'_>, _id: usize, node: &super::common::Node<'_>) -> bool {
    if node.open_brace.is_none() || node.close_brace.is_none() {
        return false;
    }
    let Some(parent_id) = node.parent else {
        return false;
    };
    // The root has no braces, so a block directly under it is not nested.
    if parent_id == 0 {
        return false;
    }
    let parent = &tree.nodes[parent_id];
    if parent.open_brace.is_none() || parent.close_brace.is_none() {
        return false;
    }
    // A block holding a nested block of its own does not end the chain.
    !node
        .children
        .iter()
        .any(|&child| tree.nodes[child].open_brace.is_some())
}

fn is_line_break_at(bytes: &[u8], i: usize) -> Option<usize> {
    if bytes.get(i) == Some(&b'\n') {
        Some(1)
    } else if bytes.get(i) == Some(&b'\r') && bytes.get(i + 1) == Some(&b'\n') {
        Some(2)
    } else {
        None
    }
}

/// `/\r?\n[\t ]*\r?\n/` search.
fn has_empty_line(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if let Some(width) = is_line_break_at(bytes, i) {
            let mut j = i + width;
            while j < bytes.len() && matches!(bytes[j], b'\t' | b' ') {
                j += 1;
            }
            if j < bytes.len() && is_line_break_at(bytes, j).is_some() {
                return true;
            }
            i += width;
        } else {
            i += 1;
        }
    }
    false
}

fn add_empty_line_after(block_after: &str, line_break: &str) -> String {
    let bytes = block_after.as_bytes();
    // Mirror Stylelint's raw replacement: a trailing semicolon before a line break keeps
    // the break doubled after the semicolon.
    let staying = bytes.iter().rposition(|&b| b == b';');
    if let Some(staying) = staying
        && contains_line_break(&block_after[staying..])
    {
        let mut out = String::new();
        out.push_str(&block_after[..staying]);
        out.push_str(&double_first_line_break(&block_after[staying..]));
        return out;
    }
    if contains_line_break(block_after) {
        return double_first_line_break(block_after);
    }
    let lines = format!("{line_break}{line_break}");
    // With no break in the tail, insert the pair before trailing whitespace so indentation
    // stays on the line holding `}`.
    if let Some(index) = find_first_js_whitespace(block_after) {
        let mut out = String::with_capacity(block_after.len() + lines.len());
        out.push_str(&block_after[..index]);
        out.push_str(&lines);
        out.push_str(&block_after[index..]);
        out
    } else {
        let mut out = block_after.to_owned();
        out.push_str(&lines);
        out
    }
}

fn contains_line_break(text: &str) -> bool {
    text.contains('\n')
}

fn double_first_line_break(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'\r' && bytes.get(i + 1) == Some(&b'\n') {
            let mut out = String::with_capacity(text.len() + 2);
            out.push_str(&text[..i]);
            out.push_str("\r\n\r\n");
            out.push_str(&text[i + 2..]);
            return out;
        }
        if bytes[i] == b'\n' {
            let mut out = String::with_capacity(text.len() + 1);
            out.push_str(&text[..i]);
            out.push_str("\n\n");
            out.push_str(&text[i + 1..]);
            return out;
        }
        i += 1;
    }
    text.to_owned()
}

/// Removes empty lines from a block tail, mirroring
/// `/\r?\n(?:[\t ]*\r?\n)+/g` while keeping the first break of each run.
fn remove_empty_lines_after(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut i = 0usize;
    let mut from = 0usize;
    while i < bytes.len() {
        if let Some(first_width) = is_line_break_at(bytes, i) {
            let first_end = i + first_width;
            let mut j = first_end;
            let mut matched = false;
            loop {
                let row_start = j;
                while j < bytes.len() && matches!(bytes[j], b'\t' | b' ') {
                    j += 1;
                }
                if let Some(width) = is_line_break_at(bytes, j) {
                    j += width;
                    matched = true;
                } else {
                    j = row_start;
                    break;
                }
            }
            if matched {
                if from < i {
                    out.push_str(&text[from..i]);
                }
                out.push_str(&text[i..first_end]);
                from = j;
                i = j;
                continue;
            }
            i = first_end;
        } else {
            i += 1;
        }
    }
    if from < text.len() {
        out.push_str(&text[from..]);
    }
    out
}

#[allow(dead_code)]
fn _unused(_: Expectation) {}

// ---- Upstream testRule conformance tests ----

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::StylisticBlockClosingBraceEmptyLineBefore;
    use crate::rules::stylistic::block_closing_brace_space_before::test_support::reject_partial_warnings;
    use crate::tester::{Tester, reject_start};

    const NAME: &str = StylisticBlockClosingBraceEmptyLineBefore::NAME;

    #[test]
    fn css_always_multi_line() {
        let pass: &[&str] = &[
            "a { color: pink; }",
            "a { color: pink;\n\n}",
            "a { color: pink;; ;\n\n}",
            "a { color: pink;;\n\n;}",
            "a {color: pink;\r\n\r\n}",
            "a {color: pink;\u{c}\u{c}}",
            "a {\ncolor: pink;\n\n}",
            "a {\r\ncolor: pink;\r\n\r\n}",
            "a { color: pink;\n\n}b { color: red;\n\n}",
            "a {\ncolor: pink;\n\n\n\n}",
            "@media print {\n  a {\n     color: pink;\n\n  }\n\n}",
            "@media print {\n\ta {\n\t\tcolor: pink;\n\t\t&:hover{\n\t\t\tcolor: red;\n\n\t\t\t}\n\n\t\t}\n\n}",
            "a {\n\t@extend .b\n\n}",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a {\ncolor: pink;\n;\n}",
                Some("a {\ncolor: pink;\n;\n\n}"),
                "Expected empty line before closing brace",
                (4, 1),
            ),
            reject_partial_warnings(
                "a {\n\tb {\n\t\tc: d\n\t}\n\t;\n}",
                Some("a {\n\tb {\n\t\tc: d\n\n\t}\n\t;\n\n}"),
                vec![
                    ("Expected empty line before closing brace", (6, 1)),
                    ("Expected empty line before closing brace", (4, 2)),
                ],
            ),
            reject_start(
                "a { color: pink;\n}",
                Some("a { color: pink;\n\n}"),
                "Expected empty line before closing brace",
                (2, 1),
            ),
            reject_start(
                "a { color: pink;\r\n}",
                Some("a { color: pink;\r\n\r\n}"),
                "Expected empty line before closing brace",
                (2, 1),
            ),
            reject_start(
                "a {\n\tcolor: pink;\r}",
                Some("a {\n\tcolor: pink;\n\n\r}"),
                "Expected empty line before closing brace",
                (2, 15),
            ),
            reject_start(
                "a { color: pink;;\n;\n}",
                Some("a { color: pink;;\n;\n\n}"),
                "Expected empty line before closing brace",
                (3, 1),
            ),
            reject_start(
                "a { color: pink;\n }",
                Some("a { color: pink;\n\n }"),
                "Expected empty line before closing brace",
                (2, 2),
            ),
            reject_start(
                "a { color: pink;\n\t}",
                Some("a { color: pink;\n\n\t}"),
                "Expected empty line before closing brace",
                (2, 2),
            ),
            reject_start(
                "a { color: pink;\r\n  }",
                Some("a { color: pink;\r\n\r\n  }"),
                "Expected empty line before closing brace",
                (2, 3),
            ),
            reject_start(
                "a { color: pink;\n;}",
                Some("a { color: pink;\n\n;}"),
                "Expected empty line before closing brace",
                (2, 2),
            ),
            reject_start(
                "a {\ncolor: pink; }",
                Some("a {\ncolor: pink;\n\n }"),
                "Expected empty line before closing brace",
                (2, 14),
            ),
            reject_start(
                "a {\ncolor: pink;; }",
                Some("a {\ncolor: pink;;\n\n }"),
                "Expected empty line before closing brace",
                (2, 15),
            ),
            reject_start(
                "a {\ncolor: pink;\n}",
                Some("a {\ncolor: pink;\n\n}"),
                "Expected empty line before closing brace",
                (3, 1),
            ),
            reject_start(
                "a {\n\ncolor: pink;\n}",
                Some("a {\n\ncolor: pink;\n\n}"),
                "Expected empty line before closing brace",
                (4, 1),
            ),
            reject_start(
                "a { color: pink;\n\n/* comment here*/\n}",
                Some("a { color: pink;\n\n/* comment here*/\n\n}"),
                "Expected empty line before closing brace",
                (4, 1),
            ),
            reject_start(
                "a { color: pink;\r\n\r\n/* comment here*/\r\n}",
                Some("a { color: pink;\r\n\r\n/* comment here*/\r\n\r\n}"),
                "Expected empty line before closing brace",
                (4, 1),
            ),
            reject_partial_warnings(
                "@media print {\n  a {\n     color: pink;\n/* comment here*/\n  }\n}",
                Some("@media print {\n  a {\n     color: pink;\n/* comment here*/\n\n  }\n\n}"),
                vec![
                    ("Expected empty line before closing brace", (6, 1)),
                    ("Expected empty line before closing brace", (5, 3)),
                ],
            ),
            reject_start(
                "a {\n\t@extend .b\n}",
                Some("a {\n\t@extend .b\n\n}"),
                "Expected empty line before closing brace",
                (3, 1),
            ),
            reject_start(
                "a {\n\t@extend .b\n\t/* c */\n}",
                Some("a {\n\t@extend .b\n\t/* c */\n\n}"),
                "Expected empty line before closing brace",
                (4, 1),
            ),
            reject_start(
                "a {\n\t--b: red\n}",
                Some("a {\n\t--b: red\n\n}"),
                "Expected empty line before closing brace",
                (3, 1),
            ),
        ];
        Tester::new(NAME, json!(["always-multi-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn css_never() {
        let pass: &[&str] = &[
            "a { color: pink; }",
            "a { color: pink;\n}",
            "a { color: pink;; ;\n}",
            "a { color: pink;;\n;}",
            "a {\ncolor: pink;\n;\n}",
            "a {color: pink;\r\n}",
            "a {\ncolor: pink;\n}",
            "a {\r\ncolor: pink;\r\n}",
            "a { color: pink;\n}b { color: red;\n}",
            "@media print {\n  a {\n     color: pink;\n  }\n}",
            "@media print {\n\ta {\n\t\tcolor: pink;\n\t\t&:hover{\n\t\t\tcolor: red;\n\t\t\t}\n\t\t}\n}",
            "a {\n\t@extend .b\n}",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a { color: pink;\n\n}",
                Some("a { color: pink;\n}"),
                "Unexpected empty line before closing brace",
                (3, 1),
            ),
            reject_start(
                "a { color: pink;\r\n\r\n}",
                Some("a { color: pink;\r\n}"),
                "Unexpected empty line before closing brace",
                (3, 1),
            ),
            reject_start(
                "a {\ncolor: pink;\n\n;\n}",
                Some("a {\ncolor: pink;\n;\n}"),
                "Unexpected empty line before closing brace",
                (5, 1),
            ),
            reject_start(
                "a {\ncolor: pink;\n;\n\n}",
                Some("a {\ncolor: pink;\n;\n}"),
                "Unexpected empty line before closing brace",
                (5, 1),
            ),
            reject_start(
                "a { color: pink;\n\n }",
                Some("a { color: pink;\n }"),
                "Unexpected empty line before closing brace",
                (3, 2),
            ),
            reject_start(
                "a { color: pink;\n\n\t}",
                Some("a { color: pink;\n\t}"),
                "Unexpected empty line before closing brace",
                (3, 2),
            ),
            reject_start(
                "a { color: pink;\r\n\r\n  }",
                Some("a { color: pink;\r\n  }"),
                "Unexpected empty line before closing brace",
                (3, 3),
            ),
            reject_start(
                "a { color: pink;\n\n;}",
                Some("a { color: pink;\n;}"),
                "Unexpected empty line before closing brace",
                (3, 2),
            ),
            reject_start(
                "a {\ncolor: pink;\n\n}",
                Some("a {\ncolor: pink;\n}"),
                "Unexpected empty line before closing brace",
                (4, 1),
            ),
            reject_start(
                "a {\n\ncolor: pink;\n\n}",
                Some("a {\n\ncolor: pink;\n}"),
                "Unexpected empty line before closing brace",
                (5, 1),
            ),
            reject_partial_warnings(
                "@media print {\n  a {\n     color: pink;\n\n  }\n\n}",
                Some("@media print {\n  a {\n     color: pink;\n  }\n}"),
                vec![
                    ("Unexpected empty line before closing brace", (7, 1)),
                    ("Unexpected empty line before closing brace", (5, 3)),
                ],
            ),
            reject_start(
                "a {\n\ncolor: pink;\n\n/* comment here */\n\n}",
                Some("a {\n\ncolor: pink;\n\n/* comment here */\n}"),
                "Unexpected empty line before closing brace",
                (7, 1),
            ),
            reject_start(
                "a {\n\t@extend .b\n\n}",
                Some("a {\n\t@extend .b\n}"),
                "Unexpected empty line before closing brace",
                (4, 1),
            ),
            reject_start(
                "a {\n\t@extend .b\n\t/* c */\n\n}",
                Some("a {\n\t@extend .b\n\t/* c */\n}"),
                "Unexpected empty line before closing brace",
                (5, 1),
            ),
            reject_start(
                "a {\n\t--b: red\n\n}",
                Some("a {\n\t--b: red\n}"),
                "Unexpected empty line before closing brace",
                (4, 1),
            ),
        ];
        Tester::new(NAME, json!(["never"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn css_never_except_after_closing_brace() {
        let pass: &[&str] = &[
            "a {\n\tcolor: aquamarine;\n}",
            "@media print {\n\n\ta {\n\t\tcolor: aquamarine;\n\t}\n\n}",
            "a {\n\n\tb {\n\t\tcolor: aquamarine;\n\t}\n\n}",
            "a {\n\n\t@media print {\n\t\tcolor: aquamarine;\n\t}\n\n}",
            "@font-face {\n\tfont-family: \"MyFont\";\n\tsrc: url(\"myfont.woff2\") format(\"woff2\");\n}",
            "@supports (animation-name: test) {\n\n\ta {\n\t\tcolor: aquamarine;\n\t}\n\n}",
            "@keyframes test {\n\n\t100% {\n\t\tcolor: aquamarine;\n\t}\n\n}",
            "a {\n\t@extend .b\n\n}",
            "a {\n\tcolor: aquamarine;\n\n\t@media print {\n\t\tcolor: hotpink;\n\t}\n\n}",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a {\n\tcolor: aquamarine;\n\n}",
                Some("a {\n\tcolor: aquamarine;\n}"),
                "Unexpected empty line before closing brace",
                (4, 1),
            ),
            reject_start(
                "a {/*c*/ }",
                Some("a {/*c*/\n\n }"),
                "Expected empty line before closing brace",
                (1, 10),
            ),
            reject_start(
                "@media print {\n\n\ta {\n\t\tcolor: aquamarine;\n\t}\n}",
                Some("@media print {\n\n\ta {\n\t\tcolor: aquamarine;\n\t}\n\n}"),
                "Expected empty line before closing brace",
                (6, 1),
            ),
            reject_start(
                "@media print {\n\n\ta {\n\t\tcolor: aquamarine;\n\t}\n\n\tb {\n\t\tcolor: hotpink;\n\t}\n}",
                Some(
                    "@media print {\n\n\ta {\n\t\tcolor: aquamarine;\n\t}\n\n\tb {\n\t\tcolor: hotpink;\n\t}\n\n}",
                ),
                "Expected empty line before closing brace",
                (10, 1),
            ),
            reject_partial_warnings(
                "@media print {\n\n\ta {\n\t\tcolor: aquamarine;\n\t}\n\n\tb {\n\t\tcolor: hotpink;\n\n\t}\n}",
                Some(
                    "@media print {\n\n\ta {\n\t\tcolor: aquamarine;\n\t}\n\n\tb {\n\t\tcolor: hotpink;\n\t}\n\n}",
                ),
                vec![
                    ("Expected empty line before closing brace", (11, 1)),
                    ("Unexpected empty line before closing brace", (10, 2)),
                ],
            ),
            reject_start(
                "@supports (animation-name: test) {\n\n\ta {\n\t\tcolor: aquamarine;\n\t}\n}",
                Some(
                    "@supports (animation-name: test) {\n\n\ta {\n\t\tcolor: aquamarine;\n\t}\n\n}",
                ),
                "Expected empty line before closing brace",
                (6, 1),
            ),
            reject_start(
                "@keyframes test {\n\n\t100% {\n\t\tcolor: aquamarine;\n\t}\n}",
                Some("@keyframes test {\n\n\t100% {\n\t\tcolor: aquamarine;\n\t}\n\n}"),
                "Expected empty line before closing brace",
                (6, 1),
            ),
            reject_start(
                "a {\n\t@extend .b\n}",
                Some("a {\n\t@extend .b\n\n}"),
                "Expected empty line before closing brace",
                (3, 1),
            ),
            reject_start(
                "a {\n\tcolor: aquamarine;\n\n\t@media print {\n\t\tcolor: hotpink;\n\t}\n}",
                Some(
                    "a {\n\tcolor: aquamarine;\n\n\t@media print {\n\t\tcolor: hotpink;\n\t}\n\n}",
                ),
                "Expected empty line before closing brace",
                (7, 1),
            ),
        ];
        Tester::new(
            NAME,
            json!(["never",{"except":["after-closing-brace"]}]),
            pass,
            fail,
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn css_always_multi_line_except_after_closing_brace() {
        let pass: &[&str] = &[
            "a {\n\tcolor: aquamarine;\n\n}",
            "a { color: aquamarine; }",
            "@media print {\n\n\ta {\n\t\tcolor: aquamarine;\n\n\t}\n}",
            "@font-face {\n\tfont-family: \"MyFont\";\n\tsrc: url(\"myfont.woff2\") format(\"woff2\");\n\n}",
            "@supports (animation-name: test) {\n\n\ta {\n\t\tcolor: aquamarine;\n\n\t}\n}",
            "@keyframes test {\n\n\t100% {\n\t\tcolor: aquamarine;\n\n\t}\n}",
            "a {\n\t@extend .b\n}",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a {\n\tcolor: aquamarine;\n}",
                Some("a {\n\tcolor: aquamarine;\n\n}"),
                "Expected empty line before closing brace",
                (3, 1),
            ),
            reject_start(
                "@media print {\n\n\ta {\n\t\tcolor: aquamarine;\n\n\t}\n\n}",
                Some("@media print {\n\n\ta {\n\t\tcolor: aquamarine;\n\n\t}\n}"),
                "Unexpected empty line before closing brace",
                (8, 1),
            ),
            reject_start(
                "@media print {\n\n\ta {\n\t\tcolor: aquamarine;\n\n\t}\n\n\tb {\n\t\tcolor: hotpink;\n\n\t}\n\n}",
                Some(
                    "@media print {\n\n\ta {\n\t\tcolor: aquamarine;\n\n\t}\n\n\tb {\n\t\tcolor: hotpink;\n\n\t}\n}",
                ),
                "Unexpected empty line before closing brace",
                (13, 1),
            ),
            reject_start(
                "@supports (animation-name: test) {\n\n\ta {\n\t\tcolor: aquamarine;\n\n\t}\n\n}",
                Some(
                    "@supports (animation-name: test) {\n\n\ta {\n\t\tcolor: aquamarine;\n\n\t}\n}",
                ),
                "Unexpected empty line before closing brace",
                (8, 1),
            ),
            reject_start(
                "@keyframes test {\n\n\t100% {\n\t\tcolor: aquamarine;\n\n\t}\n\n}",
                Some("@keyframes test {\n\n\t100% {\n\t\tcolor: aquamarine;\n\n\t}\n}"),
                "Unexpected empty line before closing brace",
                (8, 1),
            ),
            reject_start(
                "a {\n\t@extend .b\n\n}",
                Some("a {\n\t@extend .b\n}"),
                "Unexpected empty line before closing brace",
                (4, 1),
            ),
        ];
        Tester::new(
            NAME,
            json!(["always-multi-line",{"except":["after-closing-brace"]}]),
            pass,
            fail,
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn css_never_except_last_nested() {
        let pass: &[&str] = &[
            "a { color: aquamarine; }",
            "a {\n\tcolor: aquamarine;\n}",
            "a {\n\tb {\n\t\tcolor: aquamarine;\n\n\t}\n}",
            "@media print {\n\ta {\n\t\tcolor: aquamarine;\n\n\t}\n}",
            "a {\n\tb {\n\t\tc {\n\t\t\tcolor: aquamarine;\n\n\t\t}\n\t}\n}",
            "a {\n\tb {\n\t\t/* c */\n\n\t}\n}",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a {\n\tb {\n\t\tcolor: aquamarine;\n\t}\n}",
                Some("a {\n\tb {\n\t\tcolor: aquamarine;\n\n\t}\n}"),
                "Expected empty line before closing brace",
                (4, 2),
            ),
            reject_start(
                "a {\n\tb {\n\t\tcolor: aquamarine;\n\n\t}\n\n}",
                Some("a {\n\tb {\n\t\tcolor: aquamarine;\n\n\t}\n}"),
                "Unexpected empty line before closing brace",
                (7, 1),
            ),
            reject_start(
                "a {\n\tb {\n\t\tc {\n\t\t\tcolor: aquamarine;\n\n\t\t}\n\n\t}\n}",
                Some("a {\n\tb {\n\t\tc {\n\t\t\tcolor: aquamarine;\n\n\t\t}\n\t}\n}"),
                "Unexpected empty line before closing brace",
                (8, 2),
            ),
            reject_partial_warnings(
                "a {\n\tb {\n\t\tcolor: aquamarine;\n\t}\n\n\tc {\n\t\tcolor: aquamarine;\n\t}\n}",
                Some(
                    "a {\n\tb {\n\t\tcolor: aquamarine;\n\n\t}\n\n\tc {\n\t\tcolor: aquamarine;\n\n\t}\n}",
                ),
                vec![
                    ("Expected empty line before closing brace", (4, 2)),
                    ("Expected empty line before closing brace", (8, 2)),
                ],
            ),
            reject_start(
                "a {\n\tb {\n\t\t/* c */\n\t}\n}",
                Some("a {\n\tb {\n\t\t/* c */\n\n\t}\n}"),
                "Expected empty line before closing brace",
                (4, 2),
            ),
            reject_start(
                "a {\n\tb {\n\t\tcolor: aquamarine;\n\t};\n}",
                Some("a {\n\tb {\n\t\tcolor: aquamarine;\n\n\t};\n}"),
                "Expected empty line before closing brace",
                (4, 2),
            ),
        ];
        Tester::new(
            NAME,
            json!(["never",{"except":["last-nested"]}]),
            pass,
            fail,
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn css_always_multi_line_except_last_nested() {
        let pass: &[&str] = &[
            "a { color: aquamarine; }",
            "@media print {\n\n\ta {\n\t\tcolor: aquamarine;\n\t}\n\n}",
            "a {\n\tb {\n\t\tc {\n\t\t\tcolor: aquamarine;\n\t\t}\n\n\t}\n\n}",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a {\n\n\tb {\n\t\tcolor: aquamarine;\n\n\t}\n\n}",
                Some("a {\n\n\tb {\n\t\tcolor: aquamarine;\n\t}\n\n}"),
                "Unexpected empty line before closing brace",
                (6, 2),
            ),
            reject_partial_warnings(
                "a {\n\tb {\n\t\tc {\n\t\t\tcolor: aquamarine;\n\t\t}\n\t}\n}",
                Some("a {\n\tb {\n\t\tc {\n\t\t\tcolor: aquamarine;\n\t\t}\n\n\t}\n\n}"),
                vec![
                    ("Expected empty line before closing brace", (7, 1)),
                    ("Expected empty line before closing brace", (6, 2)),
                ],
            ),
        ];
        Tester::new(
            NAME,
            json!(["always-multi-line",{"except":["last-nested"]}]),
            pass,
            fail,
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn css_never_except_after_closing_brace_last_nested() {
        let pass: &[&str] = &["a {\n\tb {\n\t\t/* c */\n\n\t}\n\n}"];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_partial_warnings(
                "a {\n\tb {\n\t\tcolor: aquamarine;\n\t}\n}",
                Some("a {\n\tb {\n\t\tcolor: aquamarine;\n\n\t}\n\n}"),
                vec![
                    ("Expected empty line before closing brace", (5, 1)),
                    ("Expected empty line before closing brace", (4, 2)),
                ],
            ),
            reject_partial_warnings(
                "a {\n\tcolor: hotpink;\n\n\tb {\n\t\tcolor: aquamarine;\n\t}\n}",
                Some("a {\n\tcolor: hotpink;\n\n\tb {\n\t\tcolor: aquamarine;\n\n\t}\n\n}"),
                vec![
                    ("Expected empty line before closing brace", (7, 1)),
                    ("Expected empty line before closing brace", (6, 2)),
                ],
            ),
        ];
        Tester::new(
            NAME,
            json!(["never",{"except":["after-closing-brace","last-nested"]}]),
            pass,
            fail,
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn css_never_except_last_nested_2() {
        let pass: &[&str] = &["a {\n\tcolor: aquamarine;\n}"];
        let fail: &[crate::tester::FailCase<'_>] = &[reject_start(
            "a {\n\tb {\n\t\tcolor: aquamarine;\n\t}\n}",
            Some("a {\n\tb {\n\t\tcolor: aquamarine;\n\n\t}\n}"),
            "Expected empty line before closing brace",
            (4, 2),
        )];
        Tester::new(NAME, json!(["never",{"except":"last-nested"}]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn scss_always_multi_line() {
        let pass: &[&str] = &[
            "a {\n\tfont: 12px\n\t\tserif { family: x; }\n\n}",
            "@media (min-width: 100px // c\n\t) { a { color: red; } }",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a {\n\tfont: 12px {\n\t\tcolor: red;\n\t}\n\n}",
                Some("a {\n\tfont: 12px {\n\t\tcolor: red;\n\n\t}\n\n}"),
                "Expected empty line before closing brace",
                (4, 2),
            ),
            reject_start(
                "a { b: 1px // c\n\t2px; }",
                Some("a { b: 1px // c\n\t2px;\n\n }"),
                "Expected empty line before closing brace",
                (2, 7),
            ),
        ];
        Tester::new(
            "@stylistic/scss/block-closing-brace-empty-line-before",
            json!(["always-multi-line"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }

    #[test]
    fn scss_never_except_last_nested() {
        let pass: &[&str] = &[
            "a {\n\tfont: 12px {\n\t\tcolor: red;\n\n\t}\n}",
            "a {\n\tfont: 12px {\n\t\tb {\n\t\t\tcolor: red;\n\n\t\t}\n\t}\n}",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a {\n\tfont: 12px {\n\t\tcolor: red;\n\t}\n}",
                Some("a {\n\tfont: 12px {\n\t\tcolor: red;\n\n\t}\n}"),
                "Expected empty line before closing brace",
                (4, 2),
            ),
            reject_start(
                "a {\n\tfont: 12px {\n\t\tcolor: red;\n\n\t}\n\n}",
                Some("a {\n\tfont: 12px {\n\t\tcolor: red;\n\n\t}\n}"),
                "Unexpected empty line before closing brace",
                (7, 1),
            ),
        ];
        Tester::new(
            "@stylistic/scss/block-closing-brace-empty-line-before",
            json!(["never",{"except":["last-nested"]}]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }

    #[test]
    fn less_always_multi_line() {
        let pass: &[&str] = &[];
        let fail: &[crate::tester::FailCase<'_>] = &[reject_start(
            "a {\n\t.m() !important\n}",
            Some("a {\n\t.m() !important\n\n}"),
            "Expected empty line before closing brace",
            (3, 1),
        )];
        Tester::new(
            "@stylistic/less/block-closing-brace-empty-line-before",
            json!(["always-multi-line"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-less")
        .with_fix(true)
        .test();
    }

    #[test]
    fn less_never() {
        let pass: &[&str] = &[];
        let fail: &[crate::tester::FailCase<'_>] = &[reject_start(
            "a {\n\t.m() !important\n\n}",
            Some("a {\n\t.m() !important\n}"),
            "Unexpected empty line before closing brace",
            (4, 1),
        )];
        Tester::new(
            "@stylistic/less/block-closing-brace-empty-line-before",
            json!(["never"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-less")
        .with_fix(true)
        .test();
    }
}
