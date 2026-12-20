//! Requires a single space after at-rule names (`@stylistic/at-rule-name-space-after`).
//!
//! # Checked Constructs
//!
//! 1. Standard at-rules; `@charset` is skipped after the plugin's charset hint.
//! 2. Sass's bodiless, paramless `@content` and Less variables, mixins and
//!    detached-ruleset calls (`@dr()`, and the parser's split `@dr$()`) are skipped.
//! 3. `always` requires one space immediately after the name; `always-single-line`
//!    asks only when the at-rule head is single-line.
//! 4. Under Less, `@import`/`@plugin` fixes are refused when no whitespace already
//!    follows the name, because adding one changes how Less parses the directive.

use oxc_css_parser::Syntax;
use serde_json::Value;

use super::common::{
    Expectation, Whitespace, is_charset_at_rule, point, report_charset_warning, span, tree,
    whitespace_after_violates,
};
use crate::{
    context::LintContext,
    diagnostic::Fix,
    rules::{CssRule, scss::common::AtRuleView},
};

crate::define_oxstyle_rule! {
    /// Requires a single space after at-rule names.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/at-rule-name-space-after/README.md>
    ///
    /// ### What it does
    ///
    /// Enforces a single space between an at-rule's name and its params. `always`
    /// requires it everywhere, and `always-single-line` only in single-line at-rules.
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to keep spacing after at-rule names consistent with surrounding
    /// code.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// @import"x.css";
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// @import "x.css";
    /// ```
    "@stylistic/at-rule-name-space-after", style, fix = fix;
    #[derive(Debug, Clone, Copy)]
    pub struct StylisticAtRuleNameSpaceAfter {
        /// `always` or `always-single-line`.
        expectation: Expectation,
    }
}

impl CssRule for StylisticAtRuleNameSpaceAfter {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let expectation = match primary?.as_str()? {
            "always" => Expectation::Always,
            "always-single-line" => Expectation::AlwaysSingleLine,
            _ => return None,
        };
        Some(Self { expectation })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        report_charset_warning(ctx, Self::NAME);
        let tree = tree(ctx);
        let source = tree.source;
        for node in tree.nodes.iter().skip(1) {
            let Some(at_rule) = node.at_rule() else {
                continue;
            };
            if is_charset_at_rule(at_rule.name) || skip_at_rule(ctx.syntax, &at_rule) {
                continue;
            }
            let head = at_rule_head(source, node.start as usize, &at_rule);
            let index = at_rule.name.len();
            if !whitespace_after_violates(
                Whitespace::Space,
                self.expectation,
                head,
                index,
                None,
                false,
            ) {
                continue;
            }
            let message = format!(
                "Expected single space after at-rule name \"@{}\"",
                at_rule.name
            );
            let report_span = point(node.start as usize + index);
            let fix = if fix_allowed(ctx.syntax, source, &at_rule) {
                let (start, end) = after_name_span(&at_rule);
                Some(Fix::single(span(start, end), " "))
            } else {
                None
            };
            ctx.report_with_fix(Self::NAME, report_span, message, fix);
        }
    }
}

crate::impl_rule_runner!(StylisticAtRuleNameSpaceAfter, run_once);

/// Whether the syntax's `isStandardAtRule` passes this at-rule over.
///
/// Sass's bodiless, paramless `@content` is no standard at-rule. `postcss-scss`
/// can give our AST an `@content;` whose span includes the semicolon, so `";"`
/// is treated as empty params here too. Under Less, a detached-ruleset call is
/// recognised by its empty `after_name` and `()` params; `$()` is the parser's
/// split spelling of `@dr$()`, which Less reads as `@dr` followed by `()`.
pub(super) fn skip_at_rule(syntax: Syntax, at_rule: &AtRuleView<'_>) -> bool {
    if at_rule.is_variable || at_rule.is_mixin {
        return true;
    }
    match syntax {
        Syntax::Scss => !at_rule.has_block && (at_rule.params.is_empty() || at_rule.params == ";"),
        Syntax::Less => {
            !at_rule.has_block
                && at_rule.after_name.is_empty()
                && (at_rule.params.starts_with("()") || at_rule.params.starts_with("$()"))
        }
        _ => false,
    }
}

/// Whether a fix may write whitespace behind the at-rule's name.
///
/// Less reads `@import` and `@plugin` as directives only when whitespace already
/// follows the name; inserting a space into `@import(reference) "x"` would turn
/// text into a directive. Other at-rules and syntaxes are always fixable.
pub(super) fn fix_allowed(syntax: Syntax, source: &str, at_rule: &AtRuleView<'_>) -> bool {
    if syntax == Syntax::Less
        && (at_rule.name.eq_ignore_ascii_case("import")
            || at_rule.name.eq_ignore_ascii_case("plugin"))
    {
        let start = at_rule.name_span.end as usize;
        let end = if at_rule.params.is_empty() {
            start
        } else {
            at_rule.params_span.start as usize
        };
        let after = source.get(start..end).unwrap_or("");
        return after.chars().next().is_some_and(char::is_whitespace);
    }
    true
}

/// The source slice Stylelint checks, running from the leading `@` through the
/// at-rule name and params.
pub(super) fn at_rule_head<'a>(source: &'a str, start: usize, at_rule: &AtRuleView<'a>) -> &'a str {
    let end = if at_rule.params.is_empty() {
        at_rule.name_span.end as usize
    } else {
        at_rule.params_span.end as usize
    };
    source.get(start..end).unwrap_or("")
}

/// Byte span between the end of the at-rule's name and the start of its params.
pub(super) fn after_name_span(at_rule: &AtRuleView<'_>) -> (usize, usize) {
    let start = at_rule.name_span.end as usize;
    let end = if at_rule.params.is_empty() {
        start
    } else {
        (at_rule.params_span.start as usize).max(start)
    };
    (start, end)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::StylisticAtRuleNameSpaceAfter;
    use crate::rules::CssRule;
    use crate::tester::{FailCase, Tester, reject_start};

    const NAME: &str = StylisticAtRuleNameSpaceAfter::NAME;

    fn charset_message() -> String {
        crate::rules::stylistic::common::CHARSET_RULE_MESSAGE.to_owned()
    }

    fn expected_after(name: &str) -> String {
        format!("Expected single space after at-rule name \"{}\"", name)
    }

    #[test]
    fn from_configuration_accepts_valid_options_and_rejects_invalid_ones() {
        assert!(
            StylisticAtRuleNameSpaceAfter::from_configuration(Some(&json!("always")), None)
                .is_some()
        );
        assert!(
            StylisticAtRuleNameSpaceAfter::from_configuration(
                Some(&json!("always-single-line")),
                None
            )
            .is_some()
        );
        assert!(
            StylisticAtRuleNameSpaceAfter::from_configuration(Some(&json!("unknown")), None)
                .is_none()
        );
        assert!(StylisticAtRuleNameSpaceAfter::from_configuration(None, None).is_none());
    }

    #[test]
    fn stylelint_always() {
        let pass = &[
            "@layer base;",
            "@import \"x.css\";",
            "@import \"x.css\" screen and (orientation:landscape);",
            "@import url(\"x.css\");",
            "@import url(\"x.css\") screen and (orientation:landscape);",
            "@namespace url(XML-namespace-URL);",
            "@media (min-width: 700px) and (orientation: landscape) { }",
            "@media (min-width: 700px) and (orientation: landscape)  { }",
            "@media (min-width: 700px) and (orientation: landscape)\n{ }",
            "@media (min-width: 700px) and (orientation: landscape)\r\n{ }",
            "@media (min-width: 700px)  and (orientation: landscape) { }",
            "@media (min-width: 700px)\nand (orientation: landscape) { }",
            "@media (min-width: 700px)\r\nand (orientation: landscape) { }",
            "@supports (animation-name: test) { }",
            "@keyframes identifier { }",
            "@-webkit-keyframes identifier { }",
            "@viewport { }",
            "@viewport{ }",
            "@viewport\n{ }",
            "@viewport\r\n{ }",
            "@viewport\n\n{ }",
            "@viewport\r\n\r\n{ }",
            "@counter-style winners-list { }",
            "@font-face { };",
            "@unknown \"ident\";",
            "@unknown ident { };",
            "a { color: pink; @crazy-custom-at-rule; }",
        ];
        let fail = &[
            reject_start(
                "@layer(l);",
                Some("@layer (l);"),
                expected_after("@layer"),
                (1, 6),
            ),
            reject_start(
                "@import\"x.css\";",
                Some("@import \"x.css\";"),
                expected_after("@import"),
                (1, 7),
            ),
            reject_start(
                "@import  \"x.css\";",
                Some("@import \"x.css\";"),
                expected_after("@import"),
                (1, 7),
            ),
            reject_start(
                "@import\n\"x.css\";",
                Some("@import \"x.css\";"),
                expected_after("@import"),
                (1, 7),
            ),
            reject_start(
                "@import\r\n\"x.css\";",
                Some("@import \"x.css\";"),
                expected_after("@import"),
                (1, 7),
            ),
            reject_start(
                "@import\n\n\"x.css\";",
                Some("@import \"x.css\";"),
                expected_after("@import"),
                (1, 7),
            ),
            reject_start(
                "@import\r\n\r\n\"x.css\";",
                Some("@import \"x.css\";"),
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
                "@media(width <= 100px) { }",
                Some("@media (width <= 100px) { }"),
                expected_after("@media"),
                (1, 6),
            ),
            reject_start(
                "@media\n(width <= 100px) { }",
                Some("@media (width <= 100px) { }"),
                expected_after("@media"),
                (1, 6),
            ),
            reject_start(
                "@media\r\n(width <= 100px) { }",
                Some("@media (width <= 100px) { }"),
                expected_after("@media"),
                (1, 6),
            ),
            reject_start(
                "@media  (width <= 100px) { }",
                Some("@media (width <= 100px) { }"),
                expected_after("@media"),
                (1, 6),
            ),
            reject_start(
                "@unknown\"ident\";",
                Some("@unknown \"ident\";"),
                expected_after("@unknown"),
                (1, 8),
            ),
            reject_start(
                "@unknown\"ident\" { };",
                Some("@unknown \"ident\" { };"),
                expected_after("@unknown"),
                (1, 8),
            ),
            reject_start(
                "@unknown  ident { };",
                Some("@unknown ident { };"),
                expected_after("@unknown"),
                (1, 8),
            ),
            reject_start(
                "@-webkit-keyframes  ident { };",
                Some("@-webkit-keyframes ident { };"),
                expected_after("@-webkit-keyframes"),
                (1, 18),
            ),
            reject_start(
                "@media/*comment*/(width <= 100px) { }",
                Some("@media /*comment*/(width <= 100px) { }"),
                expected_after("@media"),
                (1, 6),
            ),
        ];
        Tester::new(NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_always_single_line() {
        let pass = &[
            "@layer base;",
            "@layer\nbase;",
            "@layer\r\nbase;",
            "@layer\n\nbase;",
            "@layer\r\n\r\nbase;",
            "@import \"x.css\";",
            "@import \"x.css\" screen and (orientation:landscape);",
            "@import url(\"x.css\");",
            "@import\nurl(\"x.css\");",
            "@import\r\nurl(\"x.css\");",
            "@import url(\"x.css\") screen and (orientation:landscape);",
            "@namespace url(XML-namespace-URL);",
            "@media (min-width: 700px) and (orientation: landscape) { }",
            "@media (min-width: 700px) and (orientation: landscape)  { }",
            "@media (min-width: 700px) and (orientation: landscape)\n{ }",
            "@media (min-width: 700px) and (orientation: landscape)\r\n{ }",
            "@media (min-width: 700px)  and (orientation: landscape) { }",
            "@media (min-width: 700px)\nand (orientation: landscape) { }",
            "@media (min-width: 700px)\r\nand (orientation: landscape) { }",
            "@media(min-width: 700px)\nand (orientation: landscape) { }",
            "@media(min-width: 700px)\r\nand (orientation: landscape) { }",
            "@media(min-width: 700px) and\n(orientation: landscape) { }",
            "@media(min-width: 700px) and\r\n(orientation: landscape) { }",
            "@media\n(min-width: 700px) and (orientation: landscape) { }",
            "@media\r\n(min-width: 700px) and (orientation: landscape) { }",
            "@supports (animation-name: test) { }",
            "@keyframes identifier { }",
            "@-webkit-keyframes identifier { }",
            "@viewport { }",
            "@viewport{ }",
            "@viewport\n{ }",
            "@viewport\r\n{ }",
            "@viewport\n\n{ }",
            "@viewport\r\n\r\n{ }",
            "@counter-style winners-list { }",
            "@font-face { };",
            "@unknown \"ident\";",
            "@unknown ident { };",
        ];
        let fail = &[
            reject_start(
                "@import\"x.css\";",
                Some("@import \"x.css\";"),
                expected_after("@import"),
                (1, 7),
            ),
            reject_start(
                "@import  \"x.css\";",
                Some("@import \"x.css\";"),
                expected_after("@import"),
                (1, 7),
            ),
            reject_start(
                "@media(width <= 100px) { }",
                Some("@media (width <= 100px) { }"),
                expected_after("@media"),
                (1, 6),
            ),
            reject_start(
                "@media  (width <= 100px) { }",
                Some("@media (width <= 100px) { }"),
                expected_after("@media"),
                (1, 6),
            ),
            reject_start(
                "@unknown\"ident\";",
                Some("@unknown \"ident\";"),
                expected_after("@unknown"),
                (1, 8),
            ),
            reject_start(
                "@unknown\"ident\" { };",
                Some("@unknown \"ident\" { };"),
                expected_after("@unknown"),
                (1, 8),
            ),
            reject_start(
                "@unknown  ident { };",
                Some("@unknown ident { };"),
                expected_after("@unknown"),
                (1, 8),
            ),
            reject_start(
                "@-webkit-keyframes  ident { };",
                Some("@-webkit-keyframes ident { };"),
                expected_after("@-webkit-keyframes"),
                (1, 18),
            ),
        ];
        Tester::new(NAME, json!(["always-single-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_always_scss() {
        let pass = &["@mixin mixin() { @content; }; .colors { @include mixin { color: $color; }}"];
        let fail: Vec<FailCase> = Vec::new();
        Tester::new(
            "@stylistic/scss/at-rule-name-space-after",
            json!(["always"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }

    #[test]
    fn stylelint_always_less() {
        let pass = &[
            "@nice-blue:#5B83AD;",
            "@nice-blue: #5B83AD;",
            "@nice-blue:\n#5B83AD;",
            "@nice-blue\t: #5B83AD;",
            "@nice-blue\n: #5B83AD;",
            "@variable: .bucket; .@{variable} { }",
            "@detached-ruleset: { background: red; }; .top { @detached-ruleset(); }",
            "@detached-ruleset: { background: red; }; .top { @detached-ruleset()[background]; }",
            "@my-ruleset: { .my-selector { background-color: black; } };",
            ".class1 { .mixin(#ddd) }",
            ".button { &-ok {} }",
        ];
        let fail = &[
            reject_start(
                "@import(reference) \"x.less\";",
                None,
                expected_after("@import"),
                (1, 7),
            ),
            reject_start(
                "@import\"x.less\";",
                None,
                expected_after("@import"),
                (1, 7),
            ),
            reject_start(
                "@import/* c */\"x.less\";",
                None,
                expected_after("@import"),
                (1, 7),
            ),
            reject_start(
                "@plugin(args) \"p\";",
                None,
                expected_after("@plugin"),
                (1, 7),
            ),
            reject_start("@plugin\"p\";", None, expected_after("@plugin"), (1, 7)),
            reject_start(
                "a { @import(reference) \"x.less\"; }",
                None,
                expected_after("@import"),
                (1, 11),
            ),
            reject_start(
                "@import  \"x.less\";",
                Some("@import \"x.less\";"),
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
                "@media(min-width: 1px) { a { color: red } }",
                Some("@media (min-width: 1px) { a { color: red } }"),
                expected_after("@media"),
                (1, 6),
            ),
        ];
        Tester::new(
            "@stylistic/less/at-rule-name-space-after",
            json!(["always"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-less")
        .with_fix(true)
        .test();
    }

    #[test]
    fn stylelint_always_less_detached_ruleset_call_with_shorter_name() {
        let pass = &["a {\n\t@dr$();\n}"];
        let fail: Vec<FailCase> = Vec::new();
        Tester::new(
            "@stylistic/less/at-rule-name-space-after",
            json!(["always"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-less")
        .test();
    }
}
