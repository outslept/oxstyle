//! Requires or disallows empty lines before `//` comments (`scss/double-slash-comment-empty-line-before`).

use serde_json::Value;

use super::common::{NodeKind, tree};
use crate::{
    context::LintContext,
    diagnostic::Fix,
    rules::CssRule,
    utils::{has_empty_line, secondary_has_flag},
};

crate::define_oxstyle_rule! {
    /// Require or disallow an empty line before `//` comments.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/double-slash-comment-empty-line-before/README.md>
    ///
    /// ### What it does
    ///
    /// Require or disallow an empty line before `//` comments.
    ///
    /// ### Why is this bad?
    ///
    /// A blank line before a `//` comment separates it from the previous statement and makes
    /// the comment easier to notice.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// a {}
    /// // comment
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// a {}
    ///
    /// // comment
    /// ```
    "scss/double-slash-comment-empty-line-before", style, fix = fix;
    #[derive(Debug, Clone)]
    pub struct ScssDoubleSlashCommentEmptyLineBefore {
        always: bool,
        except_first_nested: bool,
        except_inside_block: bool,
        ignore_stylelint_commands: bool,
        ignore_between_comments: bool,
        ignore_inside_block: bool,
    }
}

impl CssRule for ScssDoubleSlashCommentEmptyLineBefore {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        let always = match primary?.as_str()? {
            "always" => true,
            "never" => false,
            _ => return None,
        };
        let secondary = secondary.and_then(Value::as_object);
        Some(Self {
            always,
            except_first_nested: secondary_has_flag(secondary, "except", "first-nested"),
            except_inside_block: secondary_has_flag(secondary, "except", "inside-block"),
            ignore_stylelint_commands: secondary_has_flag(
                secondary,
                "ignore",
                "stylelint-commands",
            ),
            ignore_between_comments: secondary_has_flag(secondary, "ignore", "between-comments"),
            ignore_inside_block: secondary_has_flag(secondary, "ignore", "inside-block"),
        })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        let newline = if tree.source.contains("\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let NodeKind::Comment { text, kind, .. } = tree.nodes[id].kind else {
                continue;
            };
            if kind != oxc_css_parser::token::CommentKind::Line {
                continue;
            }
            let node = &tree.nodes[id];
            let inline = !node.before.contains('\n');
            if inline {
                continue;
            }
            let parent = node.parent.unwrap_or(0);
            if parent == 0 && tree.prev_sibling(id).is_none() {
                continue;
            }
            if self.ignore_stylelint_commands && text.trim_start().starts_with("stylelint-") {
                continue;
            }
            if parent != 0 && self.ignore_inside_block {
                continue;
            }
            let prev = tree.prev_sibling(id);
            if prev.is_some_and(|p| tree.nodes[p].is_comment()) && self.ignore_between_comments {
                continue;
            }
            let expect = if self.except_first_nested && parent != 0 && prev.is_none() {
                false
            } else if parent != 0 && self.except_inside_block {
                !self.always
            } else {
                self.always
            };
            let before = node.before;
            let has_empty = has_empty_line(before);
            if expect == has_empty {
                continue;
            }
            let new_before = if expect {
                super::dollar_variable_empty_line_before::add_empty_before(before, newline)
            } else {
                super::dollar_variable_empty_line_before::remove_empty_before(before, newline)
            };
            let fix = Fix::single(
                oxc_css_parser::Span {
                    start: node.before_start,
                    end: node.start,
                },
                new_before,
            )
            .with_node(node.range);
            ctx.report_with_fix(
                Self::NAME,
                node.range,
                if expect {
                    "Expected empty line before comment"
                } else {
                    "Unexpected empty line before comment"
                },
                fix,
            );
        }
    }
}

crate::impl_rule_runner!(ScssDoubleSlashCommentEmptyLineBefore, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::tester::{FailCase, Tester, reject_start};

    const NAME: &str = "scss/double-slash-comment-empty-line-before";

    #[test]
    fn always_requires_empty_line_before_line_comments() {
        let pass = [
            "// First node, ignored",
            "a { color: pink; /* CSS comment */\n  top: 0; }",
            "a {} /* CSS comment */",
            "a {} // Inline comment",
            "a {}\n\n// comment with empty line before it",
            "a {}\r\n\r\n// comment with Win empty line",
            "a {}\n\r\n// comment with mixed empty line",
            "a { color: pink;\n\n  // comment with proper empty line\n  top: 0; }",
            "a {\n\n  // First-nested, empty line before\n  color: pink;\n}",
        ];
        let fail = [
            reject_start(
                "// comment 1\n// comment 2",
                "// comment 1\n\n// comment 2",
                "Expected empty line before comment",
                (2, 1),
            ),
            reject_start(
                "// comment\r\n// comment",
                "// comment\r\n\r\n// comment",
                "Expected empty line before comment",
                (2, 1),
            ),
            reject_start(
                "a { color: pink;\n  // comment w/o empty line\n  top: 0; }",
                "a { color: pink;\n\n  // comment w/o empty line\n  top: 0; }",
                "Expected empty line before comment",
                (2, 3),
            ),
            reject_start(
                "a {\n  // First-nested, no empty line before.\n  color: pink;\n}",
                "a {\n\n  // First-nested, no empty line before.\n  color: pink;\n}",
                "Expected empty line before comment",
                (2, 3),
            ),
        ];
        Tester::new(NAME, json!("always"), pass, fail)
            .with_custom_syntax("postcss-scss")
            .with_fix(true)
            .test();
    }

    #[test]
    fn never_disallows_empty_line_before_line_comments() {
        let pass = [
            "a {\n  // comment\n  color: pink;\n}",
            "a {\n  color: pink;\n  // comment\n}",
        ];
        let fail = [
            reject_start(
                "a {\n\n  // comment\n  color: pink;\n}",
                "a {\n  // comment\n  color: pink;\n}",
                "Unexpected empty line before comment",
                (3, 3),
            ),
            reject_start(
                "// comment 1\n\n// comment 2",
                "// comment 1\n// comment 2",
                "Unexpected empty line before comment",
                (3, 1),
            ),
        ];
        Tester::new(NAME, json!("never"), pass, fail)
            .with_custom_syntax("postcss-scss")
            .with_fix(true)
            .test();
    }

    #[test]
    fn except_first_nested_reverses_nested_first_comment() {
        let pass = ["a {\n  // First nested, no empty line.\n  color: pink;\n}"];
        let fail = [reject_start(
            "a {\n\n  // First-nested, with empty line (rejected).\n  color: pink;\n}",
            "a {\n  // First-nested, with empty line (rejected).\n  color: pink;\n}",
            "Unexpected empty line before comment",
            (3, 3),
        )];
        Tester::new(
            NAME,
            json!(["always", { "except": ["first-nested"] }]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }

    #[test]
    fn except_inside_block_reverses_expectation_inside_blocks() {
        let pass = ["a {\n  // Inside block, no empty line.\n  color: pink;\n}"];
        let fail = [reject_start(
            "@if 1 == 2 {\n\n  // Inside at-rule block, with empty line (rejected).\n  p { color: pink; }\n}",
            "@if 1 == 2 {\n  // Inside at-rule block, with empty line (rejected).\n  p { color: pink; }\n}",
            "Unexpected empty line before comment",
            (3, 3),
        )];
        Tester::new(
            NAME,
            json!(["always", { "except": ["inside-block"] }]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();

        let pass_never = ["a {\n\n  // Inside block needs empty line.\n  color: pink;\n}"];
        let fail_never = [reject_start(
            "a {\n  // Inside block without empty line.\n  color: pink;\n}",
            "a {\n\n  // Inside block without empty line.\n  color: pink;\n}",
            "Expected empty line before comment",
            (2, 3),
        )];
        Tester::new(
            NAME,
            json!(["never", { "except": ["inside-block"] }]),
            pass_never,
            fail_never,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }

    #[test]
    fn ignore_options_skip_matching_comments() {
        let no_fail: [FailCase<'static>; 0] = [];
        let pass_stylelint =
            ["a {\n  color: pink;\n  // stylelint-disable something\n  top: 0;\n}"];
        Tester::new(
            NAME,
            json!(["always", { "ignore": ["stylelint-commands"] }]),
            pass_stylelint,
            &no_fail,
        )
        .with_custom_syntax("postcss-scss")
        .test();

        let pass_between = ["// comment 1\n// comment 2\n// comment 3\nbody { color: red; }"];
        Tester::new(
            NAME,
            json!(["always", { "ignore": ["between-comments"] }]),
            pass_between,
            &no_fail,
        )
        .with_custom_syntax("postcss-scss")
        .test();

        let pass_inside = ["a {\n// comment inside block\n  color: pink;\n}"];
        Tester::new(
            NAME,
            json!(["always", { "ignore": ["inside-block"] }]),
            pass_inside,
            &no_fail,
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }
}
