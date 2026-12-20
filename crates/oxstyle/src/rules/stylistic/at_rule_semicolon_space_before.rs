//! Requires or disallows whitespace before at-rule semicolons (`@stylistic/at-rule-semicolon-space-before`).
//!
//! # Checked Constructs
//!
//! 1. Blockless standard at-rules; `@charset` and preprocessor-only nodes are
//!    passed over, and an at-rule with no closing semicolon is skipped.
//! 2. `always` requires a single space before `;`; `never` forbids whitespace.
//! 3. Escapes are masked before measuring the whitespace run, so `\ ` is a
//!    character of the params rather than a run.
//! 4. Fixes are refused where they would put the semicolon inside an inline
//!    comment or change the character escaped by a trailing backslash.

use serde_json::Value;

use super::{
    at_rule_name_space_after::skip_at_rule,
    common::{
        Expectation, Whitespace, is_charset_at_rule, point, report_charset_warning, span, tree,
        whitespace_before_violates,
    },
    declaration_colon_space_before::{
        ends_with_inline_comment, mask_prefix_escapes, trailing_css_whitespace_len,
    },
};
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Requires or disallows whitespace before the semicolon of at-rules.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/at-rule-semicolon-space-before/README.md>
    ///
    /// ### What it does
    ///
    /// Enforces a single space before the semicolon of a blockless at-rule under
    /// `always`, or no whitespace under `never`.
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to keep spacing before at-rule semicolons consistent.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// @import "x.css";
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// @import "x.css" ;
    /// ```
    "@stylistic/at-rule-semicolon-space-before", style, fix = fix;
    #[derive(Debug, Clone, Copy)]
    pub struct StylisticAtRuleSemicolonSpaceBefore {
        /// `always` or `never`.
        expectation: Expectation,
    }
}

impl CssRule for StylisticAtRuleSemicolonSpaceBefore {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let expectation = match primary?.as_str()? {
            "always" => Expectation::Always,
            "never" => Expectation::Never,
            _ => return None,
        };
        Some(Self { expectation })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        report_charset_warning(ctx, Self::NAME);
        let tree = tree(ctx);
        let source = tree.source;
        let mut reports = Vec::new();
        for node in tree.nodes.iter().skip(1) {
            let Some(at_rule) = node.at_rule() else {
                continue;
            };
            if at_rule.has_block {
                continue;
            }
            if is_charset_at_rule(at_rule.name) || skip_at_rule(ctx.syntax, &at_rule) {
                continue;
            }
            let Some(semi) = find_semicolon(source, node, ctx.syntax) else {
                continue;
            };
            let node_start = node.start as usize;
            // The checked string runs from `@` through the last character before
            // `;`; trailing whitespace before the semicolon is part of it.
            let at_rule_string = &source[node_start..semi];
            let masked = mask_prefix_escapes(at_rule_string);
            if !whitespace_before_violates(
                Whitespace::Space,
                self.expectation,
                &masked,
                masked.len(),
                None,
                false,
                false,
                None,
            ) {
                continue;
            }
            let message = if self.expectation.is_always() {
                "Expected single space before \";\""
            } else {
                "Unexpected whitespace before \";\""
            };
            // Stylelint reports at `atRuleString.length - 1`: the last character
            // before the semicolon (a space when whitespace stands there).
            let report_span = point(semi.saturating_sub(1));
            let run_len = trailing_css_whitespace_len(&masked);
            let edit_start = semi - run_len;
            let replacement = if self.expectation.is_always() {
                " "
            } else {
                ""
            };
            let code_without_run = &at_rule_string[..at_rule_string.len() - run_len];
            // Replacing the run with a space could pull `;` into an inline comment;
            // replacing a backslash's escaped character is refused as well.
            let fixable = !ends_with_inline_comment(code_without_run, ctx.syntax)
                && keeps_escaped_character(
                    code_without_run,
                    &at_rule_string[..run_len],
                    replacement,
                );
            let fix = fixable.then(|| Fix::single(span(edit_start, semi), replacement));
            reports.push((report_span, message.to_string(), fix));
        }
        for (report_span, message, fix) in reports {
            ctx.report_with_fix(Self::NAME, report_span, message, fix);
        }
    }
}

crate::impl_rule_runner!(StylisticAtRuleSemicolonSpaceBefore, run_once);

/// Finds the semicolon closing a blockless at-rule.
///
/// The tree scanner skips block comments, but postcss-scss and postcss-less also
/// allow an inline `//` comment between the params and the semicolon, so this
/// scan mirrors the syntax's comment reading.
fn find_semicolon(
    source: &str,
    node: &crate::rules::scss::common::Node<'_>,
    syntax: oxc_css_parser::Syntax,
) -> Option<usize> {
    if node.has_semicolon {
        let semi = node.range.end.saturating_sub(1) as usize;
        if source.as_bytes().get(semi) == Some(&b';') {
            return Some(semi);
        }
    }
    let bytes = source.as_bytes();
    let mut i = node.end as usize;
    while i < bytes.len() {
        match bytes[i] {
            b' ' | b'\t' | b'\n' | b'\r' | 0x0c => i += 1,
            b';' => return Some(i),
            b'/' if i + 1 < bytes.len() && bytes[i + 1] == b'*' => {
                let close = source[i + 2..].find("*/")?;
                i += 2 + close + 2;
            }
            b'/' if syntax != oxc_css_parser::Syntax::Css
                && i + 1 < bytes.len()
                && bytes[i + 1] == b'/' =>
            {
                i += 2;
                while i < bytes.len() && !matches!(bytes[i], b'\n' | b'\r') {
                    if bytes[i] == 0x0c && syntax == oxc_css_parser::Syntax::Scss {
                        break;
                    }
                    i += 1;
                }
            }
            _ => return None,
        }
    }
    None
}

/// `keepsEscapedCharacter` from the upstream util: an odd trailing backslash
/// in `code` escapes the next character, so the replacement must keep starting
/// with the same character (line breaks are interchangeable delimiters).
fn keeps_escaped_character(code: &str, standing_run: &str, written: &str) -> bool {
    let backslashes = code
        .as_bytes()
        .iter()
        .rev()
        .take_while(|&&b| b == b'\\')
        .count();
    if backslashes % 2 == 0 {
        return true;
    }
    let old = standing_run.chars().next().or(Some(';')).unwrap_or(';');
    let new = written.chars().next().unwrap_or(';');
    let alike = |a: char, b: char| {
        a == b || (matches!(a, '\n' | '\r' | '\x0c') && matches!(b, '\n' | '\r' | '\x0c'))
    };
    alike(old, new)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::StylisticAtRuleSemicolonSpaceBefore;
    use crate::rules::CssRule;
    use crate::tester::{Tester, reject_start};

    const NAME: &str = StylisticAtRuleSemicolonSpaceBefore::NAME;

    fn charset_message() -> String {
        crate::rules::stylistic::common::CHARSET_RULE_MESSAGE.to_owned()
    }

    fn expected_before() -> String {
        "Expected single space before \";\"".to_owned()
    }

    fn rejected_before() -> String {
        "Unexpected whitespace before \";\"".to_owned()
    }

    #[test]
    fn from_configuration_accepts_valid_options_and_rejects_invalid_ones() {
        assert!(
            StylisticAtRuleSemicolonSpaceBefore::from_configuration(Some(&json!("always")), None)
                .is_some()
        );
        assert!(
            StylisticAtRuleSemicolonSpaceBefore::from_configuration(Some(&json!("never")), None)
                .is_some()
        );
        assert!(
            StylisticAtRuleSemicolonSpaceBefore::from_configuration(Some(&json!("unknown")), None)
                .is_none()
        );
        assert!(StylisticAtRuleSemicolonSpaceBefore::from_configuration(None, None).is_none());
    }

    #[test]
    fn stylelint_always() {
        let pass = &[
            "@import \"styles/mystyle\" ;",
            "@font-face {\n font-family: \"MyFont\"; src: url(\"myfont.woff2\") format(\"woff2\");\n}",
            "@font-face {\n font-family: \"MyFont\"; src: url(\"myfont.woff2\") format(\"woff2\");\n};",
            "a { color: @brand-primary; }",
            "@myatrule \"valuehassemicolon;\" ;",
            "@import url(http://www.example.com/location;withsemicolon) ;",
            "@import /*my styles;*/ \"styles/mystyle\" ;",
            "@import\nurl('landscape.css')\nprojection ;",
            "a {\n\t@import \"styles/mystyle\"\n}",
            "a {\n\t@import \"styles/mystyle\"\n\t/* c */\n}",
            "@import \"styles/mystyle\"",
            "a {\n\t@content\n}",
        ];
        let fail = &[
            reject_start(
                "@import a \\ ;",
                Some("@import a \\  ;"),
                expected_before(),
                (1, 12),
            ),
            reject_start(
                "@charset \"utf-8\";\n@CHARSET 'utf-8';\n@charset  \"utf-8\" ;\n@charset\n\"utf-8\";",
                None,
                charset_message(),
                (1, 1),
            ),
            reject_start("@layer(l);", Some("@layer(l) ;"), expected_before(), (1, 9)),
            reject_start(
                "@import \"x\" /* c */;",
                Some("@import \"x\" /* c */ ;"),
                expected_before(),
                (1, 19),
            ),
            reject_start(
                "@import \"x\"/* c */;",
                Some("@import \"x\"/* c */ ;"),
                expected_before(),
                (1, 18),
            ),
            reject_start(
                "@import \"styles/mystyle\";",
                Some("@import \"styles/mystyle\" ;"),
                expected_before(),
                (1, 24),
            ),
            reject_start(
                "@import \"styles/mystyle\"  ;",
                Some("@import \"styles/mystyle\" ;"),
                expected_before(),
                (1, 26),
            ),
            reject_start(
                "@import \"styles/mystyle\"\t;",
                Some("@import \"styles/mystyle\" ;"),
                expected_before(),
                (1, 25),
            ),
            reject_start(
                "@import \"styles/mystyle\"\n;",
                Some("@import \"styles/mystyle\" ;"),
                expected_before(),
                (1, 25),
            ),
            reject_start(
                "@import \"styles/mystyle\"\r\n;",
                Some("@import \"styles/mystyle\" ;"),
                expected_before(),
                (1, 26),
            ),
            reject_start(
                "@import\nurl('landscape.css')\nprojection;",
                Some("@import\nurl('landscape.css')\nprojection ;"),
                expected_before(),
                (3, 10),
            ),
            reject_start(
                "a {\n\t@import \"styles/mystyle\";\n}",
                Some("a {\n\t@import \"styles/mystyle\" ;\n}"),
                expected_before(),
                (2, 25),
            ),
            reject_start(
                "a {\n\t@import \"styles/mystyle\";\n\tcolor: pink\n}",
                Some("a {\n\t@import \"styles/mystyle\" ;\n\tcolor: pink\n}"),
                expected_before(),
                (2, 25),
            ),
            reject_start(
                "a {\n\n\t@import \"styles/mystyle\";\n}",
                Some("a {\n\n\t@import \"styles/mystyle\" ;\n}"),
                expected_before(),
                (3, 25),
            ),
            reject_start(
                "@import \"a\" ;\r\n@import \"b\";",
                Some("@import \"a\" ;\r\n@import \"b\" ;"),
                expected_before(),
                (2, 11),
            ),
            reject_start("@import a \\\n;", None, expected_before(), (1, 12)),
        ];
        Tester::new(NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_never() {
        let pass = &[
            "@import a \\ ;",
            "@import \"styles/mystyle\";",
            "@font-face {\n font-family: \"MyFont\" ; src: url(\"myfont.woff2\") format(\"woff2\") ;\n}",
            "@font-face {\n font-family: \"MyFont\" ; src: url(\"myfont.woff2\") format(\"woff2\") ;\n} ;",
            "a { color: @brand-primary ; }",
            "@myatrule \"valuehassemicolon ;\";",
            "@import url(http://www.example.com/location+;withsemicolon);",
            "@import /*my styles ;*/ \"styles/mystyle\";",
            "@import\nurl('landscape.css')\nprojection;",
            "a { @import \"styles/mystyle\" }",
            "a {\n\t@import \"styles/mystyle\"\n}",
            "a {\n\t@import \"styles/mystyle\"\n\t/* c */\n}",
            "a {\n\t@content\n}",
        ];
        let fail = &[
            reject_start(
                "@import a \\  ;",
                Some("@import a \\ ;"),
                rejected_before(),
                (1, 13),
            ),
            reject_start(
                "@import \"styles/mystyle\" ;",
                Some("@import \"styles/mystyle\";"),
                rejected_before(),
                (1, 25),
            ),
            reject_start(
                "@import \"x\" /* c */ ;",
                Some("@import \"x\" /* c */;"),
                rejected_before(),
                (1, 20),
            ),
            reject_start(
                "@import \"styles/mystyle\"  ;",
                Some("@import \"styles/mystyle\";"),
                rejected_before(),
                (1, 26),
            ),
            reject_start(
                "@import \"styles/mystyle\"\t;",
                Some("@import \"styles/mystyle\";"),
                rejected_before(),
                (1, 25),
            ),
            reject_start(
                "@import \"styles/mystyle\"\n;",
                Some("@import \"styles/mystyle\";"),
                rejected_before(),
                (1, 25),
            ),
            reject_start(
                "@import \"styles/mystyle\"\r\n;",
                Some("@import \"styles/mystyle\";"),
                rejected_before(),
                (1, 26),
            ),
            reject_start(
                "@import\nurl('landscape.css')\nprojection ;",
                Some("@import\nurl('landscape.css')\nprojection;"),
                rejected_before(),
                (3, 11),
            ),
            reject_start(
                "a {\n\t@import \"styles/mystyle\" ;\n}",
                Some("a {\n\t@import \"styles/mystyle\";\n}"),
                rejected_before(),
                (2, 26),
            ),
            reject_start(
                "a {\n\n\t@import \"styles/mystyle\" ;\n}",
                Some("a {\n\n\t@import \"styles/mystyle\";\n}"),
                rejected_before(),
                (3, 26),
            ),
        ];
        Tester::new(NAME, json!(["never"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_always_postcss_html() {
        let pass = &[
            "<div style=\"@import 'x'\">x</div>",
            "<style>\n\t@import \"x\"\n</style>",
            "<style>\n\ta {\n\t\t@import \"x\"\n\t}\n</style>",
        ];
        let fail = &[
            reject_start(
                "<div style=\"@import 'x';\">x</div>",
                Some("<div style=\"@import 'x' ;\">x</div>"),
                expected_before(),
                (1, 23),
            ),
            reject_start(
                "<style>\n\ta {\n\t\t@import \"x\";\n\t}\n</style>",
                Some("<style>\n\ta {\n\t\t@import \"x\" ;\n\t}\n</style>"),
                expected_before(),
                (3, 13),
            ),
        ];
        Tester::new(NAME, json!(["always"]), pass, fail)
            .with_custom_syntax("postcss-html")
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_never_postcss_html() {
        let pass = &[
            "<style>\n\ta {\n\t\t@import \"x\"\n\t}\n</style>",
            "<style>\n\ta { @import \"x\" }\n</style>",
        ];
        let fail = &[
            reject_start(
                "<div style=\"@import 'x' ;\">x</div>",
                Some("<div style=\"@import 'x';\">x</div>"),
                rejected_before(),
                (1, 24),
            ),
            reject_start(
                "<style>\n\ta {\n\t\t@import \"x\" ;\n\t}\n</style>",
                Some("<style>\n\ta {\n\t\t@import \"x\";\n\t}\n</style>"),
                rejected_before(),
                (3, 14),
            ),
        ];
        Tester::new(NAME, json!(["never"]), pass, fail)
            .with_custom_syntax("postcss-html")
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_never_scss() {
        let pass: &[&str] = &[];
        let fail = &[
            reject_start(
                "@import \"a\" // c\n\t\"b\" ;",
                Some("@import \"a\" // c\n\t\"b\";"),
                rejected_before(),
                (2, 5),
            ),
            reject_start(
                "a {\n\t@import \"a\" // c\n\t\t\"b\" ;\n}",
                Some("a {\n\t@import \"a\" // c\n\t\t\"b\";\n}"),
                rejected_before(),
                (3, 6),
            ),
            reject_start("@import \"x\" // c\n;", None, rejected_before(), (1, 17)),
        ];
        Tester::new(
            "@stylistic/scss/at-rule-semicolon-space-before",
            json!(["never"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }

    #[test]
    fn stylelint_always_scss() {
        let pass: &[&str] = &[];
        let fail = &[
            reject_start("@import \"x\" // c\n;", None, expected_before(), (1, 17)),
            reject_start(
                "@use \"sass:math\";",
                Some("@use \"sass:math\" ;"),
                expected_before(),
                (1, 16),
            ),
        ];
        Tester::new(
            "@stylistic/scss/at-rule-semicolon-space-before",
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
            ".someMixin() { margin: 0; }\nspan { .someMixin(); }",
            "@myVariable: #f7f8f9;\nspan { background-color: @myVariable; }",
        ];
        let fail = &[
            reject_start("@import \"x\" // c\n;", None, expected_before(), (1, 17)),
            reject_start(
                "@import (reference) \"x\";",
                Some("@import (reference) \"x\" ;"),
                expected_before(),
                (1, 23),
            ),
        ];
        Tester::new(
            "@stylistic/less/at-rule-semicolon-space-before",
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
        let fail = &[
            reject_start("@import \"x\" // c\n;", None, rejected_before(), (1, 17)),
            reject_start(
                "@import (reference) \"x\" ;",
                Some("@import (reference) \"x\";"),
                rejected_before(),
                (1, 24),
            ),
        ];
        Tester::new(
            "@stylistic/less/at-rule-semicolon-space-before",
            json!(["never"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-less")
        .with_fix(true)
        .test();
    }
}
