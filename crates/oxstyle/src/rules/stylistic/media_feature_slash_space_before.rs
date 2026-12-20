//! `@stylistic/media-feature-slash-space-before` - require a single space before the
//! solidus of a media-feature ratio.
//!
//! Uses the shared media-feature separator-solidus scanner from
//! [`super::media_feature_slash_space_after`] with the before-side whitespace check. The
//! run before a solidus is measured on the escape-masked copy; a solidus opening the
//! parameters reads its run from the raw between the at-rule name and params, and a
//! `never` fix does not empty that run because it would join the name to the params.

use serde_json::Value;

use super::media_feature_slash_space_after::check_media_feature_slashes;
use crate::{context::LintContext, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Require a single space or disallow whitespace before the solidus of a ratio in media features.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/media-feature-slash-space-before/README.md>
    ///
    /// ### What it does
    ///
    /// Enforces `"always"` (a single space before `/`) or `"never"` (no whitespace before it)
    /// for separator solidi in `@media` params, in colon form `(aspect-ratio: 16 / 9)` and
    /// range form `(16 / 9 <= aspect-ratio)`. A solidus inside a math function, a `url()`
    /// address, a string or a comment is not read, and Sass divisions between variables or
    /// calls are skipped.
    ///
    /// ### Why is this bad?
    ///
    /// Consistent spacing around a ratio solidus keeps media queries readable. Auto-fix
    /// rewrites the trailing CSS whitespace run before the solidus where safe, including
    /// the run behind the at-rule name when the solidus opens the parameters.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for `"always"`:
    /// ```css
    /// @media (aspect-ratio: 16/9) {}
    /// ```
    ///
    /// Examples of **correct** code for `"always"`:
    /// ```css
    /// @media (aspect-ratio: 16 /9) {}
    /// ```
    ///
    /// Examples of **incorrect** code for `"never"`:
    /// ```css
    /// @media (aspect-ratio: 16 /9) {}
    /// ```
    ///
    /// Examples of **correct** code for `"never"`:
    /// ```css
    /// @media (aspect-ratio: 16/9) {}
    /// ```
    "@stylistic/media-feature-slash-space-before", style, fix = fix;
    #[derive(Debug, Clone)]
    pub struct StylisticMediaFeatureSlashSpaceBefore {
        /// `true` for `"always"`, `false` for `"never"`.
        always: bool,
    }
}

impl CssRule for StylisticMediaFeatureSlashSpaceBefore {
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
        // `before = true` selects the before-side checks and head-solidus handling.
        check_media_feature_slashes(ctx, Self::NAME, true, self.always);
    }
}

crate::impl_rule_runner!(StylisticMediaFeatureSlashSpaceBefore, run_once);

// Ported from the upstream stylelint-stylistic testRule suites.
#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::StylisticMediaFeatureSlashSpaceBefore;
    use crate::tester::{ExpectedWarning, FailCase, Tester, reject, reject_start};

    const NAME: &str = StylisticMediaFeatureSlashSpaceBefore::NAME;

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
            "@media (aspect-ratio: 16 / 9) {}",
            "@mEdIa (aspect-ratio: 16 / 9) {}",
            "@MEDIA (aspect-ratio: 16 / 9) {}",
            "@media (aspect-ratio: 16 /9) {}",
            "@media (16 / 9 <= aspect-ratio) {}",
            "@media (16 / 9 <= aspect-ratio <= 2 / 1) {}",
            "@media (min-aspect-ratio: 1 / 1) and (max-aspect-ratio: 2 / 1) {}",
            "@media ((aspect-ratio: 16 / 9) and (width > 1px)) {}",
            "@media /*(aspect-ratio: 16/9) and*/ (width <= 3em) {}",
            "@media (aspect-ratio: 16/*c*/ / 9) {}",
            "@media (min-width: calc(100px/2)) {}",
            "@media (width >= url(a/b)) {}",
            "@media (width >= 1px) { a { grid-area: 1/2; } }",
        ];
        let fail = [
            reject_start(
                "@media/(x) {}",
                Some("@media /(x) {}"),
                "Expected single space before \"/\"",
                (1, 7),
            ),
            reject_start(
                "@media (a: 1\\\n/2) {}",
                None,
                "Expected single space before \"/\"",
                (2, 1),
            ),
            reject_start(
                "@media (a: 1\\ /2) {}",
                Some("@media (a: 1\\  /2) {}"),
                "Expected single space before \"/\"",
                (1, 15),
            ),
            reject_start(
                "@media (c: url(\"x\", 1/2)) {}",
                Some("@media (c: url(\"x\", 1 /2)) {}"),
                "Expected single space before \"/\"",
                (1, 22),
            ),
            reject_start(
                "@media (aspect-ratio: 16/9) {}",
                Some("@media (aspect-ratio: 16 /9) {}"),
                "Expected single space before \"/\"",
                (1, 25),
            ),
            reject_start(
                "@mEdIa (aspect-ratio: 16/9) {}",
                Some("@mEdIa (aspect-ratio: 16 /9) {}"),
                "Expected single space before \"/\"",
                (1, 25),
            ),
            reject_start(
                "@MEDIA (aspect-ratio: 16/9) {}",
                Some("@MEDIA (aspect-ratio: 16 /9) {}"),
                "Expected single space before \"/\"",
                (1, 25),
            ),
            reject_start(
                "@media (aspect-ratio: 16\t/9) {}",
                Some("@media (aspect-ratio: 16 /9) {}"),
                "Expected single space before \"/\"",
                (1, 26),
            ),
            reject_start(
                "@media (aspect-ratio: 16  /9) {}",
                Some("@media (aspect-ratio: 16 /9) {}"),
                "Expected single space before \"/\"",
                (1, 27),
            ),
            reject_start(
                "@media (aspect-ratio: 16\n/9) {}",
                Some("@media (aspect-ratio: 16 /9) {}"),
                "Expected single space before \"/\"",
                (2, 1),
            ),
            reject_start(
                "@media (aspect-ratio: 16\r\n/9) {}",
                Some("@media (aspect-ratio: 16 /9) {}"),
                "Expected single space before \"/\"",
                (2, 1),
            ),
            reject_start(
                "@media (16/9 <= aspect-ratio) {}",
                Some("@media (16 /9 <= aspect-ratio) {}"),
                "Expected single space before \"/\"",
                (1, 11),
            ),
            reject_starts(
                "@media (min-aspect-ratio: 1/1) and (max-aspect-ratio: 2/1) {}",
                Some("@media (min-aspect-ratio: 1 /1) and (max-aspect-ratio: 2 /1) {}"),
                vec![
                    ("Expected single space before \"/\"", (1, 28)),
                    ("Expected single space before \"/\"", (1, 56)),
                ],
            ),
            reject_start(
                "@media ((aspect-ratio: 16/9) and (width > 1px)) {}",
                Some("@media ((aspect-ratio: 16 /9) and (width > 1px)) {}"),
                "Expected single space before \"/\"",
                (1, 26),
            ),
            reject_start(
                "@media (aspect-ratio: 16/*c*//9) {}",
                Some("@media (aspect-ratio: 16/*c*/ /9) {}"),
                "Expected single space before \"/\"",
                (1, 30),
            ),
            reject(
                "@media (aspect-ratio: 16\u{b}/9) {}",
                Some("@media (aspect-ratio: 16\u{b} /9) {}"),
                "Expected single space before \"/\"",
                (1, 26, 1, 27),
            ),
        ];
        let mut tester = Tester::new(NAME, json!(["always"]), pass, &fail);
        tester = tester.with_fix(true);
        tester.test();
    }

    #[test]
    fn stylelint_never() {
        let pass = [
            "@media (a: 1\\ /2) {}",
            "@media (aspect-ratio: 16/ 9) {}",
            "@mEdIa (aspect-ratio: 16/ 9) {}",
            "@MEDIA (aspect-ratio: 16/ 9) {}",
            "@media (aspect-ratio: 16/9) {}",
            "@media (16/9 <= aspect-ratio) {}",
            "@media (min-aspect-ratio: 1/1) and (max-aspect-ratio: 2/1) {}",
            "@media (aspect-ratio: 16/9) /*and (aspect-ratio: 16 / 9)*/ {}",
            "@media (aspect-ratio: 16/*c*//9) {}",
            "@media (min-width: calc(100px / 2)) {}",
        ];
        let fail = [
            reject_start(
                "@media\n/(x) {}",
                None,
                "Unexpected whitespace before \"/\"",
                (2, 1),
            ),
            reject_start(
                "@media (a: 1\\\n/2) {}",
                None,
                "Unexpected whitespace before \"/\"",
                (2, 1),
            ),
            reject_start(
                "@media (aspect-ratio: 16 /9) {}",
                Some("@media (aspect-ratio: 16/9) {}"),
                "Unexpected whitespace before \"/\"",
                (1, 26),
            ),
            reject_start(
                "@mEdIa (aspect-ratio: 16 /9) {}",
                Some("@mEdIa (aspect-ratio: 16/9) {}"),
                "Unexpected whitespace before \"/\"",
                (1, 26),
            ),
            reject_start(
                "@MEDIA (aspect-ratio: 16 /9) {}",
                Some("@MEDIA (aspect-ratio: 16/9) {}"),
                "Unexpected whitespace before \"/\"",
                (1, 26),
            ),
            reject_start(
                "@media (aspect-ratio: 16  /9) {}",
                Some("@media (aspect-ratio: 16/9) {}"),
                "Unexpected whitespace before \"/\"",
                (1, 27),
            ),
            reject_start(
                "@media (aspect-ratio: 16\t/9) {}",
                Some("@media (aspect-ratio: 16/9) {}"),
                "Unexpected whitespace before \"/\"",
                (1, 26),
            ),
            reject_start(
                "@media (aspect-ratio: 16\n/9) {}",
                Some("@media (aspect-ratio: 16/9) {}"),
                "Unexpected whitespace before \"/\"",
                (2, 1),
            ),
            reject_start(
                "@media (aspect-ratio: 16\r\n/9) {}",
                Some("@media (aspect-ratio: 16/9) {}"),
                "Unexpected whitespace before \"/\"",
                (2, 1),
            ),
            reject_starts(
                "@media (min-aspect-ratio: 1 /1) and (max-aspect-ratio: 2 /1) {}",
                Some("@media (min-aspect-ratio: 1/1) and (max-aspect-ratio: 2/1) {}"),
                vec![
                    ("Unexpected whitespace before \"/\"", (1, 29)),
                    ("Unexpected whitespace before \"/\"", (1, 58)),
                ],
            ),
            reject_start(
                "@media (aspect-ratio: 16 /*c*/ /9) {}",
                Some("@media (aspect-ratio: 16 /*c*//9) {}"),
                "Unexpected whitespace before \"/\"",
                (1, 32),
            ),
            reject(
                "@media (aspect-ratio: 16\u{b} /9) {}",
                Some("@media (aspect-ratio: 16\u{b}/9) {}"),
                "Unexpected whitespace before \"/\"",
                (1, 27, 1, 28),
            ),
        ];
        let mut tester = Tester::new(NAME, json!(["never"]), pass, &fail);
        tester = tester.with_fix(true);
        tester.test();
    }

    #[test]
    fn stylelint_scss_always() {
        let pass = [
            "@media (aspect-ratio: $a/9) {}",
            "@media (min-aspect-ratio: 16/fn()) {}",
            "@media (aspect-ratio: #{$a}/9) {}",
        ];
        let fail = [reject_start(
            "@media (aspect-ratio: 16/9) {}",
            Some("@media (aspect-ratio: 16 /9) {}"),
            "Expected single space before \"/\"",
            (1, 25),
        )];
        let mut tester = Tester::new(
            "@stylistic/scss/media-feature-slash-space-before",
            json!(["always"]),
            pass,
            &fail,
        );
        tester = tester.with_custom_syntax("postcss-scss");
        tester = tester.with_fix(true);
        tester.test();
    }

    #[test]
    fn stylelint_less_always() {
        let pass: [&str; 0] = [];
        let fail = [reject_start(
            "@media (aspect-ratio: @a/9) {}",
            Some("@media (aspect-ratio: @a /9) {}"),
            "Expected single space before \"/\"",
            (1, 25),
        )];
        let mut tester = Tester::new(
            "@stylistic/less/media-feature-slash-space-before",
            json!(["always"]),
            pass,
            &fail,
        );
        tester = tester.with_custom_syntax("postcss-less");
        tester = tester.with_fix(true);
        tester.test();
    }
}
