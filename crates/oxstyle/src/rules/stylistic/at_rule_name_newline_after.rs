//! Requires a newline after at-rule names (`@stylistic/at-rule-name-newline-after`).
//!
//! # Checked Constructs
//!
//! 1. Standard at-rules at any nesting depth; `@charset` is passed over after the
//!    plugin's charset hint (`report_charset_warning`).
//! 2. Preprocessor-only nodes are skipped: Less variables, mixins and detached-ruleset
//!    calls, Sass's bodiless paramless `@content`, and any Less `@import`/`@plugin`
//!    directive where whitespace behind the name would change how Less reads it.
//! 3. `always` requires a line break immediately after the name, allowing a single
//!    trailing space only when it is not followed by another whitespace character;
//!    `always-multi-line` applies only when the at-rule head spans multiple lines.
//! 4. Fixes keep an existing line break (including `\r\n`) and add the file's own break
//!    when none stands; Less directives that rely on glued options are left unfixed.

use serde_json::Value;

use super::at_rule_name_space_after::{after_name_span, at_rule_head, fix_allowed, skip_at_rule};
use super::common::{
    Expectation, Whitespace, is_charset_at_rule, line_break, point, report_charset_warning, span,
    tree, whitespace_after_violates,
};
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Requires a newline after at-rule names.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/at-rule-name-newline-after/README.md>
    ///
    /// ### What it does
    ///
    /// Enforces a line break after the name of every standard at-rule. `always` asks
    /// for the break everywhere, while `always-multi-line` asks only when the at-rule
    /// name and params span more than one line.
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to enforce a consistent layout for at-rules, which keeps long
    /// media queries and imports easy to scan.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// @media (min-width: 1px) {}
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// @media
    /// (min-width: 1px) {}
    /// ```
    "@stylistic/at-rule-name-newline-after", style, fix = fix;
    #[derive(Debug, Clone, Copy)]
    pub struct StylisticAtRuleNameNewlineAfter {
        /// `always` or `always-multi-line`.
        expectation: Expectation,
    }
}

impl CssRule for StylisticAtRuleNameNewlineAfter {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let expectation = match primary?.as_str()? {
            "always" => Expectation::Always,
            "always-multi-line" => Expectation::AlwaysMultiLine,
            _ => return None,
        };
        Some(Self { expectation })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        report_charset_warning(ctx, Self::NAME);
        let tree = tree(ctx);
        let source = tree.source;
        let line_break = line_break(ctx, source);
        for node in tree.nodes.iter().skip(1) {
            let Some(at_rule) = node.at_rule() else {
                continue;
            };
            if is_charset_at_rule(at_rule.name) || skip_at_rule(ctx.syntax, &at_rule) {
                continue;
            }
            // Stylelint checks the character after the name in a source built as
            // `@name` + params, without the leading `@` in the measured index.
            let head = at_rule_head(source, node.start as usize, &at_rule);
            let index = at_rule.name.len();
            if !whitespace_after_violates(
                Whitespace::Newline,
                self.expectation,
                head,
                index,
                None,
                true,
            ) {
                continue;
            }
            let message = format!("Expected newline after at-rule name \"@{}\"", at_rule.name);
            let report_span = point(node.start as usize + index);
            let fix = if fix_allowed(ctx.syntax, source, &at_rule) {
                let (start, end) = after_name_span(&at_rule);
                let after_name = source.get(start..end).unwrap_or("");
                // Only the leading whitespace is trimmed to the first existing line
                // break; comments and any text behind it stay in place.
                let leading_end = after_name
                    .char_indices()
                    .find(|(_, c)| !c.is_whitespace())
                    .map_or(after_name.len(), |(i, _)| i);
                let leading = &after_name[..leading_end];
                let replacement = if let Some(pos) = find_line_break(leading) {
                    format!("{}{}", &leading[pos..], &after_name[leading_end..])
                } else {
                    format!("{line_break}{after_name}")
                };
                Some(Fix::single(span(start, end), replacement))
            } else {
                None
            };
            ctx.report_with_fix(Self::NAME, report_span, message, fix);
        }
    }
}

crate::impl_rule_runner!(StylisticAtRuleNameNewlineAfter, run_once);

/// Finds the byte offset of the first `\r\n` or `\n` in `text`.
fn find_line_break(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    for i in 0..bytes.len() {
        if bytes[i] == b'\n' {
            return Some(if i > 0 && bytes[i - 1] == b'\r' {
                i - 1
            } else {
                i
            });
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::StylisticAtRuleNameNewlineAfter;
    use crate::rules::CssRule;
    use crate::tester::{ExpectedWarning, FailCase, Tester, reject_start};

    const NAME: &str = StylisticAtRuleNameNewlineAfter::NAME;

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

    fn expected_after(name: &str) -> String {
        format!("Expected newline after at-rule name \"{}\"", name)
    }

    #[test]
    fn from_configuration_accepts_valid_options_and_rejects_invalid_ones() {
        assert!(
            StylisticAtRuleNameNewlineAfter::from_configuration(Some(&json!("always")), None)
                .is_some()
        );
        assert!(
            StylisticAtRuleNameNewlineAfter::from_configuration(
                Some(&json!("always-multi-line")),
                None
            )
            .is_some()
        );
        assert!(
            StylisticAtRuleNameNewlineAfter::from_configuration(Some(&json!("unknown")), None)
                .is_none()
        );
        assert!(StylisticAtRuleNameNewlineAfter::from_configuration(None, None).is_none());
    }

    #[test]
    fn stylelint_always() {
        let pass = &[
            "@layer\nbase;",
            "@layer\r\nbase;",
            "@import\n\"x.css\";",
            "@import\n\"x.css\" screen and (orientation:landscape);",
            "@import\nurl(\"x.css\");",
            "@import\nurl(\"x.css\") screen and (orientation:landscape);",
            "@namespace\nurl(XML-namespace-URL);",
            "@media\n(min-width: 700px) and (orientation: landscape) { }",
            "@media\n(min-width: 700px)\nand (orientation: landscape) { }",
            "@media\r\n(min-width: 700px)\r\nand (orientation: landscape) { }",
            "@media\n(min-width: 700px) and\n(orientation: landscape) { }",
            "@media\n(min-width: 700px) and (orientation: landscape)  { }",
            "@media\n(min-width: 700px) and (orientation: landscape)\n{ }",
            "@media\n(min-width: 700px) and (orientation: landscape)\r\n{ }",
            "@media\n(min-width: 700px)  and (orientation: landscape) { }",
            "@media\n(min-width: 700px)\r\nand (orientation: landscape) { }",
            "@supports\n(animation-name: test) { }",
            "@keyframes\nidentifier { }",
            "@-webkit-keyframes\nidentifier { }",
            "@viewport { }",
            "@viewport{ }",
            "@viewport\n{ }",
            "@viewport\r\n\r\n{ }",
            "@counter-style\nwinners-list { }",
            "@font-face { };",
            "@unknown\n\"ident\";",
            "@unknown\nident { };",
            "a { color: pink; @crazy-custom-at-rule; }",
            "@layer\n\nbase;",
            "@layer\r\n\r\nbase;",
            "@media\n\n(width <= 100px) { }",
        ];
        let fail = &[
            reject_start(
                "@layer(l);",
                Some("@layer\n(l);"),
                expected_after("@layer"),
                (1, 6),
            ),
            reject_start(
                "@import\"x.css\";",
                Some("@import\n\"x.css\";"),
                expected_after("@import"),
                (1, 7),
            ),
            reject_start(
                "@import  \"x.css\";",
                Some("@import\n  \"x.css\";"),
                expected_after("@import"),
                (1, 7),
            ),
            reject_start(
                "@charset \"utf-8\";\n@CHARSET 'utf-8';\n@charset  \"utf-8\" ;\n@charset\n\"utf-8\";",
                None,
                charset_message(),
                (1, 1),
            ),
            reject_start(
                "@media /* c */ (a) { }",
                Some("@media\n /* c */ (a) { }"),
                expected_after("@media"),
                (1, 6),
            ),
            reject_start(
                "@media /*\n*/ (a) { }",
                Some("@media\n /*\n*/ (a) { }"),
                expected_after("@media"),
                (1, 6),
            ),
            reject_start(
                "@media/*\n*/(a) { }",
                Some("@media\n/*\n*/(a) { }"),
                expected_after("@media"),
                (1, 6),
            ),
            reject_start(
                "@media  \n\t(a) { }",
                Some("@media\n\t(a) { }"),
                expected_after("@media"),
                (1, 6),
            ),
            reject_start(
                "@media \r\n(a) { }",
                Some("@media\r\n(a) { }"),
                expected_after("@media"),
                (1, 6),
            ),
            reject_start(
                "@media\t(a) { }",
                Some("@media\n\t(a) { }"),
                expected_after("@media"),
                (1, 6),
            ),
            reject_start(
                "@media (a) { }\r\nb { }",
                Some("@media\r\n (a) { }\r\nb { }"),
                expected_after("@media"),
                (1, 6),
            ),
            reject_start(
                "@media (width <= 100px) { }",
                Some("@media\n (width <= 100px) { }"),
                expected_after("@media"),
                (1, 6),
            ),
            reject_start(
                "@media(width <= 100px) { }",
                Some("@media\n(width <= 100px) { }"),
                expected_after("@media"),
                (1, 6),
            ),
            reject_start(
                "@media  (width <= 100px) { }",
                Some("@media\n  (width <= 100px) { }"),
                expected_after("@media"),
                (1, 6),
            ),
            reject_start(
                "@unknown \"ident\";",
                Some("@unknown\n \"ident\";"),
                expected_after("@unknown"),
                (1, 8),
            ),
            reject_start(
                "@unknown\"ident\";",
                Some("@unknown\n\"ident\";"),
                expected_after("@unknown"),
                (1, 8),
            ),
            reject_start(
                "@unknown\"ident\" { };",
                Some("@unknown\n\"ident\" { };"),
                expected_after("@unknown"),
                (1, 8),
            ),
            reject_start(
                "@unknown ident { };",
                Some("@unknown\n ident { };"),
                expected_after("@unknown"),
                (1, 8),
            ),
            reject_start(
                "@unknown  ident { };",
                Some("@unknown\n  ident { };"),
                expected_after("@unknown"),
                (1, 8),
            ),
            reject_start(
                "@-webkit-keyframes identifier { }",
                Some("@-webkit-keyframes\n identifier { }"),
                expected_after("@-webkit-keyframes"),
                (1, 18),
            ),
        ];
        Tester::new(NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_always_multi_line() {
        let pass = &[
            "@layer base;",
            "@layer base\n;",
            "@layer  base;",
            "@media  (min-width:1px) {\na {}\n}",
            "@layer\nbase;",
            "@layer\r\nbase;",
            "@import\"x.css\";",
            "@import \"x.css\";",
            "@import \"x.css\" screen and (orientation:landscape);",
            "@import url(\"x.css\");",
            "@import\nurl(\"x.css\");",
            "@import url(\"x.css\") screen and (orientation:landscape);",
            "@namespace url(XML-namespace-URL);",
            "@media(min-width: 700px) and (orientation: landscape) { }",
            "@media (min-width: 700px) and (orientation: landscape) { }",
            "@media (min-width: 700px) and (orientation: landscape)  { }",
            "@media (min-width: 700px) and (orientation: landscape)\n{ }",
            "@media\n(min-width: 700px) and (orientation: landscape) { }",
            "@media\r\n(min-width: 700px) and (orientation: landscape) { }",
            "@supports (animation-name: test) { }",
            "@supports(animation-name: test) { }",
            "@keyframes identifier { }",
            "@-webkit-keyframes identifier { }",
            "@viewport { }",
            "@viewport{ }",
            "@viewport\n{ }",
            "@viewport\n\n{ }",
            "@counter-style winners-list { }",
            "@font-face { };",
            "@unknown \"ident\";",
            "@unknown\"ident\";",
            "@unknown ident { };",
            "@layer\n\nbase;",
            "@layer\r\n\r\nbase;",
            "@media\n\n(min-width: 700px) and (orientation: landscape) { }",
        ];
        let fail = &[
            reject_start(
                "@media /*\n*/ (a) and (b) { }",
                Some("@media\n /*\n*/ (a) and (b) { }"),
                expected_after("@media"),
                (1, 6),
            ),
            reject_start(
                "@import url(\"x.css\")\nscreen and (orientation:landscape);",
                Some("@import\n url(\"x.css\")\nscreen and (orientation:landscape);"),
                expected_after("@import"),
                (1, 7),
            ),
            reject_start(
                "@import url(\"x.css\")\r\nscreen and (orientation:landscape);",
                Some("@import\r\n url(\"x.css\")\r\nscreen and (orientation:landscape);"),
                expected_after("@import"),
                (1, 7),
            ),
            reject_start(
                "@media (\nmin-width: 700px) and (orientation: landscape) { }",
                Some("@media\n (\nmin-width: 700px) and (orientation: landscape) { }"),
                expected_after("@media"),
                (1, 6),
            ),
            reject_start(
                "@media (\r\nmin-width: 700px) and (orientation: landscape) { }",
                Some("@media\r\n (\r\nmin-width: 700px) and (orientation: landscape) { }"),
                expected_after("@media"),
                (1, 6),
            ),
            reject_start(
                "@media (min-width: 700px\n) and (orientation: landscape) { }",
                Some("@media\n (min-width: 700px\n) and (orientation: landscape) { }"),
                expected_after("@media"),
                (1, 6),
            ),
            reject_start(
                "@media (min-width\n: 700px) and (orientation: landscape) { }",
                Some("@media\n (min-width\n: 700px) and (orientation: landscape) { }"),
                expected_after("@media"),
                (1, 6),
            ),
            reject_start(
                "@media (min-width:\n700px) and (orientation: landscape) { }",
                Some("@media\n (min-width:\n700px) and (orientation: landscape) { }"),
                expected_after("@media"),
                (1, 6),
            ),
        ];
        Tester::new(NAME, json!(["always-multi-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_always_scss() {
        let pass = &[
            "@mixin\nmixin() { @content; }; .colors { @include\nmixin { color: $color; }}",
            "@mixin\r\nmixin() { @content; }; .colors { @include\r\nmixin { color: $color; }}",
        ];
        let fail = &[reject_start_warnings(
            "@mixin mixin() { @content; }; .colors { @include mixin { color: $color; }}",
            Some("@mixin\n mixin() { @content; }; .colors { @include\n mixin { color: $color; }}"),
            vec![
                (expected_after("@mixin"), (1, 6)),
                (expected_after("@include"), (1, 48)),
            ],
        )];
        Tester::new(
            "@stylistic/scss/at-rule-name-newline-after",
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
            "@nice-blue:#5B83AD;",
            "@nice-blue: #5B83AD;",
            "@nice-blue:\n#5B83AD;",
            "@variable: .bucket; .@{variable} { }",
            "@detached-ruleset: { background: red; }; .top { @detached-ruleset(); }",
            "@my-ruleset: { .my-selector { background-color: black; } };",
            ".class1 { .mixin(#ddd) }",
            ".button { &-ok {} }",
        ];
        let fail = &[
            reject_start(
                "@nice-blue: #5B83AD;\n@media (min-width: 1px) { a { color: @nice-blue } }",
                Some("@nice-blue: #5B83AD;\n@media\n (min-width: 1px) { a { color: @nice-blue } }"),
                expected_after("@media"),
                (2, 6),
            ),
            reject_start(
                "@import(reference) \"x.less\";",
                None,
                expected_after("@import"),
                (1, 7),
            ),
            reject_start("@plugin\"p\";", None, expected_after("@plugin"), (1, 7)),
            reject_start(
                "@import/* c */\"x.less\";",
                None,
                expected_after("@import"),
                (1, 7),
            ),
            reject_start(
                "@IMPORT(reference) \"x.less\";",
                None,
                expected_after("@IMPORT"),
                (1, 7),
            ),
            reject_start(
                "@import (reference) \"x.less\";",
                Some("@import\n (reference) \"x.less\";"),
                expected_after("@import"),
                (1, 7),
            ),
        ];
        Tester::new(
            "@stylistic/less/at-rule-name-newline-after",
            json!(["always"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-less")
        .with_fix(true)
        .test();
    }
}
