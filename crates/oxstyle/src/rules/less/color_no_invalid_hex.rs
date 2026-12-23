//! Disallows invalid hexadecimal colors in Less variables (`less/color-no-invalid-hex`).

use serde_json::Value;

use super::common::{hex_words_in_value, is_standard_syntax_at_rule, is_valid_variable, tree};
use crate::{context::LintContext, rules::CssRule, utils::is_valid_hex};

crate::define_oxstyle_rule! {
    /// Disallow invalid hexadecimal colors in Less variables.
    ///
    /// Reference: <https://github.com/stylelint-less/stylelint-less/blob/main/packages/stylelint-less/src/rules/color-no-invalid-hex/index.js>
    ///
    /// ### What it does
    ///
    /// Reports `#` words in Less variable values whose digits are not a valid 3-, 4-, 6- or
    /// 8-digit hex color.
    ///
    /// ### Why is this bad?
    ///
    /// An invalid hex value is not a valid color, so browsers ignore the declaration.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```less
    /// @color: #ggg;
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```less
    /// @color: #fff;
    /// ```
    "less/color-no-invalid-hex", correctness;
    #[derive(Debug, Clone)]
    pub struct LessColorNoInvalidHex;
}

impl CssRule for LessColorNoInvalidHex {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        (primary?.as_bool() == Some(true)).then_some(Self)
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        let source = tree.source;
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let Some(rule) = tree.nodes[id].at_rule() else {
                continue;
            };
            if is_standard_syntax_at_rule(&rule) {
                continue;
            }
            if !is_valid_variable(&rule) {
                ctx.report(
                    Self::NAME,
                    tree.word_span(id, rule.name),
                    format!("invalid variable \"{}\"", rule.name),
                );
                continue;
            }
            for (_, word) in hex_words_in_value(source, rule.params_span) {
                if let Some(hex) = hex_prefix(word)
                    && !is_valid_hex(hex)
                {
                    ctx.report(
                        Self::NAME,
                        tree.word_span(id, rule.params),
                        format!("Unexpected invalid hex color \"{hex}\""),
                    );
                }
            }
        }
    }
}

crate::impl_rule_runner!(LessColorNoInvalidHex, run_once);

fn hex_prefix(word: &str) -> Option<&str> {
    let rest = word.strip_prefix('#')?;
    let end = rest
        .bytes()
        .position(|b| !b.is_ascii_alphanumeric())
        .unwrap_or(rest.len());
    (end > 0).then(|| &word[..end + 1])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject_message};
    use serde_json::json;

    #[test]
    fn rejects_invalid_hex() {
        Tester::new(
            LessColorNoInvalidHex::NAME,
            json!([true]),
            [
                "@a: #fff;",
                "@a: #000000;",
                "@a: #1234;",
                "@a: #12345678;",
                "@a: red;",
                "@media (min-width: 1px) { a { color: red; } }",
            ],
            [
                reject_message(
                    "@a: #12345;",
                    None,
                    "Unexpected invalid hex color \"#12345\"",
                ),
                reject_message("@a: #ggg;", None, "Unexpected invalid hex color \"#ggg\""),
                reject_message(
                    "@a: #fff #abcde;",
                    None,
                    "Unexpected invalid hex color \"#abcde\"",
                ),
                reject_message("@foo;", None, "invalid variable \"foo\""),
            ],
        )
        .with_custom_syntax("postcss-less")
        .test();
    }
}
