//! `@stylistic/selector-list-comma-newline-before` - require or disallow newline before selector list commas.
//!
//! The leading whitespace run of a selector is read when a list opens with a comma.
//! Fixes place the newline before trailing indentation spaces/tabs and refuse writes
//! that cross an inline-comment break, change an escape, or make tokenizer-held
//! parentheses parse as code. Raw selector fallback covers empty parser trees.

use serde_json::Value;

use super::common::{line_break, point, report_charset_warning, span, tree};
use super::selector_list_comma_space_after::rule_selectors;
use super::selector_list_comma_space_after::{
    break_at_rereads_parentheses, build_copies, comma_indices, edit_keeps_escaped_character,
    edits_reread_address_refuse, has_inline_comment_break, is_single_line_lf,
    is_standard_rule_selector, run_in_front_len, scan_selector, selector_line_check,
    trailing_spaces_tabs_len,
};
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule, utils::is_whitespace};

crate::define_oxstyle_rule! {
    /// Require a newline or disallow whitespace before the commas of selector lists.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/selector-list-comma-newline-before/README.md>
    ///
    /// ### Options
    ///
    /// `"always" | "always-multi-line" | "never-multi-line"`. `"always"` requires a line break before every list comma, allowing spaces or tabs as indentation; the `-multi-line` forms apply only to multi-line lists. `"never-multi-line"` removes the whitespace run before the comma. A comma opening a selector reads its leading run from the whitespace in front of the rule.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for `"always"`:
    ///
    /// ```css
    /// a, b { color: pink; }
    /// ```
    ///
    /// Examples of **correct** code for `"always"`:
    ///
    /// ```css
    /// a
    /// , b { color: pink; }
    /// ```
    "@stylistic/selector-list-comma-newline-before", style, fix = fix;
    #[derive(Debug, Clone, Copy)]
    pub struct StylisticSelectorListCommaNewlineBefore {
        /// Configured whitespace expectation.
        expectation: Expectation,
    }
}

/// Options this rule accepts; `-multi-line` forms are evaluated against the
/// whole selector list line check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Expectation {
    Always,
    AlwaysMultiLine,
    NeverMultiLine,
}

impl Expectation {
    fn parse(value: &str) -> Option<Self> {
        match value {
            "always" => Some(Self::Always),
            "always-multi-line" => Some(Self::AlwaysMultiLine),
            "never-multi-line" => Some(Self::NeverMultiLine),
            _ => None,
        }
    }

    fn is_always(self) -> bool {
        matches!(self, Self::Always | Self::AlwaysMultiLine)
    }

    fn asks_of_multi_line(self, multi_line: bool) -> bool {
        match self {
            Self::Always => true,
            Self::AlwaysMultiLine | Self::NeverMultiLine => multi_line,
        }
    }

    fn message(self) -> &'static str {
        match self {
            Self::Always => "Expected newline before \",\"",
            Self::AlwaysMultiLine => "Expected newline before \",\" in a multi-line list",
            Self::NeverMultiLine => "Unexpected whitespace before \",\" in a multi-line list",
        }
    }
}

impl CssRule for StylisticSelectorListCommaNewlineBefore {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let expectation = Expectation::parse(primary?.as_str()?)?;
        Some(Self { expectation })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        report_charset_warning(ctx, Self::NAME);
        let tree = tree(ctx);
        let source = tree.source;
        let syntax = ctx.syntax;
        let line_break = line_break(ctx, source);
        let tokenizes = syntax != oxc_css_parser::Syntax::Css;
        let first_root_rule_span = tree.nodes[0].children.first().and_then(|&id| {
            tree.nodes[id]
                .rule_selector()
                .filter(|_| tree.nodes[id].parent == Some(0))
                .map(|(_, span)| (span.start as usize, span.end as usize))
        });
        for (base, selector_cow, raw_before_cow) in rule_selectors(source, &tree, syntax) {
            let selector = selector_cow.as_ref();
            let raw_before = raw_before_cow.as_ref();
            if selector.is_empty() || !is_standard_rule_selector(syntax, selector) {
                continue;
            }
            let host_before =
                if first_root_rule_span.is_some_and(|(start, end)| base >= start && base <= end) {
                    ctx.embedded()
                        .map_or("", |embedded| embedded.code_before.as_str())
                } else {
                    ""
                };
            let host_prefix_owned;
            let check_prefix: &str = if host_before.is_empty() {
                raw_before
            } else {
                host_prefix_owned = format!("{host_before}{raw_before}");
                &host_prefix_owned
            };
            let scan = scan_selector(selector, syntax);
            let copies = build_copies(selector, &scan, syntax);
            let commas = comma_indices(&copies.search);
            if commas.is_empty() {
                continue;
            }
            let line_check = selector_line_check(selector, check_prefix, commas[0]);
            let multi_line = !is_single_line_lf(&line_check);
            if !self.expectation.asks_of_multi_line(multi_line) {
                continue;
            }
            for comma in commas {
                let prefix: &str = if comma == 0 {
                    check_prefix
                } else {
                    copies.run.get(..comma).unwrap_or("")
                };
                // `always` allows spaces/tabs as indentation between the comma
                // and the preceding line feed; `never-multi-line` rejects any
                // CSS whitespace character immediately before the comma.
                let violates = if self.expectation.is_always() {
                    let bytes = prefix.as_bytes();
                    let mut i = bytes.len();
                    let mut found = false;
                    while i > 0 {
                        match bytes[i - 1] {
                            b' ' | b'\t' => i -= 1,
                            b'\n' => {
                                found = true;
                                break;
                            }
                            _ => break,
                        }
                    }
                    !found
                } else {
                    prefix.chars().next_back().is_some_and(is_whitespace)
                };
                if !violates {
                    continue;
                }
                let mut fix = None;
                if comma == 0 {
                    let edge_start = base.saturating_sub(raw_before.len());
                    let replacement = if self.expectation.is_always() {
                        let indent_len = trailing_spaces_tabs_len(raw_before);
                        format!(
                            "{line_break}{}",
                            &raw_before[raw_before.len() - indent_len..]
                        )
                    } else {
                        String::new()
                    };
                    fix = Some(Fix::single(span(edge_start, base), replacement));
                } else {
                    let run_len = run_in_front_len(&copies.run, comma);
                    let edit_start = comma.saturating_sub(run_len);
                    let (start, end, text) = if self.expectation.is_always() {
                        let indent_len = trailing_spaces_tabs_len(
                            copies.run.get(edit_start..comma).unwrap_or(""),
                        );
                        (comma - indent_len, comma - indent_len, line_break)
                    } else {
                        (edit_start, comma, "")
                    };
                    let mut fixable = true;
                    if !self.expectation.is_always() {
                        // Taking the run out across an inline-comment break or a
                        // backslash-held character would change what is escaped.
                        if has_inline_comment_break(&scan, syntax, edit_start, comma) {
                            fixable = false;
                        }
                        if fixable
                            && !edit_keeps_escaped_character(selector, edit_start, comma, text)
                        {
                            fixable = false;
                        }
                    } else if break_at_rereads_parentheses(selector, comma, tokenizes) {
                        // A break written into tokenizer-held parentheses whose
                        // content holds an unclosed bracket would break the parse.
                        fixable = false;
                    }
                    if fixable
                        && edits_reread_address_refuse(
                            selector,
                            &[(start, end, text.to_owned())],
                            tokenizes,
                        )
                    {
                        fixable = false;
                    }
                    if fixable {
                        fix = Some(Fix::single(span(base + start, base + end), text));
                    }
                }
                ctx.report_with_fix(
                    Self::NAME,
                    point(base + comma),
                    self.expectation.message(),
                    fix,
                );
            }
        }
    }
}

crate::impl_rule_runner!(StylisticSelectorListCommaNewlineBefore, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::StylisticSelectorListCommaNewlineBefore;
    use crate::tester::{FailCase, Tester, reject, reject_messages, reject_start};

    fn reject_starts<'a>(
        code: &'a str,
        fixed: Option<&'a str>,
        warnings: &[(&str, (usize, usize))],
    ) -> FailCase<'a> {
        let messages = warnings.iter().map(|(m, _)| (*m).to_owned()).collect();
        let mut case = reject_messages(code, fixed, messages);
        for (warning, (_, (line, column))) in case.warnings.iter_mut().zip(warnings) {
            warning.span = Some(((*line, *column), None));
        }
        case
    }

    const NAME: &str = StylisticSelectorListCommaNewlineBefore::NAME;

    #[test]
    fn css_always() {
        let pass = &[
            "a\n,b {}",
            "a\n\n,b {}",
            "a\n,b\n,c {}",
            "a\r\n,b\r\n,c {}",
            "a\r\n\r\n,b\r\n,c {}",
            "a\n, b {}",
            "a\n,\nb {}",
            "a\r\n,\r\nb {}",
            "a\n,b[data-foo=\"tr,tr\"] {}",
            "x {}\n,a {}",
            "x {}\n\t,a {}",
            "a\n    ,b {}",
            "a\r\n    ,b {}",
            "a\n\t\t,b {}",
            "\ta\n\t, b {}",
            "a:matches(:hover, :focus) {}",
            ":not(:hover, :focus) {}",
            ":root { --foo: 1px; }",
            "html { --foo: 1px; }",
            ":root { --custom-property-set: {} }",
            "html { --custom-property-set: {} }",
            "a/*comment,comment*/\n,/*comment*/b {}",
        ];
        let fail = vec![
            reject_start(
                "a\u{c},b {}",
                Some("a\u{c}\n,b {}"),
                "Expected newline before \",\" (@stylistic/selector-list-comma-newline-before)",
                (1, 3),
            ),
            reject_start(
                "a,b {}",
                Some("a\n,b {}"),
                "Expected newline before \",\" (@stylistic/selector-list-comma-newline-before)",
                (1, 2),
            ),
            reject_start(
                "a ,b {}",
                Some("a\n ,b {}"),
                "Expected newline before \",\" (@stylistic/selector-list-comma-newline-before)",
                (1, 3),
            ),
            reject_start(
                "a  ,b {}",
                Some("a\n  ,b {}"),
                "Expected newline before \",\" (@stylistic/selector-list-comma-newline-before)",
                (1, 4),
            ),
            reject_start(
                "a\t,b {}",
                Some("a\n\t,b {}"),
                "Expected newline before \",\" (@stylistic/selector-list-comma-newline-before)",
                (1, 3),
            ),
            reject_start(
                "a\n,b,c {}",
                Some("a\n,b\n,c {}"),
                "Expected newline before \",\" (@stylistic/selector-list-comma-newline-before)",
                (2, 3),
            ),
            reject_start(
                "a\r\n,b,c {}",
                Some("a\r\n,b\r\n,c {}"),
                "Expected newline before \",\" (@stylistic/selector-list-comma-newline-before)",
                (2, 3),
            ),
            reject_start(
                "a/*comment*/,/*comment*/b {}",
                Some("a/*comment*/\n,/*comment*/b {}"),
                "Expected newline before \",\" (@stylistic/selector-list-comma-newline-before)",
                (1, 13),
            ),
            reject_starts(
                "a,b,c,d,e,f,g {}",
                Some("a\n,b\n,c\n,d\n,e\n,f\n,g {}"),
                &[
                    (
                        "Expected newline before \",\" (@stylistic/selector-list-comma-newline-before)",
                        (1, 2),
                    ),
                    (
                        "Expected newline before \",\" (@stylistic/selector-list-comma-newline-before)",
                        (1, 4),
                    ),
                    (
                        "Expected newline before \",\" (@stylistic/selector-list-comma-newline-before)",
                        (1, 6),
                    ),
                    (
                        "Expected newline before \",\" (@stylistic/selector-list-comma-newline-before)",
                        (1, 8),
                    ),
                    (
                        "Expected newline before \",\" (@stylistic/selector-list-comma-newline-before)",
                        (1, 10),
                    ),
                    (
                        "Expected newline before \",\" (@stylistic/selector-list-comma-newline-before)",
                        (1, 12),
                    ),
                ],
            ),
            reject_start(
                "[a=\"b\\\\\"],c {}",
                Some("[a=\"b\\\\\"]\n,c {}"),
                "Expected newline before \",\" (@stylistic/selector-list-comma-newline-before)",
                (1, 10),
            ),
            reject_start(
                "/* c */,a {}",
                Some("/* c */\n,a {}"),
                "Expected newline before \",\" (@stylistic/selector-list-comma-newline-before)",
                (1, 8),
            ),
            {
                let mut case = reject_start(
                    "[a\n,(b[c,d)] {}",
                    Some("[a\n,(b[c,d)] {}"),
                    "Expected newline before \",\" (@stylistic/selector-list-comma-newline-before)",
                    (2, 6),
                );
                case.unfixable = true;
                case
            },
            {
                let mut case = reject_start(
                    "a\n,url (b[c ,d)(b\"c\") d {}",
                    Some("a\n,url (b[c ,d)(b\"c\") d {}"),
                    "Expected newline before \",\" (@stylistic/selector-list-comma-newline-before)",
                    (2, 11),
                );
                case.unfixable = true;
                case
            },
            reject_start(
                "[a\n,(b[c],d)] {}",
                Some("[a\n,(b[c]\n,d)] {}"),
                "Expected newline before \",\" (@stylistic/selector-list-comma-newline-before)",
                (2, 7),
            ),
        ];
        Tester::new(NAME, json!(["always"]), pass, &fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn css_always_multi_line() {
        let pass = &[
            "a\n,b {}",
            "a\r\n,b {}",
            "a, b {}",
            "a, b {\n}",
            "\ta\n\t, b {\n}",
            "x {}\n,a\n,b {}",
        ];
        let fail = vec![
            reject_start(
                "a\n,b\\ ,c {}",
                Some("a\n,b\\ \n,c {}"),
                "Expected newline before \",\" in a multi-line list (@stylistic/selector-list-comma-newline-before)",
                (2, 5),
            ),
            reject_start(
                "a\n,b, c {}",
                Some("a\n,b\n, c {}"),
                "Expected newline before \",\" in a multi-line list (@stylistic/selector-list-comma-newline-before)",
                (2, 3),
            ),
            reject_start(
                "a\r\n,b, c {}",
                Some("a\r\n,b\r\n, c {}"),
                "Expected newline before \",\" in a multi-line list (@stylistic/selector-list-comma-newline-before)",
                (2, 3),
            ),
            reject_start(
                "a\n,b, c {\n}",
                Some("a\n,b\n, c {\n}"),
                "Expected newline before \",\" in a multi-line list (@stylistic/selector-list-comma-newline-before)",
                (2, 3),
            ),
            {
                let mut case = reject_start(
                    "[a\n,(b[c,d)] {}",
                    Some("[a\n,(b[c,d)] {}"),
                    "Expected newline before \",\" in a multi-line list (@stylistic/selector-list-comma-newline-before)",
                    (2, 6),
                );
                case.unfixable = true;
                case
            },
        ];
        Tester::new(NAME, json!(["always-multi-line"]), pass, &fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn css_never_multi_line() {
        let pass = &[
            "a,b\\ ,c\nd {}",
            "a,\nb {}",
            "a ,b {}",
            "a ,b {\n}",
            "a ,b {\r\n}",
            "a:matches(:hover, :focus) {}",
            ":not(:hover, :focus) {}",
            "a/*comment\n,comment*/,/*comment*/b {\n}",
        ];
        let fail = vec![
            reject_starts(
                "a {}\n,b\n,c {}",
                Some("a {},b,c {}"),
                &[
                    (
                        "Unexpected whitespace before \",\" in a multi-line list (@stylistic/selector-list-comma-newline-before)",
                        (2, 1),
                    ),
                    (
                        "Unexpected whitespace before \",\" in a multi-line list (@stylistic/selector-list-comma-newline-before)",
                        (3, 1),
                    ),
                ],
            ),
            {
                let mut case = reject_start(
                    "a,\nb\\\n,c {}",
                    Some("a,\nb\\\n,c {}"),
                    "Unexpected whitespace before \",\" in a multi-line list (@stylistic/selector-list-comma-newline-before)",
                    (3, 1),
                );
                case.unfixable = true;
                case
            },
            reject_start(
                "a,\nb , c {}",
                Some("a,\nb, c {}"),
                "Unexpected whitespace before \",\" in a multi-line list (@stylistic/selector-list-comma-newline-before)",
                (2, 3),
            ),
            reject_start(
                "a,\nb , c {\n}",
                Some("a,\nb, c {\n}"),
                "Unexpected whitespace before \",\" in a multi-line list (@stylistic/selector-list-comma-newline-before)",
                (2, 3),
            ),
            reject_start(
                "a,\r\nb , c {\r\n}",
                Some("a,\r\nb, c {\r\n}"),
                "Unexpected whitespace before \",\" in a multi-line list (@stylistic/selector-list-comma-newline-before)",
                (2, 3),
            ),
            reject_start(
                "a/*comment*/\n,/*comment*/b {\n}",
                Some("a/*comment*/,/*comment*/b {\n}"),
                "Unexpected whitespace before \",\" in a multi-line list (@stylistic/selector-list-comma-newline-before)",
                (2, 1),
            ),
        ];
        Tester::new(NAME, json!(["never-multi-line"]), pass, &fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn css_never_multi_line_vertical_tab() {
        let pass: &[&str] = &[];
        let fail = vec![reject(
            "a\u{b}\n, b,\nc {}",
            Some("a\u{b}, b,\nc {}"),
            "Unexpected whitespace before \",\" in a multi-line list (@stylistic/selector-list-comma-newline-before)",
            (2, 1, 2, 2),
        )];
        Tester::new(NAME, json!(["never-multi-line"]), pass, &fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn css_html_always() {
        let pass = &[
            "<style>\n,a { b: c }</style>",
            "<style>\n\t,a { b: c }</style>",
        ];
        let fail = vec![reject_start(
            "<style>,a { b: c }</style>",
            Some("<style>\n,a { b: c }</style>"),
            "Expected newline before \",\" (@stylistic/selector-list-comma-newline-before)",
            (1, 8),
        )];
        Tester::new(NAME, json!(["always"]), pass, &fail)
            .with_custom_syntax("postcss-html")
            .with_fix(true)
            .test();
    }

    #[test]
    fn scss_always_inline_comment_fixes() {
        let pass: &[&str] = &[];
        let fail = vec![reject_start(
            "a // c\r, b {}",
            Some("a // c\r\n, b {}"),
            "Expected newline before \",\" (@stylistic/scss/selector-list-comma-newline-before)",
            (1, 8),
        )];
        Tester::new(
            "@stylistic/scss/selector-list-comma-newline-before",
            json!(["always"]),
            pass,
            &fail,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }

    #[test]
    fn scss_never_multi_line_inline_comment_unfixable() {
        let pass: &[&str] = &[];
        let fail = vec![
            reject_start(
                ".a // c\n.b\n, .c {}",
                Some(".a // c\n.b, .c {}"),
                "Unexpected whitespace before \",\" in a multi-line list (@stylistic/scss/selector-list-comma-newline-before)",
                (3, 1),
            ),
            {
                let mut case = reject_start(
                    ".a // c\n, .b {}",
                    Some(".a // c\n, .b {}"),
                    "Unexpected whitespace before \",\" in a multi-line list (@stylistic/scss/selector-list-comma-newline-before)",
                    (2, 1),
                );
                case.unfixable = true;
                case
            },
        ];
        Tester::new(
            "@stylistic/scss/selector-list-comma-newline-before",
            json!(["never-multi-line"]),
            pass,
            &fail,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }
}
