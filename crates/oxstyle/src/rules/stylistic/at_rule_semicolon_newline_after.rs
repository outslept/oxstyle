//! Requires a newline after at-rule semicolons (`@stylistic/at-rule-semicolon-newline-after`).
//!
//! # Checked Constructs
//!
//! 1. Blockless at-rules, including `@charset` (whose warning still carries the
//!    plugin's charset hint); preprocessor-only bodiless nodes are skipped as in
//!    `at-rule-name-space-after`.
//! 2. The next sibling judged is the first comment that ends no line or, when
//!    end-of-line comments share the semicolon's line, the first non-comment node.
//! 3. A leading run may hold stray semicolons and whitespace. A `\r\n` or `\n`
//!    must open the run; an existing break is kept, otherwise the file's line break
//!    is prepended to the run and the write lands in front of the judged node.

use oxc_css_parser::Syntax;
use serde_json::Value;

use super::{
    at_rule_name_space_after::skip_at_rule,
    common::{
        Expectation, is_charset_at_rule, line_break, point, report_charset_warning, span, tree,
    },
};
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Requires a newline after the semicolon of at-rules.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/at-rule-semicolon-newline-after/README.md>
    ///
    /// ### What it does
    ///
    /// Requires a line break after the semicolon of every blockless at-rule. The
    /// break may follow an end-of-line comment.
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to keep at-rules from sharing a line with the next statement.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// @import "x.css"; a {}
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// @import "x.css";
    /// a {}
    /// ```
    "@stylistic/at-rule-semicolon-newline-after", style, fix = fix;
    #[derive(Debug, Clone, Copy)]
    pub struct StylisticAtRuleSemicolonNewlineAfter {
        /// Only `always` is accepted; kept for parity with the checker shape.
        _always: Expectation,
    }
}

impl CssRule for StylisticAtRuleSemicolonNewlineAfter {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let expectation = match primary?.as_str()? {
            "always" => Expectation::Always,
            _ => return None,
        };
        Some(Self {
            _always: expectation,
        })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        report_charset_warning(ctx, Self::NAME);
        let tree = tree(ctx);
        let source = tree.source;
        let line_break = line_break(ctx, source);
        let mut reports = Vec::new();
        for id in 1..tree.nodes.len() {
            let node = &tree.nodes[id];
            let Some(at_rule) = node.at_rule() else {
                continue;
            };
            if at_rule.has_block {
                continue;
            }
            // `@charset` is passed over by standard-at-rule guards but its semicolon
            // is still the file's, so the break behind it is this rule's business.
            if !is_charset_at_rule(at_rule.name) && skip_at_rule(ctx.syntax, &at_rule) {
                continue;
            }
            if !node.has_semicolon {
                continue;
            }
            let semi = node.range.end.saturating_sub(1) as usize;
            if source.as_bytes().get(semi) != Some(&b';') {
                continue;
            }
            let parent_id = tree.parent(id).unwrap_or(0);
            let container_end = tree.nodes[parent_id].inner_end as usize;
            let Some((node_start, run_start, run)) =
                find_node_behind_end_of_line_comments(source, ctx.syntax, semi + 1, container_end)
            else {
                // No next sibling, or only same-line comments through the container end.
                continue;
            };

            if starts_newline(run, source, node_start) {
                continue;
            }

            let message = "Expected newline after \";\"";
            // Stylelint's report index is one past `nodeString(atRule)`'s length,
            // which lands on the character right behind the semicolon.
            let report_span = point(semi + 1);
            let replacement = write_run(run, line_break);
            let fix = Some(Fix::single(span(run_start, node_start), replacement));
            reports.push((report_span, message.to_string(), fix));
        }
        for (report_span, message, fix) in reports {
            ctx.report_with_fix(Self::NAME, report_span, message, fix);
        }
    }
}

crate::impl_rule_runner!(StylisticAtRuleSemicolonNewlineAfter, run_once);

/// Finds the node whose leading run the rule judges, returning its start, the
/// start of the run, and the run text.
///
/// Comments sharing the semicolon's line are stepped over; the first comment on
/// another line, or the next non-comment node, is judged. Stray semicolons are
/// part of the run and stay in place.
fn find_node_behind_end_of_line_comments(
    source: &str,
    syntax: Syntax,
    pos: usize,
    container_end: usize,
) -> Option<(usize, usize, &str)> {
    let bytes = source.as_bytes();
    let limit = container_end.min(bytes.len());
    let mut run_start = pos;
    let mut i = pos.min(limit);
    loop {
        while i < limit && (is_space_byte(bytes[i]) || bytes[i] == b';') {
            i += 1;
        }
        if i >= limit {
            return None;
        }
        if let Some((end, _inline)) = comment_at(source, i, syntax) {
            let run = &source[run_start..i];
            let end_of_line_comment = is_end_of_line_comment_run(run);
            if end_of_line_comment {
                run_start = end;
                i = end;
                continue;
            }
            return Some((i, run_start, run));
        }
        // Anything else opens the next node; only its first character matters.
        return Some((i, run_start, &source[run_start..i]));
    }
}

fn is_space_byte(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0c)
}

/// `postcss`'s `WHITESPACE_WITHOUT_BREAK_ONLY`, weakened no further: a stray
/// semicolon is not whitespace, so it keeps a comment as the judged node.
fn is_end_of_line_comment_run(run: &str) -> bool {
    !run.contains('\n')
        && !run.contains(';')
        && run
            .bytes()
            .all(|b| matches!(b, b' ' | b'\t' | b'\r' | 0x0c))
}

/// Returns the end offset of a block comment, or of an inline comment under a
/// syntax that reads `//` comments, opening at `pos`.
fn comment_at(source: &str, pos: usize, syntax: Syntax) -> Option<(usize, bool)> {
    let rest = source.get(pos..)?;
    if let Some(after_open) = rest.strip_prefix("/*") {
        let end = after_open
            .find("*/")
            .map_or(source.len(), |offset| pos + 4 + offset);
        return Some((end, false));
    }
    if syntax != Syntax::Css
        && let Some(after_open) = rest.strip_prefix("//")
    {
        let rel = after_open
            .find(|c: char| c == '\n' || c == '\r' || (c == '\x0c' && syntax == Syntax::Scss))
            .map_or(after_open.len(), |offset| 2 + offset);
        return Some((pos + rel, true));
    }
    None
}

/// The checker's `afterOneOnly` accepts any first character after the
/// semicolon's whitespace run, but only a line feed or Windows pair is valid.
fn starts_newline(run: &str, source: &str, node_start: usize) -> bool {
    let mut bytes = run.bytes().chain(
        source
            .as_bytes()
            .get(node_start..)
            .unwrap_or(&[])
            .iter()
            .copied(),
    );
    match bytes.next() {
        Some(b'\n') => true,
        Some(b'\r') => bytes.next() == Some(b'\n'),
        _ => false,
    }
}

/// Trims to an existing break past non-break whitespace, or prepends the file's
/// break to the run. A stray semicolon opening the run is not leading
/// whitespace; it stays and gets the break written in front of it.
fn write_run(run: &str, line_break: &str) -> String {
    let bytes = run.as_bytes();
    let mut i = 0usize;
    loop {
        if i >= bytes.len() {
            break;
        }
        match bytes[i] {
            b' ' | b'\t' | 0x0c => i += 1,
            b'\r' if bytes.get(i + 1) != Some(&b'\n') => i += 1,
            _ => break,
        }
    }
    let opens_with_break = if i < bytes.len() && bytes[i] == b'\r' {
        bytes.get(i + 1) == Some(&b'\n')
    } else {
        i < bytes.len() && bytes[i] == b'\n'
    };
    if opens_with_break {
        run[i..].to_owned()
    } else {
        format!("{line_break}{run}")
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::StylisticAtRuleSemicolonNewlineAfter;
    use crate::rules::CssRule;
    use crate::tester::{ExpectedWarning, FailCase, Tester, reject_start};

    const NAME: &str = StylisticAtRuleSemicolonNewlineAfter::NAME;

    fn reject_start_warnings<'a, M: Into<String>>(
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

    fn charset_message() -> String {
        crate::rules::stylistic::common::CHARSET_RULE_MESSAGE.to_owned()
    }

    fn expected_after() -> String {
        "Expected newline after \";\"".to_owned()
    }

    #[test]
    fn from_configuration_accepts_valid_options_and_rejects_invalid_ones() {
        assert!(
            StylisticAtRuleSemicolonNewlineAfter::from_configuration(Some(&json!("always")), None)
                .is_some()
        );
        assert!(
            StylisticAtRuleSemicolonNewlineAfter::from_configuration(Some(&json!("unknown")), None)
                .is_none()
        );
        assert!(StylisticAtRuleSemicolonNewlineAfter::from_configuration(None, None).is_none());
    }

    #[test]
    fn stylelint_always() {
        let pass = &[
            "@foo;\na {}",
            "@import 'x.css';\na {}",
            "@iMpOrT 'x.css';\na {}",
            "@IMPORT 'x.css';\na {}",
            "@layer base;\na {}",
            "@layer base;\n@import 'x.css'",
            "@layer base;\n@import 'x.css'\na {}",
            "@namespace url(XML-namespace-URL);\na {}",
            "@import 'x.css'); /* comment */\n",
            "@import 'x.css');/* comment */\n",
            "@import 'x.css');   /* comment */\n",
            "@import 'x.css');\t/* comment */\n",
            "@import 'x.css'); \t/* comment */\n",
            "@layer base;\n@media {}",
            "@import 'x.css';\r\n",
            "@import 'x.css'; /* comment */\r\n",
            "@import 'x.css';\n/* comment */;\na {}",
            "@import 'x.css';\r\n/* comment */;\r\na {}",
            "@import 'x.css';\n/* comment */ a {}",
            "@import 'x.css'; /* one */\n/* two */ a {}",
            "@import 'x.css';\n;\n/* comment */\na {}",
            "@import 'x.css';",
            "a{\n@extend .b;\n@extend .c\n}",
            "@font-face {}; a {}",
        ];
        let fail = &[
            reject_start(
                "@import \"x\"; \t\na {}",
                Some("@import \"x\";\na {}"),
                expected_after(),
                (1, 13),
            ),
            reject_start(
                "span { @layer(l); color: red; }",
                Some("span { @layer(l);\n color: red; }"),
                expected_after(),
                (1, 18),
            ),
            reject_start(
                "@mixin foo; a {}",
                Some("@mixin foo;\n a {}"),
                expected_after(),
                (1, 12),
            ),
            reject_start(
                "@mIxIn foo; a {}",
                Some("@mIxIn foo;\n a {}"),
                expected_after(),
                (1, 12),
            ),
            reject_start(
                "@MIXIN foo; a {}",
                Some("@MIXIN foo;\n a {}"),
                expected_after(),
                (1, 12),
            ),
            reject_start(
                "@import 'x.css'; /* comment */ a {}",
                Some("@import 'x.css'; /* comment */\n a {}"),
                expected_after(),
                (1, 17),
            ),
            reject_start(
                "@import 'x.css';;\n/* comment */\na {}",
                Some("@import 'x.css';\n;\n/* comment */\na {}"),
                expected_after(),
                (1, 17),
            ),
            reject_start(
                "@import 'x.css';;\r\n/* comment */\r\na {}",
                Some("@import 'x.css';\r\n;\r\n/* comment */\r\na {}"),
                expected_after(),
                (1, 17),
            ),
            reject_start(
                "@import 'x.css';;\n/* comment */ a {}",
                Some("@import 'x.css';\n;\n/* comment */ a {}"),
                expected_after(),
                (1, 17),
            ),
            reject_start(
                "@import 'x.css'; \n/* comment */\na {}",
                Some("@import 'x.css';\n/* comment */\na {}"),
                expected_after(),
                (1, 17),
            ),
            reject_start(
                "@import 'x.css';;/* comment */\na {}",
                Some("@import 'x.css';\n;/* comment */\na {}"),
                expected_after(),
                (1, 17),
            ),
            reject_start(
                "@import 'x.css'; /* one */;\n/* two */ a {}",
                Some("@import 'x.css'; /* one */\n;\n/* two */ a {}"),
                expected_after(),
                (1, 17),
            ),
            reject_start(
                "@import 'x.css';;\n/* comment */",
                Some("@import 'x.css';\n;\n/* comment */"),
                expected_after(),
                (1, 17),
            ),
            reject_start(
                "@import url(\"x.css\"); @layer base;",
                Some("@import url(\"x.css\");\n @layer base;"),
                expected_after(),
                (1, 22),
            ),
            reject_start(
                "@layer base; a {};",
                Some("@layer base;\n a {};"),
                expected_after(),
                (1, 13),
            ),
            reject_start_warnings(
                "@charset \"UTF-8\"; a {}",
                Some("@charset \"UTF-8\";\n a {}"),
                vec![(charset_message(), (1, 1)), (expected_after(), (1, 18))],
            ),
            reject_start(
                "a{\n@extend .b; @extend .c\n}",
                Some("a{\n@extend .b;\n @extend .c\n}"),
                expected_after(),
                (2, 12),
            ),
            reject_start(
                "a{\r\n@extend .b; @extend .c\r\n}",
                Some("a{\r\n@extend .b;\r\n @extend .c\r\n}"),
                expected_after(),
                (2, 12),
            ),
        ];
        Tester::new(NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_always_scss() {
        let pass: &[&str] = &[];
        let fail = &[reject_start(
            "@import \"a\" // c\n\t\"b\" ;@import \"c\";",
            Some("@import \"a\" // c\n\t\"b\" ;\n@import \"c\";"),
            expected_after(),
            (2, 7),
        )];
        Tester::new(
            "@stylistic/scss/at-rule-semicolon-newline-after",
            json!(["always"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }

    #[test]
    fn stylelint_always_less() {
        let pass = &[
            ".someMixin() { margin: 0; }\nspan { .someMixin(); }",
            "@myVariable: #f7f8f9;\nspan { background-color: @myVariable; }",
            "@dr: { color: red; }; span { @dr(); color: red; }",
        ];
        let fail: Vec<FailCase> = Vec::new();
        Tester::new(
            "@stylistic/less/at-rule-semicolon-newline-after",
            json!(["always"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-less")
        .test();
    }
}
