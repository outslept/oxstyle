//! Requires or disallows whitespace after operators within attribute selectors
//! (`@stylistic/selector-attribute-operator-space-after`).
//!
//! Ported from stylelint-stylistic. Checks the character after `=`, `~=`, `|=`, `^=`,
//! `$=` or `*=` in standard selectors; fixes replace the following CSS whitespace run with
//! one space or nothing. Runs are read from a masked copy so escaped whitespace is not
//! mistaken for a run, and fixes are withheld when they would change an escaped character.

use serde_json::Value;

use super::common::{
    Expectation, Whitespace, report_charset_warning, span, tree, whitespace_after_violates,
};
use super::selector_attribute_brackets_space_inside::{
    css_escape_end, edit_keeps_escaped_character, has_reordered_escaped_tab,
    is_line_comment_syntax, is_standard_rule_selector, run_behind_len, scan_attribute_ranges,
    selector_search_copy, skip_block_comment, skip_line_comment, skip_string_end,
};
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Require a single space or disallow whitespace after an attribute operator.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/selector-attribute-operator-space-after/README.md>
    ///
    /// ### What it does
    ///
    /// With `"always"`, requires a literal space after the operator of an attribute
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
    /// [target ='_blank'] {}
    /// ```
    ///
    /// Examples of **correct** code for `"always"`:
    ///
    /// ```css
    /// [target= _blank] {}
    /// [ target = '_blank' ] {}
    /// ```
    ///
    /// Examples of **incorrect** code for `"never"`:
    ///
    /// ```css
    /// [target= _blank] {}
    /// ```
    ///
    /// Examples of **correct** code for `"never"`:
    ///
    /// ```css
    /// [target=_blank] {}
    /// ```
    "@stylistic/selector-attribute-operator-space-after", style, fix = fix;
    #[derive(Debug, Clone, Copy)]
    pub struct StylisticSelectorAttributeOperatorSpaceAfter {
        /// `true` for `"always"`, `false` for `"never"`.
        always: bool,
    }
}

impl CssRule for StylisticSelectorAttributeOperatorSpaceAfter {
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
                let Some((operator_start, operator_end, operator)) =
                    find_attribute_operator(attribute, syntax)
                else {
                    continue;
                };
                // The run copy masks strings and escapes; only the run after the operator is
                // replaced, so the fix matches `runBehind(runString, index)`.
                let (_search_string, run_string) = selector_search_copy(attribute);
                let index = operator_end - 1;
                if index < operator_start {
                    continue;
                }
                let violation = whitespace_after_violates(
                    Whitespace::Space,
                    expectation,
                    &run_string,
                    index,
                    None,
                    false,
                );
                if !violation {
                    continue;
                }
                let rel_start = index + 1;
                let rel_end = (rel_start + run_behind_len(&run_string, index)).min(attribute.len());
                let abs_start = base + range.start + rel_start;
                let abs_end = base + range.start + rel_end;
                // Refuse a fix behind an odd backslash run when it would change the escaped
                // character.
                let keeps_escape = edit_keeps_escaped_character(
                    selector,
                    range.start + rel_start,
                    range.start + rel_end,
                    written,
                );
                let message = if self.always {
                    format!("Expected single space after \"{operator}\"")
                } else {
                    format!("Unexpected whitespace after \"{operator}\"")
                };
                // After-operator warnings point at the operator's final character.
                let report_index = base + range.start + index;
                let fix = keeps_escape.then(|| Fix::single(span(abs_start, abs_end), written));
                ctx.report_with_fix(Self::NAME, span(report_index, report_index), message, fix);
            }
        }
    }
}

/// Finds the attribute operator and its byte range within `attribute`.
///
/// Skips strings, comments and escapes so an `=` in a value or comment is not read as the
/// operator. Namespace separators (`ns|attr`) are ignored because they lack `=`.
pub(super) fn find_attribute_operator(
    attribute: &str,
    syntax: oxc_css_parser::Syntax,
) -> Option<(usize, usize, &'static str)> {
    let bytes = attribute.as_bytes();
    let mut cursor = 1usize;
    let end = bytes.len().saturating_sub(1);
    while cursor < end {
        match bytes[cursor] {
            b'\\' => cursor = css_escape_end(attribute, cursor),
            b'/' if bytes.get(cursor + 1) == Some(&b'*') => {
                cursor = skip_block_comment(attribute, cursor);
            }
            b'/' if bytes.get(cursor + 1) == Some(&b'/') && is_line_comment_syntax(syntax) => {
                cursor = skip_line_comment(attribute, cursor);
            }
            b'"' | b'\'' => cursor = skip_string_end(attribute, cursor),
            b'=' => return Some((cursor, cursor + 1, "=")),
            b'~' if bytes.get(cursor + 1) == Some(&b'=') => {
                return Some((cursor, cursor + 2, "~="));
            }
            b'|' if bytes.get(cursor + 1) == Some(&b'=') => {
                return Some((cursor, cursor + 2, "|="));
            }
            b'^' if bytes.get(cursor + 1) == Some(&b'=') => {
                return Some((cursor, cursor + 2, "^="));
            }
            b'$' if bytes.get(cursor + 1) == Some(&b'=') => {
                return Some((cursor, cursor + 2, "$="));
            }
            b'*' if bytes.get(cursor + 1) == Some(&b'=') => {
                return Some((cursor, cursor + 2, "*="));
            }
            _ => cursor += 1,
        }
    }
    None
}

crate::impl_rule_runner!(StylisticSelectorAttributeOperatorSpaceAfter, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::tester::{ExpectedWarning, FailCase, Tester, reject_start};

    const NAME: &str = "@stylistic/selector-attribute-operator-space-after";
    const SCSS_NAME: &str = "@stylistic/scss/selector-attribute-operator-space-after";

    fn expected_after(operator: &str) -> String {
        format!("Expected single space after \"{operator}\"")
    }

    fn rejected_after(operator: &str) -> String {
        format!("Unexpected whitespace after \"{operator}\"")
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
            ".foo {}",
            "[target] {}",
            "[ target] {}",
            "[target ] {}",
            "[ target ] {}",
            "[target= _blank] {}",
            "[target = _blank] {}",
            "[target= _blank ] {}",
            "[target = _blank ] {}",
            "[ target= _blank] {}",
            "[ target = _blank] {}",
            "[ target= _blank ] {}",
            "[ target = _blank ] {}",
            "[target= '_blank'] {}",
            "[target = '_blank'] {}",
            "[target= ' _blank'] {}",
            "[target= '_blank' ] {}",
            "[target= '_blank '] {}",
            "[target = '_blank' ] {}",
            "[target= ' _blank '] {}",
            "[ target= '_blank'] {}",
            "[ target = '_blank'] {}",
            "[ target= ' _blank'] {}",
            "[ target= '_blank' ] {}",
            "[ target= '_blank '] {}",
            "[ target = '_blank' ] {}",
            "[ target= ' _blank '] {}",
            "[target= \"_blank\"] {}",
            "[target = \"_blank\"] {}",
            "[target= \" _blank\"] {}",
            "[target= \"_blank\" ] {}",
            "[target= \"_blank \"] {}",
            "[target = \"_blank\" ] {}",
            "[target= \" _blank \"] {}",
            "[ target= \"_blank\"] {}",
            "[ target = \"_blank\"] {}",
            "[ target= \" _blank\"] {}",
            "[ target= \"_blank\" ] {}",
            "[ target= \"_blank \"] {}",
            "[ target = \"_blank\" ] {}",
            "[ target= \" _blank \"] {}",
            "[title~= flower] { }",
            "[title ~= flower] { }",
            "[title|= flower] { }",
            "[title |= flower] { }",
            "[title^= flower] { }",
            "[title ^= flower] { }",
            "[title$= flower] { }",
            "[title $= flower] { }",
            "a[href*= w3schools] { }",
            "a[href *= w3schools] { }",
            "img[alt~= person][src*= lorem] { }",
            "img[alt ~= person][src*= lorem] { }",
            "img[alt~= person][src *= lorem] { }",
            "img[alt ~= person][src *= lorem] { }",
            "[target= _blank]:hover { }",
            "[target = _blank]:hover { }",
            "[target= _blank]::before { }",
            "[target = _blank]::before { }",
            "option[data-hidden= true] { }",
            "option[data-hidden = true] { }",
            "option[dataHidden] { }",
            "@media screen and (max-width: 480px) { img[align= right] {} }",
            "@media screen and (max-width: 480px) { img[align = right] {} }",
            "[target= _blank] .foo { }",
            "[target = _blank] .foo { }",
            "li[aria-hidden= false]:nth-child(1) { }",
            "li[aria-hidden= false]:nth-child( 1) { }",
            "li[aria-hidden= false]:nth-child(1 ) { }",
            "li[aria-hidden= false]:nth-child( 1 ) { }",
            "li[aria-hidden = false]:nth-child(1) { }",
            "li[aria-hidden = false]:nth-child( 1) { }",
            "li[aria-hidden = false]:nth-child(1 ) { }",
            "li[aria-hidden = false]:nth-child( 1 ) { }",
            "ul li[aria-hidden= false] + li[aria-hidden= false] a { }",
            "ul li[aria-hidden = false] + li[aria-hidden= false] a { }",
            "ul li[aria-hidden= false] + li[aria-hidden = false] a { }",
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
                "[a=\\\tb] {}",
                Some("[a= \\\tb] {}"),
                expected_after("="),
                (1, 3),
            ),
            reject_start(
                "a:not( [a=b] ) {}",
                Some("a:not( [a= b] ) {}"),
                expected_after("="),
                (1, 10),
            ),
            reject_start(
                "[target=_blank] { }",
                Some("[target= _blank] { }"),
                expected_after("="),
                (1, 8),
            ),
            reject_start(
                "[target =_blank] { }",
                Some("[target = _blank] { }"),
                expected_after("="),
                (1, 9),
            ),
            reject_start(
                "[target=_blank ] { }",
                Some("[target= _blank ] { }"),
                expected_after("="),
                (1, 8),
            ),
            reject_start(
                "[target =_blank ] { }",
                Some("[target = _blank ] { }"),
                expected_after("="),
                (1, 9),
            ),
            reject_start(
                "[ target=_blank] { }",
                Some("[ target= _blank] { }"),
                expected_after("="),
                (1, 9),
            ),
            reject_start(
                "[ target =_blank] { }",
                Some("[ target = _blank] { }"),
                expected_after("="),
                (1, 10),
            ),
            reject_start(
                "[ target=_blank ] { }",
                Some("[ target= _blank ] { }"),
                expected_after("="),
                (1, 9),
            ),
            reject_start(
                "[ target =_blank ] { }",
                Some("[ target = _blank ] { }"),
                expected_after("="),
                (1, 10),
            ),
            reject_start(
                "[target='_blank'] { }",
                Some("[target= '_blank'] { }"),
                expected_after("="),
                (1, 8),
            ),
            reject_start(
                "[target ='_blank'] { }",
                Some("[target = '_blank'] { }"),
                expected_after("="),
                (1, 9),
            ),
            reject_start(
                "[target=' _blank'] { }",
                Some("[target= ' _blank'] { }"),
                expected_after("="),
                (1, 8),
            ),
            reject_start(
                "[target='_blank' ] { }",
                Some("[target= '_blank' ] { }"),
                expected_after("="),
                (1, 8),
            ),
            reject_start(
                "[target='_blank '] { }",
                Some("[target= '_blank '] { }"),
                expected_after("="),
                (1, 8),
            ),
            reject_start(
                "[target ='_blank' ] { }",
                Some("[target = '_blank' ] { }"),
                expected_after("="),
                (1, 9),
            ),
            reject_start(
                "[target=' _blank '] { }",
                Some("[target= ' _blank '] { }"),
                expected_after("="),
                (1, 8),
            ),
            reject_start(
                "[ target='_blank'] { }",
                Some("[ target= '_blank'] { }"),
                expected_after("="),
                (1, 9),
            ),
            reject_start(
                "[ target ='_blank'] { }",
                Some("[ target = '_blank'] { }"),
                expected_after("="),
                (1, 10),
            ),
            reject_start(
                "[ target=' _blank'] { }",
                Some("[ target= ' _blank'] { }"),
                expected_after("="),
                (1, 9),
            ),
            reject_start(
                "[ target='_blank' ] { }",
                Some("[ target= '_blank' ] { }"),
                expected_after("="),
                (1, 9),
            ),
            reject_start(
                "[ target='_blank '] { }",
                Some("[ target= '_blank '] { }"),
                expected_after("="),
                (1, 9),
            ),
            reject_start(
                "[ target ='_blank' ] { }",
                Some("[ target = '_blank' ] { }"),
                expected_after("="),
                (1, 10),
            ),
            reject_start(
                "[ target=' _blank '] { }",
                Some("[ target= ' _blank '] { }"),
                expected_after("="),
                (1, 9),
            ),
            reject_start(
                "[target=\"_blank\"] { }",
                Some("[target= \"_blank\"] { }"),
                expected_after("="),
                (1, 8),
            ),
            reject_start(
                "[target =\"_blank\"] { }",
                Some("[target = \"_blank\"] { }"),
                expected_after("="),
                (1, 9),
            ),
            reject_start(
                "[target=\" _blank\"] { }",
                Some("[target= \" _blank\"] { }"),
                expected_after("="),
                (1, 8),
            ),
            reject_start(
                "[target=\"_blank\" ] { }",
                Some("[target= \"_blank\" ] { }"),
                expected_after("="),
                (1, 8),
            ),
            reject_start(
                "[target=\"_blank \"] { }",
                Some("[target= \"_blank \"] { }"),
                expected_after("="),
                (1, 8),
            ),
            reject_start(
                "[target =\"_blank\" ] { }",
                Some("[target = \"_blank\" ] { }"),
                expected_after("="),
                (1, 9),
            ),
            reject_start(
                "[target=\" _blank \"] { }",
                Some("[target= \" _blank \"] { }"),
                expected_after("="),
                (1, 8),
            ),
            reject_start(
                "[ target=\"_blank\"] { }",
                Some("[ target= \"_blank\"] { }"),
                expected_after("="),
                (1, 9),
            ),
            reject_start(
                "[ target =\"_blank\"] { }",
                Some("[ target = \"_blank\"] { }"),
                expected_after("="),
                (1, 10),
            ),
            reject_start(
                "[ target=\" _blank\"] { }",
                Some("[ target= \" _blank\"] { }"),
                expected_after("="),
                (1, 9),
            ),
            reject_start(
                "[ target=\"_blank\" ] { }",
                Some("[ target= \"_blank\" ] { }"),
                expected_after("="),
                (1, 9),
            ),
            reject_start(
                "[ target=\"_blank \"] { }",
                Some("[ target= \"_blank \"] { }"),
                expected_after("="),
                (1, 9),
            ),
            reject_start(
                "[ target =\"_blank\" ] { }",
                Some("[ target = \"_blank\" ] { }"),
                expected_after("="),
                (1, 10),
            ),
            reject_start(
                "[ target=\" _blank \"] { }",
                Some("[ target= \" _blank \"] { }"),
                expected_after("="),
                (1, 9),
            ),
            reject_start(
                "[title~=flower] { }",
                Some("[title~= flower] { }"),
                expected_after("~="),
                (1, 8),
            ),
            reject_start(
                "[title ~=flower] { }",
                Some("[title ~= flower] { }"),
                expected_after("~="),
                (1, 9),
            ),
            reject_start(
                "[title|=flower] { }",
                Some("[title|= flower] { }"),
                expected_after("|="),
                (1, 8),
            ),
            reject_start(
                "[title |=flower] { }",
                Some("[title |= flower] { }"),
                expected_after("|="),
                (1, 9),
            ),
            reject_start(
                "[title^=flower] { }",
                Some("[title^= flower] { }"),
                expected_after("^="),
                (1, 8),
            ),
            reject_start(
                "[title ^=flower] { }",
                Some("[title ^= flower] { }"),
                expected_after("^="),
                (1, 9),
            ),
            reject_start(
                "[title$=flower] { }",
                Some("[title$= flower] { }"),
                expected_after("$="),
                (1, 8),
            ),
            reject_start(
                "[title $=flower] { }",
                Some("[title $= flower] { }"),
                expected_after("$="),
                (1, 9),
            ),
            reject_start(
                "a[href*=w3schools] { }",
                Some("a[href*= w3schools] { }"),
                expected_after("*="),
                (1, 8),
            ),
            reject_start(
                "a[href *=w3schools] { }",
                Some("a[href *= w3schools] { }"),
                expected_after("*="),
                (1, 9),
            ),
            reject_start(
                "img[alt~=person][src*= lorem] { }",
                Some("img[alt~= person][src*= lorem] { }"),
                expected_after("~="),
                (1, 9),
            ),
            reject_start(
                "img[alt ~=person][src*= lorem] { }",
                Some("img[alt ~= person][src*= lorem] { }"),
                expected_after("~="),
                (1, 10),
            ),
            reject_start(
                "img[alt~= person][src *=lorem] { }",
                Some("img[alt~= person][src *= lorem] { }"),
                expected_after("*="),
                (1, 24),
            ),
            reject_start(
                "img[alt ~= person][src *=lorem] { }",
                Some("img[alt ~= person][src *= lorem] { }"),
                expected_after("*="),
                (1, 25),
            ),
            reject_start(
                "[target=_blank]:hover { }",
                Some("[target= _blank]:hover { }"),
                expected_after("="),
                (1, 8),
            ),
            reject_start(
                "[target =_blank]:hover { }",
                Some("[target = _blank]:hover { }"),
                expected_after("="),
                (1, 9),
            ),
            reject_start(
                "[target=_blank]::before { }",
                Some("[target= _blank]::before { }"),
                expected_after("="),
                (1, 8),
            ),
            reject_start(
                "[target =_blank]::before { }",
                Some("[target = _blank]::before { }"),
                expected_after("="),
                (1, 9),
            ),
            reject_start(
                "option[data-hidden=true] { }",
                Some("option[data-hidden= true] { }"),
                expected_after("="),
                (1, 19),
            ),
            reject_start(
                "option[data-hidden =true] { }",
                Some("option[data-hidden = true] { }"),
                expected_after("="),
                (1, 20),
            ),
            reject_start(
                "@media screen and (max-width: 480px) { img[align=right] {} }",
                Some("@media screen and (max-width: 480px) { img[align= right] {} }"),
                expected_after("="),
                (1, 49),
            ),
            reject_start(
                "@media screen and (max-width: 480px) { img[align =right] {} }",
                Some("@media screen and (max-width: 480px) { img[align = right] {} }"),
                expected_after("="),
                (1, 50),
            ),
            reject_start(
                "[target=_blank] .foo { }",
                Some("[target= _blank] .foo { }"),
                expected_after("="),
                (1, 8),
            ),
            reject_start(
                "[target =_blank] .foo { }",
                Some("[target = _blank] .foo { }"),
                expected_after("="),
                (1, 9),
            ),
            reject_start(
                "li[aria-hidden=false]:nth-child(1) { }",
                Some("li[aria-hidden= false]:nth-child(1) { }"),
                expected_after("="),
                (1, 15),
            ),
            reject_start(
                "li[aria-hidden=false]:nth-child( 1) { }",
                Some("li[aria-hidden= false]:nth-child( 1) { }"),
                expected_after("="),
                (1, 15),
            ),
            reject_start(
                "li[aria-hidden=false]:nth-child(1 ) { }",
                Some("li[aria-hidden= false]:nth-child(1 ) { }"),
                expected_after("="),
                (1, 15),
            ),
            reject_start(
                "li[aria-hidden=false]:nth-child( 1 ) { }",
                Some("li[aria-hidden= false]:nth-child( 1 ) { }"),
                expected_after("="),
                (1, 15),
            ),
            reject_start(
                "li[aria-hidden =false]:nth-child(1) { }",
                Some("li[aria-hidden = false]:nth-child(1) { }"),
                expected_after("="),
                (1, 16),
            ),
            reject_start(
                "li[aria-hidden =false]:nth-child( 1) { }",
                Some("li[aria-hidden = false]:nth-child( 1) { }"),
                expected_after("="),
                (1, 16),
            ),
            reject_start(
                "li[aria-hidden =false]:nth-child(1 ) { }",
                Some("li[aria-hidden = false]:nth-child(1 ) { }"),
                expected_after("="),
                (1, 16),
            ),
            reject_start(
                "li[aria-hidden =false]:nth-child( 1 ) { }",
                Some("li[aria-hidden = false]:nth-child( 1 ) { }"),
                expected_after("="),
                (1, 16),
            ),
            reject_start(
                "ul li[aria-hidden=false] + li[aria-hidden= false] a { }",
                Some("ul li[aria-hidden= false] + li[aria-hidden= false] a { }"),
                expected_after("="),
                (1, 18),
            ),
            reject_start(
                "ul li[aria-hidden= false] + li[aria-hidden=false] a { }",
                Some("ul li[aria-hidden= false] + li[aria-hidden= false] a { }"),
                expected_after("="),
                (1, 43),
            ),
            reject_start(
                "ul li[aria-hidden =false] + li[aria-hidden= false] a { }",
                Some("ul li[aria-hidden = false] + li[aria-hidden= false] a { }"),
                expected_after("="),
                (1, 19),
            ),
            reject_start(
                "ul li[aria-hidden = false] + li[aria-hidden=false] a { }",
                Some("ul li[aria-hidden = false] + li[aria-hidden= false] a { }"),
                expected_after("="),
                (1, 44),
            ),
            reject_start(
                "ul li[aria-hidden=false] + li[aria-hidden = false] a { }",
                Some("ul li[aria-hidden= false] + li[aria-hidden = false] a { }"),
                expected_after("="),
                (1, 18),
            ),
            reject_start(
                "ul li[aria-hidden= false] + li[aria-hidden =false] a { }",
                Some("ul li[aria-hidden= false] + li[aria-hidden = false] a { }"),
                expected_after("="),
                (1, 44),
            ),
            reject_start(
                "ul li[aria-hidden =false] + li[aria-hidden = false] a { }",
                Some("ul li[aria-hidden = false] + li[aria-hidden = false] a { }"),
                expected_after("="),
                (1, 19),
            ),
            reject_start(
                "ul li[aria-hidden = false] + li[aria-hidden =false] a { }",
                Some("ul li[aria-hidden = false] + li[aria-hidden = false] a { }"),
                expected_after("="),
                (1, 45),
            ),
            reject_starts(
                "ul li[aria-hidden=false] + li[aria-hidden=false] a { }",
                Some("ul li[aria-hidden= false] + li[aria-hidden= false] a { }"),
                vec![
                    (expected_after("="), (1, 18)),
                    (expected_after("="), (1, 42)),
                ],
            ),
            reject_start(
                "[target=/**/\"_blank\"] { }",
                Some("[target= /**/\"_blank\"] { }"),
                expected_after("="),
                (1, 8),
            ),
            reject_start(
                "[target=/**/ \"_blank\"] { }",
                Some("[target= /**/ \"_blank\"] { }"),
                expected_after("="),
                (1, 8),
            ),
        ];
        Tester::new(NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_never() {
        let pass = [
            ".foo { }",
            "[target] { }",
            "[ target] { }",
            "[target ] { }",
            "[ target ] { }",
            "[target=_blank] { }",
            "[target =_blank] { }",
            "[target=_blank ] { }",
            "[target =_blank ] { }",
            "[ target=_blank] { }",
            "[ target =_blank] { }",
            "[ target=_blank ] { }",
            "[ target =_blank ] { }",
            "[target='_blank'] { }",
            "[target ='_blank'] { }",
            "[target=' _blank'] { }",
            "[target='_blank' ] { }",
            "[target='_blank '] { }",
            "[target ='_blank' ] { }",
            "[target=' _blank '] { }",
            "[ target='_blank'] { }",
            "[ target ='_blank'] { }",
            "[ target=' _blank'] { }",
            "[ target='_blank' ] { }",
            "[ target='_blank '] { }",
            "[ target ='_blank' ] { }",
            "[ target=' _blank '] { }",
            "[target=\"_blank\"] { }",
            "[target =\"_blank\"] { }",
            "[target=\" _blank\"] { }",
            "[target=\"_blank\" ] { }",
            "[target=\"_blank \"] { }",
            "[target =\"_blank\" ] { }",
            "[target=\" _blank \"] { }",
            "[ target=\"_blank\"] { }",
            "[ target =\"_blank\"] { }",
            "[ target=\" _blank\"] { }",
            "[ target=\"_blank\" ] { }",
            "[ target=\"_blank \"] { }",
            "[ target =\"_blank\" ] { }",
            "[ target=\" _blank \"] { }",
            "[title~=flower] { }",
            "[title ~=flower] { }",
            "[title|=flower] { }",
            "[title |=flower] { }",
            "[title^=flower] { }",
            "[title ^=flower] { }",
            "[title$=flower] { }",
            "[title $=flower] { }",
            "a[href*=w3schools] { }",
            "a[href *=w3schools] { }",
            "img[alt~=person][src*=lorem] { }",
            "img[alt ~=person][src*=lorem] { }",
            "img[alt~=person][src *=lorem] { }",
            "img[alt ~=person][src *=lorem] { }",
            "[target=_blank]:hover { }",
            "[target =_blank]:hover { }",
            "[target=_blank]::before { }",
            "[target =_blank]::before { }",
            "option[data-hidden=true] { }",
            "option[data-hidden =true] { }",
            "option[dataHidden] { }",
            "@media screen and (max-width: 480px) { img[align=right] {} }",
            "@media screen and (max-width: 480px) { img[align =right] {} }",
            "[target=_blank] .foo { }",
            "[target =_blank] .foo { }",
            "li[aria-hidden=false]:nth-child(1) { }",
            "li[aria-hidden=false]:nth-child( 1) { }",
            "li[aria-hidden=false]:nth-child(1 ) { }",
            "li[aria-hidden=false]:nth-child( 1 ) { }",
            "li[aria-hidden =false]:nth-child(1) { }",
            "li[aria-hidden =false]:nth-child( 1) { }",
            "li[aria-hidden =false]:nth-child(1 ) { }",
            "li[aria-hidden =false]:nth-child( 1 ) { }",
            "ul li[aria-hidden=false] + li[aria-hidden=false] a { }",
            "ul li[aria-hidden =false] + li[aria-hidden=false] a { }",
            "ul li[aria-hidden=false] + li[aria-hidden =false] a { }",
            "ul li[aria-hidden =false] + li[aria-hidden =false] a { }",
            "[target] { content: \" \" }",
            "[target ] { content: \" \" }",
            "[ target] { content: \" \" }",
            "[ target ] { content: \" \" }",
        ];
        let fail = [
            reject_start(
                "[a= \\\tb] {}",
                Some("[a=\\\tb] {}"),
                rejected_after("="),
                (1, 3),
            ),
            reject_start(
                "[target= _blank] { }",
                Some("[target=_blank] { }"),
                rejected_after("="),
                (1, 8),
            ),
            reject_start(
                "[target = _blank] { }",
                Some("[target =_blank] { }"),
                rejected_after("="),
                (1, 9),
            ),
            reject_start(
                "[target= _blank ] { }",
                Some("[target=_blank ] { }"),
                rejected_after("="),
                (1, 8),
            ),
            reject_start(
                "[target = _blank ] { }",
                Some("[target =_blank ] { }"),
                rejected_after("="),
                (1, 9),
            ),
            reject_start(
                "[ target= _blank] { }",
                Some("[ target=_blank] { }"),
                rejected_after("="),
                (1, 9),
            ),
            reject_start(
                "[ target = _blank] { }",
                Some("[ target =_blank] { }"),
                rejected_after("="),
                (1, 10),
            ),
            reject_start(
                "[ target= _blank ] { }",
                Some("[ target=_blank ] { }"),
                rejected_after("="),
                (1, 9),
            ),
            reject_start(
                "[ target = _blank ] { }",
                Some("[ target =_blank ] { }"),
                rejected_after("="),
                (1, 10),
            ),
            reject_start(
                "[target= '_blank'] { }",
                Some("[target='_blank'] { }"),
                rejected_after("="),
                (1, 8),
            ),
            reject_start(
                "[target = '_blank'] { }",
                Some("[target ='_blank'] { }"),
                rejected_after("="),
                (1, 9),
            ),
            reject_start(
                "[target= ' _blank'] { }",
                Some("[target=' _blank'] { }"),
                rejected_after("="),
                (1, 8),
            ),
            reject_start(
                "[target= '_blank' ] { }",
                Some("[target='_blank' ] { }"),
                rejected_after("="),
                (1, 8),
            ),
            reject_start(
                "[target= '_blank '] { }",
                Some("[target='_blank '] { }"),
                rejected_after("="),
                (1, 8),
            ),
            reject_start(
                "[target = '_blank' ] { }",
                Some("[target ='_blank' ] { }"),
                rejected_after("="),
                (1, 9),
            ),
            reject_start(
                "[target= ' _blank '] { }",
                Some("[target=' _blank '] { }"),
                rejected_after("="),
                (1, 8),
            ),
            reject_start(
                "[ target= '_blank'] { }",
                Some("[ target='_blank'] { }"),
                rejected_after("="),
                (1, 9),
            ),
            reject_start(
                "[ target = '_blank'] { }",
                Some("[ target ='_blank'] { }"),
                rejected_after("="),
                (1, 10),
            ),
            reject_start(
                "[ target= ' _blank'] { }",
                Some("[ target=' _blank'] { }"),
                rejected_after("="),
                (1, 9),
            ),
            reject_start(
                "[ target= '_blank' ] { }",
                Some("[ target='_blank' ] { }"),
                rejected_after("="),
                (1, 9),
            ),
            reject_start(
                "[ target= '_blank '] { }",
                Some("[ target='_blank '] { }"),
                rejected_after("="),
                (1, 9),
            ),
            reject_start(
                "[ target = '_blank' ] { }",
                Some("[ target ='_blank' ] { }"),
                rejected_after("="),
                (1, 10),
            ),
            reject_start(
                "[ target= ' _blank '] { }",
                Some("[ target=' _blank '] { }"),
                rejected_after("="),
                (1, 9),
            ),
            reject_start(
                "[target= \"_blank\"] { }",
                Some("[target=\"_blank\"] { }"),
                rejected_after("="),
                (1, 8),
            ),
            reject_start(
                "[target = \"_blank\"] { }",
                Some("[target =\"_blank\"] { }"),
                rejected_after("="),
                (1, 9),
            ),
            reject_start(
                "[target= \" _blank\"] { }",
                Some("[target=\" _blank\"] { }"),
                rejected_after("="),
                (1, 8),
            ),
            reject_start(
                "[target= \"_blank\" ] { }",
                Some("[target=\"_blank\" ] { }"),
                rejected_after("="),
                (1, 8),
            ),
            reject_start(
                "[target= \"_blank \"] { }",
                Some("[target=\"_blank \"] { }"),
                rejected_after("="),
                (1, 8),
            ),
            reject_start(
                "[target = \"_blank\" ] { }",
                Some("[target =\"_blank\" ] { }"),
                rejected_after("="),
                (1, 9),
            ),
            reject_start(
                "[target= \" _blank \"] { }",
                Some("[target=\" _blank \"] { }"),
                rejected_after("="),
                (1, 8),
            ),
            reject_start(
                "[ target= \"_blank\"] { }",
                Some("[ target=\"_blank\"] { }"),
                rejected_after("="),
                (1, 9),
            ),
            reject_start(
                "[ target = \"_blank\"] { }",
                Some("[ target =\"_blank\"] { }"),
                rejected_after("="),
                (1, 10),
            ),
            reject_start(
                "[ target= \" _blank\"] { }",
                Some("[ target=\" _blank\"] { }"),
                rejected_after("="),
                (1, 9),
            ),
            reject_start(
                "[ target= \"_blank\" ] { }",
                Some("[ target=\"_blank\" ] { }"),
                rejected_after("="),
                (1, 9),
            ),
            reject_start(
                "[ target= \"_blank \"] { }",
                Some("[ target=\"_blank \"] { }"),
                rejected_after("="),
                (1, 9),
            ),
            reject_start(
                "[ target = \"_blank\" ] { }",
                Some("[ target =\"_blank\" ] { }"),
                rejected_after("="),
                (1, 10),
            ),
            reject_start(
                "[ target= \" _blank \"] { }",
                Some("[ target=\" _blank \"] { }"),
                rejected_after("="),
                (1, 9),
            ),
            reject_start(
                "[title~= flower] { }",
                Some("[title~=flower] { }"),
                rejected_after("~="),
                (1, 8),
            ),
            reject_start(
                "[title ~= flower] { }",
                Some("[title ~=flower] { }"),
                rejected_after("~="),
                (1, 9),
            ),
            reject_start(
                "[title|= flower] { }",
                Some("[title|=flower] { }"),
                rejected_after("|="),
                (1, 8),
            ),
            reject_start(
                "[title |= flower] { }",
                Some("[title |=flower] { }"),
                rejected_after("|="),
                (1, 9),
            ),
            reject_start(
                "[title^= flower] { }",
                Some("[title^=flower] { }"),
                rejected_after("^="),
                (1, 8),
            ),
            reject_start(
                "[title ^= flower] { }",
                Some("[title ^=flower] { }"),
                rejected_after("^="),
                (1, 9),
            ),
            reject_start(
                "[title$= flower] { }",
                Some("[title$=flower] { }"),
                rejected_after("$="),
                (1, 8),
            ),
            reject_start(
                "[title $= flower] { }",
                Some("[title $=flower] { }"),
                rejected_after("$="),
                (1, 9),
            ),
            reject_start(
                "a[href*= w3schools] { }",
                Some("a[href*=w3schools] { }"),
                rejected_after("*="),
                (1, 8),
            ),
            reject_start(
                "a[href *= w3schools] { }",
                Some("a[href *=w3schools] { }"),
                rejected_after("*="),
                (1, 9),
            ),
            reject_start(
                "img[alt~= person][src*=lorem] { }",
                Some("img[alt~=person][src*=lorem] { }"),
                rejected_after("~="),
                (1, 9),
            ),
            reject_start(
                "img[alt ~= person][src*=lorem] { }",
                Some("img[alt ~=person][src*=lorem] { }"),
                rejected_after("~="),
                (1, 10),
            ),
            reject_start(
                "img[alt~=person][src *= lorem] { }",
                Some("img[alt~=person][src *=lorem] { }"),
                rejected_after("*="),
                (1, 23),
            ),
            reject_start(
                "img[alt ~=person][src *= lorem] { }",
                Some("img[alt ~=person][src *=lorem] { }"),
                rejected_after("*="),
                (1, 24),
            ),
            reject_start(
                "[target= _blank]:hover { }",
                Some("[target=_blank]:hover { }"),
                rejected_after("="),
                (1, 8),
            ),
            reject_start(
                "[target = _blank]:hover { }",
                Some("[target =_blank]:hover { }"),
                rejected_after("="),
                (1, 9),
            ),
            reject_start(
                "[target= _blank]::before { }",
                Some("[target=_blank]::before { }"),
                rejected_after("="),
                (1, 8),
            ),
            reject_start(
                "[target = _blank]::before { }",
                Some("[target =_blank]::before { }"),
                rejected_after("="),
                (1, 9),
            ),
            reject_start(
                "option[data-hidden= true] { }",
                Some("option[data-hidden=true] { }"),
                rejected_after("="),
                (1, 19),
            ),
            reject_start(
                "option[data-hidden = true] { }",
                Some("option[data-hidden =true] { }"),
                rejected_after("="),
                (1, 20),
            ),
            reject_start(
                "@media screen and (max-width: 480px) { img[align= right] {} }",
                Some("@media screen and (max-width: 480px) { img[align=right] {} }"),
                rejected_after("="),
                (1, 49),
            ),
            reject_start(
                "@media screen and (max-width: 480px) { img[align = right] {} }",
                Some("@media screen and (max-width: 480px) { img[align =right] {} }"),
                rejected_after("="),
                (1, 50),
            ),
            reject_start(
                "[target= _blank] .foo { }",
                Some("[target=_blank] .foo { }"),
                rejected_after("="),
                (1, 8),
            ),
            reject_start(
                "[target = _blank] .foo { }",
                Some("[target =_blank] .foo { }"),
                rejected_after("="),
                (1, 9),
            ),
            reject_start(
                "li[aria-hidden= false]:nth-child(1) { }",
                Some("li[aria-hidden=false]:nth-child(1) { }"),
                rejected_after("="),
                (1, 15),
            ),
            reject_start(
                "li[aria-hidden= false]:nth-child( 1) { }",
                Some("li[aria-hidden=false]:nth-child( 1) { }"),
                rejected_after("="),
                (1, 15),
            ),
            reject_start(
                "li[aria-hidden= false]:nth-child(1 ) { }",
                Some("li[aria-hidden=false]:nth-child(1 ) { }"),
                rejected_after("="),
                (1, 15),
            ),
            reject_start(
                "li[aria-hidden= false]:nth-child( 1 ) { }",
                Some("li[aria-hidden=false]:nth-child( 1 ) { }"),
                rejected_after("="),
                (1, 15),
            ),
            reject_start(
                "li[aria-hidden = false]:nth-child(1) { }",
                Some("li[aria-hidden =false]:nth-child(1) { }"),
                rejected_after("="),
                (1, 16),
            ),
            reject_start(
                "li[aria-hidden = false]:nth-child( 1) { }",
                Some("li[aria-hidden =false]:nth-child( 1) { }"),
                rejected_after("="),
                (1, 16),
            ),
            reject_start(
                "li[aria-hidden = false]:nth-child(1 ) { }",
                Some("li[aria-hidden =false]:nth-child(1 ) { }"),
                rejected_after("="),
                (1, 16),
            ),
            reject_start(
                "li[aria-hidden = false]:nth-child( 1 ) { }",
                Some("li[aria-hidden =false]:nth-child( 1 ) { }"),
                rejected_after("="),
                (1, 16),
            ),
            reject_start(
                "ul li[aria-hidden= false] + li[aria-hidden=false] a { }",
                Some("ul li[aria-hidden=false] + li[aria-hidden=false] a { }"),
                rejected_after("="),
                (1, 18),
            ),
            reject_start(
                "ul li[aria-hidden=false] + li[aria-hidden= false] a { }",
                Some("ul li[aria-hidden=false] + li[aria-hidden=false] a { }"),
                rejected_after("="),
                (1, 42),
            ),
            reject_start(
                "ul li[aria-hidden = false] + li[aria-hidden=false] a { }",
                Some("ul li[aria-hidden =false] + li[aria-hidden=false] a { }"),
                rejected_after("="),
                (1, 19),
            ),
            reject_start(
                "ul li[aria-hidden =false] + li[aria-hidden= false] a { }",
                Some("ul li[aria-hidden =false] + li[aria-hidden=false] a { }"),
                rejected_after("="),
                (1, 43),
            ),
            reject_start(
                "ul li[aria-hidden= false] + li[aria-hidden =false] a { }",
                Some("ul li[aria-hidden=false] + li[aria-hidden =false] a { }"),
                rejected_after("="),
                (1, 18),
            ),
            reject_start(
                "ul li[aria-hidden=false] + li[aria-hidden = false] a { }",
                Some("ul li[aria-hidden=false] + li[aria-hidden =false] a { }"),
                rejected_after("="),
                (1, 43),
            ),
            reject_start(
                "ul li[aria-hidden = false] + li[aria-hidden =false] a { }",
                Some("ul li[aria-hidden =false] + li[aria-hidden =false] a { }"),
                rejected_after("="),
                (1, 19),
            ),
            reject_start(
                "ul li[aria-hidden =false] + li[aria-hidden = false] a { }",
                Some("ul li[aria-hidden =false] + li[aria-hidden =false] a { }"),
                rejected_after("="),
                (1, 44),
            ),
            reject_starts(
                "ul li[aria-hidden = false] + li[aria-hidden = false] a { }",
                Some("ul li[aria-hidden =false] + li[aria-hidden =false] a { }"),
                vec![
                    (rejected_after("="), (1, 19)),
                    (rejected_after("="), (1, 45)),
                ],
            ),
            reject_start(
                "[target= /**/\"_blank\"] { }",
                Some("[target=/**/\"_blank\"] { }"),
                rejected_after("="),
                (1, 8),
            ),
            reject_start(
                "[target= /**/ \"_blank\"] { }",
                Some("[target=/**/ \"_blank\"] { }"),
                rejected_after("="),
                (1, 8),
            ),
        ];
        Tester::new(NAME, json!(["never"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_scss_always() {
        let pass = [];
        let fail = [reject_start(
            ".a // c\n[t='y'] {}",
            Some(".a // c\n[t= 'y'] {}"),
            expected_after("="),
            (2, 3),
        )];
        Tester::new(SCSS_NAME, json!(["always"]), pass, fail)
            .with_custom_syntax("postcss-scss")
            .with_fix(true)
            .test();
    }
}
