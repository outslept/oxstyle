//! Allowed extensions for imported partial names (`scss/at-import-partial-extension-allowed-list`).

use cow_utils::CowUtils;

use serde_json::Value;

use super::common::tree;
use crate::{
    context::LintContext,
    rules::CssRule,
    utils::{OptionMatcher, options_matches, parse_primary_option_matchers},
};

crate::define_oxstyle_rule! {
    /// Specify the allowed file extensions for imported partials.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/at-import-partial-extension-allowed-list/README.md>
    ///
    /// ### What it does
    ///
    /// Specify a list of allowed file extensions for partial names in `@import` commands.
    ///
    /// ### Why is this bad?
    ///
    /// Moving between partial imports with and without extensions makes paths inconsistent; an
    /// allowlist keeps the chosen style explicit.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// @import "file.sass";
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// @import "path/fff";
    /// ```
    "scss/at-import-partial-extension-allowed-list", style;
    #[derive(Debug, Clone)]
    pub struct ScssAtImportPartialExtensionAllowedList {
        allowed: Vec<OptionMatcher>,
    }
}

impl CssRule for ScssAtImportPartialExtensionAllowedList {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        Some(Self {
            allowed: parse_primary_option_matchers(primary?),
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
                if options_matches(&self.allowed, &extension.cow_to_ascii_lowercase()) {
                    continue;
                }
                ctx.report(
                    Self::NAME,
                    tree.word_span(id, extension),
                    format!("Unexpected extension \".{extension}\" in imported partial name"),
                );
            }
        }
    }
}

crate::impl_rule_runner!(ScssAtImportPartialExtensionAllowedList, run_once);

pub(super) fn strip_quotes(path: &str) -> &str {
    let trimmed = path.trim();
    let lead = trimmed
        .strip_prefix('"')
        .or_else(|| trimmed.strip_prefix('\''))
        .map_or(trimmed, str::trim_start);
    lead.strip_suffix('"')
        .or_else(|| lead.strip_suffix('\''))
        .map_or(lead, str::trim_end)
}

pub(super) fn extname(path: &str) -> &str {
    let base = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let Some(dot) = base.rfind('.') else {
        return "";
    };
    if dot == 0 || dot + 1 == base.len() {
        return "";
    }
    &base[dot + 1..]
}

pub(super) fn partial_extension(path: &str) -> Option<(&str, &str)> {
    let stripped = strip_quotes(path);
    let extension = extname(stripped);
    if extension.is_empty() {
        return None;
    }
    if stripped.starts_with("url(")
        || stripped.ends_with(".css")
        || stripped.contains("//")
        || ends_with_media(stripped)
    {
        return None;
    }
    let original_ext = stripped.rsplit_once('.').map(|(_, ext)| ext).unwrap_or("");
    Some((original_ext, stripped))
}

pub(super) fn ends_with_media(path: &str) -> bool {
    let bytes = path.as_bytes();
    let mut end = bytes.len();
    while end > 0 && (bytes[end - 1].is_ascii_alphanumeric() || bytes[end - 1] == b'_') {
        end -= 1;
    }
    if end == bytes.len() || end == 0 {
        return false;
    }
    matches!(
        bytes[end - 1],
        b' ' | b'\t' | b'\n' | b'\r' | b',' | b')' | b'"' | b'\''
    )
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{ends_with_media, extname, partial_extension, strip_quotes};
    use crate::tester::{Tester, reject};

    const NAME: &str = "scss/at-import-partial-extension-allowed-list";

    #[test]
    fn allowed_extensions_are_accepted_and_others_reported() {
        let pass = [
            "@import \"fff\";",
            "@import 'fff';",
            "@import ' fff ';",
            "@import \"fff\", \"score\";",
            "@import \"fff.scss \";",
            "@import \" fff.scss \";",
            "@import \"df/fff.scss\";",
            "@import \"df\\fff.scss\";",
            "@import \"df/fff\", '_1.scss';",
            "@import url(\"path/_file.css\");",
            "@import \"_file.css\";",
            "@import \"http://_file.scss\";",
            "@import \"//_file.scss\";",
            "@import \"_file.scss\" screen;",
            "@import _file.scss tv, screen;",
        ];
        let fail = [
            reject(
                "@import \"fff.less\";",
                None,
                "Unexpected extension \".less\" in imported partial name",
                (1, 14, 1, 18),
            ),
            reject(
                "@import \"fff.scssy \";",
                None,
                "Unexpected extension \".scssy\" in imported partial name",
                (1, 14, 1, 19),
            ),
            reject(
                "@import \" fff.less \";",
                None,
                "Unexpected extension \".less\" in imported partial name",
                (1, 15, 1, 19),
            ),
            reject(
                "@import \"df/fff.less\";",
                None,
                "Unexpected extension \".less\" in imported partial name",
                (1, 17, 1, 21),
            ),
            reject(
                "@import \"df/fff\", '_1.less';",
                None,
                "Unexpected extension \".less\" in imported partial name",
                (1, 23, 1, 27),
            ),
        ];
        Tester::new(NAME, json!(["scss"]), pass, fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn allowed_list_supports_regex_patterns() {
        let pass = [
            "@import \"fff.scss\";",
            "@import \"fff.SCsS\";",
            "@import \"fff.less\";",
            "@import \"fff.LESS\";",
            "@import \"fff\",\n  \"fff.ruthless\";",
        ];
        let fail = [
            reject(
                "@import \"fff.foo\";",
                None,
                "Unexpected extension \".foo\" in imported partial name",
                (1, 14, 1, 17),
            ),
            reject(
                "@import \" fff.scss1 \";",
                None,
                "Unexpected extension \".scss1\" in imported partial name",
                (1, 15, 1, 20),
            ),
            reject(
                "@import \"fff\", \"fff.moi\";",
                None,
                "Unexpected extension \".moi\" in imported partial name",
                (1, 21, 1, 24),
            ),
        ];
        Tester::new(NAME, json!([["scss", "/less/"]]), pass, fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn path_helpers_handle_quotes_extensions_and_media() {
        assert_eq!(strip_quotes(" \"foo.scss\" "), "foo.scss");
        assert_eq!(strip_quotes("'foo.scss'"), "foo.scss");
        assert_eq!(strip_quotes("  foo.scss  "), "foo.scss");
        assert_eq!(strip_quotes("\"partial"), "partial");

        assert_eq!(extname("path/foo.scss"), "scss");
        assert_eq!(extname("path\\foo.scss"), "scss");
        assert_eq!(extname("foo"), "");
        assert_eq!(extname(".hidden"), "");
        assert_eq!(extname("foo."), "");
        assert_eq!(extname("foo"), "");

        assert_eq!(
            partial_extension("\"path/foo.scss\""),
            Some(("scss", "path/foo.scss"))
        );
        assert_eq!(partial_extension("\"foo\""), None);
        assert_eq!(partial_extension("\"url(foo.scss)\""), None);
        assert_eq!(partial_extension("\"foo.css\""), None);
        assert_eq!(partial_extension("\"http://foo.scss\""), None);
        assert_eq!(partial_extension("\"foo.scss\" screen"), None);

        assert!(ends_with_media("foo.scss screen"));
        assert!(ends_with_media("foo.scss tv"));
        assert!(!ends_with_media("foo.scss tv,"));
        assert!(!ends_with_media("foo.scss"));
        assert!(!ends_with_media(""));
    }
}
