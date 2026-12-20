//! Require or disallow the Unicode byte order mark (`@stylistic/unicode-bom`).
//!
//! PostCSS strips one leading BOM before rules run and exposes it as `has_bom`; the
//! rule checks that flag instead of scanning source text. Under `"always"` a plain
//! CSS file whose first node is `@charset` (any case) gets the contradiction warning,
//! because a BOM would outrank the encoding declaration. SCSS and Less files always
//! receive the BOM as any other file does.

use serde_json::Value;

use super::common::{is_charset_at_rule, point, report_charset_warning, span, tree};
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Require or disallow the Unicode Byte Order Mark.
    ///
    /// Primary option: `"always"` or `"never"`.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/unicode-bom/README.md>
    ///
    /// ### What it does
    ///
    /// Requires a leading Unicode BOM with `"always"` or forbids one with `"never"`.
    ///
    /// ### Why is this bad?
    ///
    /// A stylesheet should consistently carry or omit the BOM. Under `"always"`, a file
    /// opening with `@charset` contradicts the option because a BOM outranks it.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for `"always"`:
    ///
    /// ```css
    /// a {}
    /// ```
    ///
    /// Examples of **correct** code for `"always"`:
    ///
    /// ```css
    /// \u{feff}a {}
    /// ```
    "@stylistic/unicode-bom", style, fix = fix;
    #[derive(Debug, Clone, Copy)]
    pub struct StylisticUnicodeBom {
        /// `true` for `"always"`, `false` for `"never"`.
        always: bool,
    }
}

impl CssRule for StylisticUnicodeBom {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let always = match primary?.as_str()? {
            "always" => true,
            "never" => false,
            _ => return None,
        };
        Some(Self { always })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        if ctx.embedded().is_some() {
            return;
        }
        report_charset_warning(ctx, Self::NAME);
        if self.always {
            // A plain CSS file whose first node is a `@charset` gets the
            // contradiction warning rather than a mark: the mark would outrank
            // the encoding declaration. SCSS and Less compilers do not carry a
            // file BOM into their output, so a charset there does not contradict.
            if ctx.syntax == oxc_css_parser::Syntax::Css {
                let tree = tree(ctx);
                let first = tree.nodes[0]
                    .children
                    .first()
                    .copied()
                    .and_then(|id| tree.nodes[id].at_rule());
                if first.is_some_and(|at_rule| is_charset_at_rule(at_rule.name)) {
                    ctx.report(
                        Self::NAME,
                        point(0),
                        "The \"always\" option contradicts the \"@charset\" standing first in the file; set \"never\" or leave the rule unset",
                    );
                    return;
                }
            }
            if !ctx.has_bom {
                ctx.report_with_fix(
                    Self::NAME,
                    point(0),
                    "Expected Unicode BOM",
                    Fix::single(point(0), "\u{feff}"),
                );
            }
        } else if ctx.has_bom {
            // The BOM sits before every offset a rule sees; the fix layer owns the
            // leading mark and applies an empty head edit in the BOM-less coordinates.
            ctx.report_with_fix(
                Self::NAME,
                point(0),
                "Unexpected Unicode BOM",
                Fix::single(span(0, 0), String::new()),
            );
        }
    }
}

crate::impl_rule_runner!(StylisticUnicodeBom, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::tester::{Tester, reject_message, reject_messages};

    #[test]
    fn stylelint_css_always() {
        let pass = vec!["\u{feff}", "\u{feff}a{}"];
        let fail = vec![
            reject_message("", Some("\u{feff}"), "Expected Unicode BOM (@stylistic/unicode-bom)"),
            reject_message("a{}", Some("\u{feff}a{}"), "Expected Unicode BOM (@stylistic/unicode-bom)"),
            reject_messages("@charset \"utf-8\";\na{}", Some("@charset \"utf-8\";\na{}"), vec!["The \"@stylistic/\" rules pass over \"@charset\"; enable the \"at-charset-rule-no-invalid\" rule to have its spelling checked (@stylistic/unicode-bom)".to_string(), "The \"always\" option contradicts the \"@charset\" standing first in the file; set \"never\" or leave the rule unset (@stylistic/unicode-bom)".to_string()]),
            reject_messages("@CHARSET 'utf-8';\na{}", Some("@CHARSET 'utf-8';\na{}"), vec!["The \"@stylistic/\" rules pass over \"@charset\"; enable the \"at-charset-rule-no-invalid\" rule to have its spelling checked (@stylistic/unicode-bom)".to_string(), "The \"always\" option contradicts the \"@charset\" standing first in the file; set \"never\" or leave the rule unset (@stylistic/unicode-bom)".to_string()]),
            reject_messages("\u{feff}@charset \"utf-8\";\na{}", Some("\u{feff}@charset \"utf-8\";\na{}"), vec!["The \"@stylistic/\" rules pass over \"@charset\"; enable the \"at-charset-rule-no-invalid\" rule to have its spelling checked (@stylistic/unicode-bom)".to_string(), "The \"always\" option contradicts the \"@charset\" standing first in the file; set \"never\" or leave the rule unset (@stylistic/unicode-bom)".to_string()]),
            reject_messages("@charset \"utf-8\";\na{}", Some("@charset \"utf-8\";\na{}"), vec!["The \"@stylistic/\" rules pass over \"@charset\"; enable the \"at-charset-rule-no-invalid\" rule to have its spelling checked (@stylistic/unicode-bom)".to_string(), "The \"always\" option contradicts the \"@charset\" standing first in the file; set \"never\" or leave the rule unset (@stylistic/unicode-bom)".to_string()]),
            reject_messages("a{}\n@charset \"utf-8\";", Some("\u{feff}a{}\n@charset \"utf-8\";"), vec!["The \"@stylistic/\" rules pass over \"@charset\"; enable the \"at-charset-rule-no-invalid\" rule to have its spelling checked (@stylistic/unicode-bom)".to_string(), "Expected Unicode BOM (@stylistic/unicode-bom)".to_string()]),
            reject_messages("a { @charset \"utf-8\"; }", Some("\u{feff}a { @charset \"utf-8\"; }"), vec!["The \"@stylistic/\" rules pass over \"@charset\"; enable the \"at-charset-rule-no-invalid\" rule to have its spelling checked (@stylistic/unicode-bom)".to_string(), "Expected Unicode BOM (@stylistic/unicode-bom)".to_string()]),
        ];
        Tester::new("@stylistic/unicode-bom", json!(["always"]), pass, fail)
            .with_fix(true)
            .test();
    }
    #[test]
    fn stylelint_css_never() {
        let pass = vec!["", "a{}"];
        let fail = vec![
            reject_message("\u{feff}", Some(""), "Unexpected Unicode BOM (@stylistic/unicode-bom)"),
            reject_message("\u{feff}a{}", Some("a{}"), "Unexpected Unicode BOM (@stylistic/unicode-bom)"),
            reject_messages("\u{feff}@charset \"utf-8\";\na{}", Some("@charset \"utf-8\";\na{}"), vec!["The \"@stylistic/\" rules pass over \"@charset\"; enable the \"at-charset-rule-no-invalid\" rule to have its spelling checked (@stylistic/unicode-bom)".to_string(), "Unexpected Unicode BOM (@stylistic/unicode-bom)".to_string()]),
        ];
        Tester::new("@stylistic/unicode-bom", json!(["never"]), pass, fail)
            .with_fix(true)
            .test();
    }
    #[test]
    fn stylelint_html_always() {
        let pass = vec![
            "<a style=\"color: red;\"></a>",
            "<a style=\"\u{feff}color: red;\"></a>",
            "<style>a{}</style>",
            "<style>\u{feff}a{}</style>",
        ];
        Tester::new("@stylistic/unicode-bom", json!(["always"]), pass, [])
            .with_custom_syntax("postcss-html")
            .test();
    }
    #[test]
    fn stylelint_html_never() {
        let pass = vec![
            "<a style=\"color: red;\"></a>",
            "<a style=\"\u{feff}color: red;\"></a>",
            "<style>a{}</style>",
            "<style>\u{feff}a{}</style>",
        ];
        Tester::new("@stylistic/unicode-bom", json!(["never"]), pass, [])
            .with_custom_syntax("postcss-html")
            .test();
    }
    #[test]
    fn stylelint_scss_always() {
        let fail = vec![reject_message(
            "@charset \"utf-8\";\na{}",
            Some("\u{feff}@charset \"utf-8\";\na{}"),
            "Expected Unicode BOM (@stylistic/scss/unicode-bom)",
        )];
        Tester::new("@stylistic/scss/unicode-bom", json!(["always"]), [], fail)
            .with_custom_syntax("postcss-scss")
            .with_fix(true)
            .test();
    }
    #[test]
    fn stylelint_less_always() {
        let fail = vec![reject_message(
            "@charset \"utf-8\";\na{}",
            Some("\u{feff}@charset \"utf-8\";\na{}"),
            "Expected Unicode BOM (@stylistic/less/unicode-bom)",
        )];
        Tester::new("@stylistic/less/unicode-bom", json!(["always"]), [], fail)
            .with_custom_syntax("postcss-less")
            .with_fix(true)
            .test();
    }
}
