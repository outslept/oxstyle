//! Disallows redundant `@at-root` rules (`scss/at-root-no-redundant`).

use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

use super::common::{Tree, tree};
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule};

static INTERPOLATION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"#\{.*\}").expect("valid regex"));
static AT_ROOT_SPACE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"@at-root\s").expect("valid regex"));

crate::define_oxstyle_rule! {
    /// Disallow redundant `@at-root` rules.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/at-root-no-redundant/README.md>
    ///
    /// ### What it does
    ///
    /// Disallow redundant `@at-root` rule.
    ///
    /// ### Why is this bad?
    ///
    /// `@at-root` is redundant when the selector already starts at the root; removing it keeps
    /// the nesting simpler.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// @at-root .a { margin: 3px; }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// .a { @at-root .b { margin: 3px; } }
    /// ```
    "scss/at-root-no-redundant", style, fix = fix;
    #[derive(Debug, Clone)]
    pub struct ScssAtRootNoRedundant;
}

impl CssRule for ScssAtRootNoRedundant {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        (primary?.as_bool() == Some(true)).then_some(Self)
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let Some(rule) = tree.nodes[id].at_rule() else {
                continue;
            };
            if rule.name != "at-root" {
                continue;
            }
            let parent_root = tree.nodes[id].parent == Some(0);
            let every_has_ampersand = rule
                .params
                .split(',')
                .all(|element| INTERPOLATION.replace_all(element, "").contains('&'));
            let in_keyframes = tree.is_inside_at_rule_named(id, "keyframes");
            if !(parent_root || every_has_ampersand || in_keyframes) {
                continue;
            }
            let fix = at_root_fix(ctx, &tree, id, rule.params.trim().is_empty());
            ctx.report_with_fix(
                Self::NAME,
                tree.word_span(id, "@at-root"),
                "Unexpected @at-root rule",
                fix,
            );
        }
    }
}

fn at_root_fix(ctx: &LintContext<'_>, tree: &Tree<'_>, id: usize, no_params: bool) -> Fix {
    let node = &tree.nodes[id];
    if no_params {
        if node.children.is_empty() {
            let span = oxc_css_parser::Span {
                start: node.before_start,
                end: node.range.end,
            };
            return Fix::delete(span);
        }
        let mut children = String::new();
        for &child in &node.children {
            let child = &tree.nodes[child];
            children.push_str(child.before);
            children.push_str(child.text);
        }
        return Fix::single(
            oxc_css_parser::Span {
                start: node.before_start,
                end: node.range.end,
            },
            children,
        );
    }
    let _ = ctx;
    let replacement = AT_ROOT_SPACE.replace(node.text, "");
    Fix::single(
        oxc_css_parser::Span {
            start: node.start,
            end: node.end,
        },
        replacement,
    )
    .with_node(node.range)
}

crate::impl_rule_runner!(ScssAtRootNoRedundant, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::tester::{FailCase, Tester, reject, reject_message};

    const NAME: &str = "scss/at-root-no-redundant";
    const MESSAGE: &str = "Unexpected @at-root rule";

    #[test]
    fn accepts_non_redundant_at_root_rules() {
        let pass = [
            r#"
      .a { @at-root .b { c: d } }
      "#,
            r#"
      .a { @at-root .b#{&} { c: d; } }
      "#,
            r#"
      .a { @at-root .b { .c & { d: e; } } }
      "#,
            r#"
      @keyframes slidein {
        from {
          @include foo;
          transform: translateX(0%);
        }

        to {
          transform: translateX(100%);
        }
      }"#,
            r#"
      .foo {
        @at-root .bar,
        &baz {
          a: b;
        }
      }
      "#,
            r#"
      .a { @at-root c &, .a#{&}.b { c: d } }
      "#,
        ];
        Tester::new(NAME, json!(true), pass, [] as [FailCase<'_>; 0])
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn rejects_redundant_at_root_rules_and_fixes_them() {
        let fail = [
            reject(
                r#"
      @at-root .a { b: c; }
      "#,
                Some(
                    r#"
      .a { b: c; }
      "#,
                ),
                MESSAGE,
                (2, 7, 2, 15),
            ),
            reject(
                r#"
      .a { @at-root .b & { c: d; } }"#,
                Some(
                    r#"
      .a { .b & { c: d; } }"#,
                ),
                MESSAGE,
                (2, 12, 2, 20),
            ),
            reject_message(
                r#"
      .a { @at-root .b & #{.c} { d: e; } }"#,
                Some(
                    r#"
      .a { .b & #{.c} { d: e; } }"#,
                ),
                MESSAGE,
            ),
            reject_message(
                r#"
      .a { @at-root .b#{&} & { c: d; } }"#,
                Some(
                    r#"
      .a { .b#{&} & { c: d; } }"#,
                ),
                MESSAGE,
            ),
            reject_message(
                r#"
      @keyframes slidein {
        @at-root from {
          transform: translateX(0%);
        }

        to {
          transform: translateX(100%);
        }
      }"#,
                Some(
                    r#"
      @keyframes slidein {
        from {
          transform: translateX(0%);
        }

        to {
          transform: translateX(100%);
        }
      }"#,
                ),
                MESSAGE,
            ),
            reject_message(
                r#"
      @keyframes slidein {
        from {
          transform: translateX(0%);
             @at-root from {
              transform: translateX(100%);
             }
             to {
                transform: translateX(0%);
              }
        }

        to {
          transform: translateX(100%);
        }
      }"#,
                Some(
                    r#"
      @keyframes slidein {
        from {
          transform: translateX(0%);
             from {
              transform: translateX(100%);
             }
             to {
                transform: translateX(0%);
              }
        }

        to {
          transform: translateX(100%);
        }
      }"#,
                ),
                MESSAGE,
            ),
            reject_message(
                r#"
      .foo {
        @at-root &.bar,
        &baz {
          a: b;
        }
      }
      "#,
                Some(
                    r#"
      .foo {
        &.bar,
        &baz {
          a: b;
        }
      }
      "#,
                ),
                MESSAGE,
            ),
            reject_message(
                r#"
      .a { @at-root .a & .b, .c & { c: d } }"#,
                Some(
                    r#"
      .a { .a & .b, .c & { c: d } }"#,
                ),
                MESSAGE,
            ),
            reject_message(
                r#"
      @at-root {
        .foo {
          color: red;
        }
      }
      "#,
                Some(
                    r#"
        .foo {
          color: red;
        }
      "#,
                ),
                MESSAGE,
            ),
            reject("@at-root {}", Some(""), MESSAGE, (1, 1, 1, 9)),
        ];
        Tester::new(NAME, json!(true), [] as [&str; 0], fail)
            .with_custom_syntax("postcss-scss")
            .with_fix(true)
            .test();
    }
}
