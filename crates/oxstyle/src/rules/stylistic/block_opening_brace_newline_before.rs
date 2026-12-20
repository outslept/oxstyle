//! Requires a newline or disallows whitespace before the opening brace of non-empty blocks
//! (`@stylistic/block-opening-brace-newline-before`).
//!
//! - Primary options: `"always"`, `"always-single-line"`, `"never-single-line"`,
//!   `"always-multi-line"` and `"never-multi-line"`.
//! - Reads the trailing whitespace run of the selector or at-rule prelude, stopping before
//!   whitespace owned by a CSS escape; rules report before at-rules.
//! - Fixes keep indentation after a new break and refuse to change an escaped character or
//!   land inside an SCSS/Less inline comment.

use serde_json::Value;

use super::block_opening_brace_space_before::{
    edit_keeps_escaped_character, head_ends_with_inline_comment, is_css_whitespace_byte,
    opening_brace_message, opening_run_start, report_before_brace_offset,
    strip_hex_terminator_on_break,
};
use super::common::{Expectation, file_line_break, point, report_charset_warning, span, tree};
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Requires a newline or disallows whitespace before the opening brace of blocks.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/block-opening-brace-newline-before/README.md>
    ///
    /// ### Options
    ///
    /// `"always"` requires a line break before every opening brace; the `-single-line` and
    /// `-multi-line` forms require it, or disallow whitespace, only for blocks of that shape.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for `"always"`:
    /// ```css
    /// a{ color: pink; }
    /// ```
    ///
    /// Examples of **correct** code for `"always"`:
    /// ```css
    /// a
    /// { color: pink; }
    /// ```
    ///
    /// Examples of **incorrect** code for `"never-single-line"`:
    /// ```css
    /// a { color: pink; }
    /// ```
    ///
    /// Examples of **correct** code for `"never-single-line"`:
    /// ```css
    /// a{ color: pink; }
    /// ```
    "@stylistic/block-opening-brace-newline-before", style, fix = fix;
    #[derive(Debug, Clone, Copy)]
    pub struct StylisticBlockOpeningBraceNewlineBefore {
        /// Primary option, including its single-line/multi-line qualifier.
        expectation: Expectation,
    }
}

impl CssRule for StylisticBlockOpeningBraceNewlineBefore {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let expectation = Expectation::parse(primary?.as_str()?)?;
        Some(Self { expectation })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        report_charset_warning(ctx, Self::NAME);
        let tree = tree(ctx);
        let source = tree.source;
        let line_break = file_line_break(source);
        // Rules report before at-rules, matching Stylelint's walk order.
        for is_at_rule in [false, true] {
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
                let open = open as usize;
                let close = close as usize;
                let node_start = node.start as usize;
                let head = source.get(node_start..open).unwrap_or("");
                if head.is_empty() {
                    continue;
                }
                let block = source.get(open..=close).unwrap_or("");
                if !self.expectation.asks_of(block) {
                    continue;
                }
                // Exclude whitespace owned by a CSS escape at the selector/prelude boundary.
                let run_start = opening_run_start(head);
                let run = &head[run_start..];
                let violation = if self.expectation.is_always() {
                    !newline_allowed(run)
                } else {
                    !run.is_empty()
                };
                if !violation {
                    continue;
                }
                let message = opening_brace_message("newline", "before", self.expectation);
                let offset = report_before_brace_offset(source, open);
                let boundary = node_start + run_start;
                let head_before = &head[..run_start];
                let written = if self.expectation.is_always() {
                    break_before_the_indentation(run, line_break)
                } else {
                    remove_trailing_whitespace(run)
                };
                // An at-rule fixed under `always-single-line` yields when a nested
                // single-line rule in its range still has no break before its brace; the
                // warning is reported without a fix in that case.
                let suppress_outer = node.is_at_rule()
                    && self.expectation == Expectation::AlwaysSingleLine
                    && super::block_opening_brace_space_before::rule_would_insert_newline_before(
                        source,
                        &tree,
                        node.start as usize,
                        node.end as usize,
                    );
                let fix = if !suppress_outer
                    && !head_ends_with_inline_comment(ctx, head)
                    && edit_keeps_escaped_character(source, boundary, open, &written)
                {
                    // A break written behind a hex escape takes over the whitespace
                    // terminator, so drop the old terminator from the kept head.
                    let kept_head = if self.expectation.is_always() {
                        strip_hex_terminator_on_break(head_before, &written)
                    } else {
                        head_before
                    };
                    let mut new_head = String::with_capacity(kept_head.len() + written.len());
                    new_head.push_str(kept_head);
                    new_head.push_str(&written);
                    Some(Fix::single(span(node_start, open), new_head))
                } else {
                    None
                };
                ctx.report_with_fix(Self::NAME, point(offset), message, fix);
            }
        }
    }
}

crate::impl_rule_runner!(StylisticBlockOpeningBraceNewlineBefore, run_once);

/// Whether `run` already contains a newline before its trailing indentation.
pub(super) fn newline_allowed(run: &str) -> bool {
    let trimmed = run.trim_end_matches([' ', '\t']);
    trimmed.ends_with('\n')
}

/// Inserts `line_break` into `run` before its trailing spaces/tabs so the indentation stays
/// in front of the opening brace.
pub(super) fn break_before_the_indentation(run: &str, line_break: &str) -> String {
    let bytes = run.as_bytes();
    let mut i = bytes.len();
    while i > 0 && matches!(bytes[i - 1], b' ' | b'\t') {
        i -= 1;
    }
    let mut written = String::with_capacity(run.len() + line_break.len());
    written.push_str(&run[..i]);
    written.push_str(line_break);
    written.push_str(&run[i..]);
    written
}

/// Removes trailing whitespace characters from `run`.
pub(super) fn remove_trailing_whitespace(run: &str) -> String {
    let bytes = run.as_bytes();
    let mut end = bytes.len();
    while end > 0 && crate::utils::is_whitespace(char::from(bytes[end - 1])) {
        end -= 1;
    }
    let _ = is_css_whitespace_byte;
    run[..end].to_owned()
}

// ---- Upstream testRule conformance tests ----

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::StylisticBlockOpeningBraceNewlineBefore;
    use crate::rules::stylistic::block_closing_brace_space_before::test_support::{
        reject_partial_warnings, test_with_extra_rules, unchanged,
    };
    use crate::tester::{Tester, reject_start, reject_warnings};

    const NAME: &str = StylisticBlockOpeningBraceNewlineBefore::NAME;

    #[test]
    fn css_always() {
        let pass: &[&str] = &[
            "@import url(x.css)",
            "a\n{ color: pink; }",
            "a\r\n{ color: pink; }",
            "a\n\n{ color: pink; }",
            "a\r\n\r\n{ color: pink; }",
            "a\n{color: pink; }",
            "@media print\n{ a\n{ color: pink; } }",
            "@media print\r\n{ a\r\n{ color: pink; } }",
            "@media print\n{a\n{color: pink; } }",
            "@media print\n\t{a\n\t\t{color: pink; } }",
            "@media print\n\t{a\n\t\t{color: pink;\n\t\t&:hover\n\t\t\t{\n\t\t\t\tcolor:black;} } }",
            "@media print\r\n\t{a\r\n\t\t{color: pink;\r\n\t\t&:hover\r\n\t\t\t{\r\n\t\t\t\tcolor:black;} } }",
            "a\n{ &:hover\n{ color: pink; }}",
            "a\n{ color: red; &:hover\n{ color: pink; }}",
            "a /* x */\n{ color: pink; }",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a\\ { b: c }",
                Some("a\\ \n{ b: c }"),
                "Expected newline before \"{\"",
                (1, 3),
            ),
            reject_start(
                "a\\0000311 { b: c }",
                Some("a\\0000311\n { b: c }"),
                "Expected newline before \"{\"",
                (1, 10),
            ),
            reject_start(
                "a { color: pink; }",
                Some("a\n { color: pink; }"),
                "Expected newline before \"{\"",
                (1, 2),
            ),
            reject_start(
                "a{ color: pink; }",
                Some("a\n{ color: pink; }"),
                "Expected newline before \"{\"",
                (1, 1),
            ),
            reject_start(
                "a  { color: pink; }",
                Some("a\n  { color: pink; }"),
                "Expected newline before \"{\"",
                (1, 3),
            ),
            reject_start(
                "a\t{ color: pink; }",
                Some("a\n\t{ color: pink; }"),
                "Expected newline before \"{\"",
                (1, 2),
            ),
            reject_start(
                "@media print { a\n{ color: pink; } }",
                Some("@media print\n { a\n{ color: pink; } }"),
                "Expected newline before \"{\"",
                (1, 13),
            ),
            reject_start(
                "@media print { a\r\n{ color: pink; } }",
                Some("@media print\r\n { a\r\n{ color: pink; } }"),
                "Expected newline before \"{\"",
                (1, 13),
            ),
            reject_start(
                "@media print\n{ a { color: pink; } }",
                Some("@media print\n{ a\n { color: pink; } }"),
                "Expected newline before \"{\"",
                (2, 4),
            ),
            reject_start(
                "@media print{ a\n{ color: pink; } }",
                Some("@media print\n{ a\n{ color: pink; } }"),
                "Expected newline before \"{\"",
                (1, 12),
            ),
            reject_start(
                "@media print{ a\r\n{ color: pink; } }",
                Some("@media print\r\n{ a\r\n{ color: pink; } }"),
                "Expected newline before \"{\"",
                (1, 12),
            ),
            reject_start(
                "@media print\n{ a{ color: pink; } }",
                Some("@media print\n{ a\n{ color: pink; } }"),
                "Expected newline before \"{\"",
                (2, 3),
            ),
            reject_start(
                "a\n/* foo */{ color: pink; }",
                Some("a\n/* foo */\n{ color: pink; }"),
                "Expected newline before \"{\"",
                (2, 9),
            ),
            reject_start(
                "a\r\n/* foo */{ color: pink; }",
                Some("a\r\n/* foo */\r\n{ color: pink; }"),
                "Expected newline before \"{\"",
                (2, 9),
            ),
            reject_partial_warnings(
                "@media print /* foo */ { a /* foo */ { color: pink; } }",
                Some("@media print /* foo */\n { a /* foo */\n { color: pink; } }"),
                vec![
                    ("Expected newline before \"{\"", (1, 37)),
                    ("Expected newline before \"{\"", (1, 23)),
                ],
            ),
        ];
        Tester::new(NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn css_always_single_line() {
        let pass: &[&str] = &[
            "a\n{ color: pink; }",
            "a\n{color: pink; }",
            "@media print\n{ a\n{ color: pink; } }",
            "@media print\r\n{ a\r\n{ color: pink; } }",
            "@media print\n{a\n{color: pink; } }",
            "a{ color: pink;\nbackground:orange; }",
            "@media print { a{ color: pink;\nbackground:orange; } }",
            "@media print{ a { color: pink;\nbackground:orange; } }",
            "@media print{\na\n{ color: pink; } }",
            "@media print{\r\na\r\n{ color: pink; } }",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a { color: pink; }",
                Some("a\n { color: pink; }"),
                "Expected newline before \"{\" of a single-line block",
                (1, 2),
            ),
            reject_start(
                "a{ color: pink; }",
                Some("a\n{ color: pink; }"),
                "Expected newline before \"{\" of a single-line block",
                (1, 1),
            ),
            reject_start(
                "a  { color: pink; }",
                Some("a\n  { color: pink; }"),
                "Expected newline before \"{\" of a single-line block",
                (1, 3),
            ),
            reject_start(
                "a\t{ color: pink; }",
                Some("a\n\t{ color: pink; }"),
                "Expected newline before \"{\" of a single-line block",
                (1, 2),
            ),
            reject_start(
                "@media print\n{ a { color: pink; } }",
                Some("@media print\n{ a\n { color: pink; } }"),
                "Expected newline before \"{\" of a single-line block",
                (2, 4),
            ),
            reject_start(
                "@media print\n{ a{ color: pink; } }",
                Some("@media print\n{ a\n{ color: pink; } }"),
                "Expected newline before \"{\" of a single-line block",
                (2, 3),
            ),
            reject_start(
                "@media print\r\n{ a{ color: pink; } }",
                Some("@media print\r\n{ a\r\n{ color: pink; } }"),
                "Expected newline before \"{\" of a single-line block",
                (2, 3),
            ),
        ];
        Tester::new(NAME, json!(["always-single-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn css_never_single_line() {
        let pass: &[&str] = &[
            "a\\31 { b: c }",
            "a\\ { b: c }",
            "a{ color: pink; }",
            "a{color: pink; }",
            "@media print{ a{ color: pink; } }",
            "@media print{a{color: pink; } }",
            "a\n{ color: pink;\nbackground:orange; }",
            "a\r\n{ color: pink;\r\nbackground:orange; }",
            "@media print { a\n{ color: pink;\nbackground:orange; } }",
            "@media print{ a\n{ color: pink;\nbackground:orange; } }",
            "@media print{\na{ color: pink; } }",
            "@media print{\r\na{ color: pink; } }",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            unchanged(
                reject_start(
                    "a\\\n{ b: c }",
                    Some("a\\\n{ b: c }"),
                    "Unexpected whitespace before \"{\" of a single-line block",
                    (1, 3),
                ),
                "a\\\n{ b: c }",
            ),
            reject_start(
                "a\\  { b: c }",
                Some("a\\ { b: c }"),
                "Unexpected whitespace before \"{\" of a single-line block",
                (1, 4),
            ),
            reject_start(
                "a\\0000311 { b: c }",
                Some("a\\0000311{ b: c }"),
                "Unexpected whitespace before \"{\" of a single-line block",
                (1, 10),
            ),
            reject_start(
                "a\n{ color: pink; }",
                Some("a{ color: pink; }"),
                "Unexpected whitespace before \"{\" of a single-line block",
                (1, 2),
            ),
            reject_start(
                "a\r\n{ color: pink; }",
                Some("a{ color: pink; }"),
                "Unexpected whitespace before \"{\" of a single-line block",
                (1, 2),
            ),
            reject_start(
                "a { color: pink; }",
                Some("a{ color: pink; }"),
                "Unexpected whitespace before \"{\" of a single-line block",
                (1, 2),
            ),
            reject_start(
                "a  { color: pink; }",
                Some("a{ color: pink; }"),
                "Unexpected whitespace before \"{\" of a single-line block",
                (1, 3),
            ),
            reject_start(
                "a\t{ color: pink; }",
                Some("a{ color: pink; }"),
                "Unexpected whitespace before \"{\" of a single-line block",
                (1, 2),
            ),
            reject_start(
                "@media print\n{ a\n{ color: pink; } }",
                Some("@media print{ a{ color: pink; } }"),
                "Unexpected whitespace before \"{\" of a single-line block",
                (2, 4),
            ),
            reject_start(
                "@media print\r\n{ a\r\n{ color: pink; } }",
                Some("@media print{ a{ color: pink; } }"),
                "Unexpected whitespace before \"{\" of a single-line block",
                (2, 4),
            ),
            reject_start(
                "@media print { a\n{ color: pink; } }",
                Some("@media print{ a{ color: pink; } }"),
                "Unexpected whitespace before \"{\" of a single-line block",
                (1, 17),
            ),
            reject_start(
                "@media print/*comment*/ { a/*comment*/\n{ color: pink; } }",
                Some("@media print/*comment*/{ a/*comment*/{ color: pink; } }"),
                "Unexpected whitespace before \"{\" of a single-line block",
                (1, 39),
            ),
            reject_start(
                "@media print /*comment*/ { a /*comment*/\n{ color: pink; } }",
                Some("@media print /*comment*/{ a /*comment*/{ color: pink; } }"),
                "Unexpected whitespace before \"{\" of a single-line block",
                (1, 41),
            ),
        ];
        Tester::new(NAME, json!(["never-single-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn css_always_multi_line() {
        let pass: &[&str] = &[
            "a\n{ color: pink;\nbackground: orange; }",
            "a\r\n{ color: pink;\nbackground: orange; }",
            "@media print\n{\na\n{ color: pink;\nbackground: orange } }",
            "a { color: pink; }",
            "@media print { a { color: pink; } }",
            "a{ color: pink; }",
            "a  { color: pink; }",
            "a\t{ color: pink; }",
            "a /* foo */\n  {\n    color: pink;\n  }",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a{ color: pink;\nbackground: orange; }",
                Some("a\n{ color: pink;\nbackground: orange; }"),
                "Expected newline before \"{\" of a multi-line block",
                (1, 1),
            ),
            reject_start(
                "a  { color: pink;\nbackground: orange; }",
                Some("a\n  { color: pink;\nbackground: orange; }"),
                "Expected newline before \"{\" of a multi-line block",
                (1, 3),
            ),
            reject_start(
                "a\t{ color: pink;\nbackground: orange; }",
                Some("a\n\t{ color: pink;\nbackground: orange; }"),
                "Expected newline before \"{\" of a multi-line block",
                (1, 2),
            ),
            reject_start(
                "a { color: pink;\nbackground: orange; }",
                Some("a\n { color: pink;\nbackground: orange; }"),
                "Expected newline before \"{\" of a multi-line block",
                (1, 2),
            ),
            reject_start(
                "a { color: pink;\r\nbackground: orange; }",
                Some("a\r\n { color: pink;\r\nbackground: orange; }"),
                "Expected newline before \"{\" of a multi-line block",
                (1, 2),
            ),
            reject_start(
                "@media print\n{\na { color: pink;\nbackground: orange; } }",
                Some("@media print\n{\na\n { color: pink;\nbackground: orange; } }"),
                "Expected newline before \"{\" of a multi-line block",
                (3, 2),
            ),
            reject_start(
                "@media print { a\n{ color: pink;\nbackground: orange; } }",
                Some("@media print\n { a\n{ color: pink;\nbackground: orange; } }"),
                "Expected newline before \"{\" of a multi-line block",
                (1, 13),
            ),
            reject_start(
                "@media print { a\r\n{ color: pink;\r\nbackground: orange; } }",
                Some("@media print\r\n { a\r\n{ color: pink;\r\nbackground: orange; } }"),
                "Expected newline before \"{\" of a multi-line block",
                (1, 13),
            ),
        ];
        Tester::new(NAME, json!(["always-multi-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn css_never_multi_line() {
        let pass: &[&str] = &[
            "a{ color: pink;\nbackground: orange; }",
            "a{ color: pink;\r\nbackground: orange; }",
            "@media print{\na{ color: pink;\nbackground: orange } }",
            "a { color: pink; }",
            "@media print { a { color: pink; } }",
            "a{ color: pink; }",
            "a  { color: pink; }",
            "a\t{ color: pink; }",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a { color: pink;\nbackground: orange; }",
                Some("a{ color: pink;\nbackground: orange; }"),
                "Unexpected whitespace before \"{\" of a multi-line block",
                (1, 2),
            ),
            reject_start(
                "a { color: pink;\r\nbackground: orange; }",
                Some("a{ color: pink;\r\nbackground: orange; }"),
                "Unexpected whitespace before \"{\" of a multi-line block",
                (1, 2),
            ),
            reject_start(
                "a  { color: pink;\nbackground: orange; }",
                Some("a{ color: pink;\nbackground: orange; }"),
                "Unexpected whitespace before \"{\" of a multi-line block",
                (1, 3),
            ),
            reject_start(
                "a\t{ color: pink;\nbackground: orange; }",
                Some("a{ color: pink;\nbackground: orange; }"),
                "Unexpected whitespace before \"{\" of a multi-line block",
                (1, 2),
            ),
            reject_start(
                "a\n{ color: pink;\nbackground: orange; }",
                Some("a{ color: pink;\nbackground: orange; }"),
                "Unexpected whitespace before \"{\" of a multi-line block",
                (1, 2),
            ),
            reject_start(
                "@media print\n{\na{ color: pink;\nbackground: orange; } }",
                Some("@media print{\na{ color: pink;\nbackground: orange; } }"),
                "Unexpected whitespace before \"{\" of a multi-line block",
                (1, 13),
            ),
            reject_start(
                "@media print{ a\n{ color: pink;\nbackground: orange; } }",
                Some("@media print{ a{ color: pink;\nbackground: orange; } }"),
                "Unexpected whitespace before \"{\" of a multi-line block",
                (1, 16),
            ),
            reject_start(
                "@media print{ a\r\n{ color: pink;\r\nbackground: orange; } }",
                Some("@media print{ a{ color: pink;\r\nbackground: orange; } }"),
                "Unexpected whitespace before \"{\" of a multi-line block",
                (1, 16),
            ),
            reject_start(
                ".some-class /* v3+ */\n{\n\tcolor: green;\n\tbackground: orange;\n}",
                Some(".some-class /* v3+ */{\n\tcolor: green;\n\tbackground: orange;\n}"),
                "Unexpected whitespace before \"{\" of a multi-line block",
                (1, 22),
            ),
            reject_start(
                ".some-class /* keep // me */\n{\n\tcolor: green;\n\tbackground: orange;\n}",
                Some(".some-class /* keep // me */{\n\tcolor: green;\n\tbackground: orange;\n}"),
                "Unexpected whitespace before \"{\" of a multi-line block",
                (1, 29),
            ),
        ];
        Tester::new(NAME, json!(["never-multi-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn css_always_single_line_extra_block_closing_brace_space_before() {
        let pass: &[&str] = &[];
        let fail: &[crate::tester::FailCase<'_>] = &[reject_warnings(
            "@media(min-width:100px){a{b:c}}",
            Some("@media(min-width:100px){a\n{b:c }}"),
            vec![
                (
                    "Expected newline before \"{\" of a single-line block (@stylistic/block-opening-brace-newline-before)",
                    (1, 25, 1, 26),
                ),
                (
                    "Expected newline before \"{\" of a single-line block (@stylistic/block-opening-brace-newline-before)",
                    (1, 23, 1, 24),
                ),
                (
                    "Expected single space before \"}\" of a single-line block (@stylistic/block-closing-brace-space-before)",
                    (1, 30, 1, 31),
                ),
                (
                    "Expected single space before \"}\" of a single-line block (@stylistic/block-closing-brace-space-before)",
                    (1, 29, 1, 30),
                ),
            ],
        )];
        let rules = json!({
            "@stylistic/block-opening-brace-newline-before": ["always-single-line"],
            "@stylistic/block-closing-brace-space-before": "always-single-line"
        });
        test_with_extra_rules(rules, None, pass, fail);
    }

    #[test]
    fn css_always_single_line_extra_block_opening_brace_space_after() {
        let pass: &[&str] = &[];
        let fail: &[crate::tester::FailCase<'_>] = &[reject_warnings(
            "@media(min-width:100px){a{b:c}}",
            Some("@media(min-width:100px){a\n{ b:c}}"),
            vec![
                (
                    "Expected newline before \"{\" of a single-line block (@stylistic/block-opening-brace-newline-before)",
                    (1, 25, 1, 26),
                ),
                (
                    "Expected newline before \"{\" of a single-line block (@stylistic/block-opening-brace-newline-before)",
                    (1, 23, 1, 24),
                ),
                (
                    "Expected single space after \"{\" of a single-line block (@stylistic/block-opening-brace-space-after)",
                    (1, 27, 1, 28),
                ),
                (
                    "Expected single space after \"{\" of a single-line block (@stylistic/block-opening-brace-space-after)",
                    (1, 25, 1, 26),
                ),
            ],
        )];
        let rules = json!({
            "@stylistic/block-opening-brace-newline-before": ["always-single-line"],
            "@stylistic/block-opening-brace-space-after": "always-single-line"
        });
        test_with_extra_rules(rules, None, pass, fail);
    }

    #[test]
    fn scss_never_multi_line() {
        let pass: &[&str] = &[];
        let fail: &[crate::tester::FailCase<'_>] = &[
            unchanged(
                reject_start(
                    ".some-class // v3+\n{\n\tcolor: green;\n\tbackground: orange;\n}",
                    Some(".some-class // v3+\n{\n\tcolor: green;\n\tbackground: orange;\n}"),
                    "Unexpected whitespace before \"{\" of a multi-line block",
                    (1, 19),
                ),
                ".some-class // v3+\n{\n\tcolor: green;\n\tbackground: orange;\n}",
            ),
            unchanged(
                reject_start(
                    ".some-class // v3+\r\n{ color: pink;\r\nbackground: orange; }",
                    Some(".some-class // v3+\r\n{ color: pink;\r\nbackground: orange; }"),
                    "Unexpected whitespace before \"{\" of a multi-line block",
                    (1, 19),
                ),
                ".some-class // v3+\r\n{ color: pink;\r\nbackground: orange; }",
            ),
            unchanged(
                reject_start(
                    "a// c\n{\ncolor: pink;\n}",
                    Some("a// c\n{\ncolor: pink;\n}"),
                    "Unexpected whitespace before \"{\" of a multi-line block",
                    (1, 6),
                ),
                "a// c\n{\ncolor: pink;\n}",
            ),
        ];
        Tester::new(
            "@stylistic/scss/block-opening-brace-newline-before",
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
        let pass: &[&str] = &[];
        let fail: &[crate::tester::FailCase<'_>] = &[unchanged(
            reject_start(
                ".some-class // v3+\n{ color: green; }",
                Some(".some-class // v3+\n{ color: green; }"),
                "Unexpected whitespace before \"{\" of a single-line block",
                (1, 19),
            ),
            ".some-class // v3+\n{ color: green; }",
        )];
        Tester::new(
            "@stylistic/scss/block-opening-brace-newline-before",
            json!(["never-single-line"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }

    #[test]
    fn scss_always_single_line() {
        let pass: &[&str] = &[];
        let fail: &[crate::tester::FailCase<'_>] = &[reject_partial_warnings(
            "@media (min-width: 100px // c\n\t) { a { color: red; } }",
            Some("@media (min-width: 100px // c\n\t) { a\n { color: red; } }"),
            vec![
                (
                    "Expected newline before \"{\" of a single-line block",
                    (2, 7),
                ),
                (
                    "Expected newline before \"{\" of a single-line block",
                    (2, 3),
                ),
            ],
        )];
        Tester::new(
            "@stylistic/scss/block-opening-brace-newline-before",
            json!(["always-single-line"]),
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
                    "a // c\n{\ncolor: pink;\n}",
                    Some("a // c\n{\ncolor: pink;\n}"),
                    "Unexpected whitespace before \"{\" of a multi-line block",
                    (1, 7),
                ),
                "a // c\n{\ncolor: pink;\n}",
            ),
            unchanged(
                reject_start(
                    "@media screen // c\n{\ncolor: pink;\n}",
                    Some("@media screen // c\n{\ncolor: pink;\n}"),
                    "Unexpected whitespace before \"{\" of a multi-line block",
                    (1, 19),
                ),
                "@media screen // c\n{\ncolor: pink;\n}",
            ),
        ];
        Tester::new(
            "@stylistic/less/block-opening-brace-newline-before",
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
        let pass: &[&str] = &["a\n{\n\tcolor: pink // ; .b { c: d }\n}"];
        let fail: &[crate::tester::FailCase<'_>] = &[];
        Tester::new(
            "@stylistic/less/block-opening-brace-newline-before",
            json!(["always"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-less")
        .with_fix(true)
        .test();
    }
}
