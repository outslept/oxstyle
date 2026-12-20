//! Requires a single space or disallows whitespace after the opening brace of non-empty
//! blocks (`@stylistic/block-opening-brace-space-after`).
//!
//! - Primary options: `"always"`, `"never"`, `"always-single-line"`, `"never-single-line"`,
//!   `"always-multi-line"` and `"never-multi-line"`.
//! - Secondary `ignore: ["at-rules"]` skips at-rule blocks and still checks rules.
//! - Rules report before at-rules; the bytes after `{` decide the violation and fixes
//!   replace only the leading whitespace of the raw before the first child, keeping any
//!   stray semicolon.

use serde_json::Value;

use super::block_opening_brace_space_before::{is_css_whitespace_byte, opening_brace_message};
use super::common::{Expectation, point, report_charset_warning, span, tree};
use crate::{
    context::LintContext,
    diagnostic::Fix,
    rules::CssRule,
    utils::{parse_option_matchers, secondary_has_flag},
};

crate::define_oxstyle_rule! {
    /// Requires a single space or disallows whitespace after the opening brace of blocks.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/block-opening-brace-space-after/README.md>
    ///
    /// ### Options
    ///
    /// `"always"` requires one space after every opening brace; `"never"` disallows
    /// whitespace there. The `-single-line` and `-multi-line` forms apply only to blocks of
    /// that shape. Secondary `ignore: ["at-rules"]` skips at-rule blocks.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for `"always"`:
    /// ```css
    /// a {color: pink; }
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
    /// a {color: pink; }
    /// ```
    "@stylistic/block-opening-brace-space-after", style, fix = fix;
    #[derive(Debug, Clone, Copy)]
    pub struct StylisticBlockOpeningBraceSpaceAfter {
        /// Primary option, including its single-line/multi-line qualifier.
        expectation: Expectation,
        /// Secondary `ignore: ["at-rules"]`.
        ignore_at_rules: bool,
    }
}

impl CssRule for StylisticBlockOpeningBraceSpaceAfter {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        let expectation = Expectation::parse(primary?.as_str()?)?;
        let mut ignore_at_rules = false;
        if let Some(secondary) = secondary {
            let obj = secondary.as_object()?;
            let _ = parse_option_matchers(Some(obj), "ignore");
            ignore_at_rules = secondary_has_flag(Some(obj), "ignore", "at-rules");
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
        // Rules report before at-rules, matching Stylelint's walk order.
        for is_at_rule in [false, true] {
            if is_at_rule && self.ignore_at_rules {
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
                let open = open as usize;
                let close = close as usize;
                let block = source.get(open..=close).unwrap_or("");
                if !self.expectation.asks_of(block) {
                    continue;
                }
                let bytes = source.as_bytes();
                let first = bytes.get(open + 1).copied();
                let second = bytes.get(open + 2).copied();
                // `always` wants exactly one space followed by a non-whitespace byte; `never`
                // rejects any leading CSS whitespace.
                let violation = if self.expectation.is_always() {
                    !(first == Some(b' ') && !second.is_some_and(is_css_whitespace_byte))
                } else {
                    first.is_some_and(is_css_whitespace_byte)
                };
                if !violation {
                    continue;
                }
                let message = opening_brace_message("space", "after", self.expectation);
                let offset = (open + 1).min(source.len());
                let first_child = node.children[0];
                let raw_start = open + 1;
                let raw_end = (tree.nodes[first_child].start as usize).max(raw_start);
                let raw = source.get(raw_start..raw_end).unwrap_or("");
                let leading = raw
                    .as_bytes()
                    .iter()
                    .take_while(|&&b| is_css_whitespace_byte(b))
                    .count();
                // Replace only the leading whitespace run; a non-whitespace remainder such
                // as a stray semicolon stays in place after the wanted space.
                let mut new_raw = String::new();
                if self.expectation.is_always() {
                    new_raw.push(' ');
                }
                new_raw.push_str(&raw[leading..]);
                let fix = Fix::single(span(raw_start, raw_end), new_raw);
                ctx.report_with_fix(Self::NAME, point(offset), message, Some(fix));
            }
        }
    }
}

crate::impl_rule_runner!(StylisticBlockOpeningBraceSpaceAfter, run_once);

// ---- Upstream testRule conformance tests ----

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::StylisticBlockOpeningBraceSpaceAfter;
    use crate::rules::stylistic::block_closing_brace_space_before::test_support::{
        reject_partial_warnings, test_with_extra_rules,
    };
    use crate::tester::{Tester, reject_start, reject_warnings};

    const NAME: &str = StylisticBlockOpeningBraceSpaceAfter::NAME;

    #[test]
    fn css_always() {
        let pass: &[&str] = &[
            "@import url(x.css)",
            "a { color: pink; }",
            "@media print { a { color: pink; } }",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a {color: pink; }",
                Some("a { color: pink; }"),
                "Expected single space after \"{\"",
                (1, 4),
            ),
            reject_start(
                "a {;\ncolor: pink; }",
                Some("a { ;\ncolor: pink; }"),
                "Expected single space after \"{\"",
                (1, 4),
            ),
            reject_start(
                "a {\n; color: pink; }",
                Some("a { ; color: pink; }"),
                "Expected single space after \"{\"",
                (1, 4),
            ),
            reject_start(
                "a {  color: pink; }",
                Some("a { color: pink; }"),
                "Expected single space after \"{\"",
                (1, 4),
            ),
            reject_start(
                "a {\tcolor: pink; }",
                Some("a { color: pink; }"),
                "Expected single space after \"{\"",
                (1, 4),
            ),
            reject_start(
                "a {\ncolor: pink; }",
                Some("a { color: pink; }"),
                "Expected single space after \"{\"",
                (1, 4),
            ),
            reject_start(
                "a {\r\ncolor: pink; }",
                Some("a { color: pink; }"),
                "Expected single space after \"{\"",
                (1, 4),
            ),
            reject_start(
                "@media print {\na { color: pink; } }",
                Some("@media print { a { color: pink; } }"),
                "Expected single space after \"{\"",
                (1, 15),
            ),
            reject_start(
                "@media print { a {\ncolor: pink; } }",
                Some("@media print { a { color: pink; } }"),
                "Expected single space after \"{\"",
                (1, 19),
            ),
            reject_start(
                "@media print { a {\r\ncolor: pink; } }",
                Some("@media print { a { color: pink; } }"),
                "Expected single space after \"{\"",
                (1, 19),
            ),
            reject_start(
                "a {/*comment*/ color: pink; }",
                Some("a { /*comment*/ color: pink; }"),
                "Expected single space after \"{\"",
                (1, 4),
            ),
        ];
        Tester::new(NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn css_never() {
        let pass: &[&str] = &["a {color: pink; }", "@media print {a {color: pink; } }"];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a { color: pink; }",
                Some("a {color: pink; }"),
                "Unexpected whitespace after \"{\"",
                (1, 4),
            ),
            reject_start(
                "a { ; color: pink; }",
                Some("a {; color: pink; }"),
                "Unexpected whitespace after \"{\"",
                (1, 4),
            ),
            reject_start(
                "a {  color: pink; }",
                Some("a {color: pink; }"),
                "Unexpected whitespace after \"{\"",
                (1, 4),
            ),
            reject_start(
                "a {\tcolor: pink; }",
                Some("a {color: pink; }"),
                "Unexpected whitespace after \"{\"",
                (1, 4),
            ),
            reject_start(
                "a {\ncolor: pink; }",
                Some("a {color: pink; }"),
                "Unexpected whitespace after \"{\"",
                (1, 4),
            ),
            reject_start(
                "a {\r\ncolor: pink; }",
                Some("a {color: pink; }"),
                "Unexpected whitespace after \"{\"",
                (1, 4),
            ),
            reject_start(
                "@media print {\na {color: pink; } }",
                Some("@media print {a {color: pink; } }"),
                "Unexpected whitespace after \"{\"",
                (1, 15),
            ),
            reject_start(
                "@media print {a {\ncolor: pink; } }",
                Some("@media print {a {color: pink; } }"),
                "Unexpected whitespace after \"{\"",
                (1, 18),
            ),
            reject_start(
                "a { /*comment*/ color: pink; }",
                Some("a {/*comment*/ color: pink; }"),
                "Unexpected whitespace after \"{\"",
                (1, 4),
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
            "@media print { a { color: pink; } }",
            "a {\ncolor: pink; }",
            "a {\r\ncolor: pink; }",
            "a {color:\npink; }",
            "@media print {a {color:\npink; } }",
            "@media print{a {color:\npink; } }",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a {color: pink; }",
                Some("a { color: pink; }"),
                "Expected single space after \"{\" of a single-line block",
                (1, 4),
            ),
            reject_start(
                "a {  color: pink; }",
                Some("a { color: pink; }"),
                "Expected single space after \"{\" of a single-line block",
                (1, 4),
            ),
            reject_start(
                "a {\tcolor: pink; }",
                Some("a { color: pink; }"),
                "Expected single space after \"{\" of a single-line block",
                (1, 4),
            ),
            reject_start(
                "@media print {\ta { color: pink; } }",
                Some("@media print { a { color: pink; } }"),
                "Expected single space after \"{\" of a single-line block",
                (1, 15),
            ),
            reject_start(
                "@media print { a {\tcolor: pink; } }",
                Some("@media print { a { color: pink; } }"),
                "Expected single space after \"{\" of a single-line block",
                (1, 19),
            ),
        ];
        Tester::new(NAME, json!(["always-single-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn css_never_single_line() {
        let pass: &[&str] = &[
            "a {color: pink; }",
            "@media print {a {color: pink; } }",
            "a { color:\npink; }",
            "@media print { a { color:\npink; } }",
            "@media print { a\n{color: pink; } }",
            "@media print { a\r\n{color: pink; } }",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a { color: pink; }",
                Some("a {color: pink; }"),
                "Unexpected whitespace after \"{\" of a single-line block",
                (1, 4),
            ),
            reject_start(
                "a {  color: pink; }",
                Some("a {color: pink; }"),
                "Unexpected whitespace after \"{\" of a single-line block",
                (1, 4),
            ),
            reject_start(
                "a {\tcolor: pink; }",
                Some("a {color: pink; }"),
                "Unexpected whitespace after \"{\" of a single-line block",
                (1, 4),
            ),
            reject_start(
                "@media print { a {color: pink; } }",
                Some("@media print {a {color: pink; } }"),
                "Unexpected whitespace after \"{\" of a single-line block",
                (1, 15),
            ),
            reject_start(
                "@media print {a { color: pink; } }",
                Some("@media print {a {color: pink; } }"),
                "Unexpected whitespace after \"{\" of a single-line block",
                (1, 18),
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
            "@media print { a { color: pink;\nbackground: orange } }",
            "a {color: pink; }",
            "@media print {a {color: pink; } }",
            "a { color: pink; }",
            "a {  color: pink; }",
            "a {\tcolor: pink; }",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a {color: pink;\nbackground: orange; }",
                Some("a { color: pink;\nbackground: orange; }"),
                "Expected single space after \"{\" of a multi-line block",
                (1, 4),
            ),
            reject_start(
                "a {  color: pink;\nbackground: orange; }",
                Some("a { color: pink;\nbackground: orange; }"),
                "Expected single space after \"{\" of a multi-line block",
                (1, 4),
            ),
            reject_start(
                "a {\tcolor: pink;\nbackground: orange; }",
                Some("a { color: pink;\nbackground: orange; }"),
                "Expected single space after \"{\" of a multi-line block",
                (1, 4),
            ),
            reject_start(
                "a {\ncolor: pink;\nbackground: orange; }",
                Some("a { color: pink;\nbackground: orange; }"),
                "Expected single space after \"{\" of a multi-line block",
                (1, 4),
            ),
            reject_start(
                "a {\r\ncolor: pink;\r\nbackground: orange; }",
                Some("a { color: pink;\r\nbackground: orange; }"),
                "Expected single space after \"{\" of a multi-line block",
                (1, 4),
            ),
            reject_start(
                "@media print\n{a { color: pink;\nbackground: orange; } }",
                Some("@media print\n{ a { color: pink;\nbackground: orange; } }"),
                "Expected single space after \"{\" of a multi-line block",
                (2, 2),
            ),
            reject_start(
                "@media print { a\n{color: pink;\nbackground: orange; } }",
                Some("@media print { a\n{ color: pink;\nbackground: orange; } }"),
                "Expected single space after \"{\" of a multi-line block",
                (2, 2),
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
            "@media print {a\n{color: pink;\nbackground: orange } }",
            "@media print {a\r\n{color: pink;\r\nbackground: orange } }",
            "a { color: pink; }",
            "@media print { a { color: pink; } }",
            "a {  color: pink; }",
            "a {\tcolor: pink; }",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a { color: pink;\nbackground: orange; }",
                Some("a {color: pink;\nbackground: orange; }"),
                "Unexpected whitespace after \"{\" of a multi-line block",
                (1, 4),
            ),
            reject_start(
                "a {\n;\ncolor: pink; }",
                Some("a {;\ncolor: pink; }"),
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
                "a {\tcolor: pink;\r\nbackground: orange; }",
                Some("a {color: pink;\r\nbackground: orange; }"),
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
                "@media print\n{ a {color: pink;\nbackground: orange; } }",
                Some("@media print\n{a {color: pink;\nbackground: orange; } }"),
                "Unexpected whitespace after \"{\" of a multi-line block",
                (2, 2),
            ),
            reject_start(
                "@media print{a\n{ color: pink;\nbackground: orange; } }",
                Some("@media print{a\n{color: pink;\nbackground: orange; } }"),
                "Unexpected whitespace after \"{\" of a multi-line block",
                (2, 2),
            ),
        ];
        Tester::new(NAME, json!(["never-multi-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn css_always_ignore_at_rules() {
        let pass: &[&str] = &[
            "a { color: pink; }",
            "@media print { a { color: pink; } }",
            "@media print {\na { color: pink; } }",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[reject_start(
            "@media print {\n  a {color: pink; } }",
            Some("@media print {\n  a { color: pink; } }"),
            "Expected single space after \"{\"",
            (2, 6),
        )];
        Tester::new(NAME, json!(["always",{"ignore":["at-rules"]}]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn css_always_multi_line_extra_block_closing_brace_newline_before() {
        let pass: &[&str] = &[];
        let fail: &[crate::tester::FailCase<'_>] = &[reject_warnings(
            "@media screen{\na{b:c;d:e}\n}",
            Some("@media screen{ a{ b:c;d:e\n}\n}"),
            vec![
                (
                    "Expected newline before \"}\" (@stylistic/block-closing-brace-newline-before)",
                    (2, 9, 2, 10),
                ),
                (
                    "Expected single space after \"{\" of a multi-line block (@stylistic/block-opening-brace-space-after)",
                    (1, 15, 1, 16),
                ),
            ],
        )];
        let rules = json!({
            "@stylistic/block-opening-brace-space-after": ["always-multi-line"],
            "@stylistic/block-closing-brace-newline-before": "always"
        });
        test_with_extra_rules(rules, None, pass, fail);
    }

    #[test]
    fn css_always_single_line_extra_block_opening_brace_newline_before() {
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
            "@stylistic/block-opening-brace-space-after": ["always-single-line"],
            "@stylistic/block-opening-brace-newline-before": "always-single-line"
        });
        test_with_extra_rules(rules, None, pass, fail);
    }

    #[test]
    fn scss_never() {
        let pass: &[&str] = &[];
        let fail: &[crate::tester::FailCase<'_>] = &[reject_partial_warnings(
            "@media (min-width: 100px // c\n\t) { a { color: red; } }",
            Some("@media (min-width: 100px // c\n\t) {a {color: red; } }"),
            vec![
                ("Unexpected whitespace after \"{\"", (2, 9)),
                ("Unexpected whitespace after \"{\"", (2, 5)),
            ],
        )];
        Tester::new(
            "@stylistic/scss/block-opening-brace-space-after",
            json!(["never"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }
}
