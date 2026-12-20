//! Requires a single space or disallows whitespace before the closing brace of non-empty
//! blocks (`@stylistic/block-closing-brace-space-before`).
//!
//! - Primary options: `"always"`, `"never"`, `"always-single-line"`, `"never-single-line"`,
//!   `"always-multi-line"` and `"never-multi-line"`.
//! - Whitespace owned by a CSS escape stays with the preceding token; when the wanted space
//!   would leave a hex escape open, a terminating space is inserted first.
//! - Fixes replace only the tail before `}` and are refused when they would change an
//!   escaped character or land inside an SCSS/Less inline comment.

use serde_json::Value;

use super::block_opening_brace_space_before::{
    edit_keeps_escaped_character, head_ends_with_inline_comment, hex_escape_digits_before,
    is_css_whitespace_byte, trailing_hex_escape_open,
};
use super::common::{Expectation, Tree, point, report_charset_warning, span, tree};
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule, utils::is_js_whitespace};

crate::define_oxstyle_rule! {
    /// Requires a single space or disallows whitespace before the closing brace of blocks.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/block-closing-brace-space-before/README.md>
    ///
    /// ### Options
    ///
    /// `"always"` requires one space before every closing brace; `"never"` disallows
    /// whitespace there. The `-single-line` and `-multi-line` forms apply only to blocks of
    /// that shape.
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
    /// a { color: pink; }
    /// ```
    ///
    /// Examples of **incorrect** code for `"never"`:
    /// ```css
    /// a { color: pink; }
    /// ```
    ///
    /// Examples of **correct** code for `"never"`:
    /// ```css
    /// a { color: pink;}
    /// ```
    "@stylistic/block-closing-brace-space-before", style, fix = fix;
    #[derive(Debug, Clone, Copy)]
    pub struct StylisticBlockClosingBraceSpaceBefore {
        /// Primary option, including its single-line/multi-line qualifier.
        expectation: Expectation,
    }
}

impl CssRule for StylisticBlockClosingBraceSpaceBefore {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let expectation = Expectation::parse(primary?.as_str()?)?;
        Some(Self { expectation })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        report_charset_warning(ctx, Self::NAME);
        let tree = tree(ctx);
        let source = tree.source;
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
            if !self.expectation.asks_of(block) {
                continue;
            }
            let (tail_start, tail) = block_tail(&tree, node, close);
            // Separate leading whitespace owned by a CSS escape from the run the rule
            // rewrites before `}`.
            let escaped_len = closing_escaped_len(source, tail_start, close);
            let escaped_head = &tail[..escaped_len];
            let run = &tail[escaped_len..];
            let always = self.expectation.is_always();
            let run_chars: Vec<char> = run.chars().collect();
            let c1 = run_chars.last().copied();
            let c2 = if run_chars.len() >= 2 {
                Some(run_chars[run_chars.len() - 2])
            } else {
                None
            };
            // `always` wants exactly one space before `}`; `never` rejects any trailing CSS
            // whitespace.
            let violation = if always {
                !(c1 == Some(' ') && !c2.is_some_and(is_css_whitespace_char))
            } else {
                c1.is_some_and(is_css_whitespace_char)
            };
            if !violation {
                continue;
            }
            let message = closing_brace_message("space", self.expectation);
            let offset = closing_report_offset(source, close);
            // Keep any non-whitespace prefix and replace only the trailing whitespace run.
            let before_ws = strip_trailing_js_whitespace(run);
            let mut written = String::new();
            written.push_str(before_ws);
            if always {
                written.push(' ');
            }
            let run_start = tail_start + escaped_len;
            // A space or tab directly after a hex escape terminates it; prepend one more so
            // the wanted single space remains after the terminator.
            if written
                .chars()
                .next()
                .is_some_and(|c| c == ' ' || c == '\t')
                && trailing_hex_escape_open(source, run_start)
            {
                written.insert(0, ' ');
            }
            // Refuse writes that would land inside an SCSS/Less inline comment or change the
            // character escaped by a trailing backslash.
            let fixable = fixes_into_inline_comment(
                ctx,
                &tree,
                node,
                source,
                tail_start,
                escaped_len,
                run,
                true,
                always,
            ) && edit_keeps_escaped_character(source, run_start, close, &written);
            let fix = if fixable {
                let mut new_tail = String::with_capacity(escaped_head.len() + written.len());
                new_tail.push_str(escaped_head);
                new_tail.push_str(&written);
                Some(Fix::single(span(tail_start, close), new_tail))
            } else {
                None
            };
            ctx.report_with_fix(Self::NAME, point(offset), message, fix);
        }
    }
}

crate::impl_rule_runner!(StylisticBlockClosingBraceSpaceBefore, run_once);

/// Whether `c` is CSS whitespace for these brace rules.
pub(super) fn is_css_whitespace_char(c: char) -> bool {
    matches!(c, ' ' | '\n' | '\t' | '\r' | '\u{000c}')
}

/// Formats the closing-brace message before `}`, appending the single/multi-line suffix
/// when the primary option asks about one.
pub(super) fn closing_brace_message(whitespace: &str, expectation: Expectation) -> String {
    let expected = expectation.is_always();
    let base = match (whitespace, expected) {
        ("space", true) => "Expected single space before \"}\"".to_owned(),
        ("newline", true) => "Expected newline before \"}\"".to_owned(),
        _ => "Unexpected whitespace before \"}\"".to_owned(),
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

/// Report offset for a closing-brace warning: the character before `}`, or the `\r` of a
/// `\r\n` break directly before it.
pub(super) fn closing_report_offset(source: &str, close: usize) -> usize {
    let bytes = source.as_bytes();
    if close >= 2 && bytes[close - 2] == b'\r' && bytes[close - 1] == b'\n' {
        close - 2
    } else {
        close.saturating_sub(1)
    }
}

/// Returns the start and text of the raw tail between a block's last child and its closing
/// brace. PostCSS keeps trailing runs on different child kinds, so comments, nested blocks,
/// blockless at-rules and custom properties each expose a different tail start.
pub(super) fn block_tail<'a>(
    tree: &'a Tree<'a>,
    node: &super::common::Node<'a>,
    close: usize,
) -> (usize, &'a str) {
    let source = tree.source;
    let mut tail_start = close;
    if let Some(&last_id) = node.children.last() {
        let child = &tree.nodes[last_id];
        let start = child.start as usize;
        if child.is_comment() {
            let mut start_after = child.end as usize;
            if child.is_line_comment() && !child.before.contains('\n') {
                let rest = source.get(start_after.min(close)..close).unwrap_or("");
                let trimmed = rest.trim_end_matches(is_css_whitespace_char);
                start_after = (start_after.min(close) + trimmed.len()).min(close);
            }
            tail_start = start_after.min(close);
        } else if let (Some(_open), Some(close_brace)) = (child.open_brace, child.close_brace) {
            tail_start = (close_brace as usize + 1).min(close);
        } else {
            let holds_block_after = child.open_brace.is_none()
                && !child.has_semicolon
                && (child.is_at_rule()
                    || child.decl().is_some_and(|decl| decl.prop.starts_with("--")));
            if holds_block_after {
                let slice = source.get(start..close).unwrap_or("");
                let trimmed = slice.trim_end_matches(is_css_whitespace_char);
                tail_start = (start + trimmed.len()).min(close);
            } else {
                let end = (child.range.end as usize).min(close);
                let slice = source.get(start..end).unwrap_or("");
                let trimmed = slice.trim_end_matches(is_css_whitespace_char);
                tail_start = (start + trimmed.len()).min(close);
            }
        }
    }
    let tail = source.get(tail_start..close).unwrap_or("");
    (tail_start, tail)
}

/// Length of the leading tail whitespace that belongs to a CSS escape (an escaped space/tab
/// or the whitespace terminating a hex escape), excluding line breaks.
pub(super) fn closing_escaped_len(source: &str, tail_start: usize, close: usize) -> usize {
    if tail_start >= close {
        return 0;
    }
    let bytes = source.as_bytes();
    let first = bytes[tail_start];
    if !is_css_whitespace_byte(first) {
        return 0;
    }
    if first == b'\n' {
        return 0;
    }
    if first == b'\r' && bytes.get(tail_start + 1) == Some(&b'\n') {
        return 0;
    }
    let bs = bytes[..tail_start]
        .iter()
        .rev()
        .take_while(|&&b| b == b'\\')
        .count();
    if bs % 2 == 1 && matches!(first, b' ' | b'\t') {
        return 1;
    }
    if hex_escape_digits_before(bytes, tail_start).is_some() {
        return 1;
    }
    0
}

/// `text` without its trailing JavaScript-whitespace characters.
pub(super) fn strip_trailing_js_whitespace(text: &str) -> &str {
    let mut end = text.len();
    while let Some((idx, ch)) = text[..end].char_indices().next_back() {
        if is_js_whitespace(ch) {
            end = idx;
        } else {
            break;
        }
    }
    &text[..end]
}

/// Removes every JavaScript-whitespace character from `text`.
pub(super) fn remove_all_js_whitespace(text: &str) -> String {
    text.chars().filter(|&c| !is_js_whitespace(c)).collect()
}

/// Byte offset where the first line break in `text` starts, including the `\r` of `\r\n`.
pub(super) fn find_line_break_start(text: &str) -> Option<usize> {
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

/// Byte offset of the first JavaScript-whitespace character in `text`.
pub(super) fn find_first_js_whitespace(text: &str) -> Option<usize> {
    text.char_indices()
        .find(|(_, c)| is_js_whitespace(*c))
        .map(|(i, _)| i)
}

/// Rewrites a whitespace run so it contains a line break before `}`: keeps an existing
/// break (dropping whitespace ahead of it) or inserts `line_break` before the run's trailing
/// indentation.
pub(super) fn spell_closing_run(run: &str, line_break: &str) -> String {
    if let Some(idx) = find_line_break_start(run) {
        let mut out = remove_all_js_whitespace(&run[..idx]);
        out.push_str(&run[idx..]);
        return out;
    }
    if let Some(idx) = find_first_js_whitespace(run) {
        let mut out = String::with_capacity(run.len() + line_break.len());
        out.push_str(&run[..idx]);
        out.push_str(line_break);
        out.push_str(&run[idx..]);
        return out;
    }
    let mut out = String::with_capacity(run.len() + line_break.len());
    out.push_str(run);
    out.push_str(line_break);
    out
}

/// Whether rewriting the closing-brace tail in SCSS/Less is safe around inline comments.
/// CSS has no inline comments, so it always returns `true` there.
#[allow(clippy::too_many_arguments)]
pub(super) fn fixes_into_inline_comment(
    ctx: &LintContext<'_>,
    tree: &Tree<'_>,
    node: &super::common::Node<'_>,
    source: &str,
    tail_start: usize,
    escaped_len: usize,
    run: &str,
    space_rule: bool,
    always: bool,
) -> bool {
    if ctx.syntax == oxc_css_parser::Syntax::Css {
        return true;
    }
    let Some(&last_id) = node.children.last() else {
        return true;
    };
    let last = &tree.nodes[last_id];
    let last_start = last.start as usize;
    let run_prefix_len = strip_trailing_js_whitespace(run).len();
    let end = if space_rule || always {
        close_minus_tail(source, tail_start, escaped_len, run_prefix_len)
    } else {
        close_minus_tail(source, tail_start, escaped_len, 0)
    };
    let text = source.get(last_start..end).unwrap_or("");
    !head_ends_with_inline_comment(ctx, text)
}

/// Clamped end offset used by the inline-comment write guard: tail start plus the escaped
/// prefix and the preserved run prefix.
fn close_minus_tail(source: &str, tail_start: usize, escaped_len: usize, prefix: usize) -> usize {
    let _ = source;
    (tail_start + escaped_len + prefix).min(source.len())
}

#[cfg(test)]
pub(crate) mod test_support {
    use oxc_css_parser::Syntax;
    use serde_json::Value;

    use crate::{
        LintPatch,
        config::{Config, ConfigStore},
        lint::{DisableScope, LintOptions},
        project::{fix::lint_and_fix_with, pass::lint_once_with},
        rules::tester::{ExpectedWarning, FailCase},
    };

    /// Builds a multi-warning reject case whose warnings only assert start positions.
    pub(crate) fn reject_partial_warnings<'a>(
        code: &'a str,
        fixed: impl Into<Option<&'a str>>,
        warnings: Vec<(impl Into<String>, (usize, usize))>,
    ) -> FailCase<'a> {
        let fixed = fixed.into();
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

    /// Marks an upstream case whose expected `fixed` output equals its input as unchanged.
    pub(crate) fn unchanged<'a>(mut case: FailCase<'a>, fixed: &'a str) -> FailCase<'a> {
        case.fixed = Some(fixed);
        case.unfixable = true;
        case
    }

    /// Runs a test group that configures other rules alongside the rule under test.
    pub(crate) fn test_with_extra_rules(
        rules: Value,
        custom_syntax: Option<&str>,
        pass: &[&str],
        fail: &[FailCase<'_>],
    ) {
        let syntax = match custom_syntax {
            None => Syntax::Css,
            Some("postcss-scss") => Syntax::Scss,
            Some("postcss-sass" | "sugarss") => Syntax::Sass,
            Some("postcss-less") => Syntax::Less,
            Some(other) => panic!("Unsupported customSyntax {other:?}"),
        };
        let config_json = serde_json::json!({ "rules": rules });
        let config = Config::from_json_str(&serde_json::to_string(&config_json).unwrap())
            .expect("valid test config");
        let store = ConfigStore::new(config, LintPatch::default());
        let resolved = store.resolve(None);
        let rule_set = resolved.rule_set();
        let options = LintOptions::default();
        let scope = DisableScope::default();
        let mut errors = Vec::new();

        for (idx, &code) in pass.iter().enumerate() {
            let what = format!("pass case #{idx}");
            let result = lint_once_with(code, syntax, rule_set, false, &options, &scope);
            if let Some(err) = &result.parse_error {
                errors.push(format!("{what} failed to parse!\nCode:\n{code}\n{err:?}"));
            }
            if !result.warnings.is_empty() {
                errors.push(format!(
                    "{what} failed!\nCode:\n{code}\nUnexpected warnings:\n{:#?}",
                    result.warnings
                ));
            }
            let (fixed, _) = lint_and_fix_with(code, syntax, rule_set, false, &options, &scope);
            if fixed != code {
                errors.push(format!(
                    "{what} was changed by autofix!\nCode:\n{code}\nFixed:\n{fixed}"
                ));
            }
        }

        for (idx, case) in fail.iter().enumerate() {
            let code = case.code;
            let what = format!("fail case #{idx}");
            let result = lint_once_with(code, syntax, rule_set, false, &options, &scope);
            if let Some(err) = &result.parse_error {
                errors.push(format!("{what} failed to parse!\nCode:\n{code}\n{err:?}"));
            }
            let parsed = result.parse_error.is_none();
            let warnings = result.warnings;
            if warnings.len() != case.warnings.len() {
                errors.push(format!(
                    "{what} warning count mismatch!\nCode:\n{code}\nExpected {} warning(s), got {}:\n{warnings:#?}",
                    case.warnings.len(),
                    warnings.len()
                ));
            }
            for (w_idx, (actual, expected)) in warnings.iter().zip(case.warnings.iter()).enumerate()
            {
                let what = format!("{what} warning #{w_idx}");
                if actual.text != expected.message {
                    errors.push(format!(
                        "{what} message mismatch!\nCode:\n{code}\nExpected: {:?}\nActual:   {:?}",
                        expected.message, actual.text
                    ));
                }
                if let Some((start, end)) = expected.span {
                    let got = (
                        (actual.line, actual.column),
                        end.map(|_| (actual.end_line, actual.end_column)),
                    );
                    if got != (start, end) {
                        errors.push(format!(
                            "{what} span mismatch!\nCode:\n{code}\nExpected: {:?}\nActual:   {got:?}",
                            (start, end)
                        ));
                    }
                }
            }
            let (fixed, after) = lint_and_fix_with(code, syntax, rule_set, false, &options, &scope);
            if parsed && after.parse_error.is_some() {
                errors.push(format!(
                    "{what} autofix produced unparsable code!\nFixed:\n{fixed}"
                ));
            }
            if case.unfixable {
                if fixed != code {
                    errors.push(format!(
                        "{what} is unfixable but was changed!\nCode:\n{code}\nFixed:\n{fixed}"
                    ));
                }
            } else if let Some(expected_fixed) = case.fixed
                && fixed != expected_fixed
            {
                errors.push(format!(
                        "{what} autofix mismatch!\nCode:\n{code}\nExpected:\n{expected_fixed}\nActual:\n{fixed}"
                    ));
            }
        }

        assert!(
            errors.is_empty(),
            "[extra rules] {} problem(s):\n\n{}",
            errors.len(),
            errors.join("\n\n")
        );
    }
}

// ---- Upstream testRule conformance tests ----

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::StylisticBlockClosingBraceSpaceBefore;
    use crate::rules::stylistic::block_closing_brace_space_before::test_support::{
        reject_partial_warnings, test_with_extra_rules, unchanged,
    };
    use crate::tester::{Tester, reject, reject_start, reject_warnings};

    const NAME: &str = StylisticBlockClosingBraceSpaceBefore::NAME;

    #[test]
    fn css_always() {
        let pass: &[&str] = &[
            "a { color: pink; }",
            "a { b: \\31  }",
            "a { color: pink; } b { color: red; }",
            "a { color: pink; }b { color: red; }",
            "a { @extend .b }",
            "a { b { color: pink }\n\t; }",
            "a { color: pink };",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a { b: c\\ }",
                Some("a { b: c\\  }"),
                "Expected single space before \"}\"",
                (1, 10),
            ),
            reject_start(
                "a { b: \\31 }",
                Some("a { b: \\31  }"),
                "Expected single space before \"}\"",
                (1, 11),
            ),
            reject_start(
                "a { b: \\31}",
                Some("a { b: \\31  }"),
                "Expected single space before \"}\"",
                (1, 10),
            ),
            unchanged(
                reject_start(
                    "a { b: c \\\n}",
                    Some("a { b: c \\\n}"),
                    "Expected single space before \"}\"",
                    (1, 11),
                ),
                "a { b: c \\\n}",
            ),
            reject_start(
                "a { color: pink;}",
                Some("a { color: pink; }"),
                "Expected single space before \"}\"",
                (1, 16),
            ),
            reject_start(
                "a { color: pink;  }",
                Some("a { color: pink; }"),
                "Expected single space before \"}\"",
                (1, 18),
            ),
            reject_start(
                "a { color: pink;\n}",
                Some("a { color: pink; }"),
                "Expected single space before \"}\"",
                (1, 17),
            ),
            reject_start(
                "a { color: pink;\r\n}",
                Some("a { color: pink; }"),
                "Expected single space before \"}\"",
                (1, 17),
            ),
            reject_start(
                "a { color: pink;\t}",
                Some("a { color: pink; }"),
                "Expected single space before \"}\"",
                (1, 17),
            ),
            reject_start(
                "a { color: pink; } b { color: red;}",
                Some("a { color: pink; } b { color: red; }"),
                "Expected single space before \"}\"",
                (1, 34),
            ),
            reject_partial_warnings(
                "a { color: pink;} b { color: red;}",
                Some("a { color: pink; } b { color: red; }"),
                vec![
                    ("Expected single space before \"}\"", (1, 16)),
                    ("Expected single space before \"}\"", (1, 33)),
                ],
            ),
            reject_start(
                "a { color: pink;/*comment*/}",
                Some("a { color: pink;/*comment*/ }"),
                "Expected single space before \"}\"",
                (1, 27),
            ),
            reject_start(
                "a { color: pink;;;}",
                Some("a { color: pink;;; }"),
                "Expected single space before \"}\"",
                (1, 18),
            ),
            reject_start(
                "a {\n\t@extend .b\n}",
                Some("a {\n\t@extend .b }"),
                "Expected single space before \"}\"",
                (2, 12),
            ),
            reject_start(
                "a {\n\t@extend .b\n\t/* c */\n}",
                Some("a {\n\t@extend .b\n\t/* c */ }"),
                "Expected single space before \"}\"",
                (3, 9),
            ),
            reject_start(
                "a {\n\t@extend .b\r\n}",
                Some("a {\n\t@extend .b }"),
                "Expected single space before \"}\"",
                (2, 12),
            ),
            reject_start(
                "a { b { color: pink}; }",
                Some("a { b { color: pink }; }"),
                "Expected single space before \"}\"",
                (1, 19),
            ),
            reject_start(
                "a { --b: red  }",
                Some("a { --b: red }"),
                "Expected single space before \"}\"",
                (1, 14),
            ),
            reject_start(
                "a {\n\t--b: red\n}",
                Some("a {\n\t--b: red }"),
                "Expected single space before \"}\"",
                (2, 10),
            ),
        ];
        Tester::new(NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn css_never() {
        let pass: &[&str] = &[
            "a { b: c\\ }",
            "a { b: \\31 }",
            "a { b: \\31\t}",
            "a { --b: \\31 }",
            "a { b: \\0000311}",
            "a { color: pink;}",
            "a { color: pink;} b { color: red;}",
            "a { color: pink;}b { color: red;}",
            "a { @extend .b}",
            "a { @include \\000031 }",
            "a {color: pink} ;",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a { b: \\31  }",
                Some("a { b: \\31 }"),
                "Unexpected whitespace before \"}\"",
                (1, 12),
            ),
            unchanged(
                reject_start(
                    "a { b: c \\\n}",
                    Some("a { b: c \\\n}"),
                    "Unexpected whitespace before \"}\"",
                    (1, 11),
                ),
                "a { b: c \\\n}",
            ),
            reject_start(
                "a { b: c\\  }",
                Some("a { b: c\\ }"),
                "Unexpected whitespace before \"}\"",
                (1, 11),
            ),
            reject_start(
                "a { b: \\0000311 }",
                Some("a { b: \\0000311}"),
                "Unexpected whitespace before \"}\"",
                (1, 16),
            ),
            reject_start(
                "a { b: \\0000311  }",
                Some("a { b: \\0000311}"),
                "Unexpected whitespace before \"}\"",
                (1, 17),
            ),
            reject_start(
                "a { @include \\0000311 }",
                Some("a { @include \\0000311}"),
                "Unexpected whitespace before \"}\"",
                (1, 22),
            ),
            reject_start(
                "a { @include \\0000311  }",
                Some("a { @include \\0000311}"),
                "Unexpected whitespace before \"}\"",
                (1, 23),
            ),
            reject_start(
                "a { color: pink; }",
                Some("a { color: pink;}"),
                "Unexpected whitespace before \"}\"",
                (1, 17),
            ),
            reject_start(
                "a { color: pink;  }",
                Some("a { color: pink;}"),
                "Unexpected whitespace before \"}\"",
                (1, 18),
            ),
            reject_start(
                "a { color: pink;\n}",
                Some("a { color: pink;}"),
                "Unexpected whitespace before \"}\"",
                (1, 17),
            ),
            reject_start(
                "a { color: pink;\r\n}",
                Some("a { color: pink;}"),
                "Unexpected whitespace before \"}\"",
                (1, 17),
            ),
            reject_start(
                "a { color: pink;\t}",
                Some("a { color: pink;}"),
                "Unexpected whitespace before \"}\"",
                (1, 17),
            ),
            reject_start(
                "a { color: pink;} b { color: red; }",
                Some("a { color: pink;} b { color: red;}"),
                "Unexpected whitespace before \"}\"",
                (1, 34),
            ),
            reject_partial_warnings(
                "a { color: pink; } b { color: red; }",
                Some("a { color: pink;} b { color: red;}"),
                vec![
                    ("Unexpected whitespace before \"}\"", (1, 17)),
                    ("Unexpected whitespace before \"}\"", (1, 35)),
                ],
            ),
            reject_start(
                "a { color: pink; /*comment*/ }",
                Some("a { color: pink; /*comment*/}"),
                "Unexpected whitespace before \"}\"",
                (1, 29),
            ),
            reject_start(
                "a { color: pink ; ; ; }",
                Some("a { color: pink ; ; ;}"),
                "Unexpected whitespace before \"}\"",
                (1, 22),
            ),
            reject_start(
                "a {\n\tcolor: pink // c\n}",
                Some("a {\n\tcolor: pink // c}"),
                "Unexpected whitespace before \"}\"",
                (2, 18),
            ),
            reject_start(
                "a { @extend .b }",
                Some("a { @extend .b}"),
                "Unexpected whitespace before \"}\"",
                (1, 15),
            ),
            reject_start(
                "a {\n\t@extend .b\n}",
                Some("a {\n\t@extend .b}"),
                "Unexpected whitespace before \"}\"",
                (2, 12),
            ),
            reject_start(
                "a {\n\t@extend .b\n\t/* c */\n}",
                Some("a {\n\t@extend .b\n\t/* c */}"),
                "Unexpected whitespace before \"}\"",
                (3, 9),
            ),
            reject_start(
                "a {\n\t@extend .b\r\n}",
                Some("a {\n\t@extend .b}"),
                "Unexpected whitespace before \"}\"",
                (2, 12),
            ),
            reject_start(
                "a {b { color: pink } ;}",
                Some("a {b { color: pink} ;}"),
                "Unexpected whitespace before \"}\"",
                (1, 19),
            ),
            reject_start(
                "a { --b: red }",
                Some("a { --b: red}"),
                "Unexpected whitespace before \"}\"",
                (1, 13),
            ),
            reject_start(
                "a { --b: red !important }",
                Some("a { --b: red !important}"),
                "Unexpected whitespace before \"}\"",
                (1, 24),
            ),
            reject_start(
                "a { --b: red /* c */ }",
                Some("a { --b: red /* c */}"),
                "Unexpected whitespace before \"}\"",
                (1, 21),
            ),
        ];
        Tester::new(NAME, json!(["never"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn css_always_single_line() {
        let pass: &[&str] = &[
            "a { color: pink; }",
            "a { color: pink; } b { color: red; }",
            "a { color: pink; }b { color: red; }",
            "a,\nb { color: pink; } c { color: red; }",
            "a { color: pink;\ntop: 0;}",
            "a { color: pink;\n\ntop: 0;}",
            "a { color: pink;\ntop: 0;  } b { color: red; }",
            "a { color: pink;\ntop: 0;\n}b { color: red; }",
            "a { color: pink };",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a { color: pink;}",
                Some("a { color: pink; }"),
                "Expected single space before \"}\" of a single-line block",
                (1, 16),
            ),
            reject_start(
                "a,\nb { color: pink;}",
                Some("a,\nb { color: pink; }"),
                "Expected single space before \"}\" of a single-line block",
                (2, 16),
            ),
            reject_start(
                "a,\r\nb { color: pink;}",
                Some("a,\r\nb { color: pink; }"),
                "Expected single space before \"}\" of a single-line block",
                (2, 16),
            ),
            reject_start(
                "a { color: pink;  }",
                Some("a { color: pink; }"),
                "Expected single space before \"}\" of a single-line block",
                (1, 18),
            ),
            reject_start(
                "a { color: pink;\t}",
                Some("a { color: pink; }"),
                "Expected single space before \"}\" of a single-line block",
                (1, 17),
            ),
            reject_start(
                "a { color: pink; } b { color: red;}",
                Some("a { color: pink; } b { color: red; }"),
                "Expected single space before \"}\" of a single-line block",
                (1, 34),
            ),
            reject_start(
                "a { @extend .b}",
                Some("a { @extend .b }"),
                "Expected single space before \"}\" of a single-line block",
                (1, 14),
            ),
            reject_start(
                "a {color: pink};",
                Some("a {color: pink };"),
                "Expected single space before \"}\" of a single-line block",
                (1, 14),
            ),
        ];
        Tester::new(NAME, json!(["always-single-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn css_never_single_line() {
        let pass: &[&str] = &[
            "a { color: pink;}",
            "a { color: pink;} b { color: red;}",
            "a { color: pink;}b { color: red;}",
            "a,\nb { color: pink;} b { color: red;}",
            "a { color: pink;\ntop: 0; }",
            "a { color: pink;\r\ntop: 0; }",
            "a { color: pink;\ntop: 0;  } b { color: red;}",
            "a { color: pink;\ntop: 0;\n}b { color: red;}",
            "a {color: pink} ;",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a { color: pink; }",
                Some("a { color: pink;}"),
                "Unexpected whitespace before \"}\" of a single-line block",
                (1, 17),
            ),
            reject_start(
                "a,\nb { color: pink; }",
                Some("a,\nb { color: pink;}"),
                "Unexpected whitespace before \"}\" of a single-line block",
                (2, 17),
            ),
            reject_start(
                "a,\r\nb { color: pink; }",
                Some("a,\r\nb { color: pink;}"),
                "Unexpected whitespace before \"}\" of a single-line block",
                (2, 17),
            ),
            reject_start(
                "a { color: pink;  }",
                Some("a { color: pink;}"),
                "Unexpected whitespace before \"}\" of a single-line block",
                (1, 18),
            ),
            reject_start(
                "a { color: pink;\t}",
                Some("a { color: pink;}"),
                "Unexpected whitespace before \"}\" of a single-line block",
                (1, 17),
            ),
            reject_start(
                "a { color: pink;} b { color: red;\t}",
                Some("a { color: pink;} b { color: red;}"),
                "Unexpected whitespace before \"}\" of a single-line block",
                (1, 34),
            ),
            reject_start(
                "a { color: pink;  } b { color: red;}",
                Some("a { color: pink;} b { color: red;}"),
                "Unexpected whitespace before \"}\" of a single-line block",
                (1, 18),
            ),
            reject_start(
                "a { @extend .b }",
                Some("a { @extend .b}"),
                "Unexpected whitespace before \"}\" of a single-line block",
                (1, 15),
            ),
            reject_start(
                "a {color: pink } ;",
                Some("a {color: pink} ;"),
                "Unexpected whitespace before \"}\" of a single-line block",
                (1, 15),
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
            "a { color: pink;\ntop: 0; } b { color: red; }",
            "a { color: pink;\ntop: 0; }b { color: red; }",
            "a { color: pink;\r\ntop: 0; }b { color: red; }",
            "a { color: pink;}",
            "a { color: pink;  } b { color: red; }",
            "a { color: pink;\t}b { color: red; }",
            "a {\n\tcolor: pink };",
            "a { color: pink }\n;",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a { color: pink;\ntop: 0;}",
                Some("a { color: pink;\ntop: 0; }"),
                "Expected single space before \"}\" of a multi-line block",
                (2, 7),
            ),
            reject_start(
                "a { color: pink;\ntop: 0;  }",
                Some("a { color: pink;\ntop: 0; }"),
                "Expected single space before \"}\" of a multi-line block",
                (2, 9),
            ),
            reject_start(
                "a { color: pink;\ntop: 0;\t}",
                Some("a { color: pink;\ntop: 0; }"),
                "Expected single space before \"}\" of a multi-line block",
                (2, 8),
            ),
            reject_start(
                "a { color: pink; } b { color: red;\ntop: 0;}",
                Some("a { color: pink; } b { color: red;\ntop: 0; }"),
                "Expected single space before \"}\" of a multi-line block",
                (2, 7),
            ),
            reject_start(
                "a { color: pink;\ntop: 0;} b { color: red; }",
                Some("a { color: pink;\ntop: 0; } b { color: red; }"),
                "Expected single space before \"}\" of a multi-line block",
                (2, 7),
            ),
            reject_start(
                "a { color: pink;\r\ntop: 0;} b { color: red; }",
                Some("a { color: pink;\r\ntop: 0; } b { color: red; }"),
                "Expected single space before \"}\" of a multi-line block",
                (2, 7),
            ),
            reject_start(
                "a {\n\t@extend .b\n}",
                Some("a {\n\t@extend .b }"),
                "Expected single space before \"}\" of a multi-line block",
                (2, 12),
            ),
            reject_start(
                "a {\n\tcolor: pink};",
                Some("a {\n\tcolor: pink };"),
                "Expected single space before \"}\" of a multi-line block",
                (2, 12),
            ),
        ];
        Tester::new(NAME, json!(["always-multi-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn css_never_multi_line() {
        let pass: &[&str] = &[
            "a { color: pink;\ntop: 0;}",
            "a { color: pink;\ntop: 0;} b { color: red;}",
            "a { color: pink;\r\ntop: 0;} b { color: red;}",
            "a { color: pink;\ntop: 0;}b { color: red;}",
            "a { color: pink; }",
            "a { color: pink;  } b { color: red; }",
            "a { color: pink;\t}b { color: red; }",
            "a { color: pink }\n;",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a { color: pink;\ntop: 0; }",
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
                "a { color: pink;\r\ntop: 0;\t}",
                Some("a { color: pink;\r\ntop: 0;}"),
                "Unexpected whitespace before \"}\" of a multi-line block",
                (2, 8),
            ),
            reject_start(
                "a { color: pink; } b { color: red;\ntop: 0; }",
                Some("a { color: pink; } b { color: red;\ntop: 0;}"),
                "Unexpected whitespace before \"}\" of a multi-line block",
                (2, 8),
            ),
            reject_start(
                "a { color: pink;\ntop: 0; } b { color: red; }",
                Some("a { color: pink;\ntop: 0;} b { color: red; }"),
                "Unexpected whitespace before \"}\" of a multi-line block",
                (2, 8),
            ),
            reject_start(
                "a {\n\t@extend .b\n}",
                Some("a {\n\t@extend .b}"),
                "Unexpected whitespace before \"}\" of a multi-line block",
                (2, 12),
            ),
            reject_start(
                "a {\n\tcolor: pink } ;",
                Some("a {\n\tcolor: pink} ;"),
                "Unexpected whitespace before \"}\" of a multi-line block",
                (2, 13),
            ),
        ];
        Tester::new(NAME, json!(["never-multi-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn css_always_single_line_extra_block_opening_brace_newline_before() {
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
            "@stylistic/block-closing-brace-space-before": ["always-single-line"],
            "@stylistic/block-opening-brace-newline-before": "always-single-line"
        });
        test_with_extra_rules(rules, None, pass, fail);
    }

    #[test]
    fn scss_always() {
        let pass: &[&str] = &[];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a { font: 12px {color: red;} }",
                Some("a { font: 12px {color: red; } }"),
                "Expected single space before \"}\"",
                (1, 27),
            ),
            unchanged(
                reject_start(
                    "a {\n\tcolor: pink // c\n}",
                    Some("a {\n\tcolor: pink // c\n}"),
                    "Expected single space before \"}\"",
                    (2, 18),
                ),
                "a {\n\tcolor: pink // c\n}",
            ),
            unchanged(
                reject_start(
                    "a {\n\tcolor: pink;\n\t// c\n}",
                    Some("a {\n\tcolor: pink;\n\t// c\n}"),
                    "Expected single space before \"}\"",
                    (3, 6),
                ),
                "a {\n\tcolor: pink;\n\t// c\n}",
            ),
            reject_start(
                "a {\n\tcolor: pink;\n\t// c\n;\n}",
                Some("a {\n\tcolor: pink;\n\t// c\n; }"),
                "Expected single space before \"}\"",
                (4, 2),
            ),
            reject_start(
                "a {\n\tcolor: pink // c\n\t;\n}",
                Some("a {\n\tcolor: pink // c\n\t; }"),
                "Expected single space before \"}\"",
                (3, 3),
            ),
            unchanged(
                reject_start(
                    "a {\n\t@extend .b\n\t// c\n}",
                    Some("a {\n\t@extend .b\n\t// c\n}"),
                    "Expected single space before \"}\"",
                    (3, 6),
                ),
                "a {\n\t@extend .b\n\t// c\n}",
            ),
            reject(
                "a { @include x // c\n }",
                Some("a { @include x // c\n  }"),
                "Expected single space before \"}\"",
                (2, 1, 2, 2),
            ),
            reject(
                "a { @include x // c\n\u{b}}",
                Some("a { @include x // c\n\u{b} }"),
                "Expected single space before \"}\"",
                (2, 1, 2, 2),
            ),
        ];
        Tester::new(
            "@stylistic/scss/block-closing-brace-space-before",
            json!(["always"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }

    #[test]
    fn scss_never() {
        let pass: &[&str] = &[];
        let fail: &[crate::tester::FailCase<'_>] = &[
            unchanged(
                reject_start(
                    "a {\n\tcolor: pink // c\n}",
                    Some("a {\n\tcolor: pink // c\n}"),
                    "Unexpected whitespace before \"}\"",
                    (2, 18),
                ),
                "a {\n\tcolor: pink // c\n}",
            ),
            unchanged(
                reject_start(
                    "a {\n\tcolor: pink;\n\t// c\n}",
                    Some("a {\n\tcolor: pink;\n\t// c\n}"),
                    "Unexpected whitespace before \"}\"",
                    (3, 6),
                ),
                "a {\n\tcolor: pink;\n\t// c\n}",
            ),
            reject_start(
                "a {\n\tcolor: pink;\n\t// c\n;\n}",
                Some("a {\n\tcolor: pink;\n\t// c\n;}"),
                "Unexpected whitespace before \"}\"",
                (4, 2),
            ),
            reject_start(
                "a {\n\tcolor: pink // c\n\t;\n}",
                Some("a {\n\tcolor: pink // c\n\t;}"),
                "Unexpected whitespace before \"}\"",
                (3, 3),
            ),
            unchanged(
                reject_start(
                    "a {\n\t@extend .b\n\t// c\n}",
                    Some("a {\n\t@extend .b\n\t// c\n}"),
                    "Unexpected whitespace before \"}\"",
                    (3, 6),
                ),
                "a {\n\t@extend .b\n\t// c\n}",
            ),
        ];
        Tester::new(
            "@stylistic/scss/block-closing-brace-space-before",
            json!(["never"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }

    #[test]
    fn scss_always_multi_line() {
        let pass: &[&str] = &["a {\n\tfont: 12px\n\t\tserif { family: x;} }"];
        let fail: &[crate::tester::FailCase<'_>] = &[
            unchanged(
                reject_start(
                    "a {\n\tcolor: pink // c\n}",
                    Some("a {\n\tcolor: pink // c\n}"),
                    "Expected single space before \"}\" of a multi-line block",
                    (2, 18),
                ),
                "a {\n\tcolor: pink // c\n}",
            ),
            unchanged(
                reject_start(
                    "a {\n\tcolor: pink;\n\t// c\n}",
                    Some("a {\n\tcolor: pink;\n\t// c\n}"),
                    "Expected single space before \"}\" of a multi-line block",
                    (3, 6),
                ),
                "a {\n\tcolor: pink;\n\t// c\n}",
            ),
        ];
        Tester::new(
            "@stylistic/scss/block-closing-brace-space-before",
            json!(["always-multi-line"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }

    #[test]
    fn scss_never_multi_line() {
        let pass: &[&str] = &[];
        let fail: &[crate::tester::FailCase<'_>] = &[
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
        ];
        Tester::new(
            "@stylistic/scss/block-closing-brace-space-before",
            json!(["never-multi-line"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }

    #[test]
    fn less_always() {
        let pass: &[&str] = &[];
        let fail: &[crate::tester::FailCase<'_>] = &[
            unchanged(
                reject_start(
                    "a {\n\tcolor: pink // c\n}",
                    Some("a {\n\tcolor: pink // c\n}"),
                    "Expected single space before \"}\"",
                    (2, 18),
                ),
                "a {\n\tcolor: pink // c\n}",
            ),
            unchanged(
                reject_start(
                    "a {\n\tcolor: pink;\n\t// c\n}",
                    Some("a {\n\tcolor: pink;\n\t// c\n}"),
                    "Expected single space before \"}\"",
                    (3, 6),
                ),
                "a {\n\tcolor: pink;\n\t// c\n}",
            ),
            reject_start(
                "a {\n\t.m()\n}",
                Some("a {\n\t.m() }"),
                "Expected single space before \"}\"",
                (2, 6),
            ),
            unchanged(
                reject_start(
                    "a {\n\t.m()\n\t// c\n}",
                    Some("a {\n\t.m()\n\t// c\n}"),
                    "Expected single space before \"}\"",
                    (3, 6),
                ),
                "a {\n\t.m()\n\t// c\n}",
            ),
            reject_start(
                "a {\n\t.m() !important}",
                Some("a {\n\t.m() !important }"),
                "Expected single space before \"}\"",
                (2, 16),
            ),
            reject(
                "a { @include x // c\n }",
                Some("a { @include x // c\n  }"),
                "Expected single space before \"}\"",
                (2, 1, 2, 2),
            ),
            reject(
                "a { @include x // c\n\u{b}}",
                Some("a { @include x // c\n\u{b} }"),
                "Expected single space before \"}\"",
                (2, 1, 2, 2),
            ),
        ];
        Tester::new(
            "@stylistic/less/block-closing-brace-space-before",
            json!(["always"]),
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
        let fail: &[crate::tester::FailCase<'_>] = &[
            unchanged(
                reject_start(
                    "a {\n\tcolor: pink // ; /* c */ ;\n}",
                    Some("a {\n\tcolor: pink // ; /* c */ ;\n}"),
                    "Unexpected whitespace before \"}\"",
                    (2, 28),
                ),
                "a {\n\tcolor: pink // ; /* c */ ;\n}",
            ),
            unchanged(
                reject_start(
                    "a {\n\t@v: pink // ; /* c */ ;\n}",
                    Some("a {\n\t@v: pink // ; /* c */ ;\n}"),
                    "Unexpected whitespace before \"}\"",
                    (2, 25),
                ),
                "a {\n\t@v: pink // ; /* c */ ;\n}",
            ),
            unchanged(
                reject_start(
                    "a {\n\tcolor: pink // c\n}",
                    Some("a {\n\tcolor: pink // c\n}"),
                    "Unexpected whitespace before \"}\"",
                    (2, 18),
                ),
                "a {\n\tcolor: pink // c\n}",
            ),
            unchanged(
                reject_start(
                    "a {\n\tcolor: pink;\n\t// c\n}",
                    Some("a {\n\tcolor: pink;\n\t// c\n}"),
                    "Unexpected whitespace before \"}\"",
                    (3, 6),
                ),
                "a {\n\tcolor: pink;\n\t// c\n}",
            ),
            reject_start(
                "a {\n\tcolor: pink // c\n\t;\n}",
                Some("a {\n\tcolor: pink // c\n\t;}"),
                "Unexpected whitespace before \"}\"",
                (3, 3),
            ),
            reject_start(
                "a {\n\t.m()\n}",
                Some("a {\n\t.m()}"),
                "Unexpected whitespace before \"}\"",
                (2, 6),
            ),
            unchanged(
                reject_start(
                    "a {\n\t.m()\n\t// c\n}",
                    Some("a {\n\t.m()\n\t// c\n}"),
                    "Unexpected whitespace before \"}\"",
                    (3, 6),
                ),
                "a {\n\t.m()\n\t// c\n}",
            ),
            unchanged(
                reject_start(
                    "a { b: @{p}url(http://a/b.png) 1px; }",
                    Some("a { b: @{p}url(http://a/b.png) 1px; }"),
                    "Unexpected whitespace before \"}\"",
                    (1, 36),
                ),
                "a { b: @{p}url(http://a/b.png) 1px; }",
            ),
            unchanged(
                reject_start(
                    "a { b: \\75 url(http://a/b.png) 1px; }",
                    Some("a { b: \\75 url(http://a/b.png) 1px; }"),
                    "Unexpected whitespace before \"}\"",
                    (1, 36),
                ),
                "a { b: \\75 url(http://a/b.png) 1px; }",
            ),
            reject_start(
                "a { b: \\\u{c}url(http://a/b.png) 1px; }",
                Some("a { b: \\\u{c}url(http://a/b.png) 1px;}"),
                "Unexpected whitespace before \"}\"",
                (1, 34),
            ),
            reject_start(
                "a { b: \\\rurl(http://a/b.png) 1px; }",
                Some("a { b: \\\rurl(http://a/b.png) 1px;}"),
                "Unexpected whitespace before \"}\"",
                (1, 34),
            ),
            unchanged(
                reject_start(
                    "a { b: 1px // c\u{c}\t2px; }",
                    Some("a { b: 1px // c\u{c}\t2px; }"),
                    "Unexpected whitespace before \"}\"",
                    (1, 22),
                ),
                "a { b: 1px // c\u{c}\t2px; }",
            ),
            reject_start(
                "a {\n\t.m() !important\n}",
                Some("a {\n\t.m() !important}"),
                "Unexpected whitespace before \"}\"",
                (2, 17),
            ),
        ];
        Tester::new(
            "@stylistic/less/block-closing-brace-space-before",
            json!(["never"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-less")
        .with_fix(true)
        .test();
    }

    #[test]
    fn less_always_multi_line() {
        let pass: &[&str] = &[];
        let fail: &[crate::tester::FailCase<'_>] = &[
            unchanged(
                reject_start(
                    "a {\n\tcolor: pink // c\n}",
                    Some("a {\n\tcolor: pink // c\n}"),
                    "Expected single space before \"}\" of a multi-line block",
                    (2, 18),
                ),
                "a {\n\tcolor: pink // c\n}",
            ),
            unchanged(
                reject_start(
                    "a {\n\tcolor: pink;\n\t// c\n}",
                    Some("a {\n\tcolor: pink;\n\t// c\n}"),
                    "Expected single space before \"}\" of a multi-line block",
                    (3, 6),
                ),
                "a {\n\tcolor: pink;\n\t// c\n}",
            ),
        ];
        Tester::new(
            "@stylistic/less/block-closing-brace-space-before",
            json!(["always-multi-line"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-less")
        .with_fix(true)
        .test();
    }

    #[test]
    fn less_never_multi_line() {
        let pass: &[&str] = &[];
        let fail: &[crate::tester::FailCase<'_>] = &[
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
        ];
        Tester::new(
            "@stylistic/less/block-closing-brace-space-before",
            json!(["never-multi-line"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-less")
        .with_fix(true)
        .test();
    }

    #[test]
    fn less_always_2() {
        let pass: &[&str] = &[];
        let fail: &[crate::tester::FailCase<'_>] = &[unchanged(
            reject_start(
                "a {\n\tcolor: pink // ; .n()\n}",
                Some("a {\n\tcolor: pink // ; .n()\n}"),
                "Expected single space before \"}\"",
                (2, 23),
            ),
            "a {\n\tcolor: pink // ; .n()\n}",
        )];
        Tester::new(
            "@stylistic/less/block-closing-brace-space-before",
            json!(["always"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-less")
        .with_fix(true)
        .test();
    }
}
