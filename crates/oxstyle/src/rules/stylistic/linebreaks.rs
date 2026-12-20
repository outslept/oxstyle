//! Specifies unix or windows linebreaks (`@stylistic/linebreaks`).
//!
//! Only a line feed is a line break to PostCSS: `\n` alone or `\r\n` as a Windows
//! pair. A bare carriage return is ordinary whitespace and is left alone. Each line
//! whose break does not match the option is reported at the first character of the
//! break, and the fix respells every `\n`/`\r\n` in the file.

use serde_json::Value;

use super::common::{point, report_charset_warning, span};
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Specify unix or windows linebreaks.
    ///
    /// Primary option: `"unix"` (LF) or `"windows"` (CRLF).
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/linebreaks/README.md>
    ///
    /// ### What it does
    ///
    /// Requires every line break in the stylesheet to be `\n` (`"unix"`) or `\r\n`
    /// (`"windows"`).
    ///
    /// ### Why is this bad?
    ///
    /// Mixed line endings make diffs noisy and files inconsistent across platforms.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for `"unix"`:
    ///
    /// ```css
    /// a {}\r\nb {}
    /// ```
    ///
    /// Examples of **correct** code for `"unix"`:
    ///
    /// ```css
    /// a {}\nb {}
    /// ```
    "@stylistic/linebreaks", style, fix = fix;
    #[derive(Debug, Clone, Copy)]
    pub struct StylisticLinebreaks {
        /// `true` for `"windows"` (CRLF), `false` for `"unix"` (LF).
        windows: bool,
    }
}

impl CssRule for StylisticLinebreaks {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let windows = match primary?.as_str()? {
            "unix" => false,
            "windows" => true,
            _ => return None,
        };
        Some(Self { windows })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        report_charset_warning(ctx, Self::NAME);
        let source = ctx.source;
        let expected = if self.windows { "windows" } else { "unix" };
        let mut break_offsets = Vec::new();
        let bytes = source.as_bytes();
        let mut line_start = 0usize;
        while let Some(relative) = memchr::memchr(b'\n', &bytes[line_start..]) {
            let lf = line_start + relative;
            let has_cr = lf > line_start && bytes[lf - 1] == b'\r';
            if has_cr != self.windows {
                // The warning stands on the first character of the break: the
                // carriage return of a Windows pair, or the line feed alone.
                break_offsets.push(if has_cr { lf - 1 } else { lf });
            }
            line_start = lf + 1;
        }
        if break_offsets.is_empty() {
            return;
        }

        let replacement = respell_linebreaks(source, self.windows);
        // Every warning hands over the same whole-file respell fix; overlapping
        // edits from repeated reports are applied once by the fix pipeline.
        let fix = Fix::single(span(0, source.len()), replacement);
        for offset in break_offsets {
            ctx.report_with_fix(
                Self::NAME,
                point(offset),
                format!("Expected linebreak to be {expected}"),
                fix.clone(),
            );
        }
    }
}

/// Rewrites every `\n` or `\r\n` to the configured break, leaving bare `\r` alone.
fn respell_linebreaks(source: &str, windows: bool) -> String {
    let mut out = String::with_capacity(source.len() + source.len() / 16);
    let bytes = source.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'\r' && i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
            out.push_str(if windows { "\r\n" } else { "\n" });
            i += 2;
            continue;
        }
        if bytes[i] == b'\n' {
            out.push_str(if windows { "\r\n" } else { "\n" });
            i += 1;
            continue;
        }
        let ch = source[i..].chars().next().expect("valid UTF-8 index");
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

crate::impl_rule_runner!(StylisticLinebreaks, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::tester::{ExpectedWarning, FailCase, Tester, reject_start};

    fn reject_starts<'a, M: Into<String>>(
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

    #[test]
    fn stylelint_css_unix() {
        let pass = vec![
            "a {}\nb {}",
            "a {}\n\nb{}",
            "/** horse */\n\nb{}",
            "a{}\n\n/** horse */\n\nb{}",
            "\n\na {}\n\nb{}\n\n\n\n\n\n",
            "a { border: 1px\n solid \nred; }",
            "@media (min-width: 1px),\n(min-width: 2px) { a { b: c; } }",
            ".foo\n .bar { }",
            "a {\n}",
            "a {}\n b {}",
            "a {}\rb {}",
        ];
        let fail = vec![
            reject_start(
                "a {}\r\nb {}",
                Some("a {}\nb {}"),
                "Expected linebreak to be unix (@stylistic/linebreaks)",
                (1, 5),
            ),
            reject_start(
                "a {}\n\r\nb{}",
                Some("a {}\n\nb{}"),
                "Expected linebreak to be unix (@stylistic/linebreaks)",
                (2, 1),
            ),
            reject_start(
                "/** horse */\r\n\nb{}",
                Some("/** horse */\n\nb{}"),
                "Expected linebreak to be unix (@stylistic/linebreaks)",
                (1, 13),
            ),
            reject_start(
                "a{}\n\n/** horse */\r\n\nb{}",
                Some("a{}\n\n/** horse */\n\nb{}"),
                "Expected linebreak to be unix (@stylistic/linebreaks)",
                (3, 13),
            ),
            reject_start(
                "\n\na {}\r\n\nb{}",
                Some("\n\na {}\n\nb{}"),
                "Expected linebreak to be unix (@stylistic/linebreaks)",
                (3, 5),
            ),
            reject_start(
                "/* This is a\r\ncomment*/\na {}",
                Some("/* This is a\ncomment*/\na {}"),
                "Expected linebreak to be unix (@stylistic/linebreaks)",
                (1, 13),
            ),
            reject_start(
                "/*    This is a\r\ncomment*/\na {}",
                Some("/*    This is a\ncomment*/\na {}"),
                "Expected linebreak to be unix (@stylistic/linebreaks)",
                (1, 16),
            ),
            reject_start(
                "/*This is a\r\ncomment*/\na {}",
                Some("/*This is a\ncomment*/\na {}"),
                "Expected linebreak to be unix (@stylistic/linebreaks)",
                (1, 12),
            ),
            reject_start(
                "\n\n/* This is\na\r\ncomment*/\na {}",
                Some("\n\n/* This is\na\ncomment*/\na {}"),
                "Expected linebreak to be unix (@stylistic/linebreaks)",
                (4, 2),
            ),
            reject_start(
                "/* This is\na comment*/\r\na {}",
                Some("/* This is\na comment*/\na {}"),
                "Expected linebreak to be unix (@stylistic/linebreaks)",
                (2, 12),
            ),
            reject_start(
                "\r\n\n\n\n\n/* This is\na comment*/",
                Some("\n\n\n\n\n/* This is\na comment*/"),
                "Expected linebreak to be unix (@stylistic/linebreaks)",
                (1, 1),
            ),
            reject_start(
                "\n\r\n\n\n\n/* This is\na comment*/",
                Some("\n\n\n\n\n/* This is\na comment*/"),
                "Expected linebreak to be unix (@stylistic/linebreaks)",
                (2, 1),
            ),
            reject_start(
                "\r\n\n\n\n\n\n\n\n\n\n\na {}",
                Some("\n\n\n\n\n\n\n\n\n\n\na {}"),
                "Expected linebreak to be unix (@stylistic/linebreaks)",
                (1, 1),
            ),
            reject_start(
                "\n\n\n\n\n\n\n\r\n\n\n\na {}",
                Some("\n\n\n\n\n\n\n\n\n\n\na {}"),
                "Expected linebreak to be unix (@stylistic/linebreaks)",
                (8, 1),
            ),
            reject_start(
                "a {}\n\n\r\n\n\n",
                Some("a {}\n\n\n\n\n"),
                "Expected linebreak to be unix (@stylistic/linebreaks)",
                (3, 1),
            ),
            reject_start(
                "a {}\n\n\r\n",
                Some("a {}\n\n\n"),
                "Expected linebreak to be unix (@stylistic/linebreaks)",
                (3, 1),
            ),
            reject_start(
                ".foo\r\n .bar {}",
                Some(".foo\n .bar {}"),
                "Expected linebreak to be unix (@stylistic/linebreaks)",
                (1, 5),
            ),
            reject_start(
                "\n\n\n.foo\r\n .bar {}",
                Some("\n\n\n.foo\n .bar {}"),
                "Expected linebreak to be unix (@stylistic/linebreaks)",
                (4, 5),
            ),
            reject_start(
                "\n\n\n.foo\n .bar\r\n .baz {}",
                Some("\n\n\n.foo\n .bar\n .baz {}"),
                "Expected linebreak to be unix (@stylistic/linebreaks)",
                (5, 6),
            ),
            reject_start(
                "a { border: 1px\r\n solid red; }",
                Some("a { border: 1px\n solid red; }"),
                "Expected linebreak to be unix (@stylistic/linebreaks)",
                (1, 16),
            ),
            reject_start(
                "\n\n\na { border: 1px\r\n solid red; }",
                Some("\n\n\na { border: 1px\n solid red; }"),
                "Expected linebreak to be unix (@stylistic/linebreaks)",
                (4, 16),
            ),
            reject_start(
                "\n\n\na { border: 1px\n solid \r\nred; }",
                Some("\n\n\na { border: 1px\n solid \nred; }"),
                "Expected linebreak to be unix (@stylistic/linebreaks)",
                (5, 8),
            ),
            reject_start(
                "\n\na {\r\n}",
                Some("\n\na {\n}"),
                "Expected linebreak to be unix (@stylistic/linebreaks)",
                (3, 4),
            ),
            reject_start(
                "\n\na {\n}\r\nb {\n}",
                Some("\n\na {\n}\nb {\n}"),
                "Expected linebreak to be unix (@stylistic/linebreaks)",
                (4, 2),
            ),
            reject_start(
                "\r\na {color:red;}",
                Some("\na {color:red;}"),
                "Expected linebreak to be unix (@stylistic/linebreaks)",
                (1, 1),
            ),
            reject_start(
                "a { b: 1px /* c */\r\n\t2px; }",
                Some("a { b: 1px /* c */\n\t2px; }"),
                "Expected linebreak to be unix (@stylistic/linebreaks)",
                (1, 19),
            ),
            reject_start(
                "@media (min-width: 1px),\r\n(min-width: 2px) { a { b: c; } }",
                Some("@media (min-width: 1px),\n(min-width: 2px) { a { b: c; } }"),
                "Expected linebreak to be unix (@stylistic/linebreaks)",
                (1, 25),
            ),
            reject_start(
                "@media (min-width: 1px) /* c */,\r\n(min-width: 2px) { a { b: c; } }",
                Some("@media (min-width: 1px) /* c */,\n(min-width: 2px) { a { b: c; } }"),
                "Expected linebreak to be unix (@stylistic/linebreaks)",
                (1, 33),
            ),
            reject_start(
                "@import url(a),\r\nurl(b);",
                Some("@import url(a),\nurl(b);"),
                "Expected linebreak to be unix (@stylistic/linebreaks)",
                (1, 16),
            ),
            reject_start(
                "@font-face { a: b; }\r\n@media (c: d) { e { f: g; } }",
                Some("@font-face { a: b; }\n@media (c: d) { e { f: g; } }"),
                "Expected linebreak to be unix (@stylistic/linebreaks)",
                (1, 21),
            ),
            reject_start(
                "a /* c */,\r\nb { c: d; }",
                Some("a /* c */,\nb { c: d; }"),
                "Expected linebreak to be unix (@stylistic/linebreaks)",
                (1, 11),
            ),
            reject_start(
                "@media\r\n(min-width: 1px) { a { b: c; } }",
                Some("@media\n(min-width: 1px) { a { b: c; } }"),
                "Expected linebreak to be unix (@stylistic/linebreaks)",
                (1, 7),
            ),
            reject_start(
                "@media (min-width: 1px)\r\n{ a { b: c; } }",
                Some("@media (min-width: 1px)\n{ a { b: c; } }"),
                "Expected linebreak to be unix (@stylistic/linebreaks)",
                (1, 24),
            ),
            reject_start(
                "a\r\n{ b: c; }",
                Some("a\n{ b: c; }"),
                "Expected linebreak to be unix (@stylistic/linebreaks)",
                (1, 2),
            ),
            reject_start(
                "a { b:\r\nc; }",
                Some("a { b:\nc; }"),
                "Expected linebreak to be unix (@stylistic/linebreaks)",
                (1, 7),
            ),
            reject_start(
                "a { b: c\r\n!important; }",
                Some("a { b: c\n!important; }"),
                "Expected linebreak to be unix (@stylistic/linebreaks)",
                (1, 9),
            ),
            reject_start(
                "/*\r\na */\nb { c: d; }",
                Some("/*\na */\nb { c: d; }"),
                "Expected linebreak to be unix (@stylistic/linebreaks)",
                (1, 3),
            ),
            reject_start(
                "/* a\r\n*/\nb { c: d; }",
                Some("/* a\n*/\nb { c: d; }"),
                "Expected linebreak to be unix (@stylistic/linebreaks)",
                (1, 5),
            ),
            reject_start(
                "a /* c */\r\n{ b: c; }",
                Some("a /* c */\n{ b: c; }"),
                "Expected linebreak to be unix (@stylistic/linebreaks)",
                (1, 10),
            ),
            reject_start(
                "a { b { c: d }\r\n; }",
                Some("a { b { c: d }\n; }"),
                "Expected linebreak to be unix (@stylistic/linebreaks)",
                (1, 15),
            ),
            reject_start(
                "a { b: c }\r\n;",
                Some("a { b: c }\n;"),
                "Expected linebreak to be unix (@stylistic/linebreaks)",
                (1, 11),
            ),
        ];
        Tester::new("@stylistic/linebreaks", json!(["unix"]), pass, fail)
            .with_fix(true)
            .test();
    }
    #[test]
    fn stylelint_css_windows() {
        let pass = vec![
            "a {}\r\nb {}",
            "a {}\r\n\r\nb{}",
            "/** horse */\r\n\r\nb{}",
            "a{}\r\n\r\n/** horse */\r\n\r\nb{}",
            "\r\n\r\na {}\r\n\r\nb{}\r\n\r\n\r\n\r\n\r\n\r\n",
            "a { border: 1px\r\n solid \r\nred; }",
            "@media (min-width: 1px),\r\n(min-width: 2px) { a { b: c; } }",
            ".foo\r\n .bar { }",
            "a {\r\n}",
            "a {}\r\n b {}",
        ];
        let fail = vec![
            reject_start(
                "a {}\nb {}",
                Some("a {}\r\nb {}"),
                "Expected linebreak to be windows (@stylistic/linebreaks)",
                (1, 5),
            ),
            reject_start(
                "a {}\r\n\nb{}",
                Some("a {}\r\n\r\nb{}"),
                "Expected linebreak to be windows (@stylistic/linebreaks)",
                (2, 1),
            ),
            reject_start(
                "/** horse */\n\r\nb{}",
                Some("/** horse */\r\n\r\nb{}"),
                "Expected linebreak to be windows (@stylistic/linebreaks)",
                (1, 13),
            ),
            reject_start(
                "a{}\r\n\r\n/** horse */\n\r\nb{}",
                Some("a{}\r\n\r\n/** horse */\r\n\r\nb{}"),
                "Expected linebreak to be windows (@stylistic/linebreaks)",
                (3, 13),
            ),
            reject_start(
                "\r\n\r\na {}\n\r\nb{}",
                Some("\r\n\r\na {}\r\n\r\nb{}"),
                "Expected linebreak to be windows (@stylistic/linebreaks)",
                (3, 5),
            ),
            reject_start(
                "/* This is a\ncomment*/\r\na {}",
                Some("/* This is a\r\ncomment*/\r\na {}"),
                "Expected linebreak to be windows (@stylistic/linebreaks)",
                (1, 13),
            ),
            reject_start(
                "/*    This is a\ncomment*/\r\na {}",
                Some("/*    This is a\r\ncomment*/\r\na {}"),
                "Expected linebreak to be windows (@stylistic/linebreaks)",
                (1, 16),
            ),
            reject_start(
                "/*This is a\ncomment*/\r\na {}",
                Some("/*This is a\r\ncomment*/\r\na {}"),
                "Expected linebreak to be windows (@stylistic/linebreaks)",
                (1, 12),
            ),
            reject_start(
                "\r\n\r\n/* This is\r\na\ncomment*/\r\na {}",
                Some("\r\n\r\n/* This is\r\na\r\ncomment*/\r\na {}"),
                "Expected linebreak to be windows (@stylistic/linebreaks)",
                (4, 2),
            ),
            reject_start(
                "/* This is\r\na comment*/\na {}",
                Some("/* This is\r\na comment*/\r\na {}"),
                "Expected linebreak to be windows (@stylistic/linebreaks)",
                (2, 12),
            ),
            reject_start(
                "\n\r\n\r\n\r\n\r\n/* This is\r\na comment*/",
                Some("\r\n\r\n\r\n\r\n\r\n/* This is\r\na comment*/"),
                "Expected linebreak to be windows (@stylistic/linebreaks)",
                (1, 1),
            ),
            reject_start(
                "\r\n\n\r\n\r\n\r\n/* This is\r\na comment*/",
                Some("\r\n\r\n\r\n\r\n\r\n/* This is\r\na comment*/"),
                "Expected linebreak to be windows (@stylistic/linebreaks)",
                (2, 1),
            ),
            reject_start(
                "\n\r\n\r\n\r\n\r\n\r\n\r\n\r\n\r\n\r\n\r\na {}",
                Some("\r\n\r\n\r\n\r\n\r\n\r\n\r\n\r\n\r\n\r\n\r\na {}"),
                "Expected linebreak to be windows (@stylistic/linebreaks)",
                (1, 1),
            ),
            reject_start(
                "\r\n\r\n\r\n\r\n\r\n\r\n\r\n\n\r\n\r\n\r\na {}",
                Some("\r\n\r\n\r\n\r\n\r\n\r\n\r\n\r\n\r\n\r\n\r\na {}"),
                "Expected linebreak to be windows (@stylistic/linebreaks)",
                (8, 1),
            ),
            reject_start(
                "a {}\r\n\r\n\n\r\n\r\n",
                Some("a {}\r\n\r\n\r\n\r\n\r\n"),
                "Expected linebreak to be windows (@stylistic/linebreaks)",
                (3, 1),
            ),
            reject_start(
                "a {}\r\n\r\n\n",
                Some("a {}\r\n\r\n\r\n"),
                "Expected linebreak to be windows (@stylistic/linebreaks)",
                (3, 1),
            ),
            reject_start(
                ".foo\n .bar {}",
                Some(".foo\r\n .bar {}"),
                "Expected linebreak to be windows (@stylistic/linebreaks)",
                (1, 5),
            ),
            reject_start(
                "\r\n\r\n\r\n.foo\n .bar {}",
                Some("\r\n\r\n\r\n.foo\r\n .bar {}"),
                "Expected linebreak to be windows (@stylistic/linebreaks)",
                (4, 5),
            ),
            reject_start(
                "\r\n\r\n\r\n.foo\r\n .bar\n .baz {}",
                Some("\r\n\r\n\r\n.foo\r\n .bar\r\n .baz {}"),
                "Expected linebreak to be windows (@stylistic/linebreaks)",
                (5, 6),
            ),
            reject_start(
                "a { border: 1px\n solid red; }",
                Some("a { border: 1px\r\n solid red; }"),
                "Expected linebreak to be windows (@stylistic/linebreaks)",
                (1, 16),
            ),
            reject_start(
                "\r\n\r\n\r\na { border: 1px\n solid red; }",
                Some("\r\n\r\n\r\na { border: 1px\r\n solid red; }"),
                "Expected linebreak to be windows (@stylistic/linebreaks)",
                (4, 16),
            ),
            reject_start(
                "\r\n\r\n\r\na { border: 1px\r\n solid \nred; }",
                Some("\r\n\r\n\r\na { border: 1px\r\n solid \r\nred; }"),
                "Expected linebreak to be windows (@stylistic/linebreaks)",
                (5, 8),
            ),
            reject_start(
                "\r\n\r\na {\n}",
                Some("\r\n\r\na {\r\n}"),
                "Expected linebreak to be windows (@stylistic/linebreaks)",
                (3, 4),
            ),
            reject_start(
                "\r\n\r\na {\r\n}\nb {\r\n}",
                Some("\r\n\r\na {\r\n}\r\nb {\r\n}"),
                "Expected linebreak to be windows (@stylistic/linebreaks)",
                (4, 2),
            ),
            reject_start(
                "a { b: 1px /* c */\n\t2px; }",
                Some("a { b: 1px /* c */\r\n\t2px; }"),
                "Expected linebreak to be windows (@stylistic/linebreaks)",
                (1, 19),
            ),
            reject_start(
                "@media (min-width: 1px),\n(min-width: 2px) { a { b: c; } }",
                Some("@media (min-width: 1px),\r\n(min-width: 2px) { a { b: c; } }"),
                "Expected linebreak to be windows (@stylistic/linebreaks)",
                (1, 25),
            ),
            reject_start(
                "@media (min-width: 1px) /* c */,\n(min-width: 2px) { a { b: c; } }",
                Some("@media (min-width: 1px) /* c */,\r\n(min-width: 2px) { a { b: c; } }"),
                "Expected linebreak to be windows (@stylistic/linebreaks)",
                (1, 33),
            ),
            reject_start(
                "@import url(a),\nurl(b);",
                Some("@import url(a),\r\nurl(b);"),
                "Expected linebreak to be windows (@stylistic/linebreaks)",
                (1, 16),
            ),
            reject_start(
                "@font-face { a: b; }\n@media (c: d) { e { f: g; } }",
                Some("@font-face { a: b; }\r\n@media (c: d) { e { f: g; } }"),
                "Expected linebreak to be windows (@stylistic/linebreaks)",
                (1, 21),
            ),
            reject_start(
                "a /* c */,\nb { c: d; }",
                Some("a /* c */,\r\nb { c: d; }"),
                "Expected linebreak to be windows (@stylistic/linebreaks)",
                (1, 11),
            ),
            reject_start(
                "@media\n(min-width: 1px) { a { b: c; } }",
                Some("@media\r\n(min-width: 1px) { a { b: c; } }"),
                "Expected linebreak to be windows (@stylistic/linebreaks)",
                (1, 7),
            ),
            reject_start(
                "@media (min-width: 1px)\n{ a { b: c; } }",
                Some("@media (min-width: 1px)\r\n{ a { b: c; } }"),
                "Expected linebreak to be windows (@stylistic/linebreaks)",
                (1, 24),
            ),
            reject_start(
                "a\n{ b: c; }",
                Some("a\r\n{ b: c; }"),
                "Expected linebreak to be windows (@stylistic/linebreaks)",
                (1, 2),
            ),
            reject_start(
                "a { b:\nc; }",
                Some("a { b:\r\nc; }"),
                "Expected linebreak to be windows (@stylistic/linebreaks)",
                (1, 7),
            ),
            reject_start(
                "a { b: c\n!important; }",
                Some("a { b: c\r\n!important; }"),
                "Expected linebreak to be windows (@stylistic/linebreaks)",
                (1, 9),
            ),
            reject_start(
                "/*\na */\r\nb { c: d; }",
                Some("/*\r\na */\r\nb { c: d; }"),
                "Expected linebreak to be windows (@stylistic/linebreaks)",
                (1, 3),
            ),
            reject_start(
                "/* a\n*/\r\nb { c: d; }",
                Some("/* a\r\n*/\r\nb { c: d; }"),
                "Expected linebreak to be windows (@stylistic/linebreaks)",
                (1, 5),
            ),
            reject_start(
                "a /* c */\n{ b: c; }",
                Some("a /* c */\r\n{ b: c; }"),
                "Expected linebreak to be windows (@stylistic/linebreaks)",
                (1, 10),
            ),
            reject_start(
                "a { b { c: d }\n; }",
                Some("a { b { c: d }\r\n; }"),
                "Expected linebreak to be windows (@stylistic/linebreaks)",
                (1, 15),
            ),
            reject_start(
                "a { b: c }\n;",
                Some("a { b: c }\r\n;"),
                "Expected linebreak to be windows (@stylistic/linebreaks)",
                (1, 11),
            ),
        ];
        Tester::new("@stylistic/linebreaks", json!(["windows"]), pass, fail)
            .with_fix(true)
            .test();
    }
    #[test]
    fn stylelint_scss_unix() {
        let pass = vec![
            "a { b: 1px // c\n\t2px; }",
            "@media (min-width: 1px), // c\n(min-width: 2px) { a { b: c; } }",
        ];
        let fail = vec![
            reject_start(
                "a { b: 1px // c\r\n\t2px; }",
                Some("a { b: 1px // c\n\t2px; }"),
                "Expected linebreak to be unix (@stylistic/scss/linebreaks)",
                (1, 16),
            ),
            reject_start(
                "@media (min-width: 1px), // c\r\n(min-width: 2px) { a { b: c; } }",
                Some("@media (min-width: 1px), // c\n(min-width: 2px) { a { b: c; } }"),
                "Expected linebreak to be unix (@stylistic/scss/linebreaks)",
                (1, 30),
            ),
            reject_start(
                "a // c\r\n, b { c: d; }",
                Some("a // c\n, b { c: d; }"),
                "Expected linebreak to be unix (@stylistic/scss/linebreaks)",
                (1, 7),
            ),
            reject_start(
                "a /* c */,\r\nb { c: d; }",
                Some("a /* c */,\nb { c: d; }"),
                "Expected linebreak to be unix (@stylistic/scss/linebreaks)",
                (1, 11),
            ),
            reject_start(
                "a // c\r\n{ b: d; }",
                Some("a // c\n{ b: d; }"),
                "Expected linebreak to be unix (@stylistic/scss/linebreaks)",
                (1, 7),
            ),
            reject_start(
                "a { b // c\r\n: d; }",
                Some("a { b // c\n: d; }"),
                "Expected linebreak to be unix (@stylistic/scss/linebreaks)",
                (1, 11),
            ),
        ];
        Tester::new("@stylistic/scss/linebreaks", json!(["unix"]), pass, fail)
            .with_custom_syntax("postcss-scss")
            .with_fix(true)
            .test();
    }
    #[test]
    fn stylelint_scss_windows() {
        let pass = vec![
            "a { b: 1px // c\r\n\t2px; }",
            "@media (min-width: 1px), // c\r\n(min-width: 2px) { a { b: c; } }",
        ];
        let fail = vec![
            reject_start(
                "a { b: 1px // c\n\t2px; }",
                Some("a { b: 1px // c\r\n\t2px; }"),
                "Expected linebreak to be windows (@stylistic/scss/linebreaks)",
                (1, 16),
            ),
            reject_start(
                "@media (min-width: 1px), // c\n(min-width: 2px) { a { b: c; } }",
                Some("@media (min-width: 1px), // c\r\n(min-width: 2px) { a { b: c; } }"),
                "Expected linebreak to be windows (@stylistic/scss/linebreaks)",
                (1, 30),
            ),
            reject_start(
                "a // c\n, b { c: d; }",
                Some("a // c\r\n, b { c: d; }"),
                "Expected linebreak to be windows (@stylistic/scss/linebreaks)",
                (1, 7),
            ),
            reject_start(
                "a /* c */,\nb { c: d; }",
                Some("a /* c */,\r\nb { c: d; }"),
                "Expected linebreak to be windows (@stylistic/scss/linebreaks)",
                (1, 11),
            ),
            reject_start(
                "a // c\n{ b: d; }",
                Some("a // c\r\n{ b: d; }"),
                "Expected linebreak to be windows (@stylistic/scss/linebreaks)",
                (1, 7),
            ),
            reject_start(
                "a { b // c\n: d; }",
                Some("a { b // c\r\n: d; }"),
                "Expected linebreak to be windows (@stylistic/scss/linebreaks)",
                (1, 11),
            ),
        ];
        Tester::new("@stylistic/scss/linebreaks", json!(["windows"]), pass, fail)
            .with_custom_syntax("postcss-scss")
            .with_fix(true)
            .test();
    }
    #[test]
    fn stylelint_less_unix() {
        let fail = vec![
            reject_start(
                "a /* c */,\r\nb { c: d; }",
                Some("a /* c */,\nb { c: d; }"),
                "Expected linebreak to be unix (@stylistic/less/linebreaks)",
                (1, 11),
            ),
            reject_start(
                "a // c\r\n, b { c: d; }",
                Some("a // c\n, b { c: d; }"),
                "Expected linebreak to be unix (@stylistic/less/linebreaks)",
                (1, 7),
            ),
            reject_start(
                "@variable:\r\n1px;",
                Some("@variable:\n1px;"),
                "Expected linebreak to be unix (@stylistic/less/linebreaks)",
                (1, 11),
            ),
            reject_start(
                "a // c\r\n{ b: d; }",
                Some("a // c\n{ b: d; }"),
                "Expected linebreak to be unix (@stylistic/less/linebreaks)",
                (1, 7),
            ),
            reject_start(
                "a { b: c // x !important\r\n; }",
                Some("a { b: c // x !important\n; }"),
                "Expected linebreak to be unix (@stylistic/less/linebreaks)",
                (1, 25),
            ),
            reject_start(
                "a {\n\t.m() !important\r\n\t/* c */\n}",
                Some("a {\n\t.m() !important\n\t/* c */\n}"),
                "Expected linebreak to be unix (@stylistic/less/linebreaks)",
                (2, 17),
            ),
        ];
        Tester::new("@stylistic/less/linebreaks", json!(["unix"]), [], fail)
            .with_custom_syntax("postcss-less")
            .with_fix(true)
            .test();
    }
    #[test]
    fn stylelint_less_windows() {
        let fail = vec![
            reject_start(
                "a { b: 1px /* c */\n\t2px; }",
                Some("a { b: 1px /* c */\r\n\t2px; }"),
                "Expected linebreak to be windows (@stylistic/less/linebreaks)",
                (1, 19),
            ),
            reject_start(
                "@variable: 1px /* c */\n\t2px;",
                Some("@variable: 1px /* c */\r\n\t2px;"),
                "Expected linebreak to be windows (@stylistic/less/linebreaks)",
                (1, 23),
            ),
            reject_start(
                "@media (min-width: 1px), // c\n(min-width: 2px) { a { b: c; } }",
                Some("@media (min-width: 1px), // c\r\n(min-width: 2px) { a { b: c; } }"),
                "Expected linebreak to be windows (@stylistic/less/linebreaks)",
                (1, 30),
            ),
            reject_start(
                "a // c\n, b { c: d; }",
                Some("a // c\r\n, b { c: d; }"),
                "Expected linebreak to be windows (@stylistic/less/linebreaks)",
                (1, 7),
            ),
            reject_start(
                "a /* c */,\nb { c: d; }",
                Some("a /* c */,\r\nb { c: d; }"),
                "Expected linebreak to be windows (@stylistic/less/linebreaks)",
                (1, 11),
            ),
            reject_start(
                "@variable:\n1px;",
                Some("@variable:\r\n1px;"),
                "Expected linebreak to be windows (@stylistic/less/linebreaks)",
                (1, 11),
            ),
            reject_start(
                "a // c\n{ b: d; }",
                Some("a // c\r\n{ b: d; }"),
                "Expected linebreak to be windows (@stylistic/less/linebreaks)",
                (1, 7),
            ),
            reject_start(
                "a { b: c // x !important\n; }",
                Some("a { b: c // x !important\r\n; }"),
                "Expected linebreak to be windows (@stylistic/less/linebreaks)",
                (1, 25),
            ),
        ];
        Tester::new("@stylistic/less/linebreaks", json!(["windows"]), [], fail)
            .with_custom_syntax("postcss-less")
            .with_fix(true)
            .test();
    }
    #[test]
    fn stylelint_less_windows_repeated_fix() {
        let fail = vec![reject_starts(
            "@v: : 1PX /* c */ 2PX;\nb { c: @v; }\nc { d: e; }",
            Some("@v: : 1PX /* c */ 2PX;\r\nb { c: @v; }\r\nc { d: e; }"),
            vec![
                (
                    "Expected linebreak to be windows (@stylistic/less/linebreaks)",
                    (1, 23),
                ),
                (
                    "Expected linebreak to be windows (@stylistic/less/linebreaks)",
                    (2, 13),
                ),
            ],
        )];
        Tester::new("@stylistic/less/linebreaks", json!(["windows"]), [], fail)
            .with_custom_syntax("postcss-less")
            .with_fix(true)
            .test();
    }
}
