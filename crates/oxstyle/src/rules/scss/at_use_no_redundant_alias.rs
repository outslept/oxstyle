//! Disallows redundant namespace aliases in `@use` (`scss/at-use-no-redundant-alias`).

use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

use super::common::tree;
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Disallow `@use` aliases that match the module's default namespace.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/at-use-no-redundant-alias/README.md>
    ///
    /// ### What it does
    ///
    /// Disallow redundant namespace aliases. By default, the
    /// [module's namespace](https://sass-lang.com/documentation/at-rules/use/#loading-members)
    /// is the last component of the module’s URL.
    ///
    /// ### Why is this bad?
    ///
    /// An alias that matches the module namespace adds noise without changing how the module is
    /// referenced.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// @use "foo" as foo;
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// @use "foo" as bar;
    /// ```
    "scss/at-use-no-redundant-alias", style, fix = fix;
    #[derive(Debug, Clone)]
    pub struct ScssAtUseNoRedundantAlias;
}

impl CssRule for ScssAtUseNoRedundantAlias {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        (primary?.as_bool() == Some(true)).then_some(Self)
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        static SPLIT_RE: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"\s+as\s+|\s+with\s+").expect("valid regex"));
        static ALIAS_RE: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"as\s+\S+").expect("valid regex"));
        let tree = tree(ctx);
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let Some(rule) = tree.nodes[id].at_rule() else {
                continue;
            };
            if rule.name != "use" {
                continue;
            }
            let no_quotes: String = rule
                .params
                .chars()
                .filter(|&c| c != '"' && c != '\'')
                .collect();
            let parts: Vec<&str> = SPLIT_RE.split(&no_quotes).collect();
            if parts.len() < 2 || default_namespace(parts[0]) != parts[1] {
                continue;
            }
            let Some(alias) = ALIAS_RE.find(rule.params) else {
                continue;
            };
            let start = rule.params_span.start + alias.start() as u32;
            let span = oxc_css_parser::Span {
                start,
                end: start + alias.as_str().len() as u32,
            };
            let new_params = regex_remove_alias(rule.params);
            let fix = Fix::single(rule.params_span, new_params).with_node(tree.nodes[id].range);
            ctx.report_with_fix(Self::NAME, span, "Unexpected redundant namespace.", fix);
        }
    }
}

fn default_namespace(module: &str) -> String {
    let last = module.rsplit(['/', ':']).next().unwrap_or(module);
    let mut out = last.to_string();
    if let Some(dot) = out.find('.')
        && out.len() > dot + 1
    {
        let mut removed = String::with_capacity(out.len() - 2);
        removed.push_str(&out[..dot]);
        removed.push_str(&out[dot + 2..]);
        out = removed;
    }
    while out.ends_with('"') {
        out.pop();
    }
    out
}

fn regex_remove_alias(params: &str) -> String {
    static REMOVE_ALIAS_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\s*as\s* [^\s*]+\s*").expect("valid regex"));
    REMOVE_ALIAS_RE.replace(params, " ").trim_end().to_string()
}

crate::impl_rule_runner!(ScssAtUseNoRedundantAlias, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::tester::{FailCase, Tester, reject};

    use super::{default_namespace, regex_remove_alias};

    const NAME: &str = "scss/at-use-no-redundant-alias";
    const MESSAGE: &str = "Unexpected redundant namespace.";

    #[test]
    fn accepts_non_redundant_or_absent_aliases() {
        let pass = [
            r#"
      @use "foo";
    "#,
            r#"
      @use "foo/bar" as foo;
    "#,
            r#"
      @use 'foo/bar' as foo;
    "#,
            r#"
      @use "sass:math" as *;
    "#,
            r#"
      @use "sass:math";
    "#,
            r#"
      @use "sass:math" as maths;
    "#,
        ];
        Tester::new(NAME, json!(true), pass, [] as [FailCase<'_>; 0])
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn rejects_redundant_aliases_and_fixes_them() {
        let fail = [
            reject(
                r#"
      @use "foo" as foo;
    "#,
                Some(
                    r#"
      @use "foo";
    "#,
                ),
                MESSAGE,
                (2, 18, 2, 24),
            ),
            reject(
                r#"
      @use 'foo' as foo;
    "#,
                Some(
                    r#"
      @use 'foo';
    "#,
                ),
                MESSAGE,
                (2, 18, 2, 24),
            ),
            reject(
                r#"
      @use "src/corners" as corners;
    "#,
                Some(
                    r#"
      @use "src/corners";
    "#,
                ),
                MESSAGE,
                (2, 26, 2, 36),
            ),
            reject(
                r#"
      @use "sass:math" as math;
    "#,
                Some(
                    r#"
      @use "sass:math";
    "#,
                ),
                MESSAGE,
                (2, 24, 2, 31),
            ),
            reject(
                r#"
      @use "foo"   as   foo;
    "#,
                Some(
                    r#"
      @use "foo";
    "#,
                ),
                MESSAGE,
                (2, 20, 2, 28),
            ),
            reject(
                r#"
      @use "foo" as foo with ($baz: 1px);
    "#,
                Some(
                    r#"
      @use "foo" with ($baz: 1px);
    "#,
                ),
                MESSAGE,
                (2, 18, 2, 24),
            ),
            reject(
                r#"
      @use "sass:color" as color with (
        $baz: 1px
      );
    "#,
                Some(
                    r#"
      @use "sass:color" with (
        $baz: 1px
      );
    "#,
                ),
                MESSAGE,
                (2, 25, 2, 33),
            ),
            reject(
                r#"
      @use "foo.bar" as fooar;
    "#,
                Some(
                    r#"
      @use "foo.bar";
    "#,
                ),
                MESSAGE,
                (2, 22, 2, 30),
            ),
        ];
        Tester::new(NAME, json!(true), [] as [&str; 0], fail)
            .with_custom_syntax("postcss-scss")
            .with_fix(true)
            .test();
    }

    #[test]
    fn helper_functions_handle_namespace_and_alias_removal() {
        assert_eq!(default_namespace("foo"), "foo");
        assert_eq!(default_namespace("/path/to/foo"), "foo");
        assert_eq!(default_namespace("sass:math"), "math");
        assert_eq!(default_namespace("foo.scss"), "foocss");
        assert_eq!(default_namespace("foo.x"), "foo");
        assert_eq!(default_namespace("foo."), "foo.");
        assert_eq!(default_namespace("foo\""), "foo");

        assert_eq!(regex_remove_alias(r#""foo" as foo"#), r#""foo""#);
        assert_eq!(regex_remove_alias(r#""foo"   as   foo"#), r#""foo""#);
        assert_eq!(
            regex_remove_alias(r#""foo" as foo with ($baz: 1px)"#),
            r#""foo" with ($baz: 1px)"#
        );
        assert_eq!(regex_remove_alias(r#""foo"  "#), r#""foo""#);
    }
}
