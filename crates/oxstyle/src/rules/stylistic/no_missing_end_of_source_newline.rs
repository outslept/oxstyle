//! `@stylistic/no-missing-end-of-source-newline` - requires a newline at end of file.
//!
//! # Checked Constructs
//!
//! 1. Any non-blank stylesheet whose source does not end in `\n` (`\r\n` also ends in `\n`).
//!    Empty files, whitespace-only files and files already ending in a line feed are ignored.
//! 2. The warning is reported at the last character of the source (`rootString.length - 1`
//!    in upstream), so trailing spaces or a closing brace determine its column.
//! 3. The fix appends the file's first line break (`\r\n` when the first `\n` follows `\r`,
//!    otherwise `\n`), unless the file already ends in a line break followed only by spaces
//!    and tabs: then that trailing run is removed instead. A bare `\r` is whitespace, not a
//!    line break, and therefore still receives `\n`.
//! 4. The rule has no settings beyond the boolean `true` primary option.

use serde_json::Value;

use super::common::{file_line_break, point, report_charset_warning, span};
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Require a newline at the end of every stylesheet.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/no-missing-end-of-source-newline/README.md>
    ///
    /// ### What it does
    ///
    /// Reports a non-blank stylesheet that does not end in a line feed. The fix adds the
    /// file's own line break, or removes trailing spaces and tabs when a line break already
    /// precedes them.
    ///
    /// ### Why is this bad?
    ///
    /// Files without a trailing newline create noisy diffs and trip tools that treat a
    /// missing final line break as a malformed text file.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a { color: pink; }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a { color: pink; }
    ///
    /// ```
    "@stylistic/no-missing-end-of-source-newline", style, fix = fix;
    #[derive(Debug, Clone)]
    pub struct StylisticNoMissingEndOfSourceNewline {}
}

impl CssRule for StylisticNoMissingEndOfSourceNewline {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        if primary == Some(&Value::Bool(true)) {
            Some(Self {})
        } else {
            None
        }
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        report_charset_warning(ctx, Self::NAME);
        if ctx.inline_style_root()
            || ctx
                .embedded()
                .is_some_and(|embedded| embedded.closes_on_host_line)
        {
            return;
        }
        let source = ctx.source;
        // Blank sources are ignored; a file ending in `\n` already has its newline (including
        // CRLF files, whose final byte is `\n`).
        if source.trim().is_empty() || source.ends_with('\n') {
            return;
        }

        // Upstream reports at `rootString.length - 1`, the last character's offset. Use the
        // last char boundary so multi-byte final characters map to their own line/column.
        let problem = source.char_indices().next_back().map_or(0, |(idx, _)| idx);
        let line_break = file_line_break(source);

        // A file ending in a line break plus spaces/tabs reports because of the trailing
        // whitespace: removing that run ends the file on the existing break. Any other file
        // gets a newline appended after its last character (including trailing spaces).
        let trimmed_end = source.trim_end_matches([' ', '\t']);
        let trailing_len = source.len() - trimmed_end.len();
        let fix = if trimmed_end.ends_with('\n') {
            Fix::single(
                span(source.len() - trailing_len, source.len()),
                String::new(),
            )
        } else {
            Fix::single(point(source.len()), line_break.to_owned())
        };

        ctx.report_with_fix(
            Self::NAME,
            point(problem),
            "Unexpected missing end-of-source newline",
            fix,
        );
    }
}

crate::impl_rule_runner!(StylisticNoMissingEndOfSourceNewline, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::StylisticNoMissingEndOfSourceNewline;
    use crate::{
        rules::CssRule,
        tester::{Tester, reject},
    };

    const NAME: &str = StylisticNoMissingEndOfSourceNewline::NAME;
    const REJECTED: &str = "Unexpected missing end-of-source newline";

    #[test]
    fn stylelint_true() {
        let pass = &[
            "",
            "\n",
            "a { color: pink; }\n",
            "a { color: pink; }\r\n",
            "a { color: pink; }\n\n\n",
            "a { color: pink; }\r\n\r\n\r\n",
        ];
        let fail = &[
            reject(
                "a { color: pink; }",
                Some("a { color: pink; }\n"),
                REJECTED,
                (1, 18, 1, 19),
            ),
            reject(
                "a { color: pink; }\n\n\nb{ color: orange; }",
                Some("a { color: pink; }\n\n\nb{ color: orange; }\n"),
                REJECTED,
                (4, 19, 4, 20),
            ),
            reject(
                "a { color: pink; }\r\n\r\n\r\nb{ color: orange; }",
                Some("a { color: pink; }\r\n\r\n\r\nb{ color: orange; }\r\n"),
                REJECTED,
                (4, 19, 4, 20),
            ),
            reject(
                "a { color: pink; };;",
                Some("a { color: pink; };;\n"),
                REJECTED,
                (1, 20, 1, 21),
            ),
            reject(
                "a { color: pink; }  ;  ;  ",
                Some("a { color: pink; }  ;  ;  \n"),
                REJECTED,
                (1, 26, 1, 27),
            ),
            reject(
                "a { color: pink; }   ",
                Some("a { color: pink; }   \n"),
                REJECTED,
                (1, 21, 1, 22),
            ),
            reject(
                "a { color: pink; }\n\n   ",
                Some("a { color: pink; }\n\n"),
                REJECTED,
                (3, 3, 3, 4),
            ),
            reject(";;", Some(";;\n"), REJECTED, (1, 2, 1, 3)),
            reject(
                "a { color:/*\r*/pink; }",
                Some("a { color:/*\r*/pink; }\n"),
                REJECTED,
                (1, 22, 1, 23),
            ),
            reject(
                "&.active {\n    top:\n    .tab {}\n}",
                Some("&.active {\n    top:\n    .tab {}\n}\n"),
                REJECTED,
                (4, 1, 4, 2),
            ),
            reject(
                "&.active {\r\n    top:\r\n    .tab {}\r\n}",
                Some("&.active {\r\n    top:\r\n    .tab {}\r\n}\r\n"),
                REJECTED,
                (4, 1, 4, 2),
            ),
        ];
        Tester::new(NAME, json!([true]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_true_postcss_html() {
        let pass = &[
            "<div>\n<style>\na {\n  color: red;\n}\n</style>\n\n</div>",
            "<a style=\"color: red;\"></a>",
            "<style>a {}  </style>",
            "<style>a {}</style>",
            "<style>\n\ta {}\n</style>",
        ];
        let mut omitted_fix = reject(
            "<div>\n<style>a {\n  color: red;\n}</style>\n\n</div>",
            None,
            REJECTED,
            (4, 1, 4, 2),
        );
        omitted_fix.unfixable = false;
        let fail = &[
            omitted_fix,
            reject(
                "<div>\n<style>a {\n  color: red;\n};;</style>\n\n</div>",
                Some("<div>\n<style>a {\n  color: red;\n};;\n</style>\n\n</div>"),
                REJECTED,
                (4, 3, 4, 4),
            ),
        ];
        Tester::new(NAME, json!([true]), pass, fail)
            .with_custom_syntax("postcss-html")
            .with_fix(true)
            .test();
    }

    #[test]
    fn only_true_enables_the_rule() {
        for primary in [json!(false), json!("always"), json!(1), json!([true])] {
            assert!(
                StylisticNoMissingEndOfSourceNewline::from_configuration(Some(&primary), None)
                    .is_none()
            );
        }
        assert!(StylisticNoMissingEndOfSourceNewline::from_configuration(None, None).is_none());
        assert!(
            StylisticNoMissingEndOfSourceNewline::from_configuration(Some(&json!(true)), None)
                .is_some()
        );
    }
}
