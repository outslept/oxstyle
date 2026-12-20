//! Requires or disallows whitespace before a bang in declarations (`@stylistic/declaration-bang-space-before`).
//!
//! # Checked Constructs
//!
//! 1. Every declaration bang after the colon, including `!important` and custom
//!    preprocessor flags, skipping strings, comments, bare `url()` addresses and
//!    bangs escaped by an odd run of backslashes.
//! 2. `always` requires one single space before the bang; `never` forbids
//!    whitespace. Escapes are masked for the check, so escaped whitespace is a
//!    word character instead of a run.
//! 3. Fixes refuse to move a bang behind an inline comment's closing line break
//!    or to change the character escaped by a trailing backslash.

use serde_json::Value;

use super::{
    common::{
        Expectation, NodeKind, Whitespace, point, report_charset_warning, span, tree,
        whitespace_before_violates,
    },
    declaration_colon_space_before::{
        edit_keeps_escaped_character, ends_with_inline_comment, is_standard_declaration,
        mask_prefix_escapes, trailing_css_whitespace_len,
    },
};
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule, utils::is_whitespace};

crate::define_oxstyle_rule! {
    /// Requires or disallows whitespace before the bang of declarations.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/declaration-bang-space-before/README.md>
    ///
    /// ### What it does
    ///
    /// Enforces a single space (`always`) or no whitespace (`never`) before a
    /// declaration's `!`.
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to keep spacing before declaration flags consistent.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a { color: pink !important; }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a { color: pink!important; }
    /// ```
    "@stylistic/declaration-bang-space-before", style, fix = fix;
    #[derive(Debug, Clone, Copy)]
    pub struct StylisticDeclarationBangSpaceBefore {
        /// `always` or `never`.
        expectation: Expectation,
    }
}

impl CssRule for StylisticDeclarationBangSpaceBefore {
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
        for id in 1..tree.nodes.len() {
            let node = &tree.nodes[id];
            let NodeKind::Declaration {
                prop,
                prop_span,
                value_span,
                ..
            } = node.kind
            else {
                continue;
            };
            if !is_standard_declaration(&tree, ctx.syntax, id, prop) {
                continue;
            }
            let between = source
                .get(prop_span.end as usize..value_span.start as usize)
                .unwrap_or("");
            let Some(colon_in_between) = between.find(':') else {
                continue;
            };
            if between.is_empty() {
                continue;
            }
            let colon = prop_span.end as usize + colon_in_between;
            let decl_start = node.start as usize;
            let decl_end = (node.end as usize).max(colon + 1);
            let decl_text = &source[decl_start..decl_end];
            let colon_rel = colon - decl_start;
            let masked = mask_prefix_escapes(decl_text);
            let bangs = bang_positions(decl_text, ctx.syntax, colon_rel);
            for bang_rel in bangs {
                if !whitespace_before_violates(
                    Whitespace::Space,
                    self.expectation,
                    &masked,
                    bang_rel,
                    None,
                    false,
                    false,
                    None,
                ) {
                    continue;
                }
                let message = if self.expectation.is_always() {
                    "Expected single space before \"!\""
                } else {
                    "Unexpected whitespace before \"!\""
                };
                let report_span = point(decl_start + bang_rel);
                // Measure the leading run over the masked copy: an escaped
                // space before the bang is a character of the value, not a run.
                let run_len = trailing_css_whitespace_len(&masked[..bang_rel]);
                let edit_start = bang_rel - run_len;
                let replacement = if self.expectation.is_always() {
                    " "
                } else {
                    ""
                };
                // Closing a break in front of the bang would pull it into an
                // inline comment on the previous line; an edit after a trailing
                // backslash may change the character that backslash escapes.
                let fixable = !ends_with_inline_comment(&decl_text[..bang_rel], ctx.syntax)
                    && edit_keeps_escaped_character(decl_text, edit_start, bang_rel, replacement);
                let fix = fixable.then(|| {
                    Fix::single(
                        span(decl_start + edit_start, decl_start + bang_rel),
                        replacement,
                    )
                });
                reports.push((report_span, message.to_string(), fix));
            }
        }
        for (report_span, message, fix) in reports {
            ctx.report_with_fix(Self::NAME, report_span, message, fix);
        }
    }
}

crate::impl_rule_runner!(StylisticDeclarationBangSpaceBefore, run_once);

/// Positions of bangs in a declaration's text that spell flags or value bangs:
/// outside comments, strings, bare addresses, and not escaped by an odd run
/// of backslashes.
///
/// `from` is the colon's offset relative to the declaration, so nothing in the
/// property is considered. Strings, block comments, inline `//` comments (under
/// preprocessors) and `url()` addresses are skipped as units.
pub(super) fn bang_positions(
    text: &str,
    syntax: oxc_css_parser::Syntax,
    from: usize,
) -> Vec<usize> {
    let bytes = text.as_bytes();
    let mut result = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        // Strings
        if b == b'"' || b == b'\'' {
            let quote = b;
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' {
                    i += 2;
                    continue;
                }
                if bytes[i] == quote {
                    i += 1;
                    break;
                }
                i += 1;
            }
            continue;
        }
        // Block comments
        if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            if let Some(rel) = text[i + 2..].find("*/") {
                i += 2 + rel + 2;
            } else {
                break;
            }
            continue;
        }
        // Inline comments
        if syntax != oxc_css_parser::Syntax::Css
            && b == b'/'
            && i + 1 < bytes.len()
            && bytes[i + 1] == b'/'
        {
            i += 2;
            while i < bytes.len() && !matches!(bytes[i], b'\n' | b'\r') {
                if bytes[i] == 0x0c && syntax == oxc_css_parser::Syntax::Scss {
                    break;
                }
                i += 1;
            }
            continue;
        }
        // url(...) bare address spans: skip a bang inside them.
        if (b == b'u' || b == b'U')
            && text.len() >= i + 4
            && text[i..i + 3].eq_ignore_ascii_case("url")
            && bytes.get(i + 3).is_some_and(|&c| !is_ident_byte(c))
            && previous_is_boundary(bytes, i)
            && let Some(end) = url_address_end(text, i, syntax)
        {
            i = end;
            continue;
        }
        if b == b'!' {
            let backslashes = bytes[..i].iter().rev().take_while(|&&c| c == b'\\').count();
            if backslashes % 2 == 0 && i >= from {
                result.push(i);
            }
        }
        i += 1;
    }
    result
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'\\') || b >= 0x80
}

/// `url(` opens an address only when the name is not welded to a longer word.
fn previous_is_boundary(bytes: &[u8], i: usize) -> bool {
    if i == 0 {
        return true;
    }
    !is_ident_byte(bytes[i - 1])
}

/// Finds the end of a `url(...)` address token opening at `i`.
///
/// A quote right behind `(` keeps the parentheses as code; PostCSS and Less
/// close a bare address at the first unescaped `)`, while postcss-scss counts
/// nested parentheses.
fn url_address_end(text: &str, i: usize, syntax: oxc_css_parser::Syntax) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut j = i + 3;
    while j < bytes.len() && is_whitespace(char::from(bytes[j])) {
        j += 1;
    }
    if j >= bytes.len() || bytes[j] != b'(' {
        return None;
    }
    let open = j;
    let after = open + 1;
    if after < bytes.len() && matches!(bytes[after], b'"' | b'\'') {
        return None;
    }
    if syntax != oxc_css_parser::Syntax::Scss
        && after < bytes.len()
        && is_whitespace(char::from(bytes[after]))
    {
        return None;
    }
    if syntax == oxc_css_parser::Syntax::Scss {
        let mut depth = 1usize;
        let mut k = open;
        while k < bytes.len() {
            let b = bytes[k];
            if b == b'\\' {
                k += 2;
                continue;
            }
            if b == b'(' {
                depth += 1;
            } else if b == b')' {
                depth -= 1;
                if depth == 0 {
                    return Some(k + 1);
                }
            }
            k += 1;
        }
        Some(bytes.len())
    } else {
        let mut k = open;
        while k < bytes.len() {
            if bytes[k] == b'\\' {
                k += 2;
                continue;
            }
            if bytes[k] == b')' {
                return Some(k + 1);
            }
            k += 1;
        }
        Some(bytes.len())
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::StylisticDeclarationBangSpaceBefore;
    use crate::rules::CssRule;
    use crate::tester::{ExpectedWarning, FailCase, Tester, reject, reject_start};

    const NAME: &str = StylisticDeclarationBangSpaceBefore::NAME;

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

    fn expected_before() -> String {
        "Expected single space before \"!\"".to_owned()
    }

    fn rejected_before() -> String {
        "Unexpected whitespace before \"!\"".to_owned()
    }

    #[test]
    fn from_configuration_accepts_valid_options_and_rejects_invalid_ones() {
        assert!(
            StylisticDeclarationBangSpaceBefore::from_configuration(Some(&json!("always")), None)
                .is_some()
        );
        assert!(
            StylisticDeclarationBangSpaceBefore::from_configuration(Some(&json!("never")), None)
                .is_some()
        );
        assert!(
            StylisticDeclarationBangSpaceBefore::from_configuration(Some(&json!("unknown")), None)
                .is_none()
        );
        assert!(StylisticDeclarationBangSpaceBefore::from_configuration(None, None).is_none());
    }

    #[test]
    fn stylelint_always() {
        let pass = &[
            "a { color: red \\  !important; }",
            "a { color: pink; }",
            "a { color: pink !important; }",
            "a { color: pink ! important; }",
            "a { color: pink !\noptional; }",
            "a { color: pink !\r\nimportant; }",
            "a::before { content: \"!!!\" !default; }",
            "a { color: pink/*!important */;}",
            "a { b: url(http://x) !important; }",
            "a { b: url(x!y) !important; }",
            "a { b: c\\!d; } a { b: c \\!important; }",
            "a { b: c\\\\\\!d; }",
        ];
        let fail = &[
            reject_start(
                "a { color: red\\ !important; }",
                Some("a { color: red\\  !important; }"),
                expected_before(),
                (1, 17),
            ),
            reject_start(
                "a { color: pink  !important; }",
                Some("a { color: pink !important; }"),
                expected_before(),
                (1, 18),
            ),
            reject_start(
                "a { color: pink!default; }",
                Some("a { color: pink !default; }"),
                expected_before(),
                (1, 16),
            ),
            reject_start(
                "a { color: pink\n!important; }",
                Some("a { color: pink !important; }"),
                expected_before(),
                (2, 1),
            ),
            reject_start(
                "a { color: pink\r\n!something; }",
                Some("a { color: pink !something; }"),
                expected_before(),
                (2, 1),
            ),
            reject_start(
                "a { color: pink/*comment*/!important; }",
                Some("a { color: pink/*comment*/ !important; }"),
                expected_before(),
                (1, 27),
            ),
            reject_start(
                "a { color: pink/*comment*/!something; }",
                Some("a { color: pink/*comment*/ !something; }"),
                expected_before(),
                (1, 27),
            ),
            reject_start(
                "a { color: pink\n/*comment*/!important; }",
                Some("a { color: pink\n/*comment*/ !important; }"),
                expected_before(),
                (2, 12),
            ),
            reject_start(
                "a { color: pink\n/*comment*/!something; }",
                Some("a { color: pink\n/*comment*/ !something; }"),
                expected_before(),
                (2, 12),
            ),
            reject_start(
                "a { background: url(http://foo.bar/a.png)\n!important; }",
                Some("a { background: url(http://foo.bar/a.png) !important; }"),
                expected_before(),
                (2, 1),
            ),
            reject_start(
                "a::before { content: \"//\"\n!important; }",
                Some("a::before { content: \"//\" !important; }"),
                expected_before(),
                (2, 1),
            ),
            reject_start(
                "a { b: url(http://x)!important; }",
                Some("a { b: url(http://x) !important; }"),
                expected_before(),
                (1, 21),
            ),
            reject_start(
                "a { b: myurl(//a)!important; }",
                Some("a { b: myurl(//a) !important; }"),
                expected_before(),
                (1, 18),
            ),
            reject_start(
                "a { b: /*c*/\t!important; }",
                Some("a { b: /*c*/ !important; }"),
                expected_before(),
                (1, 14),
            ),
            reject_start(
                "a { b:  !important; }",
                Some("a { b: !important; }"),
                expected_before(),
                (1, 9),
            ),
            reject_start(
                "a { b: /*c*/\t!default; }",
                Some("a { b: /*c*/ !default; }"),
                expected_before(),
                (1, 14),
            ),
            reject_start_warnings(
                "a { b: 1px!important 2px /*c*/!important; }",
                Some("a { b: 1px !important 2px /*c*/ !important; }"),
                vec![(expected_before(), (1, 11)), (expected_before(), (1, 31))],
            ),
            reject_start_warnings(
                "a { b: 1px!important//!important; }",
                Some("a { b: 1px !important// !important; }"),
                vec![(expected_before(), (1, 11)), (expected_before(), (1, 23))],
            ),
            reject_start_warnings(
                "a { b: 1px!important 2px!important; }",
                Some("a { b: 1px !important 2px !important; }"),
                vec![(expected_before(), (1, 11)), (expected_before(), (1, 25))],
            ),
            reject_start(
                "a { b: url(x'y), \"c\\\\\"!important; }",
                Some("a { b: url(x'y), \"c\\\\\" !important; }"),
                expected_before(),
                (1, 23),
            ),
            reject_start(
                "a { b: c(x!y) !important; }",
                Some("a { b: c(x !y) !important; }"),
                expected_before(),
                (1, 11),
            ),
            reject_start(
                "a { color: red \\\n!important; }",
                None,
                expected_before(),
                (2, 1),
            ),
        ];
        Tester::new(NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_never() {
        let pass = &[
            "a { color: red \\ !important; }",
            "a { color: pink; }",
            "a { color: pink!important; }",
            "a { color: pink! important; }",
            "a { color: pink!\nimportant; }",
            "a { color: pink!\r\nimportant; }",
        ];
        let fail = &[
            reject_start(
                "a { color: pink !important; }",
                Some("a { color: pink!important; }"),
                rejected_before(),
                (1, 17),
            ),
            reject_start(
                "a { color: pink\n!important; }",
                Some("a { color: pink!important; }"),
                rejected_before(),
                (2, 1),
            ),
            reject_start(
                "a { color: pink\r\n!important; }",
                Some("a { color: pink!important; }"),
                rejected_before(),
                (2, 1),
            ),
            reject_start(
                "a { color: pink/*comment*/ !important; }",
                Some("a { color: pink/*comment*/!important; }"),
                rejected_before(),
                (1, 28),
            ),
            reject_start(
                "a { color: pink/*comment*/ !something; }",
                Some("a { color: pink/*comment*/!something; }"),
                rejected_before(),
                (1, 28),
            ),
            reject_start(
                "a { color: pink\n/*comment*/\n!important; }",
                Some("a { color: pink\n/*comment*/!important; }"),
                rejected_before(),
                (3, 1),
            ),
            reject_start(
                "a { color: pink\n/*comment*/\n!something; }",
                Some("a { color: pink\n/*comment*/!something; }"),
                rejected_before(),
                (3, 1),
            ),
            reject_start(
                "a { background: url(http://foo.bar/a.png)\n!important; }",
                Some("a { background: url(http://foo.bar/a.png)!important; }"),
                rejected_before(),
                (2, 1),
            ),
            reject_start(
                "a::before { content: \"//\"\n!important; }",
                Some("a::before { content: \"//\"!important; }"),
                rejected_before(),
                (2, 1),
            ),
            reject_start(
                "a { b: /*c*/\t!important; }",
                Some("a { b: /*c*/!important; }"),
                rejected_before(),
                (1, 14),
            ),
            reject_start(
                "a { b:  !important; }",
                Some("a { b:!important; }"),
                rejected_before(),
                (1, 9),
            ),
            reject_start(
                "a { b: /*c*/\t!default; }",
                Some("a { b: /*c*/!default; }"),
                rejected_before(),
                (1, 14),
            ),
            reject_start_warnings(
                "a { b: 1px !important 2px !important; }",
                Some("a { b: 1px!important 2px!important; }"),
                vec![(rejected_before(), (1, 12)), (rejected_before(), (1, 27))],
            ),
            reject_start(
                "a { b: url(x !y) !important; }",
                Some("a { b: url(x !y)!important; }"),
                rejected_before(),
                (1, 18),
            ),
            reject_start(
                "a { color: red \\\\ !important; }",
                Some("a { color: red \\\\!important; }"),
                rejected_before(),
                (1, 19),
            ),
        ];
        Tester::new(NAME, json!(["never"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_always_vertical_tab() {
        let pass: &[&str] = &[];
        let fail = &[reject(
            "a { b: c\u{b}!important; }",
            Some("a { b: c\u{b} !important; }"),
            expected_before(),
            (1, 10, 1, 11),
        )];
        Tester::new(NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_never_vertical_tab() {
        let pass: &[&str] = &[];
        let fail = &[reject(
            "a { b: c\u{b} !important; }",
            Some("a { b: c\u{b}!important; }"),
            rejected_before(),
            (1, 11, 1, 12),
        )];
        Tester::new(NAME, json!(["never"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_always_scss() {
        let pass: &[&str] = &[];
        let fail = &[
            reject_start(
                "a {\n\tcolor: red // keep me\n\t\t!important;\n}",
                None,
                expected_before(),
                (3, 3),
            ),
            reject_start(
                "a { color: red // keep me\r\n!important; }",
                None,
                expected_before(),
                (2, 1),
            ),
            reject_start(
                "a {\n\tcolor: red // keep me\n\t\t!default;\n}",
                None,
                expected_before(),
                (3, 3),
            ),
            reject_start(
                "a {\n\tcolor: red /* keep me */\n\t\t!important;\n}",
                Some("a {\n\tcolor: red /* keep me */ !important;\n}"),
                expected_before(),
                (3, 3),
            ),
        ];
        Tester::new(
            "@stylistic/scss/declaration-bang-space-before",
            json!(["always"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }

    #[test]
    fn stylelint_never_scss() {
        let pass: &[&str] = &[];
        let fail = &[
            reject_start(
                "a {\n\tcolor: red // keep me\n\t\t!important;\n}",
                None,
                rejected_before(),
                (3, 3),
            ),
            reject_start(
                "a { color: red // keep me\r\n!important; }",
                None,
                rejected_before(),
                (2, 1),
            ),
            reject_start(
                "a {\n\tcolor: red // keep me\n\t\t!default;\n}",
                None,
                rejected_before(),
                (3, 3),
            ),
            reject_start(
                "a {\n\tcolor: red /* keep me */\n\t\t!important;\n}",
                Some("a {\n\tcolor: red /* keep me */!important;\n}"),
                rejected_before(),
                (3, 3),
            ),
        ];
        Tester::new(
            "@stylistic/scss/declaration-bang-space-before",
            json!(["never"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }

    #[test]
    fn stylelint_always_less() {
        let pass: &[&str] = &[];
        let fail = &[
            reject_start(
                "a {\n\tcolor: red // keep me\n\t\t!important;\n}",
                None,
                expected_before(),
                (3, 3),
            ),
            reject_start(
                "a {\n\tcolor: red // keep me\n\t\t!default;\n}",
                None,
                expected_before(),
                (3, 3),
            ),
            reject_start(
                "a {\n\tcolor: red // keep me\n\tblue!default;\n}",
                Some("a {\n\tcolor: red // keep me\n\tblue !default;\n}"),
                expected_before(),
                (3, 6),
            ),
        ];
        Tester::new(
            "@stylistic/less/declaration-bang-space-before",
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
            reject_start(
                "a {\n\tcolor: red // keep me\n\t\t!important;\n}",
                None,
                rejected_before(),
                (3, 3),
            ),
            reject_start(
                "a {\n\tcolor: red // keep me\n\t\t!default;\n}",
                None,
                rejected_before(),
                (3, 3),
            ),
            reject_start(
                "a {\n\tcolor: red // keep me\n\tblue !default;\n}",
                Some("a {\n\tcolor: red // keep me\n\tblue!default;\n}"),
                rejected_before(),
                (3, 7),
            ),
        ];
        Tester::new(
            "@stylistic/less/declaration-bang-space-before",
            json!(["never"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-less")
        .with_fix(true)
        .test();
    }
}
