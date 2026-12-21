use cow_utils::CowUtils;

use crate::{
    context::{Fix, LintContext},
    utils::{
        OptionMatcher, ValueTokenKind, is_standard_syntax_property, options_matches,
        parse_option_matchers,
    },
};
use oxc_css_parser::{
    Span,
    ast::{Declaration, InterpolableIdent},
};
use serde_json::{Map, Value};

crate::define_oxstyle_rule! {
    /// Disallows vendor prefixes on a known set of value keywords and functions.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/value-no-vendor-prefix>
    ///
    /// ### What it does
    ///
    /// Set to `true`. `ignoreValues` accepts a string or a list of strings and `/regex/`
    /// patterns; use function names without parentheses. Auto-fix removes the prefix
    /// from reported keywords and function names, not from property names.
    ///
    /// Example: `.foo { display: -webkit-flex; }` is fixed to `.foo { display: flex; }`.
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to enforce a convention. For example, leave prefixing to a tool such as
    /// Autoprefixer, so that your styles only have the prefixes your browsers need.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a { display: -webkit-flex; }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a { display: flex; }
    /// ```
    "value-no-vendor-prefix", restriction, fix = fix;
    #[derive(Default, Debug, Clone)]
    pub struct ValueNoVendorPrefix {
        ignore_values: Vec<OptionMatcher>,
    }
}

const PREFIXED_VALUES: &[&str] = &[
    "-moz-all",
    "-moz-calc",
    "-moz-crisp-edges",
    "-moz-element",
    "-moz-fit-content",
    "-moz-grab",
    "-moz-grabbing",
    "-moz-initial",
    "-moz-isolate",
    "-moz-isolate-override",
    "-moz-linear-gradient",
    "-moz-max-content",
    "-moz-min-content",
    "-moz-pre-wrap",
    "-moz-plaintext",
    "-moz-radial-gradient",
    "-moz-repeating-linear-gradient",
    "-moz-repeating-radial-gradient",
    "-moz-zoom-in",
    "-moz-zoom-out",
    "-ms-flexbox",
    "-ms-grid",
    "-ms-inline-grid",
    "-ms-linear-gradient",
    "-ms-radial-gradient",
    "-ms-repeating-linear-gradient",
    "-ms-repeating-radial-gradient",
    "-o-crisp-edges",
    "-o-linear-gradient",
    "-o-pre-wrap",
    "-o-radial-gradient",
    "-o-repeating-linear-gradient",
    "-o-repeating-radial-gradient",
    "-webkit-calc",
    "-webkit-cross-fade",
    "-webkit-filter",
    "-webkit-fit-content",
    "-webkit-flex",
    "-webkit-grab",
    "-webkit-grabbing",
    "-webkit-image-set",
    "-webkit-inline-flex",
    "-webkit-isolate",
    "-webkit-linear-gradient",
    "-webkit-max-content",
    "-webkit-min-content",
    "-webkit-plaintext",
    "-webkit-radial-gradient",
    "-webkit-repeating-linear-gradient",
    "-webkit-repeating-radial-gradient",
    "-webkit-sticky",
    "-webkit-zoom-in",
    "-webkit-zoom-out",
    "-xv-digits",
    "-xv-literal-punctuation",
    "-xv-no-punctuation",
    "-moz-arabic-indic",
    "-moz-bengali",
    "-moz-cjk-earthly-branch",
    "-moz-cjk-heavenly-stem",
    "-moz-devanagari",
    "-moz-ethiopic-numeric",
    "-moz-gujarati",
    "-moz-gurmukhi",
    "-moz-hangul",
    "-moz-hangul-consonant",
    "-moz-japanese-formal",
    "-moz-japanese-informal",
    "-moz-kannada",
    "-moz-khmer",
    "-moz-lao",
    "-moz-malayalam",
    "-moz-myanmar",
    "-moz-oriya",
    "-moz-persian",
    "-moz-simp-chinese-formal",
    "-moz-simp-chinese-informal",
    "-moz-tamil",
    "-moz-telugu",
    "-moz-thai",
    "-moz-trad-chinese-formal",
    "-moz-trad-chinese-informal",
];

fn vendor_prefix_len(s: &str) -> Option<usize> {
    let lower = s.cow_to_ascii_lowercase();
    for prefix in [
        "-webkit-", "-moz-", "-ms-", "-o-", "-xv-", "-mso-", "-atsc-", "-khtml-",
    ] {
        if lower.starts_with(prefix) {
            return Some(prefix.len());
        }
    }
    None
}

impl ValueNoVendorPrefix {
    pub fn from_secondary(secondary: Option<&Map<String, Value>>) -> Self {
        Self {
            ignore_values: parse_option_matchers(secondary, "ignoreValues"),
        }
    }

    fn is_ignored(&self, val: &str) -> bool {
        options_matches(&self.ignore_values, val)
    }
}

impl crate::rules::CssRule for ValueNoVendorPrefix {
    fn from_configuration(
        _primary: Option<&serde_json::Value>,
        secondary: Option<&serde_json::Value>,
    ) -> Option<Self> {
        let secondary_map = secondary.and_then(serde_json::Value::as_object);
        Some(ValueNoVendorPrefix::from_secondary(secondary_map))
    }
    fn run<'a>(
        &self,
        node: &crate::lint::semantic::AstNode<'a>,
        ctx: &mut crate::lint::context::LintContext<'a>,
    ) {
        let crate::lint::semantic::AstKind::Declaration(decl) = node.kind() else {
            return;
        };
        self.check_declaration(decl, ctx);
    }
}

crate::impl_rule_runner!(ValueNoVendorPrefix, run = [Declaration]);

impl ValueNoVendorPrefix {
    fn check_declaration<'a>(&self, decl: &'a Declaration<'a>, ctx: &mut LintContext<'a>) {
        if !ctx.is_standard_declaration(decl) {
            return;
        }
        let InterpolableIdent::Literal(ident) = &decl.name else {
            return;
        };
        if !is_standard_syntax_property(ident.name) {
            return;
        }
        let _imp_start = decl.important.as_ref().map(|i| i.span.start);
        let Some(val_span) = ctx.decl_value_span(decl) else {
            return;
        };
        let value = ctx.slice(val_span);
        if !value.as_bytes().contains(&b'-') {
            return;
        }
        let mut fixed_in_decl = false;
        for tok in crate::utils::value_tokens(ctx.source, val_span) {
            if !tok.raw.starts_with('-') || tok.raw.starts_with("--") {
                continue;
            }
            if tok.span.start > val_span.start {
                let prev = ctx.source.as_bytes()[tok.span.start as usize - 1];
                if matches!(prev, b'$' | b'@') {
                    continue;
                }
            }
            let (candidate, report_span) = match tok.kind {
                ValueTokenKind::Ident => {
                    if !PREFIXED_VALUES
                        .iter()
                        .any(|v| v.eq_ignore_ascii_case(tok.raw))
                    {
                        continue;
                    }
                    (tok.raw, tok.span)
                }
                ValueTokenKind::Function => {
                    let fn_name = &tok.raw[..tok.raw.len() - 1];
                    if !PREFIXED_VALUES
                        .iter()
                        .any(|f| f.eq_ignore_ascii_case(fn_name))
                    {
                        continue;
                    }
                    let fn_span = Span {
                        start: tok.span.start,
                        end: tok.span.end - 1,
                    };
                    (fn_name, fn_span)
                }
                _ => continue,
            };
            if self.is_ignored(candidate) {
                continue;
            }
            let Some(prefix_len) = vendor_prefix_len(candidate) else {
                continue;
            };
            let (line, _) = ctx.line_index.line_col(ctx.source, report_span.start);
            if ctx.disables.is_suppressed(Self::NAME, line) {
                continue;
            }
            let message = format!("Vendor-prefixed value \"{candidate}\"");
            if !fixed_in_decl {
                fixed_in_decl = true;
                let prefix_span = Span {
                    start: report_span.start,
                    end: report_span.start + prefix_len as u32,
                };
                ctx.report_with_fix(
                    Self::NAME,
                    report_span,
                    message,
                    Fix::single(prefix_span, String::new()),
                );
            } else {
                ctx.report(Self::NAME, report_span, message);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::tester::{Tester, reject};

    const NAME: &str = super::ValueNoVendorPrefix::NAME;

    fn rejected(value: &str) -> String {
        format!("Vendor-prefixed value \"{value}\"")
    }

    #[test]
    fn default_config() {
        let pass = [
            "a { display: flex; }",
            ".foo { display: -webkit-box; }",
            ".foo { display: -moz-box; }",
            "a { background: linear-gradient(to top, #000, #fff); }",
            "a { max-width: max-content; }",
            "a { -webkit-transform: translate(0, 0); }",
            "a { -wEbKiT-tRaNsFoRm: translate(0, 0); }",
            "a { -WEBKIT-TRANSFORM: translate(0, 0); }",
            "a { white-space: -pre-wrap; }",
            "a { background-color: -apple-wireless-playback-target-active; }",
            "a { display: -wap-marquee; }",
            "a { list-style-type: -moz-ethiopic-halehame; }",
            "a { display: -webkit-box /*-webkit-flex*/; }",
            "a { content: \"-webkit-flex\"; }",
        ];
        let fail = [
            reject(
                ".foo { display: -webkit-flex; }",
                ".foo { display: flex; }",
                rejected("-webkit-flex"),
                (1, 17, 1, 29),
            )
            .with_edit_info(0, (16, 24, "")),
            reject(
                ".foo { display: -wEbKiT-fLeX; }",
                ".foo { display: fLeX; }",
                rejected("-wEbKiT-fLeX"),
                (1, 17, 1, 29),
            )
            .with_edit_info(0, (16, 24, "")),
            reject(
                ".foo { display: -WEBKIT-FLEX; }",
                ".foo { display: FLEX; }",
                rejected("-WEBKIT-FLEX"),
                (1, 17, 1, 29),
            )
            .with_edit_info(0, (16, 24, "")),
            reject(
                ".foo { dIsPlAy: -webkit-flex; }",
                ".foo { dIsPlAy: flex; }",
                rejected("-webkit-flex"),
                (1, 17, 1, 29),
            )
            .with_edit_info(0, (16, 24, "")),
            reject(
                ".foo { DISPLAY: -webkit-flex; }",
                ".foo { DISPLAY: flex; }",
                rejected("-webkit-flex"),
                (1, 17, 1, 29),
            )
            .with_edit_info(0, (16, 24, "")),
            reject(
                ".foo { color: pink; display: -webkit-flex; }",
                ".foo { color: pink; display: flex; }",
                rejected("-webkit-flex"),
                (1, 30, 1, 42),
            )
            .with_edit_info(0, (29, 37, "")),
            reject(
                ".foo { image-rendering: -o-crisp-edges; }",
                ".foo { image-rendering: crisp-edges; }",
                rejected("-o-crisp-edges"),
                (1, 25, 1, 39),
            )
            .with_edit_info(0, (24, 27, "")),
            reject(
                ".foo { background: -webkit-linear-gradient(bottom, #000, #fff); }",
                ".foo { background: linear-gradient(bottom, #000, #fff); }",
                rejected("-webkit-linear-gradient"),
                (1, 20, 1, 43),
            )
            .with_edit_info(0, (19, 27, "")),
            reject(
                ".foo { max-width: -moz-max-content; }",
                ".foo { max-width: max-content; }",
                rejected("-moz-max-content"),
                (1, 19, 1, 35),
            )
            .with_edit_info(0, (18, 23, "")),
            reject(
                ".foo { speak: -xv-digits; }",
                ".foo { speak: digits; }",
                rejected("-xv-digits"),
                (1, 15, 1, 25),
            )
            .with_edit_info(0, (14, 18, "")),
            reject(
                ".foo { white-space: -o-pre-wrap; }",
                ".foo { white-space: pre-wrap; }",
                rejected("-o-pre-wrap"),
                (1, 21, 1, 32),
            )
            .with_edit_info(0, (20, 23, "")),
            reject(
                ".foo { -webkit-user-select: -moz-all; }",
                ".foo { -webkit-user-select: all; }",
                rejected("-moz-all"),
                (1, 29, 1, 37),
            )
            .with_edit_info(0, (28, 33, "")),
            reject(
                "a { display: inline /* comment */ -webkit-flex; }",
                "a { display: inline /* comment */ flex; }",
                rejected("-webkit-flex"),
                (1, 35, 1, 47),
            )
            .with_edit_info(0, (34, 42, "")),
        ];
        Tester::new(NAME, json!([true]), pass, fail)
            .with_fix(true)
            .with_compute_edit_info(true)
            .test();
    }

    #[test]
    fn scss_syntax() {
        let pass = [
            "a { $foo: -webkit-plaintext; }",
            "a { margin: $variable-webkit-variable; }",
            "a { margin: #{$variable-webkit-variable}; }",
            "a { #{$foo}: -webkit-plaintext; }",
        ];
        Tester::new(NAME, json!([true]), pass, [])
            .with_custom_syntax("postcss-scss")
            .with_fix(true)
            .test();
    }

    #[test]
    fn less_syntax() {
        let pass = [
            "@new-color: -webkit-function(@color, 10%);",
            "a { margin: @variable-webkit-variable; }",
        ];
        Tester::new(NAME, json!([true]), pass, [])
            .with_custom_syntax("postcss-less")
            .with_fix(true)
            .test();
    }

    #[test]
    fn ignore_values_regex_single() {
        let pass = ["a { list-style-type: -moz-hangul; }"];
        Tester::new(
            NAME,
            json!([true, { "ignoreValues": "/^-moz-hangul$/" }]),
            pass,
            [],
        )
        .test();
    }

    #[test]
    fn ignore_values_mixed_list() {
        let pass = [
            "a { cursor: -webkit-grab; }",
            "a { list-style-type: -moz-hangul; }",
            "a { background: -webkit-linear-gradient(bottom, #000, #fff); }",
            "a { -moz-user-select: -moz-all; }",
        ];
        let fail = [
            reject(
                ".foo { display: -webkit-flex; }",
                ".foo { display: flex; }",
                rejected("-webkit-flex"),
                (1, 17, 1, 29),
            )
            .with_edit_info(0, (16, 24, "")),
            reject(
                ".foo { display: -wEbKiT-fLeX; }",
                ".foo { display: fLeX; }",
                rejected("-wEbKiT-fLeX"),
                (1, 17, 1, 29),
            )
            .with_edit_info(0, (16, 24, "")),
            reject(
                ".foo { display: -WEBKIT-FLEX; }",
                ".foo { display: FLEX; }",
                rejected("-WEBKIT-FLEX"),
                (1, 17, 1, 29),
            )
            .with_edit_info(0, (16, 24, "")),
            reject(
                ".foo { list-style-type: -moz-hangul-consonant; }",
                ".foo { list-style-type: hangul-consonant; }",
                rejected("-moz-hangul-consonant"),
                (1, 25, 1, 46),
            )
            .with_edit_info(0, (24, 29, "")),
        ];
        Tester::new(
            NAME,
            json!([
                true,
                { "ignoreValues": ["-webkit-grab", "-moz-hangul", "/^-webkit-linear-/", "/^-moz-all$/"] },
            ]),
            pass,
            fail,
        )
        .with_fix(true)
        .with_compute_edit_info(true)
        .test();
    }

    #[test]
    fn unlisted_prefixed_values_and_functions_are_not_reported() {
        let pass = [
            "a { background: -webkit-conic-gradient(red, blue); }",
            "a { background: -webkit-repeating-conic-gradient(red, blue); }",
            "a { list-style-type: -moz-urdu; }",
        ];
        Tester::new(NAME, json!([true]), pass, []).test();
    }
}
