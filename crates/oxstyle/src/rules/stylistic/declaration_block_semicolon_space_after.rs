//! Requires a single space or disallows whitespace after declaration semicolons
//! (`@stylistic/declaration-block-semicolon-space-after`).
//!
//! # Checked Constructs
//!
//! 1. Semicolons closing declarations inside rule and at-rule blocks; the final
//!    semicolon of a block is ignored.
//! 2. `always` and `never` apply to every semicolon, while the
//!    `always-single-line` and `never-single-line` forms apply only inside
//!    single-line blocks.
//! 3. The fix replaces the leading CSS-whitespace run between the semicolon and
//!    the next node, preserving any following text.

use serde_json::Value;

use super::common::{Tree, point, span, tree};
use super::declaration_block_semicolon_newline_after::{
    block_is_single_line, declaration_semicolon, is_css_whitespace_byte,
    is_last_node_without_semicolon, leading_whitespace_len, logical_next_node,
    parent_allows_declarations,
};
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Requires a single space or disallows whitespace after declaration semicolons.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/declaration-block-semicolon-space-after/README.md>
    ///
    /// ### What it does
    ///
    /// Enforces a single space after each declaration semicolon under `"always"`,
    /// no whitespace under `"never"`, and the same expectations inside
    /// single-line blocks only under `"always-single-line"` and
    /// `"never-single-line"`. The final semicolon of a block is ignored.
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to keep spacing after semicolons consistent. Single-line
    /// forms only constrain blocks whose braces stay on one line.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for `"always"`:
    /// ```css
    /// a { color: pink;top: 0; }
    /// ```
    ///
    /// Examples of **correct** code for `"always"`:
    /// ```css
    /// a { color: pink; top: 0; }
    /// ```
    "@stylistic/declaration-block-semicolon-space-after", style, fix = fix;
    #[derive(Debug, Clone, Copy)]
    pub struct StylisticDeclarationBlockSemicolonSpaceAfter {
        /// Configured option (`"always"`, `"never"`, `"always-single-line"` or
        /// `"never-single-line"`).
        expectation: Expectation,
    }
}

/// Primary option of [`StylisticDeclarationBlockSemicolonSpaceAfter`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Expectation {
    /// Require a single space after every semicolon.
    Always,
    /// Disallow whitespace after every semicolon.
    Never,
    /// Require a single space after semicolons in single-line blocks.
    AlwaysSingleLine,
    /// Disallow whitespace after semicolons in single-line blocks.
    NeverSingleLine,
}

impl Expectation {
    /// Whether the option asks for a single space.
    fn is_always(self) -> bool {
        matches!(self, Self::Always | Self::AlwaysSingleLine)
    }

    /// Whether the option applies only to single-line blocks.
    fn is_single_line(self) -> bool {
        matches!(self, Self::AlwaysSingleLine | Self::NeverSingleLine)
    }
}

impl CssRule for StylisticDeclarationBlockSemicolonSpaceAfter {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let expectation = match primary?.as_str()? {
            "always" => Expectation::Always,
            "never" => Expectation::Never,
            "always-single-line" => Expectation::AlwaysSingleLine,
            "never-single-line" => Expectation::NeverSingleLine,
            _ => return None,
        };
        Some(Self { expectation })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        let source = tree.source;
        for id in 1..tree.nodes.len() {
            let node = &tree.nodes[id];
            if !node.is_declaration() || node.open_brace.is_some() {
                continue;
            }
            let Some(parent_id) = node.parent else {
                continue;
            };
            if !parent_allows_declarations(ctx, &tree.nodes[parent_id]) {
                continue;
            }
            let Some(semi) = declaration_semicolon(&tree, id, ctx.syntax) else {
                continue;
            };
            if !semi.synthetic && is_last_node_without_semicolon(&tree, id) {
                continue;
            }
            if self.expectation.is_single_line() && !block_is_single_line(&tree, parent_id) {
                continue;
            }
            let Some((next_id, next_start)) = logical_next_node(&tree, id, &semi) else {
                continue;
            };
            let run_range = (next_start, tree.nodes[next_id].start as usize);
            let run = source.get(run_range.0..run_range.1).unwrap_or("");
            let always = self.expectation.is_always();
            let violates = if always {
                source_after_semicolon_not_single_space(run, &tree, next_id)
            } else {
                run.as_bytes()
                    .first()
                    .is_some_and(|b| is_css_whitespace_byte(*b))
            };
            if !violates {
                continue;
            }
            let message = match self.expectation {
                Expectation::Always => "Expected single space after \";\"".to_string(),
                Expectation::Never => "Unexpected whitespace after \";\"".to_string(),
                Expectation::AlwaysSingleLine => {
                    "Expected single space after \";\" in a single-line declaration block"
                        .to_string()
                }
                Expectation::NeverSingleLine => {
                    "Unexpected whitespace after \";\" in a single-line declaration block"
                        .to_string()
                }
            };
            // Replace only the leading CSS whitespace so any following text in
            // the run stays where the file put it.
            let lead_len = leading_whitespace_len(run);
            let rest = &run[lead_len..];
            let replacement = if always {
                format!(" {rest}")
            } else {
                rest.to_owned()
            };
            let fix = Some(Fix::single(span(run_range.0, run_range.1), replacement));
            ctx.report_with_fix(Self::NAME, point(semi.pos + 1), message, fix);
        }
    }
}

crate::impl_rule_runner!(StylisticDeclarationBlockSemicolonSpaceAfter, run_once);

/// Whether the text after a semicolon is not exactly one space. An empty run
/// reads the first characters of the next node because the semicolon abuts it.
fn source_after_semicolon_not_single_space(run: &str, tree: &Tree<'_>, next_id: usize) -> bool {
    let bytes = run.as_bytes();
    let first = bytes.first().copied();
    let (first, second) = match first {
        Some(b) => (b, bytes.get(1).copied()),
        None => {
            let node = &tree.nodes[next_id];
            let text = node.text.as_bytes();
            (text.first().copied().unwrap_or(0), text.get(1).copied())
        }
    };
    if first != b' ' {
        return true;
    }
    match second {
        None => false,
        Some(b) => is_css_whitespace_byte(b),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::StylisticDeclarationBlockSemicolonSpaceAfter;
    use crate::tester::{Tester, reject, reject_messages, reject_start};

    const NAME: &str = StylisticDeclarationBlockSemicolonSpaceAfter::NAME;

    const EXPECTEDAFTER: &str = "Expected single space after \";\"";
    const REJECTEDAFTER: &str = "Unexpected whitespace after \";\"";
    const EXPECTEDAFTERSINGLELINE: &str =
        "Expected single space after \";\" in a single-line declaration block";
    const REJECTEDAFTERSINGLELINE: &str =
        "Unexpected whitespace after \";\" in a single-line declaration block";

    #[test]
    fn stylelint_always() {
        let pass: &[&str] = &[
            "a {\n\tcolor: pink\n\t/* c */\n}",
            "a { color: pink; }",
            "a::before { content: \";a\"; }",
            "a { color: pink; top: 0;}",
            "a { color: pink; top: 0}",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a { color: pink;top: 0; }",
                "a { color: pink; top: 0; }",
                EXPECTEDAFTER,
                (1, 17),
            ),
            reject_start(
                "a { color: pink;  top: 0; }",
                "a { color: pink; top: 0; }",
                EXPECTEDAFTER,
                (1, 17),
            ),
            reject_start(
                "a { color: pink;\ntop: 0; }",
                "a { color: pink; top: 0; }",
                EXPECTEDAFTER,
                (1, 17),
            ),
            reject_start(
                "a { color: pink;\r\ntop: 0; }",
                "a { color: pink; top: 0; }",
                EXPECTEDAFTER,
                (1, 17),
            ),
            reject_start(
                "a { color: pink;\ttop: 0; }",
                "a { color: pink; top: 0; }",
                EXPECTEDAFTER,
                (1, 17),
            ),
            reject_start(
                "a { color: pink;;top: 0; }",
                "a { color: pink; ;top: 0; }",
                EXPECTEDAFTER,
                (1, 17),
            ),
            reject_start(
                "a { color: pink;\n; top: 0; }",
                "a { color: pink; ; top: 0; }",
                EXPECTEDAFTER,
                (1, 17),
            ),
        ];
        Tester::new(NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_never() {
        let pass: &[&str] = &[
            "a { color: pink /* c */ }",
            "color: pink;",
            "a { color: pink;}",
            "a::before { content: \";a\";}",
            "a { color: pink;top: 0;}",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a { color: pink;\n top: 0;  }",
                "a { color: pink;top: 0;  }",
                REJECTEDAFTER,
                (1, 17),
            ),
            reject_start(
                "a { color: pink; top: 0; }",
                "a { color: pink;top: 0; }",
                REJECTEDAFTER,
                (1, 17),
            ),
            reject_start(
                "a { color: pink; ; top: 0; }",
                "a { color: pink;; top: 0; }",
                REJECTEDAFTER,
                (1, 17),
            ),
        ];
        Tester::new(NAME, json!(["never"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_always_single_line() {
        let pass: &[&str] = &[
            "a { color: pink; }",
            "a::before { content: \";a\"; }",
            "a { color: pink; top: 0;}",
            "a,\nb { color: pink; top: 0; }",
            "a,\r\nb { color: pink; top: 0; }",
            "a {\n  color: pink;\n  top: 0;\n}",
            "a {\r\n  color: pink;\r\n  top: 0;\r\n}",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a { color: pink;top: 0\u{c}}",
                "a { color: pink; top: 0\u{c}}",
                EXPECTEDAFTERSINGLELINE,
                (1, 17),
            ),
            reject_start(
                "a { color: pink;top: 0; }",
                "a { color: pink; top: 0; }",
                EXPECTEDAFTERSINGLELINE,
                (1, 17),
            ),
            reject_start(
                "a,\nb { color: pink;top: 0; }",
                "a,\nb { color: pink; top: 0; }",
                EXPECTEDAFTERSINGLELINE,
                (2, 17),
            ),
            reject_start(
                "a,\r\nb { color: pink;top: 0; }",
                "a,\r\nb { color: pink; top: 0; }",
                EXPECTEDAFTERSINGLELINE,
                (2, 17),
            ),
            reject_start(
                "a { color: pink;  top: 0; }",
                "a { color: pink; top: 0; }",
                EXPECTEDAFTERSINGLELINE,
                (1, 17),
            ),
            reject_start(
                "a { color: pink;\ttop: 0; }",
                "a { color: pink; top: 0; }",
                EXPECTEDAFTERSINGLELINE,
                (1, 17),
            ),
        ];
        Tester::new(NAME, json!(["always-single-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_never_single_line() {
        let pass: &[&str] = &[
            "a { color: pink; }",
            "a::before { content: \"; a\"; }",
            "a { color: pink;top: 0; }",
            "a,\nb { color: pink;top: 0; }",
            "a {\n  color: pink; top: 0;\n}",
            "a {\r\n  color: pink; top: 0;\r\n}",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a { color: pink; top: 0; }",
                "a { color: pink;top: 0; }",
                REJECTEDAFTERSINGLELINE,
                (1, 17),
            ),
            reject_start(
                "a,\nb { color: pink; top: 0; }",
                "a,\nb { color: pink;top: 0; }",
                REJECTEDAFTERSINGLELINE,
                (2, 17),
            ),
            reject_start(
                "a,\r\nb { color: pink; top: 0; }",
                "a,\r\nb { color: pink;top: 0; }",
                REJECTEDAFTERSINGLELINE,
                (2, 17),
            ),
            reject_start(
                "a { color: pink;  top: 0; }",
                "a { color: pink;top: 0; }",
                REJECTEDAFTERSINGLELINE,
                (1, 17),
            ),
            reject_start(
                "a { color: pink;\ttop: 0; }",
                "a { color: pink;top: 0; }",
                REJECTEDAFTERSINGLELINE,
                (1, 17),
            ),
        ];
        Tester::new(NAME, json!(["never-single-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_always_html() {
        let pass: &[&str] = &[
            "<div style=\"color: pink; top: 0;\">x</div>",
            "<div style=\"color: pink\">x</div>",
            "<div style=\"\">x</div>",
            "<span :style=\"{ color: 'pink' }\">x</span>",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "<div style=\"color: pink;top: 0;\">x</div>",
                "<div style=\"color: pink; top: 0;\">x</div>",
                EXPECTEDAFTER,
                (1, 25),
            ),
            reject_start(
                "<template>\n\t<span style=\"padding: 2px;margin: 1px;\">broken</span>\n</template>",
                "<template>\n\t<span style=\"padding: 2px; margin: 1px;\">broken</span>\n</template>",
                EXPECTEDAFTER,
                (2, 28),
            ),
            {
                let mut case = reject_messages(
                    "<div style=\"color: pink;top: 0;\">x</div>\n<style>a { color: pink;top: 0; }</style>",
                    "<div style=\"color: pink; top: 0;\">x</div>\n<style>a { color: pink; top: 0; }</style>",
                    vec![EXPECTEDAFTER.to_string(), EXPECTEDAFTER.to_string()],
                );
                case.warnings[0].span = Some(((1, 25), None));
                case.warnings[1].span = Some(((2, 24), None));
                case
            },
        ];
        Tester::new(NAME, json!(["always"]), pass, fail)
            .with_custom_syntax("postcss-html")
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_always_scss() {
        let pass: &[&str] = &[
            "a {\n\tfont: 12px\n\t{ family: serif; }\n\ttop: 0;\n}",
            "a { font: 12px { family: serif; }; top: 0; }",
            "$a: 1;$b: 2;",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[];
        Tester::new(
            "@stylistic/scss/declaration-block-semicolon-space-after",
            json!(["always"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }

    #[test]
    fn stylelint_always_scss_no_space_behind_a_semicolon_standing_on_the() {
        let pass: &[&str] = &[];
        let fail: &[crate::tester::FailCase<'_>] = &[reject_start(
            "a { color: red // c\n;\ntop: 0;\n}",
            "a { color: red // c\n; top: 0;\n}",
            EXPECTEDAFTER,
            (2, 2),
        )];
        Tester::new(
            "@stylistic/scss/declaration-block-semicolon-space-after",
            json!(["always"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }

    #[test]
    fn stylelint_always_scss_html() {
        let pass: &[&str] = &["<style lang=\"scss\">$a: 1;$b: 2;</style>"];
        let fail: &[crate::tester::FailCase<'_>] = &[];
        Tester::new(
            "@stylistic/scss/declaration-block-semicolon-space-after",
            json!(["always"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-html")
        .test();
    }

    #[test]
    fn stylelint_never_less() {
        let pass: &[&str] = &[];
        let fail: &[crate::tester::FailCase<'_>] = &[reject(
            "a {\n\tcolor: pink // ;\n\t;\n\ttop: 0;\n}",
            "a {\n\tcolor: pink // ;\n\t;top: 0;\n}",
            REJECTEDAFTER,
            (3, 3, 3, 4),
        )];
        Tester::new(
            "@stylistic/less/declaration-block-semicolon-space-after",
            json!(["never"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-less")
        .with_fix(true)
        .test();
    }
}
