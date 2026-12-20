//! Requires a newline or disallows whitespace before the closing brace of non-empty blocks
//! (`@stylistic/block-closing-brace-newline-before`).
//!
//! - Primary options: `"always"`, `"always-multi-line"` and `"never-multi-line"`.
//! - A trailing stray semicolon is ignored when judging whether the tail already starts
//!   with a newline.
//! - Whitespace owned by a CSS escape stays with the preceding token; fixes keep the
//!   file's line ending, refuse to change an escaped character, and under `never-multi-line`
//!   refuse to land inside an SCSS/Less inline comment.

use serde_json::Value;

use super::block_closing_brace_space_before::{
    block_tail, closing_escaped_len, closing_report_offset, remove_all_js_whitespace,
    spell_closing_run,
};
use super::block_opening_brace_space_before::{
    edit_keeps_escaped_character, head_ends_with_inline_comment, hex_escape_digits_before,
};
use super::common::{
    Expectation, Tree, file_line_break, point, report_charset_warning, span, tree,
};
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Requires a newline or disallows whitespace before the closing brace of blocks.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/block-closing-brace-newline-before/README.md>
    ///
    /// ### Options
    ///
    /// `"always"` requires a line break before every closing brace; `"always-multi-line"`
    /// requires one only in multi-line blocks; `"never-multi-line"` removes whitespace before
    /// the brace of a multi-line block.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for `"always"`:
    /// ```css
    /// a { color: pink;}
    /// ```
    ///
    /// Examples of **correct** code for `"always"`:
    /// ```css
    /// a { color: pink;
    /// }
    /// ```
    ///
    /// Examples of **incorrect** code for `"never-multi-line"`:
    /// ```css
    /// a {
    ///   color: pink; }
    /// ```
    ///
    /// Examples of **correct** code for `"never-multi-line"`:
    /// ```css
    /// a {
    ///   color: pink;}
    /// ```
    "@stylistic/block-closing-brace-newline-before", style, fix = fix;
    #[derive(Debug, Clone, Copy)]
    pub struct StylisticBlockClosingBraceNewlineBefore {
        /// Primary option, including its single-line/multi-line qualifier.
        expectation: Expectation,
    }
}

impl CssRule for StylisticBlockClosingBraceNewlineBefore {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let expectation = match primary?.as_str()? {
            "always" => Expectation::Always,
            "always-multi-line" => Expectation::AlwaysMultiLine,
            "never-multi-line" => Expectation::NeverMultiLine,
            _ => return None,
        };
        Some(Self { expectation })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        report_charset_warning(ctx, Self::NAME);
        let tree = tree(ctx);
        let source = tree.source;
        let line_break = file_line_break(source);
        for node in tree.nodes.iter().skip(1) {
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
            let block = source.get(open..=close).unwrap_or("");
            // Any line break between the braces classifies the block as multi-line.
            let block_is_multiline = block.contains('\n');
            let (tail_start, tail) = block_tail(&tree, node, close);
            // Leading whitespace owned by a CSS escape belongs to the preceding token, not to
            // the run this rule rewrites.
            let escaped_len = closing_escaped_len(source, tail_start, close);
            let escaped_head = &tail[..escaped_len];
            let run = &tail[escaped_len..];
            // Stylelint ignores a trailing stray semicolon run when looking for the break.
            let after = remove_first_semicolon_run(run);
            let leading_break = after.starts_with('\n') || after.starts_with("\r\n");
            let mut message: Option<String> = None;
            if !leading_break {
                match self.expectation {
                    Expectation::Always => {
                        message = Some("Expected newline before \"}\"".to_owned());
                    }
                    Expectation::AlwaysMultiLine if block_is_multiline => {
                        message =
                            Some("Expected newline before \"}\" of a multi-line block".to_owned());
                    }
                    _ => {}
                }
            }
            if message.is_none()
                && !after.is_empty()
                && block_is_multiline
                && self.expectation == Expectation::NeverMultiLine
            {
                message =
                    Some("Unexpected whitespace before \"}\" of a multi-line block".to_owned());
            }
            let Some(message) = message else {
                continue;
            };
            let always = self.expectation.is_always();
            let written_run = if always {
                spell_closing_run(run, line_break)
            } else {
                // `never-multi-line` removes every JavaScript whitespace character from the
                // run, matching Stylelint's global whitespace regex.
                remove_all_js_whitespace(run)
            };
            let kept_escaped = if always {
                strip_closing_hex_terminator(escaped_head, tail_start, source, &written_run)
            } else {
                escaped_head
            };
            let mut new_tail = String::with_capacity(kept_escaped.len() + written_run.len());
            new_tail.push_str(kept_escaped);
            new_tail.push_str(&written_run);
            let run_start = tail_start + escaped_len;
            // Deleting whitespace must not merge the preceding line into an SCSS/Less inline
            // comment that would swallow the brace.
            let comment_ok = if !always {
                !closing_write_lands_in_inline_comment(
                    ctx,
                    &tree,
                    node,
                    source,
                    tail_start,
                    escaped_head,
                    run,
                )
            } else {
                true
            };
            // Refuse a fix behind a trailing backslash when the replacement changes the
            // escaped character.
            let fixable =
                comment_ok && edit_keeps_escaped_character(source, run_start, close, &written_run);
            let fix = if fixable {
                Some(Fix::single(span(tail_start, close), new_tail))
            } else {
                None
            };
            let offset = closing_report_offset(source, close);
            ctx.report_with_fix(Self::NAME, point(offset), message, fix);
        }
    }
}

crate::impl_rule_runner!(StylisticBlockClosingBraceNewlineBefore, run_once);

/// Returns `run` with its first contiguous semicolon run removed, leaving other characters
/// in place.
fn remove_first_semicolon_run(run: &str) -> String {
    let bytes = run.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b';' {
            let start = i;
            while i < bytes.len() && bytes[i] == b';' {
                i += 1;
            }
            let mut out = String::with_capacity(run.len() - (i - start));
            out.push_str(&run[..start]);
            out.push_str(&run[i..]);
            return out;
        }
        i += 1;
    }
    run.to_owned()
}

/// Drops the whitespace terminator of a hex escape when the new run starts with a line
/// break, because the break itself now terminates the escape.
fn strip_closing_hex_terminator<'a>(
    escaped_head: &'a str,
    tail_start: usize,
    source: &str,
    written_run: &str,
) -> &'a str {
    if escaped_head.is_empty()
        || !(written_run.starts_with('\n') || written_run.starts_with("\r\n"))
    {
        return escaped_head;
    }
    if hex_escape_digits_before(source.as_bytes(), tail_start).is_some() {
        ""
    } else {
        escaped_head
    }
}

/// Whether rewriting the tail in SCSS/Less would place the edit after an inline comment.
fn closing_write_lands_in_inline_comment(
    ctx: &LintContext<'_>,
    tree: &Tree<'_>,
    node: &super::common::Node<'_>,
    source: &str,
    tail_start: usize,
    escaped_head: &str,
    run: &str,
) -> bool {
    if ctx.syntax == oxc_css_parser::Syntax::Css {
        return false;
    }
    let Some(&last_id) = node.children.last() else {
        return false;
    };
    let last = &tree.nodes[last_id];
    let last_start = last.start as usize;
    let mut text = String::new();
    text.push_str(source.get(last_start..tail_start).unwrap_or(""));
    text.push_str(escaped_head);
    text.push_str(&remove_all_js_whitespace(run));
    text.push(';');
    head_ends_with_inline_comment(ctx, &text)
}

// ---- Upstream testRule conformance tests ----

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::StylisticBlockClosingBraceNewlineBefore;
    use crate::rules::stylistic::block_closing_brace_space_before::test_support::unchanged;
    use crate::tester::{Tester, reject_start};

    const NAME: &str = StylisticBlockClosingBraceNewlineBefore::NAME;

    #[test]
    fn css_always() {
        let pass: &[&str] = &[
            "a { color: pink;\n}",
            "a { color: pink;;\n}",
            "a { color: pink;;;\n}",
            "a { color: pink;\r\n}",
            "a { color: pink;\n\n}",
            "a { color: pink;\r\n\r\n}",
            "a { color: pink;\n\t\t}",
            "a { color: pink;\n} b { color: red;\n}",
            "a { color: pink;\n}b { color: red;\n}",
            "@media print {\n  a {\n     color: pink;\n  }\n}",
            "@media print {\n\ta {\n\t\tcolor: pink;\n\t\t{\n\t\t\t&:hover;\n\t\t\t}\n\t\t}\n}",
            "a {\n\t@extend .b\n}",
            "a {\n\t@extend .b\n\t/* c */\n}",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a { b: \\31\t}",
                Some("a { b: \\31\n}"),
                "Expected newline before \"}\"",
                (1, 11),
            ),
            reject_start(
                "a {\n\tb {\n\t\tc: d }\n\t;\n}",
                Some("a {\n\tb {\n\t\tc: d\n }\n\t;\n}"),
                "Expected newline before \"}\"",
                (3, 7),
            ),
            reject_start(
                "a { b: c\\ }",
                Some("a { b: c\\ \n}"),
                "Expected newline before \"}\"",
                (1, 10),
            ),
            reject_start(
                "a { color: pink;}",
                Some("a { color: pink;\n}"),
                "Expected newline before \"}\"",
                (1, 16),
            ),
            reject_start(
                "a { color: pink;;}",
                Some("a { color: pink;;\n}"),
                "Expected newline before \"}\"",
                (1, 17),
            ),
            reject_start(
                "a { color: pink; }",
                Some("a { color: pink;\n }"),
                "Expected newline before \"}\"",
                (1, 17),
            ),
            reject_start(
                "a { color: pink; \n}",
                Some("a { color: pink;\n}"),
                "Expected newline before \"}\"",
                (1, 18),
            ),
            reject_start(
                "a { color: pink; ;\n}",
                Some("a { color: pink;;\n}"),
                "Expected newline before \"}\"",
                (1, 19),
            ),
            reject_start(
                "a { color: pink; ; }",
                Some("a { color: pink;\n ; }"),
                "Expected newline before \"}\"",
                (1, 19),
            ),
            reject_start(
                "a { color: pink; \r\n}",
                Some("a { color: pink;\r\n}"),
                "Expected newline before \"}\"",
                (1, 18),
            ),
            reject_start(
                "a { color: pink;  }",
                Some("a { color: pink;\n  }"),
                "Expected newline before \"}\"",
                (1, 18),
            ),
            reject_start(
                "a { color: pink;\t}",
                Some("a { color: pink;\n\t}"),
                "Expected newline before \"}\"",
                (1, 17),
            ),
            reject_start(
                "a { color: pink;\n} b { color: red; }",
                Some("a { color: pink;\n} b { color: red;\n }"),
                "Expected newline before \"}\"",
                (2, 18),
            ),
            reject_start(
                "a { @extend .b }",
                Some("a { @extend .b\n }"),
                "Expected newline before \"}\"",
                (1, 15),
            ),
            reject_start(
                "a { @extend .b}",
                Some("a { @extend .b\n}"),
                "Expected newline before \"}\"",
                (1, 14),
            ),
            reject_start(
                "a { --b: red }",
                Some("a { --b: red\n }"),
                "Expected newline before \"}\"",
                (1, 13),
            ),
            reject_start(
                "a { --b: red !important }",
                Some("a { --b: red !important\n }"),
                "Expected newline before \"}\"",
                (1, 24),
            ),
            reject_start(
                "a { --b: red /* c */ }",
                Some("a { --b: red /* c */\n }"),
                "Expected newline before \"}\"",
                (1, 21),
            ),
        ];
        Tester::new(NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn css_always_multi_line() {
        let pass: &[&str] = &[
            "a { color: pink;\ntop: 0;\n}",
            "a { color: pink;\r\ntop: 0;\r\n}",
            "a { color: pink;;\ntop: 0;;\n}",
            "a { color: pink;;\r\ntop: 0;;\r\n}",
            "a { color: pink;;;\ntop: 0;;;\n}",
            "a { color: pink;;;\r\ntop: 0;;;\r\n}",
            "a {\u{c}color: pink;\u{c}}",
            "a { color: pink;\ntop: 0;\n\t\t}",
            "a { color: pink;\r\ntop: 0;\r\n\t\t}",
            "a { color: pink;\ntop: 0;\n} b { color: red;\n}",
            "a { color: pink;\ntop: 0;\n}b { color: red;\n}",
            "a { color: pink;}",
            "a { color: pink;;}",
            "a { color: pink;;;}",
            "a { color: pink;} b { color: red;}",
            "a { color: pink;}b { color: red;}",
            "a {\n\t@extend .b\n}",
            "a { color: pink}\n;",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a { color: pink;\ntop: 0;}",
                Some("a { color: pink;\ntop: 0;\n}"),
                "Expected newline before \"}\" of a multi-line block",
                (2, 7),
            ),
            reject_start(
                "a { color: pink;\r\ntop: 0;}",
                Some("a { color: pink;\r\ntop: 0;\r\n}"),
                "Expected newline before \"}\" of a multi-line block",
                (2, 7),
            ),
            reject_start(
                "a { color: pink;;\ntop: 0;;}",
                Some("a { color: pink;;\ntop: 0;;\n}"),
                "Expected newline before \"}\" of a multi-line block",
                (2, 8),
            ),
            reject_start(
                "a { color: pink;\ntop: 0; ;\n}",
                Some("a { color: pink;\ntop: 0;;\n}"),
                "Expected newline before \"}\" of a multi-line block",
                (2, 10),
            ),
            reject_start(
                "a { color: pink;;\r\ntop: 0;;}",
                Some("a { color: pink;;\r\ntop: 0;;\r\n}"),
                "Expected newline before \"}\" of a multi-line block",
                (2, 8),
            ),
            reject_start(
                "a { color: pink;;;\ntop: 0;;;}",
                Some("a { color: pink;;;\ntop: 0;;;\n}"),
                "Expected newline before \"}\" of a multi-line block",
                (2, 9),
            ),
            reject_start(
                "a { color: pink;;;\r\ntop: 0;;;}",
                Some("a { color: pink;;;\r\ntop: 0;;;\r\n}"),
                "Expected newline before \"}\" of a multi-line block",
                (2, 9),
            ),
            reject_start(
                "a { color: pink;\ntop: 0; }",
                Some("a { color: pink;\ntop: 0;\n }"),
                "Expected newline before \"}\" of a multi-line block",
                (2, 8),
            ),
            reject_start(
                "a { color: pink;\ntop: 0; \n}",
                Some("a { color: pink;\ntop: 0;\n}"),
                "Expected newline before \"}\" of a multi-line block",
                (2, 9),
            ),
            reject_start(
                "a { color: pink;\ntop: 0;  }",
                Some("a { color: pink;\ntop: 0;\n  }"),
                "Expected newline before \"}\" of a multi-line block",
                (2, 9),
            ),
            reject_start(
                "a { color: pink;\ntop: 0;\t}",
                Some("a { color: pink;\ntop: 0;\n\t}"),
                "Expected newline before \"}\" of a multi-line block",
                (2, 8),
            ),
        ];
        Tester::new(NAME, json!(["always-multi-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn css_never_multi_line() {
        let pass: &[&str] = &[
            "a {\n\tb: \\31\t}",
            "a { color: pink;\ntop: 0\\ }",
            "a { color: pink;\ntop: 0;}",
            "a { color: pink;\r\ntop: 0;}",
            "a { color: pink;;\ntop: 0;;}",
            "a { color: pink;;\r\ntop: 0;;}",
            "a { color: pink;;;\ntop: 0;;;}",
            "a { color: pink;;;\r\ntop: 0;;;}",
            "a { color: pink;\ntop: 0;} b { color: red;\ntop: 0;}",
            "a { color: pink;\ntop: 0;}b { color: red;\ntop: 0;}",
            "a { color: pink; }",
            "a { color: pink;\t}",
            "a { color: pink;  }",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            unchanged(
                reject_start(
                    "a { b: c\\\n};",
                    Some("a { b: c\\\n};"),
                    "Unexpected whitespace before \"}\" of a multi-line block",
                    (1, 10),
                ),
                "a { b: c\\\n};",
            ),
            unchanged(
                reject_start(
                    "a { b: c \\\n}",
                    Some("a { b: c \\\n}"),
                    "Unexpected whitespace before \"}\" of a multi-line block",
                    (1, 11),
                ),
                "a { b: c \\\n}",
            ),
            reject_start(
                "a { b: c\\ \n}",
                Some("a { b: c\\ }"),
                "Unexpected whitespace before \"}\" of a multi-line block",
                (1, 11),
            ),
            reject_start(
                "a { color: pink;\ntop: 0; }",
                Some("a { color: pink;\ntop: 0;}"),
                "Unexpected whitespace before \"}\" of a multi-line block",
                (2, 8),
            ),
            reject_start(
                "a { color: pink;\r\ntop: 0; }",
                Some("a { color: pink;\r\ntop: 0;}"),
                "Unexpected whitespace before \"}\" of a multi-line block",
                (2, 8),
            ),
            reject_start(
                "a { color: pink;;\ntop: 0;; }",
                Some("a { color: pink;;\ntop: 0;;}"),
                "Unexpected whitespace before \"}\" of a multi-line block",
                (2, 9),
            ),
            reject_start(
                "a { color: pink;;\r\ntop: 0;; }",
                Some("a { color: pink;;\r\ntop: 0;;}"),
                "Unexpected whitespace before \"}\" of a multi-line block",
                (2, 9),
            ),
            reject_start(
                "a { color: pink;;;\ntop: 0;;; }",
                Some("a { color: pink;;;\ntop: 0;;;}"),
                "Unexpected whitespace before \"}\" of a multi-line block",
                (2, 10),
            ),
            reject_start(
                "a { color: pink;;;\r\ntop: 0;;; }",
                Some("a { color: pink;;;\r\ntop: 0;;;}"),
                "Unexpected whitespace before \"}\" of a multi-line block",
                (2, 10),
            ),
            reject_start(
                "a { color: pink;\ntop: 0;\n}",
                Some("a { color: pink;\ntop: 0;}"),
                "Unexpected whitespace before \"}\" of a multi-line block",
                (2, 8),
            ),
            reject_start(
                "a { color: pink;\ntop: 0;  }",
                Some("a { color: pink;\ntop: 0;}"),
                "Unexpected whitespace before \"}\" of a multi-line block",
                (2, 9),
            ),
            reject_start(
                "a { color: pink;\ntop: 0;\t}",
                Some("a { color: pink;\ntop: 0;}"),
                "Unexpected whitespace before \"}\" of a multi-line block",
                (2, 8),
            ),
            reject_start(
                "a { color: pink;\ntop: 0;} b { color: red;\ntop: 0;\n}",
                Some("a { color: pink;\ntop: 0;} b { color: red;\ntop: 0;}"),
                "Unexpected whitespace before \"}\" of a multi-line block",
                (3, 8),
            ),
            reject_start(
                "a { color: pink;;;\ntop: 0; ;;}",
                Some("a { color: pink;;;\ntop: 0;;;}"),
                "Unexpected whitespace before \"}\" of a multi-line block",
                (2, 10),
            ),
            reject_start(
                "a { color: pink;;;\ntop: 0;; ;}",
                Some("a { color: pink;;;\ntop: 0;;;}"),
                "Unexpected whitespace before \"}\" of a multi-line block",
                (2, 10),
            ),
            reject_start(
                "a { color: pink;;;\ntop: 0; ; ; }",
                Some("a { color: pink;;;\ntop: 0;;;}"),
                "Unexpected whitespace before \"}\" of a multi-line block",
                (2, 12),
            ),
            reject_start(
                "a {\n\tcolor: pink // c\n}",
                Some("a {\n\tcolor: pink // c}"),
                "Unexpected whitespace before \"}\" of a multi-line block",
                (2, 18),
            ),
            reject_start(
                "a {\n\t@extend .b\n}",
                Some("a {\n\t@extend .b}"),
                "Unexpected whitespace before \"}\" of a multi-line block",
                (2, 12),
            ),
            reject_start(
                "a {\n\t@extend .b\n\t/* c */\n}",
                Some("a {\n\t@extend .b\n\t/* c */}"),
                "Unexpected whitespace before \"}\" of a multi-line block",
                (3, 9),
            ),
            reject_start(
                "a {\n\t--b: red\n}",
                Some("a {\n\t--b: red}"),
                "Unexpected whitespace before \"}\" of a multi-line block",
                (2, 10),
            ),
        ];
        Tester::new(NAME, json!(["never-multi-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn scss_never_multi_line() {
        let pass: &[&str] = &["a {\n\tfont: 12px\n\t\tserif { family: x; }}"];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a { font: 12px { color: red;\n\t}}",
                Some("a { font: 12px { color: red;}}"),
                "Unexpected whitespace before \"}\" of a multi-line block",
                (2, 1),
            ),
            unchanged(
                reject_start(
                    "a {\n\tcolor: pink // c\n}",
                    Some("a {\n\tcolor: pink // c\n}"),
                    "Unexpected whitespace before \"}\" of a multi-line block",
                    (2, 18),
                ),
                "a {\n\tcolor: pink // c\n}",
            ),
            unchanged(
                reject_start(
                    "a {\n\tcolor: pink;\n\t// c\n}",
                    Some("a {\n\tcolor: pink;\n\t// c\n}"),
                    "Unexpected whitespace before \"}\" of a multi-line block",
                    (3, 6),
                ),
                "a {\n\tcolor: pink;\n\t// c\n}",
            ),
            unchanged(
                reject_start(
                    "a {\n\tcolor: pink;\n\t// c\n;\n}",
                    Some("a {\n\tcolor: pink;\n\t// c\n;\n}"),
                    "Unexpected whitespace before \"}\" of a multi-line block",
                    (4, 2),
                ),
                "a {\n\tcolor: pink;\n\t// c\n;\n}",
            ),
            reject_start(
                "a {\n\tcolor: pink // c\n\t;\n}",
                Some("a {\n\tcolor: pink // c\n\t;}"),
                "Unexpected whitespace before \"}\" of a multi-line block",
                (3, 3),
            ),
            unchanged(
                reject_start(
                    "a {\n\t@extend .b\n\t// c\n}",
                    Some("a {\n\t@extend .b\n\t// c\n}"),
                    "Unexpected whitespace before \"}\" of a multi-line block",
                    (3, 6),
                ),
                "a {\n\t@extend .b\n\t// c\n}",
            ),
        ];
        Tester::new(
            "@stylistic/scss/block-closing-brace-newline-before",
            json!(["never-multi-line"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }

    #[test]
    fn less_never_multi_line() {
        let pass: &[&str] = &[];
        let fail: &[crate::tester::FailCase<'_>] = &[
            unchanged(
                reject_start(
                    "a {\n\tcolor: pink // ; /* c */ ;\n}",
                    Some("a {\n\tcolor: pink // ; /* c */ ;\n}"),
                    "Unexpected whitespace before \"}\" of a multi-line block",
                    (2, 28),
                ),
                "a {\n\tcolor: pink // ; /* c */ ;\n}",
            ),
            unchanged(
                reject_start(
                    "a {\n\t@extend .b // ; /* c */ ;\n}",
                    Some("a {\n\t@extend .b // ; /* c */ ;\n}"),
                    "Unexpected whitespace before \"}\" of a multi-line block",
                    (2, 27),
                ),
                "a {\n\t@extend .b // ; /* c */ ;\n}",
            ),
            unchanged(
                reject_start(
                    "a {\n\tcolor: pink // c\n}",
                    Some("a {\n\tcolor: pink // c\n}"),
                    "Unexpected whitespace before \"}\" of a multi-line block",
                    (2, 18),
                ),
                "a {\n\tcolor: pink // c\n}",
            ),
            unchanged(
                reject_start(
                    "a {\n\tcolor: pink;\n\t// c\n}",
                    Some("a {\n\tcolor: pink;\n\t// c\n}"),
                    "Unexpected whitespace before \"}\" of a multi-line block",
                    (3, 6),
                ),
                "a {\n\tcolor: pink;\n\t// c\n}",
            ),
            reject_start(
                "a {\n\tcolor: pink // c\n\t;\n}",
                Some("a {\n\tcolor: pink // c\n\t;}"),
                "Unexpected whitespace before \"}\" of a multi-line block",
                (3, 3),
            ),
            reject_start(
                "a {\n\t.m()\n}",
                Some("a {\n\t.m()}"),
                "Unexpected whitespace before \"}\" of a multi-line block",
                (2, 6),
            ),
            unchanged(
                reject_start(
                    "a {\n\t.m()\n\t// c\n}",
                    Some("a {\n\t.m()\n\t// c\n}"),
                    "Unexpected whitespace before \"}\" of a multi-line block",
                    (3, 6),
                ),
                "a {\n\t.m()\n\t// c\n}",
            ),
            reject_start(
                "a {\n\t.m() !important\n}",
                Some("a {\n\t.m() !important}"),
                "Unexpected whitespace before \"}\" of a multi-line block",
                (2, 17),
            ),
        ];
        Tester::new(
            "@stylistic/less/block-closing-brace-newline-before",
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
        let pass: &[&str] = &["a {\n\tcolor: pink // ; ;\n}"];
        let fail: &[crate::tester::FailCase<'_>] = &[reject_start(
            "a {\n\t.m() !important}",
            Some("a {\n\t.m() !important\n}"),
            "Expected newline before \"}\"",
            (2, 16),
        )];
        Tester::new(
            "@stylistic/less/block-closing-brace-newline-before",
            json!(["always"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-less")
        .with_fix(true)
        .test();
    }

    #[test]
    fn less_never_multi_line_2() {
        let pass: &[&str] = &[];
        let fail: &[crate::tester::FailCase<'_>] = &[unchanged(
            reject_start(
                "a {\n\tcolor: pink // ; .n()\n}",
                Some("a {\n\tcolor: pink // ; .n()\n}"),
                "Unexpected whitespace before \"}\" of a multi-line block",
                (2, 23),
            ),
            "a {\n\tcolor: pink // ; .n()\n}",
        )];
        Tester::new(
            "@stylistic/less/block-closing-brace-newline-before",
            json!(["never-multi-line"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-less")
        .with_fix(true)
        .test();
    }
}
