//! Disallows `quote()` around quoted strings (`scss/function-quote-no-quoted-strings-inside`).

use rustc_hash::FxHashMap;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

use super::common::{function_calls, tree};
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule};

static QUOTE_CALL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"quote\((.*)\)").expect("valid regex"));

crate::define_oxstyle_rule! {
    /// Disallow `quote()` around already-quoted strings.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/function-quote-no-quoted-strings-inside/README.md>
    ///
    /// ### What it does
    ///
    /// Disallow quoted strings inside the
    /// [quote function](https://sass-lang.com/documentation/modules/string#quote).
    ///
    /// ### Why is this bad?
    ///
    /// `quote()` adds quotes itself, so quoting the argument first is redundant.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// a {
    ///   font-family: quote("Helvetica");
    /// }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// a {
    ///   color: quote(blue);
    /// }
    /// ```
    "scss/function-quote-no-quoted-strings-inside", style, fix = fix;
    #[derive(Debug, Clone)]
    pub struct ScssFunctionQuoteNoQuotedStringsInside;
}

impl CssRule for ScssFunctionQuoteNoQuotedStringsInside {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        (primary?.as_bool() == Some(true)).then_some(Self)
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        let source = tree.source;
        let vars = variable_kinds(&tree);
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let Some(decl) = tree.nodes[id].decl() else {
                continue;
            };
            for call in function_calls(source, decl.value_span) {
                if call.name != "quote" {
                    continue;
                }
                let Some(inner) = source
                    .get(call.open_paren as usize + 1..call.close_paren as usize)
                    .map(str::trim)
                else {
                    continue;
                };
                if inner.is_empty() {
                    continue;
                }
                let first_arg = inner.split(',').next().unwrap_or("").trim();
                let quoted = first_arg.starts_with('"') || first_arg.starts_with('\'');
                let var_is_string = vars.get(first_arg).is_some_and(|kind| *kind == "string");
                if !quoted && !var_is_string {
                    continue;
                }
                let new_value = QUOTE_CALL.replacen(decl.value, 1, "$1");
                let fix = Fix::single(decl.value_span, new_value).with_node(tree.nodes[id].range);
                ctx.report_with_fix(
                    Self::NAME,
                    oxc_css_parser::Span {
                        start: call.name_start,
                        end: call.name_start + call.name.len() as u32,
                    },
                    "Quote function used with an already-quoted string",
                    fix,
                );
            }
        }
    }
}

fn variable_kinds<'a>(tree: &super::common::Tree<'a>) -> FxHashMap<&'a str, &'static str> {
    let mut vars = FxHashMap::default();
    for (id, _) in tree.nodes.iter().enumerate().skip(1) {
        let Some(decl) = tree.nodes[id].decl() else {
            continue;
        };
        if !decl.prop.starts_with('$') {
            continue;
        }
        let value = decl.value.trim();
        let kind = if (value.starts_with('"') && value.ends_with('"'))
            || (value.starts_with('\'') && value.ends_with('\''))
        {
            "string"
        } else {
            "word"
        };
        vars.insert(decl.prop, kind);
    }
    vars
}

crate::impl_rule_runner!(ScssFunctionQuoteNoQuotedStringsInside, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::tester::{Tester, reject, reject_warnings};

    const NAME: &str = "scss/function-quote-no-quoted-strings-inside";
    const MESSAGE: &str = "Quote function used with an already-quoted string";

    #[test]
    fn quoted_strings_inside_quote_are_reported_and_fixed() {
        let pass = [
            "
        p {
          font-family: quote();
        }
      ",
            "
        p {
          font-family: quote(Helvetica);
        }
      ",
            "
        $font: Helvetica;
        p {
          font-family: quote($font);
        }
      ",
        ];
        let fail = [
            reject(
                "
        p {
          font-family: quote(\"Helvetica\");
        }
      ",
                "
        p {
          font-family: \"Helvetica\";
        }
      ",
                MESSAGE,
                (3, 24, 3, 29),
            ),
            reject(
                "
        $font: \"Helvetica\";
        p {
          font-family: quote($font);
        }
      ",
                "
        $font: \"Helvetica\";
        p {
          font-family: $font;
        }
      ",
                MESSAGE,
                (4, 24, 4, 29),
            ),
            reject_warnings(
                "
      $area-row: \"1\";
      @if $template {
        $template: $template quote($area-row);
      }
      @else {
        $template: quote($area-row);
      }
      ",
                Some(
                    "
      $area-row: \"1\";
      @if $template {
        $template: $template $area-row;
      }
      @else {
        $template: $area-row;
      }
      ",
                ),
                vec![(MESSAGE, (4, 30, 4, 35)), (MESSAGE, (7, 20, 7, 25))],
            ),
        ];
        Tester::new(NAME, json!(true), pass, fail)
            .with_custom_syntax("postcss-scss")
            .with_fix(true)
            .test();
    }
}
