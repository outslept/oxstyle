//! Requires or disallows a line break before declaration semicolons
//! (`@stylistic/declaration-block-semicolon-newline-before`).
//!
//! # Checked Constructs
//!
//! 1. Semicolons closing declarations inside rule and at-rule blocks, including
//!    the synthetic SCSS/Less semicolon after an inline comment.
//! 2. `always` requires a line break before every semicolon, `always-multi-line`
//!    asks for it inside multi-line blocks only, and `never-multi-line` forbids
//!    whitespace before semicolons in multi-line blocks.
//! 3. Escapes are masked before measuring the whitespace run, so `\ ` is a value
//!    character rather than a run.
//! 4. Fixes are refused where moving `;` would put it inside an inline comment or
//!    change the character escaped by a trailing backslash.

use serde_json::Value;

use super::common::{line_break, point, span, tree};
use super::declaration_block_semicolon_newline_after::{
    block_is_single_line, declaration_semicolon, has_line_comment_before_semicolon,
    is_css_whitespace_byte, is_last_node_without_semicolon, keeps_escaped_character, mask_escapes,
    parent_allows_declarations, trailing_css_whitespace_len,
};
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Requires or disallows a line break before declaration semicolons.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/declaration-block-semicolon-newline-before/README.md>
    ///
    /// ### What it does
    ///
    /// Enforces a line break before each declaration semicolon under `"always"`,
    /// inside multi-line blocks under `"always-multi-line"`, or no whitespace
    /// before it inside multi-line blocks under `"never-multi-line"`.
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to keep the placement of semicolons consistent. The
    /// multi-line forms put the semicolon on its own indented line before it,
    /// while `"never-multi-line"` keeps it on the value's line.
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
    /// a { color: pink
    /// ; }
    /// ```
    "@stylistic/declaration-block-semicolon-newline-before", style, fix = fix;
    #[derive(Debug, Clone, Copy)]
    pub struct StylisticDeclarationBlockSemicolonNewlineBefore {
        /// Configured option (`"always"`, `"always-multi-line"` or `"never-multi-line"`).
        expectation: Expectation,
    }
}

/// Primary option of [`StylisticDeclarationBlockSemicolonNewlineBefore`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Expectation {
    /// Require a line break before every semicolon.
    Always,
    /// Require a line break before semicolons in multi-line blocks.
    AlwaysMultiLine,
    /// Disallow whitespace before semicolons in multi-line blocks.
    NeverMultiLine,
}

impl CssRule for StylisticDeclarationBlockSemicolonNewlineBefore {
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
        let tree = tree(ctx);
        let source = tree.source;
        let lb = line_break(ctx, source);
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
            if matches!(
                self.expectation,
                Expectation::AlwaysMultiLine | Expectation::NeverMultiLine
            ) && block_is_single_line(&tree, parent_id)
            {
                continue;
            }
            let text_before = source.get(node.start as usize..semi.pos).unwrap_or("");
            let masked = mask_escapes(text_before);
            let decl = node.decl();
            let prop = decl.as_ref().map_or("", |d| d.prop);
            let colon_pos = text_before.find(':').map(|i| node.start as usize + i);
            let after_colon = colon_pos
                .and_then(|colon| source.get(colon + 1..semi.pos))
                .unwrap_or("");
            let is_custom = prop.starts_with("--");
            // A custom property whose whole value is the single space behind
            // its colon keeps that space; it is not trailing whitespace before
            // the semicolon.
            if self.expectation == Expectation::NeverMultiLine && is_custom && after_colon == " " {
                continue;
            }
            let always = !matches!(self.expectation, Expectation::NeverMultiLine);
            let run_len = trailing_css_whitespace_len(text_before);
            // Escapes are masked so `\ ` is a value character, not whitespace;
            // `always` allows indentation between the line break and `;`.
            let violates = if always {
                !before_allowing_indentation(&masked)
            } else {
                masked
                    .as_bytes()
                    .last()
                    .is_some_and(|b| is_css_whitespace_byte(*b))
            };
            if !violates {
                continue;
            }
            let message = match self.expectation {
                Expectation::Always => "Expected newline before \";\"".to_string(),
                Expectation::AlwaysMultiLine => {
                    "Expected newline before \";\" in a multi-line declaration block".to_string()
                }
                Expectation::NeverMultiLine => {
                    "Unexpected whitespace before \";\" in a multi-line declaration block"
                        .to_string()
                }
            };
            let whitespace = if always { lb } else { "" };
            // A synthetic semicolon sits on the line after its inline comment,
            // and rewriting across a line comment could pull `;` into it. The
            // escaped-character guard keeps a trailing backslash's escapee.
            let fixable = !semi.synthetic
                && !has_line_comment_before_semicolon(
                    source,
                    node.start as usize,
                    semi.pos,
                    ctx.syntax != oxc_css_parser::Syntax::Css,
                )
                && keeps_escaped_character(text_before, &masked, whitespace);
            let mut replacement = if always {
                lb.to_string()
            } else {
                String::new()
            };
            if !always && is_custom && horizontal_spaces_only(after_colon) {
                replacement = " ".to_string();
            }
            let fix = fixable
                .then(|| Fix::single(span(semi.pos - run_len, semi.pos), replacement.clone()));
            ctx.report_with_fix(Self::NAME, point(semi.pos - 1), message, fix);
        }
    }
}

crate::impl_rule_runner!(StylisticDeclarationBlockSemicolonNewlineBefore, run_once);

/// Whether the text before the semicolon has a line break behind any trailing
/// spaces or tabs, matching Stylelint's `beforeAllowingIndentation`.
fn before_allowing_indentation(masked: &str) -> bool {
    let bytes = masked.as_bytes();
    let mut i = bytes.len();
    while i > 0 {
        let b = bytes[i - 1];
        if b == b' ' || b == b'\t' {
            i -= 1;
            continue;
        }
        return b == b'\n';
    }
    false
}

/// Whether the custom property's value contains only horizontal spaces, which
/// keeps one space behind the colon when `never` removes the run before `;`.
fn horizontal_spaces_only(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b == b' ' || b == b'\t')
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::StylisticDeclarationBlockSemicolonNewlineBefore;
    use crate::tester::{Tester, reject_messages, reject_start};

    const NAME: &str = StylisticDeclarationBlockSemicolonNewlineBefore::NAME;

    const EXPECTEDBEFORE: &str = "Expected newline before \";\"";
    const EXPECTEDBEFOREMULTILINE: &str =
        "Expected newline before \";\" in a multi-line declaration block";
    const REJECTEDBEFOREMULTILINE: &str =
        "Unexpected whitespace before \";\" in a multi-line declaration block";

    #[test]
    fn stylelint_always() {
        let pass: &[&str] = &[
            "a { color: pink /* c */ }",
            "a {\n\tcolor: pink\n\t/* c */\n\t/* d */\n}",
            "a {--a:\n;}",
            "a {\n\t--a:\n;\n}",
            "color: pink\n;",
            "a { color: pink\n; }",
            "a { color: pink\n\n; }",
            "a::before { content: \";a\"\n; }",
            "a { color: pink\n;top: 0 }",
            "a { color: pink\n;top: 0}",
            "a { color: pink\r\n;top: 0}",
            "a { color: pink\r\n\r\n;top: 0}",
            "a,\nb { color: pink\n;top: 0}",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a { color: pink; b {} }",
                "a { color: pink\n; b {} }",
                EXPECTEDBEFORE,
                (1, 15),
            ),
            reject_start("a {--a:;}", "a {--a:\n;}", EXPECTEDBEFORE, (1, 7)),
            reject_start(
                "a {\n\t--a:;\n}",
                "a {\n\t--a:\n;\n}",
                EXPECTEDBEFORE,
                (2, 5),
            ),
            reject_start(
                "a { color: pink;top: 0 }",
                "a { color: pink\n;top: 0 }",
                EXPECTEDBEFORE,
                (1, 15),
            ),
            reject_start(
                "a { color: pink ;top: 0 }",
                "a { color: pink\n;top: 0 }",
                EXPECTEDBEFORE,
                (1, 16),
            ),
            reject_start(
                "a { color: pink  ;top: 0 }",
                "a { color: pink\n;top: 0 }",
                EXPECTEDBEFORE,
                (1, 17),
            ),
            reject_start(
                "a { color: pink\t;top: 0 }",
                "a { color: pink\n;top: 0 }",
                EXPECTEDBEFORE,
                (1, 16),
            ),
            reject_start(
                "a { color: pink\t ;top: 0 }",
                "a { color: pink\n;top: 0 }",
                EXPECTEDBEFORE,
                (1, 17),
            ),
            reject_start(
                "a { color: pink/*comment*/;top: 0 }",
                "a { color: pink/*comment*/\n;top: 0 }",
                EXPECTEDBEFORE,
                (1, 26),
            ),
            reject_start(
                "a { color: pink/*comment*/ ;top: 0 }",
                "a { color: pink/*comment*/\n;top: 0 }",
                EXPECTEDBEFORE,
                (1, 27),
            ),
            reject_start(
                "a { color: pink !important; }",
                "a { color: pink !important\n; }",
                EXPECTEDBEFORE,
                (1, 26),
            ),
            reject_start(
                "a { color: pink!important; }",
                "a { color: pink!important\n; }",
                EXPECTEDBEFORE,
                (1, 25),
            ),
            reject_start(
                "a { color: pink !IMPORTANT ; }",
                "a { color: pink !IMPORTANT\n; }",
                EXPECTEDBEFORE,
                (1, 27),
            ),
            reject_start(
                "a { color: pink /* c */ !important; }",
                "a { color: pink /* c */ !important\n; }",
                EXPECTEDBEFORE,
                (1, 34),
            ),
            reject_start(
                "a { color: pink !important /* c */; }",
                "a { color: pink !important /* c */\n; }",
                EXPECTEDBEFORE,
                (1, 34),
            ),
            reject_start(
                "a { --x: 1 !important; }",
                "a { --x: 1 !important\n; }",
                EXPECTEDBEFORE,
                (1, 21),
            ),
            reject_start(
                "a { color: red \\ ; }",
                "a { color: red \\ \n; }",
                EXPECTEDBEFORE,
                (1, 17),
            ),
        ];
        Tester::new(NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_always_multi_line() {
        let pass: &[&str] = &[
            "a {\n\t--a:\n;\n}",
            "color: pink\n;",
            "a {\ncolor: pink\n; }",
            "a::before {\ncontent: \";a\"\n; }",
            "a::before {\r\ncontent: \";a\"\r\n; }",
            "a {\ncolor: pink\n;top: 0 }",
            "a {\ncolor: pink\n;top: 0}",
            "a {\r\ncolor: pink\r\n;top: 0}",
            "a { color: pink;top: 0; }",
            "a,\nb { color: pink; top: 0}",
            "a,\r\nb { color: pink; top: 0}",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a {\n\t--a:;\n}",
                "a {\n\t--a:\n;\n}",
                EXPECTEDBEFOREMULTILINE,
                (2, 5),
            ),
            reject_start(
                "a {\ncolor: pink;top: 0\n}",
                "a {\ncolor: pink\n;top: 0\n}",
                EXPECTEDBEFOREMULTILINE,
                (2, 11),
            ),
            reject_start(
                "a {\ncolor: pink ;top: 0\n}",
                "a {\ncolor: pink\n;top: 0\n}",
                EXPECTEDBEFOREMULTILINE,
                (2, 12),
            ),
            reject_start(
                "a {\ncolor: pink  ;top: 0\n}",
                "a {\ncolor: pink\n;top: 0\n}",
                EXPECTEDBEFOREMULTILINE,
                (2, 13),
            ),
            reject_start(
                "a {\r\ncolor: pink  ;top: 0\r\n}",
                "a {\r\ncolor: pink\r\n;top: 0\r\n}",
                EXPECTEDBEFOREMULTILINE,
                (2, 13),
            ),
            reject_start(
                "a {\ncolor: pink\t;top: 0\n}",
                "a {\ncolor: pink\n;top: 0\n}",
                EXPECTEDBEFOREMULTILINE,
                (2, 12),
            ),
            reject_start(
                "a {\ncolor: pink/*comment*/;top: 0\n}",
                "a {\ncolor: pink/*comment*/\n;top: 0\n}",
                EXPECTEDBEFOREMULTILINE,
                (2, 22),
            ),
            reject_start(
                "a {\ncolor: pink !important;top: 0\n}",
                "a {\ncolor: pink !important\n;top: 0\n}",
                EXPECTEDBEFOREMULTILINE,
                (2, 22),
            ),
        ];
        Tester::new(NAME, json!(["always-multi-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_never_multi_line() {
        let pass: &[&str] = &[
            "color: pink;",
            "a {\n\t--a:;\n}",
            "a {\n\t--a: ;\n}",
            "a {\ncolor: pink;\n}",
            "a {\r\ncolor: pink;\r\n}",
            "a::before {\ncontent: \";a\";\n}",
            "a {\ncolor: pink;\ntop: 0 }",
            "a {\ncolor: pink;\ntop: 0}",
            "a {\r\ncolor: pink;\r\ntop: 0}",
            "a { color: pink; top: 0; }",
            "a,\nb { color: pink ;top: 0}",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a {\n\tcolor: red \\ \n;\n\ttop: 0;\n}",
                "a {\n\tcolor: red \\ ;\n\ttop: 0;\n}",
                REJECTEDBEFOREMULTILINE,
                (2, 15),
            ),
            reject_start(
                "a {\n\t--a:\n;\n}",
                "a {\n\t--a:;\n}",
                REJECTEDBEFOREMULTILINE,
                (2, 6),
            ),
            reject_start(
                "a {\ncolor: pink\n;top: 0\n}",
                "a {\ncolor: pink;top: 0\n}",
                REJECTEDBEFOREMULTILINE,
                (2, 12),
            ),
            reject_start(
                "a {\ncolor: pink ;top: 0\n}",
                "a {\ncolor: pink;top: 0\n}",
                REJECTEDBEFOREMULTILINE,
                (2, 12),
            ),
            reject_start(
                "a {\r\ncolor: pink ;top: 0\r\n}",
                "a {\r\ncolor: pink;top: 0\r\n}",
                REJECTEDBEFOREMULTILINE,
                (2, 12),
            ),
            reject_start(
                "a {\ncolor: pink  ;top: 0\n}",
                "a {\ncolor: pink;top: 0\n}",
                REJECTEDBEFOREMULTILINE,
                (2, 13),
            ),
            reject_start(
                "a {\ncolor: pink\t;top: 0\n}",
                "a {\ncolor: pink;top: 0\n}",
                REJECTEDBEFOREMULTILINE,
                (2, 12),
            ),
            reject_start(
                "a {\r\ncolor: pink\t;top: 0\r\n}",
                "a {\r\ncolor: pink;top: 0\r\n}",
                REJECTEDBEFOREMULTILINE,
                (2, 12),
            ),
            reject_start(
                "a {\ncolor: pink/*comment*/\n;top: 0\n}",
                "a {\ncolor: pink/*comment*/;top: 0\n}",
                REJECTEDBEFOREMULTILINE,
                (2, 23),
            ),
            reject_start(
                "a {\ncolor: pink/*comment*/ ;top: 0\n}",
                "a {\ncolor: pink/*comment*/;top: 0\n}",
                REJECTEDBEFOREMULTILINE,
                (2, 23),
            ),
            reject_start(
                "a {\ncolor: pink !important\n;top: 0\n}",
                "a {\ncolor: pink !important;top: 0\n}",
                REJECTEDBEFOREMULTILINE,
                (2, 23),
            ),
            reject_start(
                "a {\n\tb: 1px//c\n\t;\n}",
                "a {\n\tb: 1px//c;\n}",
                REJECTEDBEFOREMULTILINE,
                (3, 1),
            ),
            reject_start(
                "a {\n\tcolor: red \\\n;\n\ttop: 0;\n}",
                None,
                REJECTEDBEFOREMULTILINE,
                (2, 14),
            ),
        ];
        Tester::new(NAME, json!(["never-multi-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_always_html() {
        let pass: &[&str] = &[
            "<div style=\"color: pink\n;top: 0\n;\">x</div>",
            "<div style=\"color: pink\">x</div>",
            "<div style=\"\">x</div>",
            "<span :style=\"{ color: 'pink' }\">x</span>",
            "<style>a { color: pink\n;top: 0\n; }</style>",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[{
            let mut case = reject_messages(
                "<div style=\"color: pink;top: 0;\">x</div>",
                "<div style=\"color: pink\n;top: 0\n;\">x</div>",
                vec![EXPECTEDBEFORE.to_string(), EXPECTEDBEFORE.to_string()],
            );
            case.warnings[0].span = Some(((1, 23), None));
            case.warnings[1].span = Some(((1, 30), None));
            case
        }];
        Tester::new(NAME, json!(["always"]), pass, fail)
            .with_custom_syntax("postcss-html")
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_always_scss() {
        let pass: &[&str] = &[
            "a {\n\tfont: 12px\n\t{ family: serif; }\n\ttop: 0\n\t;\n}",
            "a { font: 12px { family: serif; }; top: 0\n; }",
            "$a: 1;$b: 2;",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[];
        Tester::new(
            "@stylistic/scss/declaration-block-semicolon-newline-before",
            json!(["always"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }

    #[test]
    fn stylelint_never_multi_line_scss() {
        let pass: &[&str] = &["a {\n\tfont: 12px\n\t{ family: serif; }\n\ttop: 0;\n}"];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a {\n\tcolor: red // keep me\n\t;\n}",
                None,
                REJECTEDBEFOREMULTILINE,
                (3, 1),
            ),
            reject_start(
                "a {\n\tcolor: red \\// keep me\n\t;\n}",
                None,
                REJECTEDBEFOREMULTILINE,
                (3, 1),
            ),
            reject_start(
                "a {\n\tcolor: red !important // keep me\n\t;\n}",
                None,
                REJECTEDBEFOREMULTILINE,
                (3, 1),
            ),
            reject_start(
                "a {\n\tcolor: red // keep me\n\t\t!important\n\t;\n}",
                "a {\n\tcolor: red // keep me\n\t\t!important;\n}",
                REJECTEDBEFOREMULTILINE,
                (4, 1),
            ),
            reject_start(
                "a {\n\tcolor: red /* keep me */\n\t;\n}",
                "a {\n\tcolor: red /* keep me */;\n}",
                REJECTEDBEFOREMULTILINE,
                (3, 1),
            ),
            reject_start(
                "a {\n\tbackground: url(http://foo.bar/a.png)\n\t;\n}",
                "a {\n\tbackground: url(http://foo.bar/a.png);\n}",
                REJECTEDBEFOREMULTILINE,
                (3, 1),
            ),
            reject_start(
                "a::before {\n\tcontent: \"a//b\"\n\t;\n}",
                "a::before {\n\tcontent: \"a//b\";\n}",
                REJECTEDBEFOREMULTILINE,
                (3, 1),
            ),
        ];
        Tester::new(
            "@stylistic/scss/declaration-block-semicolon-newline-before",
            json!(["never-multi-line"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }

    #[test]
    fn stylelint_always_scss_a_sass_nested_property_with_a_declaration() {
        let pass: &[&str] = &["a {\n\tfont: 12px\n\t{ family: serif; }\n\ttop: 0\n;\n}"];
        let fail: &[crate::tester::FailCase<'_>] = &[];
        Tester::new(
            "@stylistic/scss/declaration-block-semicolon-newline-before",
            json!(["always"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }

    #[test]
    fn stylelint_always_scss_html() {
        let pass: &[&str] = &["<style lang=\"scss\">$a: 1;$b: 2;</style>"];
        let fail: &[crate::tester::FailCase<'_>] = &[];
        Tester::new(
            "@stylistic/scss/declaration-block-semicolon-newline-before",
            json!(["always"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-html")
        .test();
    }

    #[test]
    fn stylelint_never_multi_line_less() {
        let pass: &[&str] = &[];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a {\n\tcolor: red // keep me\n\t;\n}",
                None,
                REJECTEDBEFOREMULTILINE,
                (3, 1),
            ),
            reject_start(
                "a {\n\tcolor: red // c !important\n\t;\n}",
                None,
                REJECTEDBEFOREMULTILINE,
                (3, 1),
            ),
        ];
        Tester::new(
            "@stylistic/less/declaration-block-semicolon-newline-before",
            json!(["never-multi-line"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-less")
        .with_fix(true)
        .test();
    }

    #[test]
    fn stylelint_always_less() {
        let pass: &[&str] = &["a {\n\tcolor: pink // ;\n}"];
        let fail: &[crate::tester::FailCase<'_>] = &[];
        Tester::new(
            "@stylistic/less/declaration-block-semicolon-newline-before",
            json!(["always"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-less")
        .test();
    }
}
