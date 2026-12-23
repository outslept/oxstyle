//! Disallowed extensions for imported partial names (`scss/at-import-partial-extension-disallowed-list`).

use cow_utils::CowUtils;

use serde_json::Value;

use super::at_import_partial_extension_allowed_list::partial_extension;
use super::common::tree;
use crate::{
    context::LintContext,
    rules::CssRule,
    utils::{OptionMatcher, parse_primary_option_matchers},
};

crate::define_oxstyle_rule! {
    /// Specify the disallowed file extensions for imported partials.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/at-import-partial-extension-disallowed-list/README.md>
    ///
    /// ### What it does
    ///
    /// Specify a list of disallowed file extensions for partial names in `@import` commands.
    ///
    /// ### Why is this bad?
    ///
    /// Partial imports usually omit the extension; enforcing that omission keeps imports stable
    /// when files change.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// @import "foo.scss";
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// @import "path/fff";
    /// ```
    "scss/at-import-partial-extension-disallowed-list", style;
    #[derive(Debug, Clone)]
    pub struct ScssAtImportPartialExtensionDisallowedList {
        disallowed: Vec<OptionMatcher>,
    }
}

impl CssRule for ScssAtImportPartialExtensionDisallowedList {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        Some(Self {
            disallowed: parse_primary_option_matchers(primary?),
        })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let Some(rule) = tree.nodes[id].at_rule() else {
                continue;
            };
            if rule.name != "import" {
                continue;
            }
            for path in rule.params.split(',') {
                let Some((extension, _)) = partial_extension(path) else {
                    continue;
                };
                let normalized = extension.cow_to_ascii_lowercase();
                let matches = self
                    .disallowed
                    .iter()
                    .filter(|matcher| matcher.is_match(&normalized))
                    .count();
                for _ in 0..matches {
                    ctx.report(
                        Self::NAME,
                        tree.word_span(id, extension),
                        format!("Unexpected extension \".{extension}\" in imported partial name"),
                    );
                }
            }
        }
    }
}

crate::impl_rule_runner!(ScssAtImportPartialExtensionDisallowedList, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::tester::{Tester, reject, reject_messages};

    const NAME: &str = "scss/at-import-partial-extension-disallowed-list";

    #[test]
    fn disallowed_extensions_are_reported() {
        let pass = [
            "@import \"fff\";",
            "@import 'fff';",
            "@import ' fff ';",
            "@import \"fff\", \"score\";",
            "@import url(\"path/_file.css\");",
            "@import \"_file.css\";",
            "@import \"http://_file.scss\";",
            "@import \"//_file.scss\";",
            "@import \"_file.scss\" screen;",
            "@import \"_file.scss\"screen;",
            "@import _file.scss tv, screen;",
            "@import \"fff.foo\";",
        ];
        let fail = [
            reject(
                "@import \"fff.scss\";",
                None,
                "Unexpected extension \".scss\" in imported partial name",
                (1, 14, 1, 18),
            ),
            reject(
                "@import \"fff.scss \";",
                None,
                "Unexpected extension \".scss\" in imported partial name",
                (1, 14, 1, 18),
            ),
            reject(
                "@import \" fff.scss \";",
                None,
                "Unexpected extension \".scss\" in imported partial name",
                (1, 15, 1, 19),
            ),
            reject(
                "@import \"df/fff.scss\";",
                None,
                "Unexpected extension \".scss\" in imported partial name",
                (1, 17, 1, 21),
            ),
            reject(
                "@import \"df\\fff.scss\";",
                None,
                "Unexpected extension \".scss\" in imported partial name",
                (1, 17, 1, 21),
            ),
            reject(
                "@import \"df/fff\", '_1.scss';",
                None,
                "Unexpected extension \".scss\" in imported partial name",
                (1, 23, 1, 27),
            ),
            reject(
                "@import \"fff.SCsS\";",
                None,
                "Unexpected extension \".SCsS\" in imported partial name",
                (1, 14, 1, 18),
            ),
        ];
        Tester::new(NAME, json!([["scss", "/less/"]]), pass, fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn multiple_matching_patterns_report_once_per_match() {
        let fail = [reject_messages(
            "@import \"fff.scss\";",
            None,
            vec![
                "Unexpected extension \".scss\" in imported partial name".to_string(),
                "Unexpected extension \".scss\" in imported partial name".to_string(),
            ],
        )];
        let no_pass: [&str; 0] = [];
        Tester::new(NAME, json!([["scss", "/s/"]]), no_pass, fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }
}
