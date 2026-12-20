//! `@stylistic/media-feature-colon-space-before` — require a single space before the
//! colon in media features.
//!
//! Colons inside function arguments such as `url(a:b)` are ignored. The whitespace check
//! runs over the escape-masked copy Stylelint uses, so an escaped space is a character of
//! the word and not a removable run. Fixes are refused when writing in front of the colon
//! would change the character read behind an odd trailing backslash.

use serde_json::Value;

use super::common::{
    Expectation, Whitespace, point, report_charset_warning, tree, whitespace_before_violates,
};
use super::media_feature_colon_space_after::{
    edit_keeps_escaped_character, excluded_function_spans, media_rules, search_copy,
    whitespace_run_start,
};
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Require a single space or disallow whitespace before the colon in media features.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/media-feature-colon-space-before/README.md>
    ///
    /// ### What it does
    ///
    /// Enforces `"always"` (a single space before `:`) or `"never"` (no whitespace before `:`)
    /// in `@media` feature params. Colons inside function arguments are ignored, and an
    /// escaped space counts as part of the feature name rather than whitespace.
    ///
    /// ### Why is this bad?
    ///
    /// Media queries read cleaner with one consistent spacing convention. Auto-fix rewrites
    /// the trailing CSS whitespace run before the colon unless that write would change the
    /// character escaped by a trailing backslash.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for `"always"`:
    /// ```css
    /// @media (max-width:600px) {}
    /// ```
    ///
    /// Examples of **correct** code for `"always"`:
    /// ```css
    /// @media (max-width :600px) {}
    /// ```
    ///
    /// Examples of **incorrect** code for `"never"`:
    /// ```css
    /// @media (max-width :600px) {}
    /// ```
    ///
    /// Examples of **correct** code for `"never"`:
    /// ```css
    /// @media (max-width:600px) {}
    /// ```
    "@stylistic/media-feature-colon-space-before", style, fix = fix;
    #[derive(Debug, Clone)]
    pub struct StylisticMediaFeatureColonSpaceBefore {
        /// `true` for `"always"`, `false` for `"never"`.
        always: bool,
    }
}

impl CssRule for StylisticMediaFeatureColonSpaceBefore {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let always = match primary?.as_str()? {
            "always" => true,
            "never" => false,
            // Other primaries are invalid options for this rule.
            _ => return None,
        };
        Some(Self { always })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        report_charset_warning(ctx, Self::NAME);
        let tree = tree(ctx);
        let rules = media_rules(&tree, ctx.syntax);
        for rule in rules {
            // `search` hides comments, strings and escapes for delimiter scanning; `run`
            // masks escapes only, for the whitespace check.
            let (search, run) = search_copy(rule.params, ctx.syntax);
            let excluded = excluded_function_spans(&search);
            let mut colons = Vec::new();
            for (idx, byte) in search.bytes().enumerate() {
                if byte != b':' {
                    continue;
                }
                if excluded
                    .iter()
                    .any(|&(start, end)| idx >= start && idx < end)
                {
                    continue;
                }
                colons.push(idx);
            }
            for idx in colons {
                let expectation = if self.always {
                    Expectation::Always
                } else {
                    Expectation::Never
                };
                if !whitespace_before_violates(
                    Whitespace::Space,
                    expectation,
                    &run,
                    idx,
                    None,
                    false,
                    false,
                    None,
                ) {
                    continue;
                }
                let message = if self.always {
                    "Expected single space before \":\""
                } else {
                    "Unexpected whitespace before \":\""
                };
                let abs = rule.offset + idx;
                // Measure the run on the escape-masked copy, while the edit guard reads the
                // original source so a space written behind `\`/line break is refused.
                let run_start = whitespace_run_start(&run, idx);
                let written = if self.always { " " } else { "" };
                let fixable = edit_keeps_escaped_character(rule.params, run_start, idx, written);
                let fix = if fixable {
                    Some(Fix::single(
                        super::common::span(abs - (idx - run_start), abs),
                        written,
                    ))
                } else {
                    None
                };
                ctx.report_with_fix(Self::NAME, point(abs), message, fix);
            }
        }
    }
}

crate::impl_rule_runner!(StylisticMediaFeatureColonSpaceBefore, run_once);

// Ported from the upstream stylelint-stylistic testRule suites.
#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::StylisticMediaFeatureColonSpaceBefore;
    use crate::tester::{ExpectedWarning, FailCase, Tester, reject, reject_start};

    const NAME: &str = StylisticMediaFeatureColonSpaceBefore::NAME;

    fn reject_starts<'a, M: Into<String>>(
        code: &'a str,
        fixed: impl Into<Option<&'a str>>,
        warnings: Vec<(M, (usize, usize))>,
    ) -> FailCase<'a> {
        let fixed = fixed.into();
        let unfixable = fixed.is_none() || fixed == Some(code);
        let fixed = if fixed == Some(code) { None } else { fixed };
        FailCase {
            code,
            fixed,
            unfixable,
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
    fn stylelint_always() {
        let pass = [
            "@media (max-width :600px) {}",
            "@mEdIa (max-width :600px) {}",
            "@MEDIA (max-width :600px) {}",
            "@media (max-width : 600px) {}",
            "@media (max-width :600px) and (min-width :3em) {}",
            "@custom-selector:--enter :hover;",
            "@media (min-width : url(a:b)) { a { b: c; } }",
            "@media (min-width : url(http://x)) and (max-width :1px) { a { b: c; } }",
        ];
        let fail = [
            reject_start(
                "@media (a\\\n:b) {}",
                None,
                "Expected single space before \":\"",
                (2, 1),
            ),
            reject_start(
                "@media (a\\ :b) {}",
                Some("@media (a\\  :b) {}"),
                "Expected single space before \":\"",
                (1, 12),
            ),
            reject_start(
                "@media (max-width:600px) {}",
                Some("@media (max-width :600px) {}"),
                "Expected single space before \":\"",
                (1, 18),
            ),
            reject_start(
                "@mEdIa (max-width:600px) {}",
                Some("@mEdIa (max-width :600px) {}"),
                "Expected single space before \":\"",
                (1, 18),
            ),
            reject_start(
                "@MEDIA (max-width:600px) {}",
                Some("@MEDIA (max-width :600px) {}"),
                "Expected single space before \":\"",
                (1, 18),
            ),
            reject_start(
                "@media (max-width  :600px) {}",
                Some("@media (max-width :600px) {}"),
                "Expected single space before \":\"",
                (1, 20),
            ),
            reject_start(
                "@media (max-width\t:600px) {}",
                Some("@media (max-width :600px) {}"),
                "Expected single space before \":\"",
                (1, 19),
            ),
            reject_start(
                "@media (max-width\n:600px) {}",
                Some("@media (max-width :600px) {}"),
                "Expected single space before \":\"",
                (2, 1),
            ),
            reject_start(
                "@media (max-width\r\n:600px) {}",
                Some("@media (max-width :600px) {}"),
                "Expected single space before \":\"",
                (2, 1),
            ),
            reject_start(
                "@media (max-width:600px) and (min-width :3em) {}",
                Some("@media (max-width :600px) and (min-width :3em) {}"),
                "Expected single space before \":\"",
                (1, 18),
            ),
            reject_start(
                "@media (max-width :600px) and (min-width:3em) {}",
                Some("@media (max-width :600px) and (min-width :3em) {}"),
                "Expected single space before \":\"",
                (1, 41),
            ),
            reject_starts(
                "@media (max-width:600px) and (min-width:3em) {}",
                Some("@media (max-width :600px) and (min-width :3em) {}"),
                vec![
                    ("Expected single space before \":\"", (1, 18)),
                    ("Expected single space before \":\"", (1, 40)),
                ],
            ),
            reject_start(
                "@media (max-width/*comment*/:600px) {}",
                Some("@media (max-width/*comment*/ :600px) {}"),
                "Expected single space before \":\"",
                (1, 29),
            ),
            reject_start(
                "@media (min-width : url(http://x)) and (max-width:1px) { a { b: c; } }",
                Some("@media (min-width : url(http://x)) and (max-width :1px) { a { b: c; } }"),
                "Expected single space before \":\"",
                (1, 50),
            ),
        ];
        let mut tester = Tester::new(NAME, json!(["always"]), pass, &fail);
        tester = tester.with_fix(true);
        tester.test();
    }

    #[test]
    fn stylelint_never() {
        let pass = [
            "@media (a\\ :b) {}",
            "@media (max-width:600px) {}",
            "@mEdIa (max-width:600px) {}",
            "@MEDIA (max-width:600px) {}",
            "@media (max-width: 600px) {}",
            "@media (max-width:600px) and (min-width:3em) {}",
            "@custom-selector :--enter :hover;",
        ];
        let fail = [
            reject_start(
                "@media (a\\\n:b) {}",
                None,
                "Unexpected whitespace before \":\"",
                (2, 1),
            ),
            reject_start(
                "@media (max-width :600px) {}",
                Some("@media (max-width:600px) {}"),
                "Unexpected whitespace before \":\"",
                (1, 19),
            ),
            reject_start(
                "@mEdIa (max-width :600px) {}",
                Some("@mEdIa (max-width:600px) {}"),
                "Unexpected whitespace before \":\"",
                (1, 19),
            ),
            reject_start(
                "@MEDIA (max-width :600px) {}",
                Some("@MEDIA (max-width:600px) {}"),
                "Unexpected whitespace before \":\"",
                (1, 19),
            ),
            reject_start(
                "@media (max-width  :600px) {}",
                Some("@media (max-width:600px) {}"),
                "Unexpected whitespace before \":\"",
                (1, 20),
            ),
            reject_start(
                "@media (max-width\t:600px) {}",
                Some("@media (max-width:600px) {}"),
                "Unexpected whitespace before \":\"",
                (1, 19),
            ),
            reject_start(
                "@media (max-width\n:600px) {}",
                Some("@media (max-width:600px) {}"),
                "Unexpected whitespace before \":\"",
                (2, 1),
            ),
            reject_start(
                "@media (max-width\r\n:600px) {}",
                Some("@media (max-width:600px) {}"),
                "Unexpected whitespace before \":\"",
                (2, 1),
            ),
            reject_start(
                "@media (max-width:600px) and (min-width :3em) {}",
                Some("@media (max-width:600px) and (min-width:3em) {}"),
                "Unexpected whitespace before \":\"",
                (1, 41),
            ),
            reject_start(
                "@media (max-width :600px) and (min-width:3em) {}",
                Some("@media (max-width:600px) and (min-width:3em) {}"),
                "Unexpected whitespace before \":\"",
                (1, 19),
            ),
            reject_starts(
                "@media (max-width :600px) and (min-width :3em) {}",
                Some("@media (max-width:600px) and (min-width:3em) {}"),
                vec![
                    ("Unexpected whitespace before \":\"", (1, 19)),
                    ("Unexpected whitespace before \":\"", (1, 42)),
                ],
            ),
            reject_start(
                "@media (max-width /*comment*/ :600px) {}",
                Some("@media (max-width /*comment*/:600px) {}"),
                "Unexpected whitespace before \":\"",
                (1, 31),
            ),
        ];
        let mut tester = Tester::new(NAME, json!(["never"]), pass, &fail);
        tester = tester.with_fix(true);
        tester.test();
    }

    #[test]
    fn stylelint_always_vertical_tab() {
        let pass: [&str; 0] = [];
        let fail = [reject(
            "@media (a\u{b}: 10px) {}",
            Some("@media (a\u{b} : 10px) {}"),
            "Expected single space before \":\"",
            (1, 11, 1, 12),
        )];
        let mut tester = Tester::new(NAME, json!(["always"]), pass, &fail);
        tester = tester.with_fix(true);
        tester.test();
    }

    #[test]
    fn stylelint_never_vertical_tab() {
        let pass: [&str; 0] = [];
        let fail = [reject(
            "@media (a\u{b} : 10px) {}",
            Some("@media (a\u{b}: 10px) {}"),
            "Unexpected whitespace before \":\"",
            (1, 12, 1, 13),
        )];
        let mut tester = Tester::new(NAME, json!(["never"]), pass, &fail);
        tester = tester.with_fix(true);
        tester.test();
    }
}
