//! Disallows redundant nesting selectors (`scss/selector-no-redundant-nesting-selector`).

use serde_json::Value;

use super::common::tree;
use crate::{
    context::LintContext,
    rules::CssRule,
    utils::{options_matches, parse_option_matchers},
};

crate::define_oxstyle_rule! {
    /// Disallow unnecessary nesting selectors (`&`).
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/selector-no-redundant-nesting-selector/README.md>
    ///
    /// ### What it does
    ///
    /// Disallow redundant nesting selectors (`&`).
    ///
    /// ### Why is this bad?
    ///
    /// The parent selector `&` is unnecessary when it only repeats the parent; removing it
    /// makes the nested selector shorter.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// p {
    ///   & a {}
    /// }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// p {
    ///   &.foo {}
    /// }
    /// ```
    "scss/selector-no-redundant-nesting-selector", style;
    #[derive(Debug, Clone)]
    pub struct ScssSelectorNoRedundantNestingSelector {
        ignore_keywords: Vec<crate::utils::OptionMatcher>,
    }
}

impl CssRule for ScssSelectorNoRedundantNestingSelector {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        if primary?.as_bool() != Some(true) {
            return None;
        }
        Some(Self {
            ignore_keywords: parse_option_matchers(
                secondary.and_then(Value::as_object),
                "ignoreKeywords",
            ),
        })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let Some((selector, selector_span)) = tree.nodes[id].rule_selector() else {
                continue;
            };
            if !selector.contains('&') || selector.trim() == "&" {
                continue;
            }
            for (segment_start, segment) in split_selector_segments(selector) {
                let trimmed = segment.trim();
                if trimmed.is_empty() || trimmed == "&" || !trimmed.contains('&') {
                    continue;
                }
                if trimmed.matches('&').count() != 1 {
                    continue;
                }
                let Some(amp_index) = trimmed.find('&') else {
                    continue;
                };
                if !trimmed[..amp_index].trim().is_empty() {
                    continue;
                }
                let after = &trimmed[amp_index + 1..];
                let mut rest = after;
                if rest.is_empty() {
                    continue;
                }
                let starts_with_combinator = rest
                    .chars()
                    .next()
                    .is_some_and(|c| matches!(c, ' ' | '\t' | '\n' | '\r' | '>' | '+' | '~'));
                if !starts_with_combinator {
                    continue;
                }
                while rest
                    .chars()
                    .next()
                    .is_some_and(|c| matches!(c, ' ' | '\t' | '\n' | '\r' | '>' | '+' | '~'))
                {
                    rest = &rest[1..];
                }
                if rest.is_empty() || rest.starts_with(['>', '+', '~']) {
                    continue;
                }
                let keyword: String = rest
                    .chars()
                    .take_while(|c| !c.is_whitespace() && !matches!(c, '.' | '#' | '[' | ':' | '%'))
                    .collect();
                if !keyword.is_empty() && options_matches(&self.ignore_keywords, &keyword) {
                    continue;
                }
                let local_start = segment.find(trimmed).unwrap_or(0) + amp_index;
                let start = selector_span.start + (segment_start + local_start) as u32;
                ctx.report(
                    Self::NAME,
                    oxc_css_parser::Span {
                        start,
                        end: start + 1,
                    },
                    "Unnecessary nesting selector (&)",
                );
            }
        }
    }
}

fn split_selector_segments(selector: &str) -> Vec<(usize, &str)> {
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut quote = None;
    let mut start = 0usize;
    for (i, ch) in selector.char_indices() {
        if let Some(q) = quote {
            if ch == q {
                quote = None;
            }
            continue;
        }
        match ch {
            '"' | '\'' => quote = Some(ch),
            '(' | '[' => depth += 1,
            ')' | ']' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                out.push((start, &selector[start..i]));
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push((start, &selector[start..]));
    out
}

crate::impl_rule_runner!(ScssSelectorNoRedundantNestingSelector, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{ScssSelectorNoRedundantNestingSelector, split_selector_segments};
    use crate::rules::CssRule;
    use crate::tester::{Tester, reject, reject_messages, reject_start};

    const NAME: &str = "scss/selector-no-redundant-nesting-selector";
    const MESSAGE: &str = "Unnecessary nesting selector (&)";

    #[test]
    fn configuration_requires_true_primary() {
        let on = json!(true);
        let off = json!(false);
        assert!(
            ScssSelectorNoRedundantNestingSelector::from_configuration(Some(&on), None).is_some()
        );
        assert!(
            ScssSelectorNoRedundantNestingSelector::from_configuration(Some(&off), None).is_none()
        );
        assert!(ScssSelectorNoRedundantNestingSelector::from_configuration(None, None).is_none());
    }

    #[test]
    fn split_selector_segments_respects_quotes_and_nesting() {
        assert_eq!(
            split_selector_segments(".a, .b"),
            vec![(0, ".a"), (3, " .b")]
        );
        assert_eq!(
            split_selector_segments(":is(.a, .b), .c"),
            vec![(0, ":is(.a, .b)"), (12, " .c")]
        );
        assert_eq!(
            split_selector_segments("[a=\"x,y\"], .b"),
            vec![(0, "[a=\"x,y\"]"), (10, " .b")]
        );
        assert_eq!(
            split_selector_segments("'a,b', .c"),
            vec![(0, "'a,b'"), (6, " .c")]
        );
        // Unmatched closers saturate depth instead of panicking.
        assert_eq!(split_selector_segments("a), b"), vec![(0, "a)"), (3, " b")]);
        assert_eq!(split_selector_segments(".a"), vec![(0, ".a")]);
    }

    #[test]
    fn non_redundant_ampersands_are_accepted() {
        let pass = [
            "p {\n  &.foo {}\n}",
            "p {\n  .foo > & {}\n}",
            "p {\n  .foo  >  & {}\n}",
            "p {\n  .foo>& {}\n}",
            "p {\n  & + & {}\n  & ~ & {}\n}",
            "p {\n  & + &:hover {}\n}",
            "p {\n  &,\n  .foo,\n  .bar {\n    margin: 0;\n  }\n}",
            ".icon {\n  &-small {}\n}",
            ".icon {\n  & & {}\n}",
            ".foo {\n  & > .bar:not(&--1):not(&--2) {}\n}",
            ".foo {\n  & .bar:is(&.baz) {}\n}",
            "div[id=\"foo&bar\"] {\n  &.foo {}\n}",
            ".foo {\n  &bar {\n    &baz {}\n  }\n}",
            ".block {\n  &__element {}\n  &--modifier {}\n}",
            ".my-input {\n  &:placeholder {}\n  &::placeholder {}\n}",
            ".my-input {\n  :where(&)::placeholder {}\n}",
            "p {\n  & {}\n}",
            "p {\n  &   {}\n}",
            "p {\n  .foo {}\n}",
            "p {\n  &,\n  .bar {}\n}",
            "p {\n  & > {}\n}",
        ];
        Tester::new(NAME, json!(true), pass, [])
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn redundant_ampersands_are_reported_with_spans() {
        let pass = ["p {\n  &.foo {}\n}"];
        let fail = [
            reject("p {\n  & > a {}\n}", None, MESSAGE, (2, 3, 2, 4)),
            reject("p {\n  &  >  a {}\n}", None, MESSAGE, (2, 3, 2, 4)),
            reject("p {\n  &>a{}\n}", None, MESSAGE, (2, 3, 2, 4)),
            reject("p {\n  & a {}\n}", None, MESSAGE, (2, 3, 2, 4)),
            reject("p {\n  & .class {}\n}", None, MESSAGE, (2, 3, 2, 4)),
            reject("p {\n  & + .foo {}\n}", None, MESSAGE, (2, 3, 2, 4)),
            reject("p {\n  & ~ .foo {}\n}", None, MESSAGE, (2, 3, 2, 4)),
            reject("p {\n  & #class {}\n}", None, MESSAGE, (2, 3, 2, 4)),
            reject("p {\n  & [class] {}\n}", None, MESSAGE, (2, 3, 2, 4)),
            reject("p {\n  & %class {}\n}", None, MESSAGE, (2, 3, 2, 4)),
            reject("p {\n  &\n  span{}\n}", None, MESSAGE, (2, 3, 2, 4)),
            reject(".a {\n  .b .c,\n  & .d {}\n}", None, MESSAGE, (3, 3, 3, 4)),
            reject(
                ".foo {\n  &,\n  & .bar {\n    color: #f00;\n  }\n}",
                None,
                MESSAGE,
                (3, 3, 3, 4),
            ),
            reject_start(
                "@theme: ~'dark';\np {\n  & when (@theme = dark) {\n    color: #000;\n  }\n}",
                None,
                MESSAGE,
                (3, 3),
            ),
        ];
        Tester::new(NAME, json!(true), pass, fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn multiple_redundant_segments_each_report() {
        let fail = [reject_messages(
            "p {\n  & > a,\n  & .b {}\n}",
            None,
            vec![MESSAGE.to_string(), MESSAGE.to_string()],
        )];
        Tester::new(NAME, json!(true), [], fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn ignore_keywords_option_accepts_strings_and_regexes() {
        let pass = [
            "@theme: ~'dark';\np {\n  & when (@theme = dark) {\n    color: #000;\n  }\n  & when not (@theme = dark) {\n    color: #fff;\n  }\n}",
            ".breadcrumb {\n  & > span:last-child &-separator {\n    display: none;\n  }\n}",
            "@theme: ~'dark';\np {\n  & regex (@theme = dark) {}\n  & regex not (@theme = dark) {}\n}",
            "@theme: ~'dark';\np {\n  & WHEN (@theme = dark) {}\n}",
        ];
        let fail = [reject_start(
            "@theme: ~'dark';\np {\n  & other (@theme = dark) {}\n}",
            None,
            MESSAGE,
            (3, 3),
        )];
        Tester::new(
            NAME,
            json!([true, { "ignoreKeywords": ["when", "/^regex$/", "/^when$/i"] }]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .test();

        let single = ["@theme: ~'dark';\np {\n  & when (@theme = dark) {}\n}"];
        let single_fail = [reject_start(
            "@theme: ~'dark';\np {\n  & regex (@theme = dark) {}\n}",
            None,
            MESSAGE,
            (3, 3),
        )];
        Tester::new(
            NAME,
            json!([true, { "ignoreKeywords": "when" }]),
            single,
            single_fail,
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }
}
