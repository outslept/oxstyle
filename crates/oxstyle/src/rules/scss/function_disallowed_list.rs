//! Disallows configured functions (`scss/function-disallowed-list`).

use cow_utils::CowUtils;

use serde_json::Value;

use super::common::{function_calls, tree};
use crate::{
    context::LintContext,
    rules::CssRule,
    utils::{OptionMatcher, parse_primary_option_matchers},
};

crate::define_oxstyle_rule! {
    /// Specify a list of disallowed functions.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/function-disallowed-list/README.md>
    ///
    /// ### What it does
    ///
    /// Reports function calls whose names match the configured list of literal strings or
    /// `/regex/` patterns.
    ///
    /// ### Why is this bad?
    ///
    /// A project-specific function list documents which helpers should not appear in
    /// stylesheets.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// a { margin-left: math.random(100); }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// a { margin-left: math.abs(100); }
    /// ```
    "scss/function-disallowed-list", style;
    #[derive(Debug, Clone)]
    pub struct ScssFunctionDisallowedList {
        disallowed: Vec<OptionMatcher>,
    }
}

impl CssRule for ScssFunctionDisallowedList {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        Some(Self {
            disallowed: parse_primary_option_matchers(primary?),
        })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        let source = tree.source;
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let (value, span, skip_first) = if let Some(decl) = tree.nodes[id].decl() {
                (decl.value, decl.value_span, false)
            } else if let Some(rule) = tree.nodes[id].at_rule() {
                let skip = matches!(
                    rule.name.cow_to_ascii_lowercase().as_ref(),
                    "function" | "include" | "mixin"
                );
                (rule.params, rule.params_span, skip)
            } else {
                continue;
            };
            if value.is_empty() {
                continue;
            }
            let mut first_skipped = !skip_first;
            for call in function_calls(source, span) {
                if !first_skipped {
                    first_skipped = true;
                    continue;
                }
                if call.name.is_empty()
                    || (crate::rules::standard::function_no_unknown::is_known_function(call.name)
                        && !matches!(
                            call.name.cow_to_ascii_lowercase().as_ref(),
                            "random" | "regexp"
                        ))
                {
                    continue;
                }
                let name = call
                    .name
                    .find('.')
                    .map_or(call.name, |index| &call.name[index + 1..]);
                let matches = self
                    .disallowed
                    .iter()
                    .filter(|matcher| matcher.is_match(name))
                    .count();
                for _ in 0..matches {
                    ctx.report(
                        Self::NAME,
                        tree.word_span(id, name),
                        format!("Unexpected function \"{name}\""),
                    );
                }
            }
        }
    }
}

crate::impl_rule_runner!(ScssFunctionDisallowedList, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::tester::{Tester, reject, reject_message, reject_messages};

    const NAME: &str = "scss/function-disallowed-list";

    #[test]
    fn single_disallowed_function() {
        let pass = ["
        @use \"sass:math\"
        .a { margin-left: math.round(100.5); }
      "];
        let fail = [reject(
            "
            @use \"sass:math\"
            .a { margin-left: math.random(100); }
          ",
            None,
            "Unexpected function \"random\"",
            (3, 36, 3, 42),
        )];
        Tester::new(NAME, json!("random"), pass, fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn array_of_strings_and_regexes() {
        let pass = [
            "
      @use \"sass:math\"
      .a { margin-left: math.round(100.5); }
    ",
            "
          @function funcName($num){@return $num;}
          .a { margin-left: funcName(3); }
        ",
        ];
        let fail = [
            reject(
                "
          @use \"sass:math\"
          .a { margin-left: math.random(100); }
        ",
                None,
                "Unexpected function \"random\"",
                (3, 34, 3, 40),
            ),
            reject(
                "
        @function test($num){@return $num;}
        .a { margin-left: test(3); }
      ",
                None,
                "Unexpected function \"test\"",
                (3, 27, 3, 31),
            ),
            reject(
                "
        @function random($num){@return $num;}
        .a { margin-left: random(5); }
      ",
                None,
                "Unexpected function \"random\"",
                (3, 27, 3, 33),
            ),
        ];
        Tester::new(NAME, json!([["random", "/test/"]]), pass, fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn at_return_expression_is_checked() {
        let fail = [reject_message(
            "
        @use \"sass:math\"
        @function get-random-value() {
          @return math.random(100.5);
        }
        .a { margin-left: get-random-value(); }
      ",
            None,
            "Unexpected function \"random\"",
        )];
        Tester::new(NAME, json!("random"), [], fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn at_rule_params_are_checked() {
        let pass = ["
        @use \"sass:math\";
        .a {
          @if math.round(100.5) > 50 { margin-left: 10px; }
        }
      "];
        let fail = [
            reject_message(
                "
        @use \"sass:math\";
        .a {
          @if math.random(100) > 50 { margin-left: 10px; }
        }
      ",
                None,
                "Unexpected function \"random\"",
            ),
            reject_message(
                "
        @use \"sass:math\";
        .a {
          @if $a { margin-left: 10px; }
          @else if math.random(100) > 50 { margin-left: 20px; }
        }
      ",
                None,
                "Unexpected function \"random\"",
            ),
            reject_message(
                "
        @use \"sass:math\";
        @media (width >= #{math.random(100)}) { .a { margin-left: 10px; } }
      ",
                None,
                "Unexpected function \"random\"",
            ),
            reject_message(
                "
        @use \"sass:math\";
        @each $i in math.random(3) { .a { margin-left: 10px; } }
      ",
                None,
                "Unexpected function \"random\"",
            ),
            reject_message(
                "
        @use \"sass:math\";
        @mixin min-width($value) { @media (width >= #{$value}) { @content; } }
        @include min-width(math.random(100)) { .a { margin-left: 10px; } }
      ",
                None,
                "Unexpected function \"random\"",
            ),
            reject_message(
                "
        @use \"sass:math\";
        @mixin min-width($value: math.random(100)) { @content; }
      ",
                None,
                "Unexpected function \"random\"",
            ),
            reject_message(
                "
        @use \"sass:math\";
        @function min-width($value: math.random(100)) { @return $value; }
      ",
                None,
                "Unexpected function \"random\"",
            ),
        ];
        Tester::new(NAME, json!("random"), pass, fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn mixin_and_function_declaration_names_are_skipped() {
        let pass = [
            "
        @mixin min-width($value) { @media (width >= #{$value}) { @content; } }
        @include min-width(100px) { .a { margin-left: 10px; } }
      ",
            "
        @function min-width($value) { @return $value; }
      ",
        ];
        let fail = [reject_message(
            "
        .a { margin-left: min-width(100px); }
      ",
            None,
            "Unexpected function \"min-width\"",
        )];
        Tester::new(NAME, json!("min-width"), pass, fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn duplicate_matchers_report_once_per_match() {
        let fail = [reject_messages(
            "a { color: random(1); }",
            None,
            vec![
                "Unexpected function \"random\"".to_string(),
                "Unexpected function \"random\"".to_string(),
            ],
        )];
        Tester::new(NAME, json!([["random", "/random/"]]), [], fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn known_functions_are_skipped_except_random_and_regexp() {
        let pass = [
            "a { width: calc(1px); }",
            "a { width: round(1.5); }",
            "a { width: rgb(0, 0, 0); }",
        ];
        let fail = [
            reject_message(
                "a { width: random(1); }",
                None,
                "Unexpected function \"random\"",
            ),
            reject_message(
                "a { width: regexp(\"x\"); }",
                None,
                "Unexpected function \"regexp\"",
            ),
            reject_message(
                "a { width: math.round(1.5); }",
                None,
                "Unexpected function \"round\"",
            ),
        ];
        Tester::new(
            NAME,
            json!([["calc", "round", "random", "regexp"]]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }
}
