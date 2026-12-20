//! `@stylistic/no-empty-first-line` - disallows empty first lines.
//!
//! # Checked Constructs
//!
//! 1. A non-blank stylesheet whose leading CSS whitespace (`space`, `tab`, `\r`, `\n`, form
//!    feed) contains a line feed reports one warning at the start of the file. Blank
//!    stylesheets (empty, spaces only, line feeds only) are ignored.
//! 2. A no-break space or vertical tab is not CSS whitespace here: the tokenizer reads it as
//!    the head of the first selector, so it opens no empty first line.
//! 3. The fix deletes everything through the last leading line feed, keeping any indentation
//!    that precedes the first token, matching upstream's `OPENS_WITH_LINE_BREAK` run.
//!
//! PostCSS HTML host-line handling is not represented in this rule: the core receives the raw
//! file, not an extracted `<style>` section, so the upstream `postcss-html` group's host
//! coordinates are covered by the shared runner when present.

use serde_json::Value;

use super::common::{point, report_charset_warning, span};
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Disallow an empty line at the beginning of a stylesheet.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/no-empty-first-line/README.md>
    ///
    /// ### What it does
    ///
    /// Reports a stylesheet that opens with one or more empty lines before its first token
    /// and removes the leading line breaks in its fix. Blank stylesheets are ignored.
    ///
    /// ### Why is this bad?
    ///
    /// Leading empty lines add noise and make line numbers in reports and diffs less
    /// predictable. This rule keeps the first line meaningful.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    ///
    /// .class {}
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// .class {}
    /// ```
    "@stylistic/no-empty-first-line", style, fix = fix;
    #[derive(Debug, Clone)]
    pub struct StylisticNoEmptyFirstLine {}
}

impl CssRule for StylisticNoEmptyFirstLine {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        if primary == Some(&Value::Bool(true)) {
            Some(Self {})
        } else {
            None
        }
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        report_charset_warning(ctx, Self::NAME);
        let source = ctx.source;
        // A blank stylesheet has no first line token to displace, so it never reports.
        if source.trim().is_empty() {
            return;
        }

        // OPENS_WITH_LINE_BREAK: leading CSS whitespace down to its last line feed.
        let bytes = source.as_bytes();
        let mut prefix_end = 0usize;
        while prefix_end < bytes.len()
            && matches!(bytes[prefix_end], b' ' | b'\t' | b'\n' | b'\r' | 0x0c)
        {
            prefix_end += 1;
        }
        let Some(last_lf) = source[..prefix_end].rfind('\n') else {
            return;
        };
        // A leading no-break space or vertical tab stops the prefix before any line feed,
        // matching the tokenizer, which reads it as the head of the first selector.
        let lines = source[..=last_lf].bytes().filter(|&b| b == b'\n').count();
        if lines == 0 {
            return;
        }

        // Keep the indentation after the last leading line feed; only the run through that
        // break belongs to the reported empty first lines.
        let cut = last_lf + 1;
        ctx.report_with_fix(
            Self::NAME,
            point(0),
            "Unexpected empty line",
            Fix::single(span(0, cut), String::new()),
        );
    }
}

crate::impl_rule_runner!(StylisticNoEmptyFirstLine, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::StylisticNoEmptyFirstLine;
    use crate::{
        rules::CssRule,
        tester::{Tester, reject},
    };

    const NAME: &str = StylisticNoEmptyFirstLine::NAME;
    const REJECTED: &str = "Unexpected empty line";

    #[test]
    fn stylelint_true() {
        let pass = &[
            "",
            "  ",
            "\n",
            "\n\n",
            ".class {}",
            "\t.class {}   ",
            "   .class {}   ",
            "/* comment */",
            "\u{00A0}\n.class {}\n",
            "\u{000B}\n.class {}\n",
        ];
        let fail = &[
            reject(
                "\n.class {} \n",
                Some(".class {} \n"),
                REJECTED,
                (1, 1, 1, 2),
            ),
            reject("\r\n.class {}", Some(".class {}"), REJECTED, (1, 1, 1, 2)),
            reject(
                "\n/*some comment*/\n",
                Some("/*some comment*/\n"),
                REJECTED,
                (1, 1, 1, 2),
            ),
            reject(
                "\n/*some comment*/.class {}\na {}\n",
                Some("/*some comment*/.class {}\na {}\n"),
                REJECTED,
                (1, 1, 1, 2),
            ),
            reject(
                "\r\n\r\n\r\n\r\n.class {}",
                Some(".class {}"),
                REJECTED,
                (1, 1, 1, 2),
            ),
            reject(
                " \r\n\r\n\r\n\r\n.class {}",
                Some(".class {}"),
                REJECTED,
                (1, 1, 1, 2),
            ),
            reject(
                "               \n.class {}",
                Some(".class {}"),
                REJECTED,
                (1, 1, 1, 2),
            ),
            reject(
                "\n    .class {}",
                Some("    .class {}"),
                REJECTED,
                (1, 1, 1, 2),
            ),
            reject("\n;", Some(";"), REJECTED, (1, 1, 1, 2)),
            reject("\r\n;", Some(";"), REJECTED, (1, 1, 1, 2)),
            reject("\n;\n\n", Some(";\n\n"), REJECTED, (1, 1, 1, 2)),
            reject("\n; ;", Some("; ;"), REJECTED, (1, 1, 1, 2)),
            reject(
                "\n\u{00A0}\n.class {}\n",
                Some("\u{00A0}\n.class {}\n"),
                REJECTED,
                (1, 1, 1, 2),
            ),
        ];
        Tester::new(NAME, json!([true]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_true_postcss_html() {
        let pass = &["<style>\n;</style>"];
        let fail = &[reject(
            "<style>\n\n;</style>",
            Some("<style>\n;</style>"),
            REJECTED,
            (2, 1, 2, 2),
        )];
        Tester::new(NAME, json!([true]), pass, fail)
            .with_custom_syntax("postcss-html")
            .with_fix(true)
            .test();
    }

    #[test]
    fn only_true_enables_the_rule() {
        for primary in [json!(false), json!("always"), json!(1), json!([true])] {
            assert!(StylisticNoEmptyFirstLine::from_configuration(Some(&primary), None).is_none());
        }
        assert!(StylisticNoEmptyFirstLine::from_configuration(None, None).is_none());
        assert!(StylisticNoEmptyFirstLine::from_configuration(Some(&json!(true)), None).is_some());
    }
}
