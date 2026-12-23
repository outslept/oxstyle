//! Disallows a newline before operators (`scss/operator-no-newline-before`).

use serde_json::Value;

use super::common::tree;
use super::operator_no_unspaced::operator_sites;
use crate::{context::LintContext, rules::CssRule, utils::is_js_whitespace};

crate::define_oxstyle_rule! {
    /// Disallow a newline before operators.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/operator-no-newline-before/README.md>
    ///
    /// ### What it does
    ///
    /// Disallow linebreaks before Sass operators. This rule checks math operators (`+`, `-`,
    /// `/`, `*`, `%`) and comparison operators (`>`, `<`, `!=`, `==`, `>=`, `<=`).
    ///
    /// ### Why is this bad?
    ///
    /// A line break before an operator hides the continuation and can change how a Sass
    /// expression is grouped.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// a { width: 10
    /// + 1; }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// a {
    ///   width: 10px
    ///     -1; // not a math operator, ignored
    /// }
    /// ```
    "scss/operator-no-newline-before", style;
    #[derive(Debug, Clone)]
    pub struct ScssOperatorNoNewlineBefore;
}

impl CssRule for ScssOperatorNoNewlineBefore {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        (primary?.as_bool() == Some(true)).then_some(Self)
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        let source = tree.source;
        let bytes = source.as_bytes();
        let sites = operator_sites(ctx, &tree);
        for site in sites.iter() {
            let lower = site.segment_start as usize;
            let mut index = site.start as usize;
            let mut newline = false;
            while index > lower && is_js_whitespace(bytes[index - 1] as char) {
                if bytes[index - 1] == b'\n' {
                    newline = true;
                    break;
                }
                index -= 1;
            }
            if newline {
                ctx.report(
                    Self::NAME,
                    oxc_css_parser::Span {
                        start: site.start,
                        end: site.end,
                    },
                    format!("Unexpected newline before \"{}\"", site.symbol),
                );
            }
        }
    }
}

crate::impl_rule_runner!(ScssOperatorNoNewlineBefore, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::tester::{Tester, reject, reject_start};

    const NAME: &str = "scss/operator-no-newline-before";

    #[test]
    fn newlines_before_operators_are_reported() {
        let pass = [
            "a { width: 1 +1; }",
            "a { width: s1- +1; }",
            "
      a {
        width: 10px +
          1;
      }
    ",
            "
      a {
        width: 10px
          -1;
      }
    ",
            "
      a {
        width: 10px +
          1 + 1;
      }
    ",
            "
        :root {
          --foo: '{{}}';
        }
      ",
            "
      @font-face {
        font-family: 'Ampersand';
        src: local('Times New Roman');
        unicode-range: U+26;
      }
      ",
        ];
        let fail = [
            reject(
                "
      a {
        width: 10px
        + 1;
      }
    ",
                None,
                "Unexpected newline before \"+\"",
                (4, 9, 4, 10),
            ),
            reject_start(
                "
      a {
        width: 10px
+ 1;
      }
    ",
                None,
                "Unexpected newline before \"+\"",
                (4, 1),
            ),
        ];
        Tester::new(NAME, json!(true), pass, fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }
}
