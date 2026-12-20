//! `@stylistic/selector-list-comma-space-before` - require or disallow space before selector list commas.
//!
//! A comma opening a selector is checked against the raw whitespace run in front of
//! the rule, and its fix edits that edge run directly. Other commas replace the
//! escape-masked trailing whitespace run. Fixes are refused across inline-comment
//! breaks, escaped characters and parser-reread address parentheses.

use serde_json::Value;

use super::common::{point, report_charset_warning, span, tree};
use super::selector_list_comma_space_after::rule_selectors;
use super::selector_list_comma_space_after::{
    build_copies, comma_indices, edit_keeps_escaped_character, edits_reread_address_refuse,
    has_inline_comment_break, is_single_line_lf, is_standard_rule_selector, run_in_front_len,
    scan_selector, selector_line_check,
};
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule, utils::is_whitespace};

crate::define_oxstyle_rule! {
    /// Require a single space or disallow whitespace before the commas of selector lists.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/selector-list-comma-space-before/README.md>
    ///
    /// ### Options
    ///
    /// `"always" | "never" | "always-single-line" | "never-single-line"`. `"always"` requires a single space directly before every list comma; a space preceded by another CSS whitespace character, including an indentation space after a newline, does not count. `"never"` removes the whitespace run before the comma. The `-single-line` forms apply only to single-line lists.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for `"always"`:
    ///
    /// ```css
    /// a,b { color: pink; }
    /// ```
    ///
    /// Examples of **correct** code for `"always"`:
    ///
    /// ```css
    /// a ,b { color: pink; }
    /// ```
    "@stylistic/selector-list-comma-space-before", style, fix = fix;
    #[derive(Debug, Clone, Copy)]
    pub struct StylisticSelectorListCommaSpaceBefore {
        /// Configured whitespace expectation.
        expectation: Expectation,
    }
}

/// Options this rule accepts; `-single-line` forms apply only to one-line lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Expectation {
    Always,
    Never,
    AlwaysSingleLine,
    NeverSingleLine,
}

impl Expectation {
    fn parse(value: &str) -> Option<Self> {
        match value {
            "always" => Some(Self::Always),
            "never" => Some(Self::Never),
            "always-single-line" => Some(Self::AlwaysSingleLine),
            "never-single-line" => Some(Self::NeverSingleLine),
            _ => None,
        }
    }

    fn is_always(self) -> bool {
        matches!(self, Self::Always | Self::AlwaysSingleLine)
    }

    fn asks_of_single_line(self, single_line: bool) -> bool {
        match self {
            Self::Always | Self::Never => true,
            Self::AlwaysSingleLine | Self::NeverSingleLine => single_line,
        }
    }

    fn message(self) -> &'static str {
        match self {
            Self::Always => "Expected single space before \",\"",
            Self::Never => "Unexpected whitespace before \",\"",
            Self::AlwaysSingleLine => "Expected single space before \",\" in a single-line list",
            Self::NeverSingleLine => "Unexpected whitespace before \",\" in a single-line list",
        }
    }
}

impl CssRule for StylisticSelectorListCommaSpaceBefore {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let expectation = Expectation::parse(primary?.as_str()?)?;
        Some(Self { expectation })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        report_charset_warning(ctx, Self::NAME);
        let tree = tree(ctx);
        let source = tree.source;
        let syntax = ctx.syntax;
        let tokenizes = syntax != oxc_css_parser::Syntax::Css;
        for (base, selector_cow, raw_before_cow) in rule_selectors(source, &tree, syntax) {
            let selector = selector_cow.as_ref();
            let raw_before = raw_before_cow.as_ref();
            if selector.is_empty() || !is_standard_rule_selector(syntax, selector) {
                continue;
            }
            let scan = scan_selector(selector, syntax);
            let copies = build_copies(selector, &scan, syntax);
            let commas = comma_indices(&copies.search);
            if commas.is_empty() {
                continue;
            }
            let line_check = selector_line_check(selector, raw_before, commas[0]);
            let single_line = is_single_line_lf(&line_check);
            if !self.expectation.asks_of_single_line(single_line) {
                continue;
            }
            for comma in commas {
                let combined = if comma == 0 {
                    format!("{raw_before}{}", copies.run)
                } else {
                    copies.run.clone()
                };
                let idx = if comma == 0 { raw_before.len() } else { comma };
                let prefix = &combined[..idx.min(combined.len())];
                let one_before = prefix.chars().next_back();
                let two_before = one_before.and_then(|c| {
                    let cut = prefix.len().saturating_sub(c.len_utf8());
                    prefix[..cut].chars().next_back()
                });
                // `always` requires one literal space whose predecessor is not CSS
                // whitespace (indentation behind a newline is not a single space);
                // `never` rejects any whitespace character directly before the comma.
                let violates = if self.expectation.is_always() {
                    if one_before.is_none() {
                        true
                    } else {
                        !(one_before == Some(' ') && two_before.is_none_or(|c| !is_whitespace(c)))
                    }
                } else {
                    one_before.is_some_and(is_whitespace)
                };
                if !violates {
                    continue;
                }
                let replacement = if self.expectation.is_always() {
                    " "
                } else {
                    ""
                };
                let mut fix = None;
                if comma == 0 {
                    let edge_start = base.saturating_sub(raw_before.len());
                    fix = Some(Fix::single(span(edge_start, base), replacement));
                } else {
                    let run_len = run_in_front_len(&copies.run, comma);
                    let edit_start = comma.saturating_sub(run_len);
                    let mut fixable = true;
                    // The run in front of the comma may hold an inline-comment
                    // break or the character held by a preceding odd backslash.
                    if has_inline_comment_break(&scan, syntax, edit_start, comma) {
                        fixable = false;
                    }
                    if fixable
                        && !edit_keeps_escaped_character(selector, edit_start, comma, replacement)
                    {
                        fixable = false;
                    }
                    if fixable
                        && edits_reread_address_refuse(
                            selector,
                            &[(edit_start, comma, replacement.to_owned())],
                            tokenizes,
                        )
                    {
                        fixable = false;
                    }
                    if fixable {
                        fix = Some(Fix::single(
                            span(base + edit_start, base + comma),
                            replacement,
                        ));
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

crate::impl_rule_runner!(StylisticSelectorListCommaSpaceBefore, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::StylisticSelectorListCommaSpaceBefore;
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

    const NAME: &str = StylisticSelectorListCommaSpaceBefore::NAME;

    #[test]
    fn css_always() {
        let pass = &[
            "a ,b\\,c {}",
            "a ,b {}",
            "a ,b ,c {}",
            "a , b {}",
            "a ,\nb {}",
            "a ,\r\nb {}",
            "a ,b[data-foo=\"tr,tr\"] {}",
            "a:matches(:hover, :focus) {}",
            ":not(:hover, :focus) {}",
            ":root { --foo: 1px; }",
            "html { --foo: 1px; }",
            ":root { --custom-property-set: {} }",
            "html { --custom-property-set: {} }",
            "a/*comment,comment*/ ,/*comment*/b {}",
        ];
        let fail = vec![
            reject_start(
                "x {}\n,a { b: c }",
                Some("x {} ,a { b: c }"),
                "Expected single space before \",\" (@stylistic/selector-list-comma-space-before)",
                (2, 1),
            ),
            reject_start(
                "x {},a { b: c }",
                Some("x {} ,a { b: c }"),
                "Expected single space before \",\" (@stylistic/selector-list-comma-space-before)",
                (1, 5),
            ),
            {
                let mut case = reject_start(
                    "a ,b\\\n,c {}",
                    Some("a ,b\\\n,c {}"),
                    "Expected single space before \",\" (@stylistic/selector-list-comma-space-before)",
                    (2, 1),
                );
                case.unfixable = true;
                case
            },
            reject_start(
                "a ,b\\ ,c {}",
                Some("a ,b\\  ,c {}"),
                "Expected single space before \",\" (@stylistic/selector-list-comma-space-before)",
                (1, 7),
            ),
            reject_start(
                "a ,b\\\\,c {}",
                Some("a ,b\\\\ ,c {}"),
                "Expected single space before \",\" (@stylistic/selector-list-comma-space-before)",
                (1, 7),
            ),
            reject_start(
                "a,b {}",
                Some("a ,b {}"),
                "Expected single space before \",\" (@stylistic/selector-list-comma-space-before)",
                (1, 2),
            ),
            reject_start(
                "a  ,b {}",
                Some("a ,b {}"),
                "Expected single space before \",\" (@stylistic/selector-list-comma-space-before)",
                (1, 4),
            ),
            reject_start(
                "a\n,b {}",
                Some("a ,b {}"),
                "Expected single space before \",\" (@stylistic/selector-list-comma-space-before)",
                (2, 1),
            ),
            reject_start(
                "a\r\n,b {}",
                Some("a ,b {}"),
                "Expected single space before \",\" (@stylistic/selector-list-comma-space-before)",
                (2, 1),
            ),
            reject_start(
                "a\t,b {}",
                Some("a ,b {}"),
                "Expected single space before \",\" (@stylistic/selector-list-comma-space-before)",
                (1, 3),
            ),
            reject_start(
                "a ,b,c {}",
                Some("a ,b ,c {}"),
                "Expected single space before \",\" (@stylistic/selector-list-comma-space-before)",
                (1, 5),
            ),
            reject_start(
                "a ,b  ,c {}",
                Some("a ,b ,c {}"),
                "Expected single space before \",\" (@stylistic/selector-list-comma-space-before)",
                (1, 7),
            ),
            reject_starts(
                "a,b,c {}",
                Some("a ,b ,c {}"),
                &[
                    (
                        "Expected single space before \",\" (@stylistic/selector-list-comma-space-before)",
                        (1, 2),
                    ),
                    (
                        "Expected single space before \",\" (@stylistic/selector-list-comma-space-before)",
                        (1, 4),
                    ),
                ],
            ),
            reject_start(
                "a/*comment*/,/*comment*/b {}",
                Some("a/*comment*/ ,/*comment*/b {}"),
                "Expected single space before \",\" (@stylistic/selector-list-comma-space-before)",
                (1, 13),
            ),
            reject_starts(
                "a,b,c,d,e,f,g {}",
                Some("a ,b ,c ,d ,e ,f ,g {}"),
                &[
                    (
                        "Expected single space before \",\" (@stylistic/selector-list-comma-space-before)",
                        (1, 2),
                    ),
                    (
                        "Expected single space before \",\" (@stylistic/selector-list-comma-space-before)",
                        (1, 4),
                    ),
                    (
                        "Expected single space before \",\" (@stylistic/selector-list-comma-space-before)",
                        (1, 6),
                    ),
                    (
                        "Expected single space before \",\" (@stylistic/selector-list-comma-space-before)",
                        (1, 8),
                    ),
                    (
                        "Expected single space before \",\" (@stylistic/selector-list-comma-space-before)",
                        (1, 10),
                    ),
                    (
                        "Expected single space before \",\" (@stylistic/selector-list-comma-space-before)",
                        (1, 12),
                    ),
                ],
            ),
            reject_start(
                "[a=\"b\\\\\"],c {}",
                Some("[a=\"b\\\\\"] ,c {}"),
                "Expected single space before \",\" (@stylistic/selector-list-comma-space-before)",
                (1, 10),
            ),
        ];
        Tester::new(NAME, json!(["always"]), pass, &fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn css_never() {
        let pass = &[
            "a,b\\ ,c {}",
            "a,b {}",
            "a,b,c {}",
            "a, b {}",
            "a,\nb {}",
            "a,\r\nb {}",
            "a,b[data-foo=\"tr ,tr\"] {}",
            "a:matches(:hover , :focus) {}",
            ":not(:hover , :focus) {}",
            "a/*comment ,comment*/,/*comment*/b {}",
        ];
        let fail = vec![
            {
                let mut case = reject_start(
                    "url ( ,\"b)c\") d {}",
                    Some("url ( ,\"b)c\") d {}"),
                    "Unexpected whitespace before \",\" (@stylistic/selector-list-comma-space-before)",
                    (1, 7),
                );
                case.unfixable = true;
                case
            },
            reject_start(
                "x {}\n,a { b: c }",
                Some("x {},a { b: c }"),
                "Unexpected whitespace before \",\" (@stylistic/selector-list-comma-space-before)",
                (2, 1),
            ),
            {
                let mut case = reject_start(
                    "a,b\\\n,c {}",
                    Some("a,b\\\n,c {}"),
                    "Unexpected whitespace before \",\" (@stylistic/selector-list-comma-space-before)",
                    (2, 1),
                );
                case.unfixable = true;
                case
            },
            reject_start(
                "a ,b {}",
                Some("a,b {}"),
                "Unexpected whitespace before \",\" (@stylistic/selector-list-comma-space-before)",
                (1, 3),
            ),
            reject_start(
                "a  ,b {}",
                Some("a,b {}"),
                "Unexpected whitespace before \",\" (@stylistic/selector-list-comma-space-before)",
                (1, 4),
            ),
            reject_start(
                "a\n,b {}",
                Some("a,b {}"),
                "Unexpected whitespace before \",\" (@stylistic/selector-list-comma-space-before)",
                (2, 1),
            ),
            reject_start(
                "a\r\n,b {}",
                Some("a,b {}"),
                "Unexpected whitespace before \",\" (@stylistic/selector-list-comma-space-before)",
                (2, 1),
            ),
            reject_start(
                "a\t,b {}",
                Some("a,b {}"),
                "Unexpected whitespace before \",\" (@stylistic/selector-list-comma-space-before)",
                (1, 3),
            ),
            reject_start(
                "a,b ,c {}",
                Some("a,b,c {}"),
                "Unexpected whitespace before \",\" (@stylistic/selector-list-comma-space-before)",
                (1, 5),
            ),
            reject_start(
                "a,b  ,c {}",
                Some("a,b,c {}"),
                "Unexpected whitespace before \",\" (@stylistic/selector-list-comma-space-before)",
                (1, 6),
            ),
            reject_start(
                "a/*comment*/ ,/*comment*/b {}",
                Some("a/*comment*/,/*comment*/b {}"),
                "Unexpected whitespace before \",\" (@stylistic/selector-list-comma-space-before)",
                (1, 14),
            ),
        ];
        Tester::new(NAME, json!(["never"]), pass, &fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn css_always_single_line() {
        let pass = &["a {}\n,b {}", "a ,b {}", "a ,b {\n}", "a ,b {\r\n}"];
        let fail = vec![
            reject_start(
                "a,b {}",
                Some("a ,b {}"),
                "Expected single space before \",\" in a single-line list (@stylistic/selector-list-comma-space-before)",
                (1, 2),
            ),
            reject_start(
                "a,b {\n}",
                Some("a ,b {\n}"),
                "Expected single space before \",\" in a single-line list (@stylistic/selector-list-comma-space-before)",
                (1, 2),
            ),
            reject_start(
                "a,b {\r\n}",
                Some("a ,b {\r\n}"),
                "Expected single space before \",\" in a single-line list (@stylistic/selector-list-comma-space-before)",
                (1, 2),
            ),
            reject_start(
                "a/*comment*/,/*comment*/b {\n}",
                Some("a/*comment*/ ,/*comment*/b {\n}"),
                "Expected single space before \",\" in a single-line list (@stylistic/selector-list-comma-space-before)",
                (1, 13),
            ),
        ];
        Tester::new(NAME, json!(["always-single-line"]), pass, &fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn css_never_single_line() {
        let pass = &["a {}\n,b {}", "a,b {}", "a,b {\n}", "a,b {\r\n}"];
        let fail = vec![
            reject_start(
                "a ,b {}",
                Some("a,b {}"),
                "Unexpected whitespace before \",\" in a single-line list (@stylistic/selector-list-comma-space-before)",
                (1, 3),
            ),
            reject_start(
                "a ,b {\n}",
                Some("a,b {\n}"),
                "Unexpected whitespace before \",\" in a single-line list (@stylistic/selector-list-comma-space-before)",
                (1, 3),
            ),
            reject_start(
                "a ,b {\r\n}",
                Some("a,b {\r\n}"),
                "Unexpected whitespace before \",\" in a single-line list (@stylistic/selector-list-comma-space-before)",
                (1, 3),
            ),
            reject_start(
                "a/*comment*/ ,/*comment*/b {\n}",
                Some("a/*comment*/,/*comment*/b {\n}"),
                "Unexpected whitespace before \",\" in a single-line list (@stylistic/selector-list-comma-space-before)",
                (1, 14),
            ),
        ];
        Tester::new(NAME, json!(["never-single-line"]), pass, &fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn css_always_vertical_tab_before_comma() {
        let pass: &[&str] = &[];
        let fail = vec![reject(
            "a\u{b}, b {}",
            Some("a\u{b} , b {}"),
            "Expected single space before \",\" (@stylistic/selector-list-comma-space-before)",
            (1, 3, 1, 4),
        )];
        Tester::new(NAME, json!(["always"]), pass, &fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn css_never_vertical_tab_before_run() {
        let pass: &[&str] = &[];
        let fail = vec![reject(
            "a\u{b} , b {}",
            Some("a\u{b}, b {}"),
            "Unexpected whitespace before \",\" (@stylistic/selector-list-comma-space-before)",
            (1, 4, 1, 5),
        )];
        Tester::new(NAME, json!(["never"]), pass, &fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn scss_never() {
        let pass: &[&str] = &[];
        let fail = vec![
            reject_start(
                ".a // c\n.b , .c {}",
                Some(".a // c\n.b, .c {}"),
                "Unexpected whitespace before \",\" (@stylistic/scss/selector-list-comma-space-before)",
                (2, 4),
            ),
            {
                let mut case = reject_start(
                    ".a // c\n, .b {}",
                    Some(".a // c\n, .b {}"),
                    "Unexpected whitespace before \",\" (@stylistic/scss/selector-list-comma-space-before)",
                    (2, 1),
                );
                case.unfixable = true;
                case
            },
        ];
        Tester::new(
            "@stylistic/scss/selector-list-comma-space-before",
            json!(["never"]),
            pass,
            &fail,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }

    #[test]
    fn scss_always() {
        let pass: &[&str] = &[];
        let fail = vec![{
            let mut case = reject_start(
                ".a // c\n, .b {}",
                Some(".a // c\n, .b {}"),
                "Expected single space before \",\" (@stylistic/scss/selector-list-comma-space-before)",
                (2, 1),
            );
            case.unfixable = true;
            case
        }];
        Tester::new(
            "@stylistic/scss/selector-list-comma-space-before",
            json!(["always"]),
            pass,
            &fail,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }
}
