//! `@stylistic/declaration-block-semicolon-space-before` - require a single space or disallow whitespace before semicolons.

use serde_json::Value;

use super::common::{point, span, tree};
use super::declaration_block_semicolon_newline_after::{
    SemicolonInfo, block_is_single_line, declaration_semicolon, has_line_comment_before_semicolon,
    is_css_whitespace_byte, is_last_node_without_semicolon, keeps_escaped_character, mask_escapes,
    parent_allows_declarations, trailing_css_whitespace_len,
};
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Stylelint-stylistic rule `declaration-block-semicolon-space-before`.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/declaration-block-semicolon-space-before/README.md>
    "@stylistic/declaration-block-semicolon-space-before", style, fix = fix;
    #[derive(Debug, Clone, Copy)]
    pub struct StylisticDeclarationBlockSemicolonSpaceBefore {
        expectation: Expectation,
    }
}

/// Primary option: always/never on all blocks or only single-line blocks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Expectation {
    Always,
    Never,
    AlwaysSingleLine,
    NeverSingleLine,
}

impl Expectation {
    fn is_always(self) -> bool {
        matches!(self, Self::Always | Self::AlwaysSingleLine)
    }

    fn is_single_line(self) -> bool {
        matches!(self, Self::AlwaysSingleLine | Self::NeverSingleLine)
    }
}

impl CssRule for StylisticDeclarationBlockSemicolonSpaceBefore {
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
            let semi = if let Some(semi) = declaration_semicolon(&tree, id, ctx.syntax) {
                semi
            } else if ctx.syntax == oxc_css_parser::Syntax::Less && node.is_declaration() {
                // Less can keep a semicolon after a form feed inside a line comment
                // as the declaration terminator; find that synthetic semicolon.
                let Some(pos) = less_form_feed_semicolon(
                    source,
                    node.start as usize,
                    tree.nodes[parent_id].inner_end as usize,
                ) else {
                    continue;
                };
                SemicolonInfo {
                    pos,
                    synthetic: true,
                }
            } else {
                continue;
            };
            if !semi.synthetic && is_last_node_without_semicolon(&tree, id) {
                continue;
            }
            if self.expectation.is_single_line() && !block_is_single_line(&tree, parent_id) {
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
            // A custom property whose value is only one space is already valid
            // under `never`; do not report or change it.
            if !self.expectation.is_always() && is_custom && after_colon == " " {
                continue;
            }
            let always = self.expectation.is_always();
            let violates = if always {
                !before_single_space(&masked)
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
                Expectation::Always => "Expected single space before \";\"".to_string(),
                Expectation::Never => "Unexpected whitespace before \";\"".to_string(),
                Expectation::AlwaysSingleLine => {
                    "Expected single space before \";\" in a single-line declaration block"
                        .to_string()
                }
                Expectation::NeverSingleLine => {
                    "Unexpected whitespace before \";\" in a single-line declaration block"
                        .to_string()
                }
            };
            let whitespace = if always { " " } else { "" };
            let run_len = trailing_css_whitespace_len(text_before);
            // Whitespace-only custom property values keep a single space before
            // `;`; otherwise removing whitespace would empty the value.
            let custom_whitespace_only = !always
                && is_custom
                && !after_colon.is_empty()
                && after_colon.bytes().all(is_css_whitespace_byte);
            let fixable = !semi.synthetic
                && !has_line_comment_before_semicolon(
                    source,
                    node.start as usize,
                    semi.pos,
                    ctx.syntax != oxc_css_parser::Syntax::Css,
                )
                && keeps_escaped_character(text_before, &masked, whitespace);
            let replacement = if custom_whitespace_only {
                " ".to_string()
            } else {
                whitespace.to_string()
            };
            let fix = fixable
                .then(|| Fix::single(span(semi.pos - run_len, semi.pos), replacement.clone()));
            ctx.report_with_fix(Self::NAME, point(semi.pos - 1), message, fix);
        }
    }
}

crate::impl_rule_runner!(StylisticDeclarationBlockSemicolonSpaceBefore, run_once);

/// Finds a `;` after a form feed inside a Less `//` comment; Less still treats
/// that semicolon as terminating the declaration.
fn less_form_feed_semicolon(source: &str, start: usize, end: usize) -> Option<usize> {
    let bytes = source.as_bytes();
    let end = end.min(bytes.len());
    let mut i = start.min(end);
    while i + 1 < end {
        if bytes[i] == b'/' && bytes[i + 1] == b'/' {
            let mut j = i + 2;
            let mut saw_form_feed = false;
            while j < end && bytes[j] != b'\n' && bytes[j] != b'\r' {
                if bytes[j] == 0x0c {
                    saw_form_feed = true;
                }
                if saw_form_feed && bytes[j] == b';' {
                    return Some(j);
                }
                j += 1;
            }
            i = j;
            continue;
        }
        i += 1;
    }
    None
}

// Whether masked text ends with exactly one space (or is empty).
fn before_single_space(masked: &str) -> bool {
    let bytes = masked.as_bytes();
    if bytes.is_empty() {
        return true;
    }
    let len = bytes.len();
    if bytes[len - 1] != b' ' {
        return false;
    }
    len < 2 || !is_css_whitespace_byte(bytes[len - 2])
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::StylisticDeclarationBlockSemicolonSpaceBefore;
    use crate::tester::{Tester, reject_messages, reject_start};

    const NAME: &str = StylisticDeclarationBlockSemicolonSpaceBefore::NAME;

    const EXPECTEDBEFORE: &str = "Expected single space before \";\"";
    const REJECTEDBEFORE: &str = "Unexpected whitespace before \";\"";
    const EXPECTEDBEFORESINGLELINE: &str =
        "Expected single space before \";\" in a single-line declaration block";
    const REJECTEDBEFORESINGLELINE: &str =
        "Unexpected whitespace before \";\" in a single-line declaration block";

    #[test]
    fn stylelint_always() {
        let pass: &[&str] = &[
            "a { color: red \\  ; }",
            "a { color: pink /* c */ }",
            "a {\n\tcolor: pink\n\t/* c */\n\t/* d */\n}",
            "color: pink ;",
            "a { color: pink ; }",
            "a::before { content: \";a\" ; }",
            "a { color: pink ; top: 0 ; }",
            "a { color: pink ; top: 0}",
            "a { width: 50% !important ;}",
            "a { --foo: ; }",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a { b: c //d\\ ; e: f }",
                "a { b: c //d\\  ; e: f }",
                EXPECTEDBEFORE,
                (1, 14),
            ),
            reject_start(
                "a { color: red \\ ; }",
                "a { color: red \\  ; }",
                EXPECTEDBEFORE,
                (1, 17),
            ),
            reject_start(
                "a { color: pink; b {} }",
                "a { color: pink ; b {} }",
                EXPECTEDBEFORE,
                (1, 15),
            ),
            reject_start(
                "a { color: pink; }",
                "a { color: pink ; }",
                EXPECTEDBEFORE,
                (1, 15),
            ),
            reject_start(
                "a { color: pink  ; }",
                "a { color: pink ; }",
                EXPECTEDBEFORE,
                (1, 17),
            ),
            reject_start(
                "a { color: pink\t; }",
                "a { color: pink ; }",
                EXPECTEDBEFORE,
                (1, 16),
            ),
            reject_start(
                "a { color: pink\n; }",
                "a { color: pink ; }",
                EXPECTEDBEFORE,
                (1, 16),
            ),
            reject_start(
                "a { color: pink\r\n; }",
                "a { color: pink ; }",
                EXPECTEDBEFORE,
                (1, 17),
            ),
            reject_start(
                "a { color: pink ; top: 0; }",
                "a { color: pink ; top: 0 ; }",
                EXPECTEDBEFORE,
                (1, 24),
            ),
            reject_start(
                "a { color: pink/*comment*/; }",
                "a { color: pink/*comment*/ ; }",
                EXPECTEDBEFORE,
                (1, 26),
            ),
            reject_start(
                "a { color: pink /*comment*/; }",
                "a { color: pink /*comment*/ ; }",
                EXPECTEDBEFORE,
                (1, 27),
            ),
            reject_start(
                "a { width: 50% !important; }",
                "a { width: 50% !important ; }",
                EXPECTEDBEFORE,
                (1, 25),
            ),
            reject_start("a { --foo:; }", "a { --foo: ; }", EXPECTEDBEFORE, (1, 10)),
            reject_start(
                "a { color: pink\n!important; }",
                "a { color: pink\n!important ; }",
                EXPECTEDBEFORE,
                (2, 10),
            ),
            reject_start(
                "a { background: url(http://foo.bar/a.png)\n; }",
                "a { background: url(http://foo.bar/a.png) ; }",
                EXPECTEDBEFORE,
                (1, 42),
            ),
            reject_start(
                "a::before { content: \"//\"\n; }",
                "a::before { content: \"//\" ; }",
                EXPECTEDBEFORE,
                (1, 26),
            ),
            reject_start("a { color: red \\\n; }", None, EXPECTEDBEFORE, (1, 17)),
        ];
        Tester::new(NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_never() {
        let pass: &[&str] = &[
            "a { color: red \\ ; top: 0 }",
            "color: pink;",
            "a { color: pink; }",
            "a::before { content: \";a\"; }",
            "a { color: pink; top: 0; }",
            "a { width: 50% !important;}",
            "a { --foo:; }",
            "a { --foo: ; }",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a { b: c //d\\  ; e: f }",
                "a { b: c //d\\ ; e: f }",
                REJECTEDBEFORE,
                (1, 15),
            ),
            reject_start(
                "a { color: red \\  ; top: 0 }",
                "a { color: red \\ ; top: 0 }",
                REJECTEDBEFORE,
                (1, 18),
            ),
            reject_start(
                "a { color: pink ; }",
                "a { color: pink; }",
                REJECTEDBEFORE,
                (1, 16),
            ),
            reject_start(
                "a { color: pink  ; }",
                "a { color: pink; }",
                REJECTEDBEFORE,
                (1, 17),
            ),
            reject_start(
                "a { color: pink\t; }",
                "a { color: pink; }",
                REJECTEDBEFORE,
                (1, 16),
            ),
            reject_start(
                "a { color: pink\n; }",
                "a { color: pink; }",
                REJECTEDBEFORE,
                (1, 16),
            ),
            reject_start(
                "a { color: pink\r\n; }",
                "a { color: pink; }",
                REJECTEDBEFORE,
                (1, 17),
            ),
            reject_start(
                "a { color: pink; top: 0 ; }",
                "a { color: pink; top: 0; }",
                REJECTEDBEFORE,
                (1, 24),
            ),
            reject_start(
                "a { color: pink/*comment*/ ; }",
                "a { color: pink/*comment*/; }",
                REJECTEDBEFORE,
                (1, 27),
            ),
            reject_start(
                "a { color: pink /*comment*/ ; }",
                "a { color: pink /*comment*/; }",
                REJECTEDBEFORE,
                (1, 28),
            ),
            reject_start(
                "a { width: 50% !important ; }",
                "a { width: 50% !important; }",
                REJECTEDBEFORE,
                (1, 26),
            ),
            reject_start(
                "a { width: 50% !important     ; }",
                "a { width: 50% !important; }",
                REJECTEDBEFORE,
                (1, 30),
            ),
            reject_start(
                "a { --b: !important ; }",
                "a { --b: !important; }",
                REJECTEDBEFORE,
                (1, 20),
            ),
            reject_start(
                "a { --b:  !important ; }",
                "a { --b:  !important; }",
                REJECTEDBEFORE,
                (1, 21),
            ),
            reject_start(
                "a { --b:\n!important ; }",
                "a { --b:\n!important; }",
                REJECTEDBEFORE,
                (2, 11),
            ),
            reject_start(
                "a { --foo:      ; }",
                "a { --foo: ; }",
                REJECTEDBEFORE,
                (1, 16),
            ),
            reject_start(
                "a { background: url(http://foo.bar/a.png)\n; }",
                "a { background: url(http://foo.bar/a.png); }",
                REJECTEDBEFORE,
                (1, 42),
            ),
            reject_start(
                "a::before { content: \"//\"\n; }",
                "a::before { content: \"//\"; }",
                REJECTEDBEFORE,
                (1, 26),
            ),
            reject_start(
                "a {\n\tb: 1px//c\n\t;\n}",
                "a {\n\tb: 1px//c;\n}",
                REJECTEDBEFORE,
                (3, 1),
            ),
        ];
        Tester::new(NAME, json!(["never"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_always_single_line() {
        let pass: &[&str] = &[
            "color: pink ;",
            "a { color: pink ; }",
            "a::before { content: \";a\" ; }",
            "a { color: pink ; top: 0 ; }",
            "a,\nb { color: pink ; top: 0 ; }",
            "a {\n  color: pink;\n  top: 0;\n}",
            "a {\r\n  color: pink;\r\n  top: 0;\r\n}",
            "a { width: 50% !important ; }",
            "a {\n  width: 50% !important;\n}",
            "a { --foo: ; }",
            "a {\n  --foo: ;\n}",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a { color: pink; }",
                "a { color: pink ; }",
                EXPECTEDBEFORESINGLELINE,
                (1, 15),
            ),
            reject_start(
                "a,\nb { color: pink; }",
                "a,\nb { color: pink ; }",
                EXPECTEDBEFORESINGLELINE,
                (2, 15),
            ),
            reject_start(
                "a,\r\nb { color: pink; }",
                "a,\r\nb { color: pink ; }",
                EXPECTEDBEFORESINGLELINE,
                (2, 15),
            ),
            reject_start(
                "a { color: pink  ; }",
                "a { color: pink ; }",
                EXPECTEDBEFORESINGLELINE,
                (1, 17),
            ),
            reject_start(
                "a { color: pink\t; }",
                "a { color: pink ; }",
                EXPECTEDBEFORESINGLELINE,
                (1, 16),
            ),
            reject_start(
                "a { color: pink ; top: 0; }",
                "a { color: pink ; top: 0 ; }",
                EXPECTEDBEFORESINGLELINE,
                (1, 24),
            ),
            reject_start(
                "a { width: 50% !important; }",
                "a { width: 50% !important ; }",
                EXPECTEDBEFORESINGLELINE,
                (1, 25),
            ),
            reject_start(
                "a { --foo:; }",
                "a { --foo: ; }",
                EXPECTEDBEFORESINGLELINE,
                (1, 10),
            ),
        ];
        Tester::new(NAME, json!(["always-single-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_never_single_line() {
        let pass: &[&str] = &[
            "color: pink;",
            "a { color: pink; }",
            "a::before { content: \";a\"; }",
            "a { color: pink; top: 0; }",
            "a,\nb { color: pink; top: 0; }",
            "a {\n  color: pink ;\n  top: 0 ;\n}",
            "a { width: 50% !important; }",
            "a {\n  width: 50% !important ;\n}",
            "a { --foo:; }",
            "a { --foo: ; }",
            "a {\n  --foo: ;\n  --bar:;\n}",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a { color: pink ; }",
                "a { color: pink; }",
                REJECTEDBEFORESINGLELINE,
                (1, 16),
            ),
            reject_start(
                "a,\nb { color: pink ; }",
                "a,\nb { color: pink; }",
                REJECTEDBEFORESINGLELINE,
                (2, 16),
            ),
            reject_start(
                "a,\r\nb { color: pink ; }",
                "a,\r\nb { color: pink; }",
                REJECTEDBEFORESINGLELINE,
                (2, 16),
            ),
            reject_start(
                "a { color: pink  ; }",
                "a { color: pink; }",
                REJECTEDBEFORESINGLELINE,
                (1, 17),
            ),
            reject_start(
                "a { color: pink\t; }",
                "a { color: pink; }",
                REJECTEDBEFORESINGLELINE,
                (1, 16),
            ),
            reject_start(
                "a { color: pink; top: 0 ; }",
                "a { color: pink; top: 0; }",
                REJECTEDBEFORESINGLELINE,
                (1, 24),
            ),
            reject_start(
                "a { width: 50% !important ; }",
                "a { width: 50% !important; }",
                REJECTEDBEFORESINGLELINE,
                (1, 26),
            ),
            reject_start(
                "a { width: 50% !important     ; }",
                "a { width: 50% !important; }",
                REJECTEDBEFORESINGLELINE,
                (1, 30),
            ),
            reject_start(
                "a { --foo:      ; }",
                "a { --foo: ; }",
                REJECTEDBEFORESINGLELINE,
                (1, 16),
            ),
        ];
        Tester::new(NAME, json!(["never-single-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_never_html() {
        let pass: &[&str] = &[
            "<div style=\"color: pink;top: 0;\">x</div>",
            "<div style=\"color: pink\">x</div>",
            "<div style=\"\">x</div>",
            "<span :style=\"{ color: 'pink' }\">x</span>",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "<div style=\"color: pink ;top: 0;\">x</div>",
                "<div style=\"color: pink;top: 0;\">x</div>",
                REJECTEDBEFORE,
                (1, 24),
            ),
            {
                let mut case = reject_messages(
                    "<div style=\"color: pink ;top: 0;\">x</div>\n<style>a { color: pink ;top: 0; }</style>",
                    "<div style=\"color: pink;top: 0;\">x</div>\n<style>a { color: pink;top: 0; }</style>",
                    vec![REJECTEDBEFORE.to_string(), REJECTEDBEFORE.to_string()],
                );
                case.warnings[0].span = Some(((1, 24), None));
                case.warnings[1].span = Some(((2, 23), None));
                case
            },
        ];
        Tester::new(NAME, json!(["never"]), pass, fail)
            .with_custom_syntax("postcss-html")
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_always_scss() {
        let pass: &[&str] = &[
            "a {\n\tfont: 12px\n\t{ family: serif; }\n\ttop: 0 ;\n}",
            "a { font: 12px { family: serif; }; top: 0 ; }",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a {\n\tcolor: red // keep me\n\t;\n}",
                None,
                EXPECTEDBEFORE,
                (3, 1),
            ),
            reject_start(
                "a {\n\tcolor: red !important // keep me\n\t;\n}",
                None,
                EXPECTEDBEFORE,
                (3, 1),
            ),
            reject_start(
                "a {\n\tcolor: red // keep me\n\t\t!important;\n}",
                "a {\n\tcolor: red // keep me\n\t\t!important ;\n}",
                EXPECTEDBEFORE,
                (3, 12),
            ),
            reject_start(
                "a {\n\tcolor: red !important /* keep me */\n\t;\n}",
                "a {\n\tcolor: red !important /* keep me */ ;\n}",
                EXPECTEDBEFORE,
                (3, 1),
            ),
            reject_start(
                "a {\n\tcolor: red // c !important\n\t;\n}",
                None,
                EXPECTEDBEFORE,
                (3, 1),
            ),
        ];
        Tester::new(
            "@stylistic/scss/declaration-block-semicolon-space-before",
            json!(["always"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }

    #[test]
    fn stylelint_never_scss() {
        let pass: &[&str] = &["a { b: url(a\\) x; }"];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a {\n\tb: URL(a/*b) // c */)\n\t;\n}",
                None,
                REJECTEDBEFORE,
                (3, 1),
            ),
            reject_start(
                "a {\n\tcolor: red // keep me\n\t;\n}",
                None,
                REJECTEDBEFORE,
                (3, 1),
            ),
            reject_start(
                "a {\n\tcolor: red \\// keep me\n\t;\n}",
                None,
                REJECTEDBEFORE,
                (3, 1),
            ),
            reject_start(
                "a {\n\tb: url(a\\) //x\n\t;\n}",
                None,
                REJECTEDBEFORE,
                (3, 1),
            ),
            reject_start(
                "a {\n\tcolor: red !important // keep me\n\t;\n}",
                None,
                REJECTEDBEFORE,
                (3, 1),
            ),
            reject_start(
                "a {\n\tcolor: red // keep me\n\t\t!important\n\t;\n}",
                "a {\n\tcolor: red // keep me\n\t\t!important;\n}",
                REJECTEDBEFORE,
                (4, 1),
            ),
            reject_start(
                "a {\n\tcolor: red // c !important\n\t;\n}",
                None,
                REJECTEDBEFORE,
                (3, 1),
            ),
        ];
        Tester::new(
            "@stylistic/scss/declaration-block-semicolon-space-before",
            json!(["never"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }

    #[test]
    fn stylelint_never_scss_a_sass_nested_property_standing_in_front_of() {
        let pass: &[&str] = &[
            "a {\n\tfont: 12px\n\t{ family: serif; }\n\ttop: 0;\n}",
            "a { font: 12px { family: serif; }; top: 0; }",
            "$a: 1 ;$b: 2 ;",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[];
        Tester::new(
            "@stylistic/scss/declaration-block-semicolon-space-before",
            json!(["never"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }

    #[test]
    fn stylelint_always_scss_a_double_slash_comment_behind_an_address_the() {
        let pass: &[&str] = &[
            "a { font: 12px { family: serif; } ; top: 0 ; }",
            "a { b: url(a\\) x ; }",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[reject_start(
            "a {\n\tb: url(a\\) //x\n\t;\n}",
            None,
            EXPECTEDBEFORE,
            (3, 1),
        )];
        Tester::new(
            "@stylistic/scss/declaration-block-semicolon-space-before",
            json!(["always"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }

    #[test]
    fn stylelint_never_scss_html() {
        let pass: &[&str] = &["<style lang=\"scss\">$a: 1 ;$b: 2 ;</style>"];
        let fail: &[crate::tester::FailCase<'_>] = &[];
        Tester::new(
            "@stylistic/scss/declaration-block-semicolon-space-before",
            json!(["never"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-html")
        .test();
    }

    #[test]
    fn stylelint_always_less() {
        let pass: &[&str] = &["a {\n\tcolor: red // c !important;\n}"];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a {\n\tcolor: red // keep me\n\t;\n}",
                None,
                EXPECTEDBEFORE,
                (3, 1),
            ),
            reject_start(
                "a {\n\tcolor: red // keep me\n\t\t!important;\n}",
                "a {\n\tcolor: red // keep me\n\t\t!important ;\n}",
                EXPECTEDBEFORE,
                (3, 12),
            ),
            reject_start(
                "a {\n\tcolor: red // c !important\n\t;\n}",
                None,
                EXPECTEDBEFORE,
                (3, 1),
            ),
            reject_start(
                "a { b: 1px // c\u{c}\t2px; }",
                None,
                EXPECTEDBEFORE,
                (1, 20),
            ),
            reject_start(
                "a { b: x /url(a/* ) // */) 1px; }",
                "a { b: x /url(a/* ) // */) 1px ; }",
                EXPECTEDBEFORE,
                (1, 30),
            ),
        ];
        Tester::new(
            "@stylistic/less/declaration-block-semicolon-space-before",
            json!(["always"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-less")
        .with_fix(true)
        .test();
    }

    #[test]
    fn stylelint_never_less() {
        let pass: &[&str] = &[];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a {\n\tcolor: red // keep me\n\t;\n}",
                None,
                REJECTEDBEFORE,
                (3, 1),
            ),
            reject_start(
                "a {\n\tcolor: red // c !important\n\t;\n}",
                None,
                REJECTEDBEFORE,
                (3, 1),
            ),
        ];
        Tester::new(
            "@stylistic/less/declaration-block-semicolon-space-before",
            json!(["never"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-less")
        .with_fix(true)
        .test();
    }
}
