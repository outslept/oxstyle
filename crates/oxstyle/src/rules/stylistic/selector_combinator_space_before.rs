//! `@stylistic/selector-combinator-space-before` - require or disallow space before selector combinators.
//!
//! Uses the shared combinator scan from the `-after` module and skips combinators
//! that open a complex selector or are preceded only by comments. Fixes replace the masked
//! trailing whitespace run, refusing writes that cross an inline-comment break or
//! change the character escaped by a preceding odd backslash.

use serde_json::Value;

use super::common::{
    Expectation, Whitespace, point, report_charset_warning, span, tree, whitespace_before_violates,
};
use super::selector_combinator_space_after::find_combinators;
use super::selector_list_comma_space_after::rule_selectors;
use super::selector_list_comma_space_after::{
    build_copies, edit_keeps_escaped_character, has_inline_comment_break,
    is_standard_rule_selector, run_in_front_len, scan_selector,
};
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Require a single space or disallow whitespace before the combinators of selectors.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/selector-combinator-space-before/README.md>
    ///
    /// ### Options
    ///
    /// `"always" | "never"`. Checks the space in front of `>`, `+`, `~`, `>>>` and `||` combinators. A combinator opening a nested selector or a selector after a comment is left alone, the descendant combinator is not checked, and combinators inside parenthesized pseudo arguments are skipped. The whitespace run is read over an escape-masked copy so an escaped space is not treated as a separator.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for `"always"`:
    ///
    /// ```css
    /// a+ b { color: pink; }
    /// a>b { color: pink; }
    /// ```
    ///
    /// Examples of **correct** code for `"always"`:
    ///
    /// ```css
    /// a + b { color: pink; }
    /// a >b { color: pink; }
    /// ```
    "@stylistic/selector-combinator-space-before", style, fix = fix;
    #[derive(Debug, Clone, Copy)]
    pub struct StylisticSelectorCombinatorSpaceBefore {
        /// `true` for `"always"`, `false` for `"never"`.
        always: bool,
    }
}

impl CssRule for StylisticSelectorCombinatorSpaceBefore {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let always = match primary?.as_str()? {
            "always" => true,
            "never" => false,
            _ => return None,
        };
        Some(Self { always })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        report_charset_warning(ctx, Self::NAME);
        let tree = tree(ctx);
        let source = tree.source;
        let syntax = ctx.syntax;
        let expectation = if self.always {
            Expectation::Always
        } else {
            Expectation::Never
        };
        for (base, selector_cow, raw_before_cow) in rule_selectors(source, &tree, syntax) {
            let selector = selector_cow.as_ref();
            let _raw_before = raw_before_cow.as_ref();
            if selector.is_empty() || !is_standard_rule_selector(syntax, selector) {
                continue;
            }
            let scan = scan_selector(selector, syntax);
            let copies = build_copies(selector, &scan, syntax);
            let hits = find_combinators(selector, syntax, true);
            for hit in hits {
                let combinator = &selector[hit.start..hit.end];
                let check_index = hit.start;
                if !whitespace_before_violates(
                    Whitespace::Space,
                    expectation,
                    &copies.run,
                    check_index,
                    None,
                    false,
                    false,
                    None,
                ) {
                    continue;
                }
                // The run is read over the escape-masked selector copy, so an
                // escaped space stays part of the adjacent identifier.
                let run_len = run_in_front_len(&copies.run, check_index);
                let edit_start = check_index - run_len;
                let edit_end = check_index;
                let replacement = if self.always { " " } else { "" };
                // Refuse writes that cross an inline-comment break or change the
                // character escaped by a preceding odd backslash.
                let mut fixable = true;
                if has_inline_comment_break(&scan, syntax, edit_start, edit_end) {
                    fixable = false;
                }
                if fixable
                    && !edit_keeps_escaped_character(selector, edit_start, edit_end, replacement)
                {
                    fixable = false;
                }
                let fix = if fixable {
                    Some(Fix::single(
                        span(base + edit_start, base + edit_end),
                        replacement,
                    ))
                } else {
                    None
                };
                let message = if self.always {
                    format!("Expected single space before \"{combinator}\"")
                } else {
                    format!("Unexpected whitespace before \"{combinator}\"")
                };
                ctx.report_with_fix(Self::NAME, point(base + hit.start), message, fix);
            }
        }
    }
}

crate::impl_rule_runner!(StylisticSelectorCombinatorSpaceBefore, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::StylisticSelectorCombinatorSpaceBefore;
    use crate::tester::{Tester, reject_message, reject_start};

    const NAME: &str = StylisticSelectorCombinatorSpaceBefore::NAME;

    #[test]
    fn css_always() {
        let pass = &[
            "a + a {}",
            "a > a {}",
            "a ~ a {}",
            "a >>> a {}",
            ".foo ~ a + bar {}",
            "a +a {}",
            "a >a {}",
            "a ~a {}",
            "a >>>a {}",
            "a +\na {}",
            "a +\r\na {}",
            "a >\na {}",
            "a ~\na {}",
            "a ~\r\na {}",
            "a >>>\na {}",
            "a >>>\r\na {}",
            "a ~a +bar {}",
            ".foo:nth-child(2n+1) {}",
            ".foo:nth-child(2n-1) {}",
            "a[rel~='copyright'] {}",
            ".foo {\n\t> span,\n\t> b { color:pink; } }",
            ".foo\\+bar {}",
            "a [type='button'] {}",
            "a  a {}",
            "a\na {}",
            "a\r\na {}",
            "a\n\na {}",
            "a\r\n\r\na {}",
            ":root { --foo: 1px; }",
            "html { --foo: 1px; }",
            ":root { --custom-property-set: {} }",
            "html { --custom-property-set: {} }",
            "a[b=#{c}] { }",
            "namespace|type#id > .foo {}",
            "namespace|type#id > .foo {}, space|customtype#id_withunder > a {}",
            ".a,\n/* A comment. */\n+ .b {}",
        ];
        let fail = vec![
            {
                let mut case = reject_start(
                    "a,b\\\n>c { d: e }",
                    Some("a,b\\\n>c { d: e }"),
                    "Expected single space before \">\" (@stylistic/selector-combinator-space-before)",
                    (2, 1),
                );
                case.unfixable = true;
                case
            },
            reject_start(
                "a\\ >b {}",
                Some("a\\  >b {}"),
                "Expected single space before \">\" (@stylistic/selector-combinator-space-before)",
                (1, 4),
            ),
            reject_start(
                "a\\\t>b {}",
                Some("a\\\t >b {}"),
                "Expected single space before \">\" (@stylistic/selector-combinator-space-before)",
                (1, 4),
            ),
            reject_start(
                ".foo  /* c */  >  .bar { }",
                Some(".foo  /* c */ >  .bar { }"),
                "Expected single space before \">\" (@stylistic/selector-combinator-space-before)",
                (1, 16),
            ),
            reject_start(
                "a /* c */\n>b { }",
                Some("a /* c */ >b { }"),
                "Expected single space before \">\" (@stylistic/selector-combinator-space-before)",
                (2, 1),
            ),
            reject_start(
                "a  +a {}",
                Some("a +a {}"),
                "Expected single space before \"+\" (@stylistic/selector-combinator-space-before)",
                (1, 4),
            ),
            reject_start(
                "a\n+ a {}",
                Some("a + a {}"),
                "Expected single space before \"+\" (@stylistic/selector-combinator-space-before)",
                (2, 1),
            ),
            reject_start(
                "a\r\n+ a {}",
                Some("a + a {}"),
                "Expected single space before \"+\" (@stylistic/selector-combinator-space-before)",
                (2, 1),
            ),
            reject_start(
                "a+a {}",
                Some("a +a {}"),
                "Expected single space before \"+\" (@stylistic/selector-combinator-space-before)",
                (1, 2),
            ),
            reject_start(
                "a>a {}",
                Some("a >a {}"),
                "Expected single space before \">\" (@stylistic/selector-combinator-space-before)",
                (1, 2),
            ),
            reject_start(
                "a~a {}",
                Some("a ~a {}"),
                "Expected single space before \"~\" (@stylistic/selector-combinator-space-before)",
                (1, 2),
            ),
            reject_start(
                "a + .foo.bar~ a {}",
                Some("a + .foo.bar ~ a {}"),
                "Expected single space before \"~\" (@stylistic/selector-combinator-space-before)",
                (1, 13),
            ),
            reject_start(
                "#foo+ .foo.bar ~ a {}",
                Some("#foo + .foo.bar ~ a {}"),
                "Expected single space before \"+\" (@stylistic/selector-combinator-space-before)",
                (1, 5),
            ),
            reject_start(
                "a>>> a {}",
                Some("a >>> a {}"),
                "Expected single space before \">>>\" (@stylistic/selector-combinator-space-before)",
                (1, 2),
            ),
        ];
        Tester::new(NAME, json!(["always"]), pass, &fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn css_never() {
        let pass = &[
            "a\\ >b {}",
            "a+ a {}",
            "a> a {}",
            "a~ a {}",
            "a>>> a {}",
            ".foo~ a+ bar {}",
            "a+a {}",
            "a>a {}",
            "a~a {}",
            "a+\na {}",
            "a>\na {}",
            "a>\r\na {}",
            "a~\na {}",
            "a>>>\na {}",
            "a>>>\r\na {}",
            ".foo:nth-child(2n + 1) {}",
            ".foo:nth-child(2n - 1) {}",
            "a[rel~='copyright'] {}",
            "a [type='button'] {}",
            "a  a {}",
            "a\na {}",
            "a\r\na {}",
            "a\n\na {}",
            "a\r\n\r\na {}",
            "namespace|type#id> .foo {}",
            ".a,\n/* A comment. */\n+ .b {}",
        ];
        let fail = vec![
            reject_start(
                "a /* c */ >b { }",
                Some("a /* c */>b { }"),
                "Unexpected whitespace before \">\" (@stylistic/selector-combinator-space-before)",
                (1, 11),
            ),
            {
                let mut case = reject_start(
                    "a,b\\\n>c { d: e }",
                    Some("a,b\\\n>c { d: e }"),
                    "Unexpected whitespace before \">\" (@stylistic/selector-combinator-space-before)",
                    (2, 1),
                );
                case.unfixable = true;
                case
            },
            reject_start(
                "a\\\t >b {}",
                Some("a\\\t>b {}"),
                "Unexpected whitespace before \">\" (@stylistic/selector-combinator-space-before)",
                (1, 5),
            ),
            reject_start(
                "a,b\\\\\n>c { d: e }",
                Some("a,b\\\\>c { d: e }"),
                "Unexpected whitespace before \">\" (@stylistic/selector-combinator-space-before)",
                (2, 1),
            ),
            reject_start(
                "a +a {}",
                Some("a+a {}"),
                "Unexpected whitespace before \"+\" (@stylistic/selector-combinator-space-before)",
                (1, 3),
            ),
            reject_start(
                "a >a {}",
                Some("a>a {}"),
                "Unexpected whitespace before \">\" (@stylistic/selector-combinator-space-before)",
                (1, 3),
            ),
            reject_start(
                "a ~a {}",
                Some("a~a {}"),
                "Unexpected whitespace before \"~\" (@stylistic/selector-combinator-space-before)",
                (1, 3),
            ),
            reject_start(
                "a\n+a {}",
                Some("a+a {}"),
                "Unexpected whitespace before \"+\" (@stylistic/selector-combinator-space-before)",
                (2, 1),
            ),
            reject_start(
                "a\r\n+a {}",
                Some("a+a {}"),
                "Unexpected whitespace before \"+\" (@stylistic/selector-combinator-space-before)",
                (2, 1),
            ),
            reject_start(
                "a\n>a {}",
                Some("a>a {}"),
                "Unexpected whitespace before \">\" (@stylistic/selector-combinator-space-before)",
                (2, 1),
            ),
            reject_start(
                "a\r\n>a {}",
                Some("a>a {}"),
                "Unexpected whitespace before \">\" (@stylistic/selector-combinator-space-before)",
                (2, 1),
            ),
            reject_start(
                "a\n~a {}",
                Some("a~a {}"),
                "Unexpected whitespace before \"~\" (@stylistic/selector-combinator-space-before)",
                (2, 1),
            ),
            reject_start(
                "a\r\n~a {}",
                Some("a~a {}"),
                "Unexpected whitespace before \"~\" (@stylistic/selector-combinator-space-before)",
                (2, 1),
            ),
            reject_start(
                "a + .foo.bar~ a {}",
                Some("a+ .foo.bar~ a {}"),
                "Unexpected whitespace before \"+\" (@stylistic/selector-combinator-space-before)",
                (1, 3),
            ),
            reject_start(
                "#foo+ .foo.bar ~ a {}",
                Some("#foo+ .foo.bar~ a {}"),
                "Unexpected whitespace before \"~\" (@stylistic/selector-combinator-space-before)",
                (1, 16),
            ),
            reject_start(
                "a >>> a {}",
                Some("a>>> a {}"),
                "Unexpected whitespace before \">>>\" (@stylistic/selector-combinator-space-before)",
                (1, 3),
            ),
        ];
        Tester::new(NAME, json!(["never"]), pass, &fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn less_always() {
        let pass = &[
            ".a when (@size>=60) and (@size<102) {}",
            ".a,\n/* A comment. */\n+ .b {}",
        ];
        let fail = vec![reject_message(
            "a  +a {}",
            Some("a +a {}"),
            "Expected single space before \"+\" (@stylistic/less/selector-combinator-space-before)",
        )];
        Tester::new(
            "@stylistic/less/selector-combinator-space-before",
            json!(["always"]),
            pass,
            &fail,
        )
        .with_custom_syntax("postcss-less")
        .with_fix(true)
        .test();
    }

    #[test]
    fn scss_always() {
        let pass = &[
            "a {> a {}}",
            "a {> a,> .b {}}",
            "a {> /*comment*/ a,> /*comment*/ .b {}}",
            ".some_class {\n\t.blue,\n\t// There's a comment here.\n\t+ .green,\n\t// And another.\n\t> .purple {\n\t\tbackground: yellow;\n\t}\n}",
        ];
        let fail = vec![
            {
                let mut case = reject_start(
                    ".foo  // c\n  >  .bar { }",
                    Some(".foo  // c\n  >  .bar { }"),
                    "Expected single space before \">\" (@stylistic/scss/selector-combinator-space-before)",
                    (2, 3),
                );
                case.unfixable = true;
                case
            },
            reject_start(
                "a {> /*comment*/ a,> /*comment*/ .b> .c {}}",
                Some("a {> /*comment*/ a,> /*comment*/ .b > .c {}}"),
                "Expected single space before \">\" (@stylistic/scss/selector-combinator-space-before)",
                (1, 36),
            ),
            reject_start(
                ".a,\n// A comment.\n.b>.c {\n\tcolor: green;\n}",
                Some(".a,\n// A comment.\n.b >.c {\n\tcolor: green;\n}"),
                "Expected single space before \">\" (@stylistic/scss/selector-combinator-space-before)",
                (3, 3),
            ),
        ];
        Tester::new(
            "@stylistic/scss/selector-combinator-space-before",
            json!(["always"]),
            pass,
            &fail,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }

    #[test]
    fn scss_never() {
        let pass = &[
            "a { > a {}}",
            "a { > a, > .b {}}",
            "a { > /*comment*/ a, > /*commenttest*/ .b {}}",
            ".some_class {\n\t.blue,\n\t// There's a comment here.\n\t+ .green,\n\t// And another.\n\t> .purple {\n\t\tbackground: yellow;\n\t}\n}",
        ];
        let fail = vec![
            {
                let mut case = reject_start(
                    "a // c\n >b { }",
                    Some("a // c\n >b { }"),
                    "Unexpected whitespace before \">\" (@stylistic/scss/selector-combinator-space-before)",
                    (2, 2),
                );
                case.unfixable = true;
                case
            },
            reject_start(
                "a { > /*comment*/ a, > /*comment*/ .b >.c {}}",
                Some("a { > /*comment*/ a, > /*comment*/ .b>.c {}}"),
                "Unexpected whitespace before \">\" (@stylistic/scss/selector-combinator-space-before)",
                (1, 39),
            ),
        ];
        Tester::new(
            "@stylistic/scss/selector-combinator-space-before",
            json!(["never"]),
            pass,
            &fail,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }
}
