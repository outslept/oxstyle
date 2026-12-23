//! Disallows non-numeric values for dimensions (`scss/dimension-no-non-numeric-values`).

use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

use super::common::tree;
use crate::{context::LintContext, rules::CssRule};

const UNITS: &[&str] = &[
    "em", "ex", "cap", "ch", "ic", "rem", "lh", "rlh", "vw", "vh", "vi", "vb", "vmin", "vmax",
    "cm", "mm", "Q", "in", "pc", "pt", "px", "deg", "grad", "rad", "turn", "s", "ms", "Hz", "kHz",
    "dpi", "dpcm", "dppx", "x", "fr",
];

static INTERPOLATED_WORD: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(
        r"^#\{{[$a-z_0-9 +\-]*\}}(?:{});?$",
        UNITS.join("|")
    ))
    .expect("valid regex")
});
static INTERPOLATED_FRAGMENT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^#\{\$[a-z]*$").expect("valid regex"));
static MATCH_UNIT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(r"#\{{[$a-z_0-9 +\-]*\}}({});?", UNITS.join("|"))).expect("valid regex")
});

crate::define_oxstyle_rule! {
    /// Disallow interpolating values into dimensions instead of converting numbers.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/dimension-no-non-numeric-values/README.md>
    ///
    /// ### What it does
    ///
    /// Interpolating a value with a unit (e.g. `#{$value}px`) results in a _string_ value, not
    /// as numeric value. This value then cannot be used in numerical operations. It is better
    /// to use arithmetic to apply a unit to a number (e.g. `$value * 1px`).
    ///
    /// ### Why is this bad?
    ///
    /// Interpolating a unit turns a number into a string, so arithmetic and unit-aware
    /// functions stop working; multiplying by a unit keeps it numeric.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// $value: 4;
    ///
    /// p {
    ///   padding: #{value}px;
    /// }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// $value: 4;
    ///
    /// p {
    ///   padding: $value * 1px;
    /// }
    /// ```
    "scss/dimension-no-non-numeric-values", style;
    #[derive(Debug, Clone)]
    pub struct ScssDimensionNoNonNumericValues;
}

impl CssRule for ScssDimensionNoNonNumericValues {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        (primary?.as_bool() == Some(true)).then_some(Self)
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let Some((value, _)) = tree.nodes[id].decl().map(|d| (d.value, d.value_span)) else {
                continue;
            };
            if !value.contains("#{") {
                continue;
            }
            let interpolated = value
                .split(|c: char| c.is_whitespace() || c == ',' || c == '(' || c == ')')
                .any(|word| {
                    INTERPOLATED_FRAGMENT.is_match(word) || INTERPOLATED_WORD.is_match(word)
                });
            if !interpolated {
                continue;
            }
            let Some(caps) = MATCH_UNIT.captures(value) else {
                continue;
            };
            let Some(found) = caps.get(0) else {
                continue;
            };
            let unit = caps.get(1).map_or("", |m| m.as_str());
            ctx.report(
                Self::NAME,
                tree.word_span(id, found.as_str()),
                format!(
                    "Expected \"$value * 1{unit}\" instead of \"#{{$value}}{unit}\". Consider writing \"value\" in terms of {unit} originally."
                ),
            );
        }
    }
}

crate::impl_rule_runner!(ScssDimensionNoNonNumericValues, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::UNITS;
    use crate::tester::{Tester, reject, reject_message};

    const NAME: &str = "scss/dimension-no-non-numeric-values";

    #[test]
    fn every_known_unit_is_checked() {
        for unit in UNITS {
            let pass_code = format!("p {{ padding: 1 * 1{unit}; }}");
            Tester::new(NAME, json!(true), [pass_code.as_str()], [])
                .with_custom_syntax("postcss-scss")
                .test();

            let fail_code = format!(
                "
      p {{
        padding: #{{$value}}{unit};
      }}
      "
            );
            let message = format!(
                "Expected \"$value * 1{unit}\" instead of \"#{{$value}}{unit}\". Consider writing \"value\" in terms of {unit} originally."
            );
            let fail = [reject(
                fail_code.as_str(),
                None,
                message,
                (3, 18, 3, 27 + unit.len()),
            )];
            Tester::new(NAME, json!(true), [], fail)
                .with_custom_syntax("postcss-scss")
                .test();
        }
    }

    #[test]
    fn non_interpolated_and_unknown_units_are_accepted() {
        let pass = [
            "
    p {
      padding: 1 * 1px;
    }
    ",
            "$pad: 2; $doublePad: px#{$pad}px;",
            "$pad: 2; $doublePad: #{$pad}pxx;",
            "$pad: \"2\";
      $string: \"#{$pad}px\";",
            "
      @include media-breakpoint-up($grid-gutter-breakpoint) {
        --#{$variable-prefix}gutter-x: #{$gutter * 2};
      }",
            "a { color: #{$color}; }",
            "a { color: #zzz; }",
        ];
        Tester::new(NAME, json!(true), pass, [])
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn expressions_and_mixed_values_are_reported() {
        let fail = [
            reject(
                "$pad: 2; $padAndMore: #{$pad + 5}px;",
                None,
                "Expected \"$value * 1px\" instead of \"#{$value}px\". Consider writing \"value\" in terms of px originally.",
                (1, 23, 1, 36),
            ),
            reject(
                "
      p {
        padding: ($foo * 1rem) #{$foo}px;
      }
      ",
                None,
                "Expected \"$value * 1px\" instead of \"#{$value}px\". Consider writing \"value\" in terms of px originally.",
                (3, 32, 3, 41),
            ),
            reject(
                "
      p {
        padding: ($foo * 1rem) #{$foo}px 4vmin;
      }
      ",
                None,
                "Expected \"$value * 1px\" instead of \"#{$value}px\". Consider writing \"value\" in terms of px originally.",
                (3, 32, 3, 41),
            ),
            reject(
                "
      p {
        padding: 1em #{$foo}vmin;
      }
      ",
                None,
                "Expected \"$value * 1vmin\" instead of \"#{$value}vmin\". Consider writing \"value\" in terms of vmin originally.",
                (3, 22, 3, 33),
            ),
            reject(
                "
      p {
        padding: 1em #{$foo}vmin 2rem;
      }
      ",
                None,
                "Expected \"$value * 1vmin\" instead of \"#{$value}vmin\". Consider writing \"value\" in terms of vmin originally.",
                (3, 22, 3, 33),
            ),
        ];
        Tester::new(NAME, json!(true), [], fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn mixed_first_unit_and_reported_message_use_the_matched_unit() {
        let fail = [reject_message(
            "$foo: 1; a { margin: #{$foo}px #{$foo}em; }",
            None,
            "Expected \"$value * 1px\" instead of \"#{$value}px\". Consider writing \"value\" in terms of px originally.",
        )];
        Tester::new(NAME, json!(true), [], fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }
}
