//! Requires or disallows whitespace before operators within attribute selectors
//! (`@stylistic/selector-attribute-operator-space-before`).
//!
//! Ported from stylelint-stylistic. Checks the character before `=`, `~=`, `|=`, `^=`,
//! `$=` or `*=` in standard selectors; fixes replace the preceding CSS whitespace run with
//! one space or nothing. Runs are read from a masked copy so escaped whitespace is not
//! mistaken for a run, and fixes are withheld when they would change an escaped character.

use serde_json::Value;

use super::common::{
    Expectation, Whitespace, report_charset_warning, span, tree, whitespace_before_violates,
};
use super::selector_attribute_brackets_space_inside::{
    edit_keeps_escaped_character, has_reordered_escaped_tab, is_standard_rule_selector,
    run_in_front_len, scan_attribute_ranges, selector_search_copy,
};
use super::selector_attribute_operator_space_after::find_attribute_operator;
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Require a single space or disallow whitespace before an attribute operator.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/selector-attribute-operator-space-before/README.md>
    ///
    /// ### What it does
    ///
    /// With `"always"`, requires a literal space before the operator of an attribute
    /// selector; with `"never"`, forbids whitespace there. Attribute selectors without an
    /// operator are ignored.
    ///
    /// ### Why is this bad?
    ///
    /// Inconsistent spacing around attribute operators makes selectors harder to read.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for `"always"`:
    ///
    /// ```css
    /// [target=_blank] {}
    /// [target='_blank'] {}
    /// ```
    ///
    /// Examples of **correct** code for `"always"`:
    ///
    /// ```css
    /// [target =_blank] {}
    /// [ target = '_blank' ] {}
    /// ```
    ///
    /// Examples of **incorrect** code for `"never"`:
    ///
    /// ```css
    /// [target =_blank] {}
    /// ```
    ///
    /// Examples of **correct** code for `"never"`:
    ///
    /// ```css
    /// [target=_blank] {}
    /// ```
    "@stylistic/selector-attribute-operator-space-before", style, fix = fix;
    #[derive(Debug, Clone, Copy)]
    pub struct StylisticSelectorAttributeOperatorSpaceBefore {
        /// `true` for `"always"`, `false` for `"never"`.
        always: bool,
    }
}

impl CssRule for StylisticSelectorAttributeOperatorSpaceBefore {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let always = match primary?.as_str()? {
            "always" => true,
            "never" => false,
            _ => return None,
        };
        Some(Self { always })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        // The plugin emits this hint before any rule's own warnings on plain CSS.
        report_charset_warning(ctx, Self::NAME);
        let tree = tree(ctx);
        let syntax = ctx.syntax;
        let expectation = if self.always {
            Expectation::Always
        } else {
            Expectation::Never
        };
        let written = if self.always { " " } else { "" };
        for node in tree.nodes.iter().skip(1) {
            let Some((_, selector_span)) = node.rule_selector() else {
                continue;
            };
            let raw = ctx.slice(selector_span);
            let trimmed = raw.trim();
            if trimmed.is_empty() || !is_standard_rule_selector(syntax, trimmed) {
                continue;
            }
            let leading = raw.len() - raw.trim_start().len();
            let base = selector_span.start as usize + leading;
            let selector = trimmed;
            if !selector.contains('[') || !selector.contains('=') {
                continue;
            }
            for range in scan_attribute_ranges(selector, syntax) {
                let attribute = &selector[range.start..range.end];
                // Attributes with two escaped tabs print differently in the selector parser
                // and are passed over by upstream.
                if has_reordered_escaped_tab(attribute) {
                    continue;
                }
                let Some((operator_start, _operator_end, operator)) =
                    find_attribute_operator(attribute, syntax)
                else {
                    continue;
                };
                // The run copy masks strings and escapes; only the run before the operator is
                // replaced, so the fix matches `runInFront(runString, index)`.
                let (_search_string, run_string) = selector_search_copy(attribute);
                let index = operator_start;
                let violation = whitespace_before_violates(
                    Whitespace::Space,
                    expectation,
                    &run_string,
                    index,
                    None,
                    false,
                    false,
                    None,
                );
                if !violation {
                    continue;
                }
                let rel_start = index.saturating_sub(run_in_front_len(&run_string, index));
                let rel_end = index;
                let abs_start = base + range.start + rel_start;
                let abs_end = base + range.start + rel_end;
                // Refuse a fix behind an odd backslash run when it would change the escaped
                // character (for example before a line break).
                let keeps_escape = edit_keeps_escaped_character(
                    selector,
                    range.start + rel_start,
                    range.start + rel_end,
                    written,
                );
                let message = if self.always {
                    format!("Expected single space before \"{operator}\"")
                } else {
                    format!("Unexpected whitespace before \"{operator}\"")
                };
                // Before-operator warnings point at the operator's first character.
                let report_index = base + range.start + index;
                let fix = keeps_escape.then(|| Fix::single(span(abs_start, abs_end), written));
                ctx.report_with_fix(Self::NAME, span(report_index, report_index), message, fix);
            }
        }
    }
}

crate::impl_rule_runner!(StylisticSelectorAttributeOperatorSpaceBefore, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::tester::{ExpectedWarning, FailCase, Tester, reject_start};

    const NAME: &str = "@stylistic/selector-attribute-operator-space-before";
    const SCSS_NAME: &str = "@stylistic/scss/selector-attribute-operator-space-before";

    fn expected_before(operator: &str) -> String {
        format!("Expected single space before \"{operator}\"")
    }

    fn rejected_before(operator: &str) -> String {
        format!("Unexpected whitespace before \"{operator}\"")
    }

    fn reject_starts<'a, M: Into<String>>(
        code: &'a str,
        fixed: Option<&'a str>,
        warnings: Vec<(M, (usize, usize))>,
    ) -> FailCase<'a> {
        FailCase {
            code,
            fixed,
            unfixable: fixed.is_none(),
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
            "[a=\\\t\\\tb] {}",
            ".foo { }",
            "[target] { }",
            "[ target] { }",
            "[target ] { }",
            "[ target ] { }",
            "[target =_blank] { }",
            "[target = _blank] { }",
            "[target =_blank ] { }",
            "[target = _blank ] { }",
            "[ target =_blank] { }",
            "[ target = _blank] { }",
            "[ target =_blank ] { }",
            "[ target = _blank ] { }",
            "[target ='_blank'] { }",
            "[target = '_blank'] { }",
            "[target =' _blank'] { }",
            "[target ='_blank' ] { }",
            "[target ='_blank '] { }",
            "[target = '_blank' ] { }",
            "[target =' _blank '] { }",
            "[ target ='_blank'] { }",
            "[ target = '_blank'] { }",
            "[ target =' _blank'] { }",
            "[ target ='_blank' ] { }",
            "[ target ='_blank '] { }",
            "[ target = '_blank' ] { }",
            "[ target =' _blank '] { }",
            "[target =\"_blank\"] { }",
            "[target = \"_blank\"] { }",
            "[target =\" _blank\"] { }",
            "[target =\"_blank\" ] { }",
            "[target =\"_blank \"] { }",
            "[target = \"_blank\" ] { }",
            "[target =\" _blank \"] { }",
            "[ target =\"_blank\"] { }",
            "[ target = \"_blank\"] { }",
            "[ target =\" _blank\"] { }",
            "[ target =\"_blank\" ] { }",
            "[ target =\"_blank \"] { }",
            "[ target = \"_blank\" ] { }",
            "[ target =\" _blank \"] { }",
            "[title ~=flower] { }",
            "[title ~= flower] { }",
            "[title |=flower] { }",
            "[title |= flower] { }",
            "[title ^=flower] { }",
            "[title ^= flower] { }",
            "[title $=flower] { }",
            "[title $= flower] { }",
            "a[href *=w3schools] { }",
            "a[href *= w3schools] { }",
            "img[alt ~=person][src *=lorem] { }",
            "img[alt ~= person][src *=lorem] { }",
            "img[alt ~=person][src *= lorem] { }",
            "img[alt ~= person][src *= lorem] { }",
            "[target =_blank]:hover { }",
            "[target = _blank]:hover { }",
            "[target =_blank]::before { }",
            "[target = _blank]::before { }",
            "option[data-hidden =true] { }",
            "option[data-hidden = true] { }",
            "option[dataHidden] { }",
            "@media screen and (max-width: 480px) { img[align =right] {} }",
            "@media screen and (max-width: 480px) { img[align = right] {} }",
            "[target =_blank] .foo { }",
            "[target = _blank] .foo { }",
            "li[aria-hidden =false]:nth-child(1) { }",
            "li[aria-hidden =false]:nth-child( 1) { }",
            "li[aria-hidden =false]:nth-child(1 ) { }",
            "li[aria-hidden =false]:nth-child( 1 ) { }",
            "li[aria-hidden = false]:nth-child(1) { }",
            "li[aria-hidden = false]:nth-child( 1) { }",
            "li[aria-hidden = false]:nth-child(1 ) { }",
            "li[aria-hidden = false]:nth-child( 1 ) { }",
            "ul li[aria-hidden =false] + li[aria-hidden =false] a { }",
            "ul li[aria-hidden = false] + li[aria-hidden =false] a { }",
            "ul li[aria-hidden =false] + li[aria-hidden = false] a { }",
            "ul li[aria-hidden = false] + li[aria-hidden = false] a { }",
            "[target] { content: \" \" }",
            "[target ] { content: \" \" }",
            "[ target] { content: \" \" }",
            "[ target ] { content: \" \" }",
            ":root { --foo: 1px; }",
            "html { --foo: 1px; }",
            ":root { --custom-property-set: {} }",
            "html { --custom-property-set: {} }",
            "a[b=#{c}] { }",
        ];
        let fail = [
            reject_start(
                "[a\\\t=b] {}",
                Some("[a\\\t =b] {}"),
                expected_before("="),
                (1, 5),
            ),
            reject_start("[a\\\n=b] {}", None, expected_before("="), (2, 1)),
            reject_start(
                "[a\\ =b] {}",
                Some("[a\\  =b] {}"),
                expected_before("="),
                (1, 5),
            ),
            reject_start(
                "[target=_blank] { }",
                Some("[target =_blank] { }"),
                expected_before("="),
                (1, 8),
            ),
            reject_start(
                "[target= _blank] { }",
                Some("[target = _blank] { }"),
                expected_before("="),
                (1, 8),
            ),
            reject_start(
                "[target=_blank ] { }",
                Some("[target =_blank ] { }"),
                expected_before("="),
                (1, 8),
            ),
            reject_start(
                "[target= _blank ] { }",
                Some("[target = _blank ] { }"),
                expected_before("="),
                (1, 8),
            ),
            reject_start(
                "[ target=_blank] { }",
                Some("[ target =_blank] { }"),
                expected_before("="),
                (1, 9),
            ),
            reject_start(
                "[ target= _blank] { }",
                Some("[ target = _blank] { }"),
                expected_before("="),
                (1, 9),
            ),
            reject_start(
                "[ target=_blank ] { }",
                Some("[ target =_blank ] { }"),
                expected_before("="),
                (1, 9),
            ),
            reject_start(
                "[ target= _blank ] { }",
                Some("[ target = _blank ] { }"),
                expected_before("="),
                (1, 9),
            ),
            reject_start(
                "[target='_blank'] { }",
                Some("[target ='_blank'] { }"),
                expected_before("="),
                (1, 8),
            ),
            reject_start(
                "[target= '_blank'] { }",
                Some("[target = '_blank'] { }"),
                expected_before("="),
                (1, 8),
            ),
            reject_start(
                "[target=' _blank'] { }",
                Some("[target =' _blank'] { }"),
                expected_before("="),
                (1, 8),
            ),
            reject_start(
                "[target='_blank' ] { }",
                Some("[target ='_blank' ] { }"),
                expected_before("="),
                (1, 8),
            ),
            reject_start(
                "[target='_blank '] { }",
                Some("[target ='_blank '] { }"),
                expected_before("="),
                (1, 8),
            ),
            reject_start(
                "[target= '_blank' ] { }",
                Some("[target = '_blank' ] { }"),
                expected_before("="),
                (1, 8),
            ),
            reject_start(
                "[target=' _blank '] { }",
                Some("[target =' _blank '] { }"),
                expected_before("="),
                (1, 8),
            ),
            reject_start(
                "[ target='_blank'] { }",
                Some("[ target ='_blank'] { }"),
                expected_before("="),
                (1, 9),
            ),
            reject_start(
                "[ target= '_blank'] { }",
                Some("[ target = '_blank'] { }"),
                expected_before("="),
                (1, 9),
            ),
            reject_start(
                "[ target=' _blank'] { }",
                Some("[ target =' _blank'] { }"),
                expected_before("="),
                (1, 9),
            ),
            reject_start(
                "[ target='_blank' ] { }",
                Some("[ target ='_blank' ] { }"),
                expected_before("="),
                (1, 9),
            ),
            reject_start(
                "[ target='_blank '] { }",
                Some("[ target ='_blank '] { }"),
                expected_before("="),
                (1, 9),
            ),
            reject_start(
                "[ target= '_blank' ] { }",
                Some("[ target = '_blank' ] { }"),
                expected_before("="),
                (1, 9),
            ),
            reject_start(
                "[ target=' _blank '] { }",
                Some("[ target =' _blank '] { }"),
                expected_before("="),
                (1, 9),
            ),
            reject_start(
                "[target=\"_blank\"] { }",
                Some("[target =\"_blank\"] { }"),
                expected_before("="),
                (1, 8),
            ),
            reject_start(
                "[target= \"_blank\"] { }",
                Some("[target = \"_blank\"] { }"),
                expected_before("="),
                (1, 8),
            ),
            reject_start(
                "[target=\" _blank\"] { }",
                Some("[target =\" _blank\"] { }"),
                expected_before("="),
                (1, 8),
            ),
            reject_start(
                "[target=\"_blank\" ] { }",
                Some("[target =\"_blank\" ] { }"),
                expected_before("="),
                (1, 8),
            ),
            reject_start(
                "[target=\"_blank \"] { }",
                Some("[target =\"_blank \"] { }"),
                expected_before("="),
                (1, 8),
            ),
            reject_start(
                "[target= \"_blank\" ] { }",
                Some("[target = \"_blank\" ] { }"),
                expected_before("="),
                (1, 8),
            ),
            reject_start(
                "[target=\" _blank \"] { }",
                Some("[target =\" _blank \"] { }"),
                expected_before("="),
                (1, 8),
            ),
            reject_start(
                "[ target=\"_blank\"] { }",
                Some("[ target =\"_blank\"] { }"),
                expected_before("="),
                (1, 9),
            ),
            reject_start(
                "[ target= \"_blank\"] { }",
                Some("[ target = \"_blank\"] { }"),
                expected_before("="),
                (1, 9),
            ),
            reject_start(
                "[ target=\" _blank\"] { }",
                Some("[ target =\" _blank\"] { }"),
                expected_before("="),
                (1, 9),
            ),
            reject_start(
                "[ target=\"_blank\" ] { }",
                Some("[ target =\"_blank\" ] { }"),
                expected_before("="),
                (1, 9),
            ),
            reject_start(
                "[ target=\"_blank \"] { }",
                Some("[ target =\"_blank \"] { }"),
                expected_before("="),
                (1, 9),
            ),
            reject_start(
                "[ target= \"_blank\" ] { }",
                Some("[ target = \"_blank\" ] { }"),
                expected_before("="),
                (1, 9),
            ),
            reject_start(
                "[ target=\" _blank \"] { }",
                Some("[ target =\" _blank \"] { }"),
                expected_before("="),
                (1, 9),
            ),
            reject_start(
                "[title~=flower] { }",
                Some("[title ~=flower] { }"),
                expected_before("~="),
                (1, 7),
            ),
            reject_start(
                "[title~= flower] { }",
                Some("[title ~= flower] { }"),
                expected_before("~="),
                (1, 7),
            ),
            reject_start(
                "[title|=flower] { }",
                Some("[title |=flower] { }"),
                expected_before("|="),
                (1, 7),
            ),
            reject_start(
                "[title|= flower] { }",
                Some("[title |= flower] { }"),
                expected_before("|="),
                (1, 7),
            ),
            reject_start(
                "[title^=flower] { }",
                Some("[title ^=flower] { }"),
                expected_before("^="),
                (1, 7),
            ),
            reject_start(
                "[title^= flower] { }",
                Some("[title ^= flower] { }"),
                expected_before("^="),
                (1, 7),
            ),
            reject_start(
                "[title$=flower] { }",
                Some("[title $=flower] { }"),
                expected_before("$="),
                (1, 7),
            ),
            reject_start(
                "[title$= flower] { }",
                Some("[title $= flower] { }"),
                expected_before("$="),
                (1, 7),
            ),
            reject_start(
                "a[href*=w3schools] { }",
                Some("a[href *=w3schools] { }"),
                expected_before("*="),
                (1, 7),
            ),
            reject_start(
                "a[href*= w3schools] { }",
                Some("a[href *= w3schools] { }"),
                expected_before("*="),
                (1, 7),
            ),
            reject_start(
                "img[alt~=person][src *=lorem] { }",
                Some("img[alt ~=person][src *=lorem] { }"),
                expected_before("~="),
                (1, 8),
            ),
            reject_start(
                "img[alt~= person][src *=lorem] { }",
                Some("img[alt ~= person][src *=lorem] { }"),
                expected_before("~="),
                (1, 8),
            ),
            reject_start(
                "img[alt ~=person][src*= lorem] { }",
                Some("img[alt ~=person][src *= lorem] { }"),
                expected_before("*="),
                (1, 22),
            ),
            reject_start(
                "img[alt ~= person][src*= lorem] { }",
                Some("img[alt ~= person][src *= lorem] { }"),
                expected_before("*="),
                (1, 23),
            ),
            reject_start(
                "[target=_blank]:hover { }",
                Some("[target =_blank]:hover { }"),
                expected_before("="),
                (1, 8),
            ),
            reject_start(
                "[target= _blank]:hover { }",
                Some("[target = _blank]:hover { }"),
                expected_before("="),
                (1, 8),
            ),
            reject_start(
                "[target=_blank]::before { }",
                Some("[target =_blank]::before { }"),
                expected_before("="),
                (1, 8),
            ),
            reject_start(
                "[target= _blank]::before { }",
                Some("[target = _blank]::before { }"),
                expected_before("="),
                (1, 8),
            ),
            reject_start(
                "option[data-hidden=true] { }",
                Some("option[data-hidden =true] { }"),
                expected_before("="),
                (1, 19),
            ),
            reject_start(
                "option[data-hidden= true] { }",
                Some("option[data-hidden = true] { }"),
                expected_before("="),
                (1, 19),
            ),
            reject_start(
                "@media screen and (max-width: 480px) { img[align=right] {} }",
                Some("@media screen and (max-width: 480px) { img[align =right] {} }"),
                expected_before("="),
                (1, 49),
            ),
            reject_start(
                "@media screen and (max-width: 480px) { img[align= right] {} }",
                Some("@media screen and (max-width: 480px) { img[align = right] {} }"),
                expected_before("="),
                (1, 49),
            ),
            reject_start(
                "[target=_blank] .foo { }",
                Some("[target =_blank] .foo { }"),
                expected_before("="),
                (1, 8),
            ),
            reject_start(
                "[target= _blank] .foo { }",
                Some("[target = _blank] .foo { }"),
                expected_before("="),
                (1, 8),
            ),
            reject_start(
                "li[aria-hidden=false]:nth-child(1) { }",
                Some("li[aria-hidden =false]:nth-child(1) { }"),
                expected_before("="),
                (1, 15),
            ),
            reject_start(
                "li[aria-hidden=false]:nth-child( 1) { }",
                Some("li[aria-hidden =false]:nth-child( 1) { }"),
                expected_before("="),
                (1, 15),
            ),
            reject_start(
                "li[aria-hidden=false]:nth-child(1 ) { }",
                Some("li[aria-hidden =false]:nth-child(1 ) { }"),
                expected_before("="),
                (1, 15),
            ),
            reject_start(
                "li[aria-hidden=false]:nth-child( 1 ) { }",
                Some("li[aria-hidden =false]:nth-child( 1 ) { }"),
                expected_before("="),
                (1, 15),
            ),
            reject_start(
                "li[aria-hidden= false]:nth-child(1) { }",
                Some("li[aria-hidden = false]:nth-child(1) { }"),
                expected_before("="),
                (1, 15),
            ),
            reject_start(
                "li[aria-hidden= false]:nth-child( 1) { }",
                Some("li[aria-hidden = false]:nth-child( 1) { }"),
                expected_before("="),
                (1, 15),
            ),
            reject_start(
                "li[aria-hidden= false]:nth-child(1 ) { }",
                Some("li[aria-hidden = false]:nth-child(1 ) { }"),
                expected_before("="),
                (1, 15),
            ),
            reject_start(
                "li[aria-hidden= false]:nth-child( 1 ) { }",
                Some("li[aria-hidden = false]:nth-child( 1 ) { }"),
                expected_before("="),
                (1, 15),
            ),
            reject_start(
                "ul li[aria-hidden=false] + li[aria-hidden =false] a { }",
                Some("ul li[aria-hidden =false] + li[aria-hidden =false] a { }"),
                expected_before("="),
                (1, 18),
            ),
            reject_start(
                "ul li[aria-hidden =false] + li[aria-hidden=false] a { }",
                Some("ul li[aria-hidden =false] + li[aria-hidden =false] a { }"),
                expected_before("="),
                (1, 43),
            ),
            reject_start(
                "ul li[aria-hidden= false] + li[aria-hidden =false] a { }",
                Some("ul li[aria-hidden = false] + li[aria-hidden =false] a { }"),
                expected_before("="),
                (1, 18),
            ),
            reject_start(
                "ul li[aria-hidden = false] + li[aria-hidden=false] a { }",
                Some("ul li[aria-hidden = false] + li[aria-hidden =false] a { }"),
                expected_before("="),
                (1, 44),
            ),
            reject_start(
                "ul li[aria-hidden=false] + li[aria-hidden = false] a { }",
                Some("ul li[aria-hidden =false] + li[aria-hidden = false] a { }"),
                expected_before("="),
                (1, 18),
            ),
            reject_start(
                "ul li[aria-hidden =false] + li[aria-hidden= false] a { }",
                Some("ul li[aria-hidden =false] + li[aria-hidden = false] a { }"),
                expected_before("="),
                (1, 43),
            ),
            reject_start(
                "ul li[aria-hidden= false] + li[aria-hidden = false] a { }",
                Some("ul li[aria-hidden = false] + li[aria-hidden = false] a { }"),
                expected_before("="),
                (1, 18),
            ),
            reject_start(
                "ul li[aria-hidden = false] + li[aria-hidden= false] a { }",
                Some("ul li[aria-hidden = false] + li[aria-hidden = false] a { }"),
                expected_before("="),
                (1, 44),
            ),
            reject_starts(
                "ul li[aria-hidden= false] + li[aria-hidden= false] a { }",
                Some("ul li[aria-hidden = false] + li[aria-hidden = false] a { }"),
                vec![
                    (expected_before("="), (1, 18)),
                    (expected_before("="), (1, 43)),
                ],
            ),
            reject_start(
                "[target/**/=\"_blank\"] { }",
                Some("[target/**/ =\"_blank\"] { }"),
                expected_before("="),
                (1, 12),
            ),
            reject_start(
                "[target /**/=\"_blank\"] { }",
                Some("[target /**/ =\"_blank\"] { }"),
                expected_before("="),
                (1, 13),
            ),
        ];
        Tester::new(NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_never() {
        let pass = [
            "[a\\ =b] {}",
            ".foo { }",
            "[target] { }",
            "[ target] { }",
            "[target ] { }",
            "[ target ] { }",
            "[target=_blank] { }",
            "[target= _blank] { }",
            "[target=_blank ] { }",
            "[target= _blank ] { }",
            "[ target=_blank] { }",
            "[ target= _blank] { }",
            "[ target=_blank ] { }",
            "[ target= _blank ] { }",
            "[target='_blank'] { }",
            "[target= '_blank'] { }",
            "[target=' _blank'] { }",
            "[target='_blank' ] { }",
            "[target='_blank '] { }",
            "[target= '_blank' ] { }",
            "[target=' _blank '] { }",
            "[ target='_blank'] { }",
            "[ target= '_blank'] { }",
            "[ target=' _blank'] { }",
            "[ target='_blank' ] { }",
            "[ target='_blank '] { }",
            "[ target= '_blank' ] { }",
            "[ target=' _blank '] { }",
            "[target=\"_blank\"] { }",
            "[target= \"_blank\"] { }",
            "[target=\" _blank\"] { }",
            "[target=\"_blank\" ] { }",
            "[target=\"_blank \"] { }",
            "[target= \"_blank\" ] { }",
            "[target=\" _blank \"] { }",
            "[ target=\"_blank\"] { }",
            "[ target= \"_blank\"] { }",
            "[ target=\" _blank\"] { }",
            "[ target=\"_blank\" ] { }",
            "[ target=\"_blank \"] { }",
            "[ target= \"_blank\" ] { }",
            "[ target=\" _blank \"] { }",
            "[title~=flower] { }",
            "[title~= flower] { }",
            "[title|=flower] { }",
            "[title|= flower] { }",
            "[title^=flower] { }",
            "[title^= flower] { }",
            "[title$=flower] { }",
            "[title$= flower] { }",
            "a[href*=w3schools] { }",
            "a[href*= w3schools] { }",
            "img[alt~=person][src*=lorem] { }",
            "img[alt~= person][src*=lorem] { }",
            "img[alt~=person][src*= lorem] { }",
            "img[alt~= person][src*= lorem] { }",
            "[target=_blank]:hover { }",
            "[target= _blank]:hover { }",
            "[target=_blank]::before { }",
            "[target= _blank]::before { }",
            "option[data-hidden=true] { }",
            "option[data-hidden= true] { }",
            "option[dataHidden] { }",
            "@media screen and (max-width: 480px) { img[align=right] {} }",
            "@media screen and (max-width: 480px) { img[align= right] {} }",
            "[target=_blank] .foo { }",
            "[target= _blank] .foo { }",
            "li[aria-hidden=false]:nth-child(1) { }",
            "li[aria-hidden=false]:nth-child( 1) { }",
            "li[aria-hidden=false]:nth-child(1 ) { }",
            "li[aria-hidden=false]:nth-child( 1 ) { }",
            "li[aria-hidden= false]:nth-child(1) { }",
            "li[aria-hidden= false]:nth-child( 1) { }",
            "li[aria-hidden= false]:nth-child(1 ) { }",
            "li[aria-hidden= false]:nth-child( 1 ) { }",
            "ul li[aria-hidden=false] + li[aria-hidden=false] a { }",
            "ul li[aria-hidden= false] + li[aria-hidden=false] a { }",
            "ul li[aria-hidden=false] + li[aria-hidden= false] a { }",
            "ul li[aria-hidden= false] + li[aria-hidden= false] a { }",
            "[target] { content: \" \" }",
            "[target ] { content: \" \" }",
            "[ target] { content: \" \" }",
            "[ target ] { content: \" \" }",
        ];
        let fail = [
            reject_start(
                "[a\\\t =b] {}",
                Some("[a\\\t=b] {}"),
                rejected_before("="),
                (1, 6),
            ),
            reject_start("[a\\\n=b] {}", None, rejected_before("="), (2, 1)),
            reject_start(
                "a:not( [a =b] ) {}",
                Some("a:not( [a=b] ) {}"),
                rejected_before("="),
                (1, 11),
            ),
            reject_starts(
                "a:is(\n\t[a =b], [c =d]\n) {}",
                Some("a:is(\n\t[a=b], [c=d]\n) {}"),
                vec![
                    (rejected_before("="), (2, 5)),
                    (rejected_before("="), (2, 13)),
                ],
            ),
            reject_start(
                "[target =_blank] { }",
                Some("[target=_blank] { }"),
                rejected_before("="),
                (1, 9),
            ),
            reject_start(
                "[target = _blank] { }",
                Some("[target= _blank] { }"),
                rejected_before("="),
                (1, 9),
            ),
            reject_start(
                "[target =_blank ] { }",
                Some("[target=_blank ] { }"),
                rejected_before("="),
                (1, 9),
            ),
            reject_start(
                "[target = _blank ] { }",
                Some("[target= _blank ] { }"),
                rejected_before("="),
                (1, 9),
            ),
            reject_start(
                "[ target =_blank] { }",
                Some("[ target=_blank] { }"),
                rejected_before("="),
                (1, 10),
            ),
            reject_start(
                "[ target = _blank] { }",
                Some("[ target= _blank] { }"),
                rejected_before("="),
                (1, 10),
            ),
            reject_start(
                "[ target =_blank ] { }",
                Some("[ target=_blank ] { }"),
                rejected_before("="),
                (1, 10),
            ),
            reject_start(
                "[ target = _blank ] { }",
                Some("[ target= _blank ] { }"),
                rejected_before("="),
                (1, 10),
            ),
            reject_start(
                "[target ='_blank'] { }",
                Some("[target='_blank'] { }"),
                rejected_before("="),
                (1, 9),
            ),
            reject_start(
                "[target = '_blank'] { }",
                Some("[target= '_blank'] { }"),
                rejected_before("="),
                (1, 9),
            ),
            reject_start(
                "[target =' _blank'] { }",
                Some("[target=' _blank'] { }"),
                rejected_before("="),
                (1, 9),
            ),
            reject_start(
                "[target ='_blank' ] { }",
                Some("[target='_blank' ] { }"),
                rejected_before("="),
                (1, 9),
            ),
            reject_start(
                "[target ='_blank '] { }",
                Some("[target='_blank '] { }"),
                rejected_before("="),
                (1, 9),
            ),
            reject_start(
                "[target = '_blank' ] { }",
                Some("[target= '_blank' ] { }"),
                rejected_before("="),
                (1, 9),
            ),
            reject_start(
                "[target =' _blank '] { }",
                Some("[target=' _blank '] { }"),
                rejected_before("="),
                (1, 9),
            ),
            reject_start(
                "[ target ='_blank'] { }",
                Some("[ target='_blank'] { }"),
                rejected_before("="),
                (1, 10),
            ),
            reject_start(
                "[ target = '_blank'] { }",
                Some("[ target= '_blank'] { }"),
                rejected_before("="),
                (1, 10),
            ),
            reject_start(
                "[ target =' _blank'] { }",
                Some("[ target=' _blank'] { }"),
                rejected_before("="),
                (1, 10),
            ),
            reject_start(
                "[ target ='_blank' ] { }",
                Some("[ target='_blank' ] { }"),
                rejected_before("="),
                (1, 10),
            ),
            reject_start(
                "[ target ='_blank '] { }",
                Some("[ target='_blank '] { }"),
                rejected_before("="),
                (1, 10),
            ),
            reject_start(
                "[ target = '_blank' ] { }",
                Some("[ target= '_blank' ] { }"),
                rejected_before("="),
                (1, 10),
            ),
            reject_start(
                "[ target =' _blank '] { }",
                Some("[ target=' _blank '] { }"),
                rejected_before("="),
                (1, 10),
            ),
            reject_start(
                "[target =\"_blank\"] { }",
                Some("[target=\"_blank\"] { }"),
                rejected_before("="),
                (1, 9),
            ),
            reject_start(
                "[target = \"_blank\"] { }",
                Some("[target= \"_blank\"] { }"),
                rejected_before("="),
                (1, 9),
            ),
            reject_start(
                "[target =\" _blank\"] { }",
                Some("[target=\" _blank\"] { }"),
                rejected_before("="),
                (1, 9),
            ),
            reject_start(
                "[target =\"_blank\" ] { }",
                Some("[target=\"_blank\" ] { }"),
                rejected_before("="),
                (1, 9),
            ),
            reject_start(
                "[target =\"_blank \"] { }",
                Some("[target=\"_blank \"] { }"),
                rejected_before("="),
                (1, 9),
            ),
            reject_start(
                "[target = \"_blank\" ] { }",
                Some("[target= \"_blank\" ] { }"),
                rejected_before("="),
                (1, 9),
            ),
            reject_start(
                "[target =\" _blank \"] { }",
                Some("[target=\" _blank \"] { }"),
                rejected_before("="),
                (1, 9),
            ),
            reject_start(
                "[ target =\"_blank\"] { }",
                Some("[ target=\"_blank\"] { }"),
                rejected_before("="),
                (1, 10),
            ),
            reject_start(
                "[ target = \"_blank\"] { }",
                Some("[ target= \"_blank\"] { }"),
                rejected_before("="),
                (1, 10),
            ),
            reject_start(
                "[ target =\" _blank\"] { }",
                Some("[ target=\" _blank\"] { }"),
                rejected_before("="),
                (1, 10),
            ),
            reject_start(
                "[ target =\"_blank\" ] { }",
                Some("[ target=\"_blank\" ] { }"),
                rejected_before("="),
                (1, 10),
            ),
            reject_start(
                "[ target =\"_blank \"] { }",
                Some("[ target=\"_blank \"] { }"),
                rejected_before("="),
                (1, 10),
            ),
            reject_start(
                "[ target = \"_blank\" ] { }",
                Some("[ target= \"_blank\" ] { }"),
                rejected_before("="),
                (1, 10),
            ),
            reject_start(
                "[ target =\" _blank \"] { }",
                Some("[ target=\" _blank \"] { }"),
                rejected_before("="),
                (1, 10),
            ),
            reject_start(
                "[title ~=flower] { }",
                Some("[title~=flower] { }"),
                rejected_before("~="),
                (1, 8),
            ),
            reject_start(
                "[title ~= flower] { }",
                Some("[title~= flower] { }"),
                rejected_before("~="),
                (1, 8),
            ),
            reject_start(
                "[title |=flower] { }",
                Some("[title|=flower] { }"),
                rejected_before("|="),
                (1, 8),
            ),
            reject_start(
                "[title |= flower] { }",
                Some("[title|= flower] { }"),
                rejected_before("|="),
                (1, 8),
            ),
            reject_start(
                "[title ^=flower] { }",
                Some("[title^=flower] { }"),
                rejected_before("^="),
                (1, 8),
            ),
            reject_start(
                "[title ^= flower] { }",
                Some("[title^= flower] { }"),
                rejected_before("^="),
                (1, 8),
            ),
            reject_start(
                "[title $=flower] { }",
                Some("[title$=flower] { }"),
                rejected_before("$="),
                (1, 8),
            ),
            reject_start(
                "[title $= flower] { }",
                Some("[title$= flower] { }"),
                rejected_before("$="),
                (1, 8),
            ),
            reject_start(
                "a[href *=w3schools] { }",
                Some("a[href*=w3schools] { }"),
                rejected_before("*="),
                (1, 8),
            ),
            reject_start(
                "a[href *= w3schools] { }",
                Some("a[href*= w3schools] { }"),
                rejected_before("*="),
                (1, 8),
            ),
            reject_start(
                "img[alt ~=person][src*=lorem] { }",
                Some("img[alt~=person][src*=lorem] { }"),
                rejected_before("~="),
                (1, 9),
            ),
            reject_start(
                "img[alt ~= person][src*=lorem] { }",
                Some("img[alt~= person][src*=lorem] { }"),
                rejected_before("~="),
                (1, 9),
            ),
            reject_start(
                "img[alt~=person][src *= lorem] { }",
                Some("img[alt~=person][src*= lorem] { }"),
                rejected_before("*="),
                (1, 22),
            ),
            reject_start(
                "img[alt~= person][src *= lorem] { }",
                Some("img[alt~= person][src*= lorem] { }"),
                rejected_before("*="),
                (1, 23),
            ),
            reject_start(
                "[target =_blank]:hover { }",
                Some("[target=_blank]:hover { }"),
                rejected_before("="),
                (1, 9),
            ),
            reject_start(
                "[target = _blank]:hover { }",
                Some("[target= _blank]:hover { }"),
                rejected_before("="),
                (1, 9),
            ),
            reject_start(
                "[target =_blank]::before { }",
                Some("[target=_blank]::before { }"),
                rejected_before("="),
                (1, 9),
            ),
            reject_start(
                "[target = _blank]::before { }",
                Some("[target= _blank]::before { }"),
                rejected_before("="),
                (1, 9),
            ),
            reject_start(
                "option[data-hidden =true] { }",
                Some("option[data-hidden=true] { }"),
                rejected_before("="),
                (1, 20),
            ),
            reject_start(
                "option[data-hidden = true] { }",
                Some("option[data-hidden= true] { }"),
                rejected_before("="),
                (1, 20),
            ),
            reject_start(
                "@media screen and (max-width: 480px) { img[align =right] {} }",
                Some("@media screen and (max-width: 480px) { img[align=right] {} }"),
                rejected_before("="),
                (1, 50),
            ),
            reject_start(
                "@media screen and (max-width: 480px) { img[align = right] {} }",
                Some("@media screen and (max-width: 480px) { img[align= right] {} }"),
                rejected_before("="),
                (1, 50),
            ),
            reject_start(
                "[target =_blank] .foo { }",
                Some("[target=_blank] .foo { }"),
                rejected_before("="),
                (1, 9),
            ),
            reject_start(
                "[target = _blank] .foo { }",
                Some("[target= _blank] .foo { }"),
                rejected_before("="),
                (1, 9),
            ),
            reject_start(
                "li[aria-hidden =false]:nth-child(1) { }",
                Some("li[aria-hidden=false]:nth-child(1) { }"),
                rejected_before("="),
                (1, 16),
            ),
            reject_start(
                "li[aria-hidden =false]:nth-child( 1) { }",
                Some("li[aria-hidden=false]:nth-child( 1) { }"),
                rejected_before("="),
                (1, 16),
            ),
            reject_start(
                "li[aria-hidden =false]:nth-child(1 ) { }",
                Some("li[aria-hidden=false]:nth-child(1 ) { }"),
                rejected_before("="),
                (1, 16),
            ),
            reject_start(
                "li[aria-hidden =false]:nth-child( 1 ) { }",
                Some("li[aria-hidden=false]:nth-child( 1 ) { }"),
                rejected_before("="),
                (1, 16),
            ),
            reject_start(
                "li[aria-hidden = false]:nth-child(1) { }",
                Some("li[aria-hidden= false]:nth-child(1) { }"),
                rejected_before("="),
                (1, 16),
            ),
            reject_start(
                "li[aria-hidden = false]:nth-child( 1) { }",
                Some("li[aria-hidden= false]:nth-child( 1) { }"),
                rejected_before("="),
                (1, 16),
            ),
            reject_start(
                "li[aria-hidden = false]:nth-child(1 ) { }",
                Some("li[aria-hidden= false]:nth-child(1 ) { }"),
                rejected_before("="),
                (1, 16),
            ),
            reject_start(
                "li[aria-hidden = false]:nth-child( 1 ) { }",
                Some("li[aria-hidden= false]:nth-child( 1 ) { }"),
                rejected_before("="),
                (1, 16),
            ),
            reject_start(
                "ul li[aria-hidden =false] + li[aria-hidden=false] a { }",
                Some("ul li[aria-hidden=false] + li[aria-hidden=false] a { }"),
                rejected_before("="),
                (1, 19),
            ),
            reject_start(
                "ul li[aria-hidden=false] + li[aria-hidden =false] a { }",
                Some("ul li[aria-hidden=false] + li[aria-hidden=false] a { }"),
                rejected_before("="),
                (1, 43),
            ),
            reject_start(
                "ul li[aria-hidden = false] + li[aria-hidden=false] a { }",
                Some("ul li[aria-hidden= false] + li[aria-hidden=false] a { }"),
                rejected_before("="),
                (1, 19),
            ),
            reject_start(
                "ul li[aria-hidden= false] + li[aria-hidden =false] a { }",
                Some("ul li[aria-hidden= false] + li[aria-hidden=false] a { }"),
                rejected_before("="),
                (1, 44),
            ),
            reject_start(
                "ul li[aria-hidden =false] + li[aria-hidden= false] a { }",
                Some("ul li[aria-hidden=false] + li[aria-hidden= false] a { }"),
                rejected_before("="),
                (1, 19),
            ),
            reject_start(
                "ul li[aria-hidden=false] + li[aria-hidden = false] a { }",
                Some("ul li[aria-hidden=false] + li[aria-hidden= false] a { }"),
                rejected_before("="),
                (1, 43),
            ),
            reject_start(
                "ul li[aria-hidden = false] + li[aria-hidden= false] a { }",
                Some("ul li[aria-hidden= false] + li[aria-hidden= false] a { }"),
                rejected_before("="),
                (1, 19),
            ),
            reject_start(
                "ul li[aria-hidden= false] + li[aria-hidden = false] a { }",
                Some("ul li[aria-hidden= false] + li[aria-hidden= false] a { }"),
                rejected_before("="),
                (1, 44),
            ),
            reject_starts(
                "ul li[aria-hidden = false] + li[aria-hidden = false] a { }",
                Some("ul li[aria-hidden= false] + li[aria-hidden= false] a { }"),
                vec![
                    (rejected_before("="), (1, 19)),
                    (rejected_before("="), (1, 45)),
                ],
            ),
            reject_start(
                "[target/**/ =\"_blank\"] { }",
                Some("[target/**/=\"_blank\"] { }"),
                rejected_before("="),
                (1, 13),
            ),
            reject_start(
                "[target /**/ =\"_blank\"] { }",
                Some("[target /**/=\"_blank\"] { }"),
                rejected_before("="),
                (1, 14),
            ),
        ];
        Tester::new(NAME, json!(["never"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_scss_never() {
        let pass = [];
        let fail = [reject_start(
            ".a // c\n[t ='y'] {}",
            Some(".a // c\n[t='y'] {}"),
            rejected_before("="),
            (2, 4),
        )];
        Tester::new(SCSS_NAME, json!(["never"]), pass, fail)
            .with_custom_syntax("postcss-scss")
            .with_fix(true)
            .test();
    }
}
