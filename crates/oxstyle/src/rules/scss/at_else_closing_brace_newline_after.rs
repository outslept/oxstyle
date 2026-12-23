//! Controls the newline after the closing brace of `@else` (`scss/at-else-closing-brace-newline-after`).

use serde_json::Value;

use super::common::{Tree, tree};
use crate::{
    context::LintContext, diagnostic::Fix, rules::CssRule, utils::options::secondary_bool,
};

crate::define_oxstyle_rule! {
    /// Require a newline after the closing brace of `@else`.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/at-else-closing-brace-newline-after/README.md>
    ///
    /// ### What it does
    ///
    /// Require or disallow a newline after the closing brace of `@else` statements. This rule
    /// might have conflicts with Stylelint's core rule
    /// [`block-closing-brace-newline-after`](https://stylelint.io/user-guide/rules/block-closing-brace-newline-after)
    /// if it doesn't have `"ignoreAtRules": ["else"]` in a `.oxstylerc` config file. That's
    /// because an `@else { ... }` statement can be successfully parsed as an at-rule with a
    /// block. You might also want to set `"ignoreAtRules": ["else"]` for another Stylelint's
    /// core rule -
    /// [`at-rule-empty-line-before`](https://stylelint.io/user-guide/rules/at-rule-empty-line-before)
    /// that could be forcing empty lines before at-rules (including `@else`s that follow `@if`s
    /// or other `@else`s).
    ///
    /// ### Why is this bad?
    ///
    /// Inside an `@if`/`@else` chain, only the final `@else` should have a newline after its
    /// closing brace so the chain reads as one statement.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// a {
    ///   @if ($x == 1) {
    ///     // ...
    ///   } @else {
    ///     // ...
    ///   } width: 10px; // No @else after, so should have a newline
    /// }
    ///
    /// @if ($x == 1) {
    ///   // ...
    /// } @else if { } // Has @else after it, so shouldn't have a newline
    /// @else { }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// a {
    ///   @if ($x == 1) {} @else {}
    ///   width: 10px;
    /// }
    ///
    /// a {
    ///   @if ($x == 1) {
    ///     // ...
    ///   } @else if {
    ///     // ...
    ///   } @else {}
    ///
    ///   width: 10px;
    /// }
    ///
    /// a {
    ///   @if ($x == 1) { } @else if { }@else { }
    ///
    ///   width: 10px;
    /// }
    /// ```
    "scss/at-else-closing-brace-newline-after", style, fix = fix;
    #[derive(Debug, Clone)]
    pub struct ScssAtElseClosingBraceNewlineAfter {
        disable_fix: bool,
    }
}

impl CssRule for ScssAtElseClosingBraceNewlineAfter {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        if primary?.as_str()? != "always-last-in-chain" {
            return None;
        }
        let secondary = secondary.and_then(Value::as_object);
        Some(Self {
            disable_fix: secondary_bool(secondary, "disableFix").unwrap_or(false),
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
            let Some(rule) = tree.nodes[id].at_rule() else {
                continue;
            };
            if rule.name != "else" {
                continue;
            }
            let Some(next_id) = tree.next_sibling(id) else {
                continue;
            };
            let next = &tree.nodes[next_id];
            let has_newline = next.before.contains('\n');
            let is_else = next
                .at_rule()
                .is_some_and(|rule| rule.name == "else" || rule.name == "elseif");
            let node = &tree.nodes[id];
            let report_span = oxc_css_parser::Span {
                start: node.start + node.text.len() as u32,
                end: node.start + node.text.len() as u32,
            };
            let (message, replacement) = if is_else {
                if !has_newline {
                    continue;
                }
                ("Unexpected newline after \"}\" of @else statement", " ")
            } else {
                if has_newline {
                    continue;
                }
                ("Expected newline after \"}\" of @else statement", newline)
            };
            let fix = (!self.disable_fix).then(|| {
                Fix::single(
                    oxc_css_parser::Span {
                        start: next.before_start,
                        end: next.start,
                    },
                    replacement,
                )
            });
            ctx.report_with_fix(Self::NAME, report_span, message, fix);
            let _ = Tree::<'_>::node_text;
        }
    }
}

crate::impl_rule_runner!(ScssAtElseClosingBraceNewlineAfter, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::tester::{Tester, reject_message};

    const NAME: &str = "scss/at-else-closing-brace-newline-after";
    const EXPECTED: &str = "Expected newline after \"}\" of @else statement";
    const REJECTED: &str = "Unexpected newline after \"}\" of @else statement";

    #[test]
    fn always_last_in_chain_requires_newline_only_after_last_else() {
        let pass = [
            r#"a {
      @if ($x == 1) {} @else {}
      width: 10px;
    }"#,
            r#"a {
      @if ($x == 1) {

      } @else if true {

      } @else {}

      width: 10px;
    }"#,
            r#"a {
      @if ($x == 1) { } @else if { } @else { }

      width: 10px;
    }"#,
            "@if ($x == 1) {} @else { }",
        ];
        let fail = [
            reject_message(
                r#"a {
      @if ($x == 1) {

      } @else {

      } width: 10px;
    }"#,
                Some(
                    r#"a {
      @if ($x == 1) {

      } @else {

      }
width: 10px;
    }"#,
                ),
                EXPECTED,
            ),
            reject_message(
                r#"a {
      @if ($x == 1) {

      } @else if { }
      @else { }
    }"#,
                Some(
                    r#"a {
      @if ($x == 1) {

      } @else if { } @else { }
    }"#,
                ),
                REJECTED,
            ),
            reject_message(
                r#"a {
      @if ($x == 1) {

      } @else {}

      @else { }
    }"#,
                Some(
                    r#"a {
      @if ($x == 1) {

      } @else {} @else { }
    }"#,
                ),
                REJECTED,
            ),
            reject_message(
                r#"a {
      @if ($x == 1) {

      } @else {} @include x;
    }"#,
                Some(
                    r#"a {
      @if ($x == 1) {

      } @else {}
@include x;
    }"#,
                ),
                EXPECTED,
            ),
        ];
        Tester::new(NAME, json!("always-last-in-chain"), pass, fail)
            .with_custom_syntax("postcss-scss")
            .with_fix(true)
            .test();
    }

    #[test]
    fn disable_fix_reports_without_changing_source() {
        let pass = [
            r#"a {
      @if ($x == 1) {} @else {}
      width: 10px;
    }"#,
            r#"a {
      @if ($x == 1) {
      } @else if {
      } @else {}
      width: 10px;
    }"#,
        ];
        let fail = [
            reject_message(
                r#"a {
      @if ($x == 1) {

      } @else {

      } width: 10px;
    }"#,
                None,
                EXPECTED,
            ),
            reject_message(
                r#"a {
      @if ($x == 1) {

      } @else if { }
      @else { }
    }"#,
                None,
                REJECTED,
            ),
        ];
        Tester::new(
            NAME,
            json!(["always-last-in-chain", { "disableFix": true }]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }

    #[test]
    fn uses_crlf_when_the_source_contains_crlf() {
        let pass: [&str; 0] = [];
        let fail = [reject_message(
            "@if ($x == 1) {\r\n} @else {\r\n} width: 10px;",
            Some("@if ($x == 1) {\r\n} @else {\r\n}\r\nwidth: 10px;"),
            EXPECTED,
        )];
        Tester::new(NAME, json!("always-last-in-chain"), pass, fail)
            .with_custom_syntax("postcss-scss")
            .with_fix(true)
            .test();
    }
}
