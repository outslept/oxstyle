//! Requires or disallows nesting of combinators in selectors (`scss/selector-nest-combinators`).

use serde_json::Value;

use super::common::tree;
use crate::{context::LintContext, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Require or disallow nesting of combinators in selectors.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/selector-nest-combinators/README.md>
    ///
    /// ### What it does
    ///
    /// Enforces whether combinators are nested with the parent selector or kept in the inner
    /// selector.
    ///
    /// ### Why is this bad?
    ///
    /// One convention for combinators inside nested selectors makes the generated selectors
    /// easier to predict.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// .foo .bar {}
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// .foo {
    ///   .bar {}
    /// }
    /// ```
    "scss/selector-nest-combinators", style;
    #[derive(Debug, Clone)]
    pub struct ScssSelectorNestCombinators {
        always: bool,
    }
}

impl CssRule for ScssSelectorNestCombinators {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let always = match primary?.as_str()? {
            "always" => true,
            "never" => false,
            _ => return None,
        };
        Some(Self { always })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let Some((selector, selector_span)) = tree.nodes[id].rule_selector() else {
                continue;
            };
            if selector.ends_with(':') || tree.is_inside_at_rule_named(id, "keyframes") {
                continue;
            }
            let parent = tree.nodes[id].parent.unwrap_or(0);
            if !self.always {
                if tree.nodes[parent].is_rule() {
                    ctx.report(
                        Self::NAME,
                        tree.word_span(id, selector),
                        "Unexpected nesting found in selector",
                    );
                }
                continue;
            }
            let base = selector_span.start;
            if !selector.contains('&')
                && !selector.contains("#{")
                && let Some((start, end, value, kind)) = find_chained(selector)
            {
                ctx.report(
                    Self::NAME,
                    oxc_css_parser::Span {
                        start: base + start as u32,
                        end: base + end as u32,
                    },
                    format!(
                        "Expected combinator \"{value}\" of type \"{kind}\" to be in a nested form"
                    ),
                );
                continue;
            }
            let bytes = selector.as_bytes();
            let mut depth = 0usize;
            let mut i = 0;
            let mut reported = false;
            while i < bytes.len() {
                match bytes[i] {
                    b'(' | b'[' => depth += 1,
                    b')' | b']' => depth = depth.saturating_sub(1),
                    b' ' | b'\t' | b'\n' | b'\r' | b'>' | b'+' | b'~' if depth == 0 => {
                        let start = i;
                        while i < bytes.len()
                            && matches!(bytes[i], b' ' | b'\t' | b'\n' | b'\r' | b'>' | b'+' | b'~')
                        {
                            i += 1;
                        }
                        let comb = selector[start..i].trim();
                        if comb.is_empty() {
                            let before = selector[..start].trim_end();
                            if start > 0
                                && i < bytes.len()
                                && !before.is_empty()
                                && !before.ends_with('&')
                                && !before.ends_with(',')
                                && !selector[i..].trim_start().starts_with('&')
                            {
                                let message = if selector.contains("#{") {
                                    "Expected interpolation to be in a nested form".to_string()
                                } else {
                                    "Expected combinator \" \" of type \"combinator\" to be in a nested form".to_string()
                                };
                                ctx.report(
                                    Self::NAME,
                                    oxc_css_parser::Span {
                                        start: base + start as u32,
                                        end: base + i as u32,
                                    },
                                    message,
                                );
                                reported = true;
                            }
                        } else if start > 0 && i < bytes.len() {
                            let before = selector[..start].trim_end();
                            if !before.ends_with('&') {
                                ctx.report(
                                    Self::NAME,
                                    oxc_css_parser::Span {
                                        start: base + start as u32,
                                        end: base + i as u32,
                                    },
                                    format!(
                                        "Expected combinator \"{comb}\" of type \"combinator\" to be in a nested form"
                                    ),
                                );
                                reported = true;
                            }
                        }
                        if reported {
                            break;
                        }
                        continue;
                    }
                    _ => {}
                }
                i += 1;
            }
        }
    }
}

/// Finds an adjacent chained class/pseudo selector at the top level: `.foo.bar`, `.foo:hover`,
/// `:nth-child(...):last-child`.
fn find_chained(selector: &str) -> Option<(usize, usize, String, &'static str)> {
    let bytes = selector.as_bytes();
    let mut i = 0usize;
    let mut first = true;
    let mut prev_end = 0usize;
    let mut quote = None;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        if matches!(b, b' ' | b'\t' | b'\n' | b'\r' | b'>' | b'+' | b'~' | b',') {
            break;
        }
        let start = i;
        let (end, value, kind, reportable) = match b {
            b'"' | b'\'' => {
                quote = Some(b);
                i += 1;
                continue;
            }
            b'.' => {
                i += 1;
                while i < bytes.len() && is_ident_byte(bytes[i]) {
                    i += 1;
                }
                let token = &selector[start + 1..i];
                (i, token.to_string(), "class", true)
            }
            b':' => {
                i += 1;
                while i < bytes.len() && is_ident_byte(bytes[i]) {
                    i += 1;
                }
                if i < bytes.len() && bytes[i] == b'(' {
                    i = skip_balanced(bytes, i);
                }
                (i, selector[start..i].to_string(), "pseudo", true)
            }
            b'[' => {
                i = skip_balanced(bytes, i);
                (i, selector[start..i].to_string(), "attribute", false)
            }
            b'*' => {
                i += 1;
                (i, "*".to_string(), "universal", false)
            }
            _ => {
                while i < bytes.len() && is_ident_byte(bytes[i]) {
                    i += 1;
                }
                if i == start {
                    break;
                }
                (i, selector[start..i].to_string(), "tag", false)
            }
        };
        if !first && reportable && start == prev_end {
            return Some((start, end, value, kind));
        }
        prev_end = end;
        first = false;
    }
    None
}

fn is_ident_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-') || byte >= 0x80
}

fn skip_balanced(bytes: &[u8], open: usize) -> usize {
    let mut depth = 0usize;
    let mut quote = None;
    let mut i = open;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        match b {
            b'"' | b'\'' => quote = Some(b),
            b'(' | b'[' => depth += 1,
            b')' | b']' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return i + 1;
                }
            }
            _ => {}
        }
        i += 1;
    }
    i
}

crate::impl_rule_runner!(ScssSelectorNestCombinators, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{ScssSelectorNestCombinators, find_chained, is_ident_byte, skip_balanced};
    use crate::rules::CssRule;
    use crate::tester::{Tester, reject, reject_messages, reject_warnings};

    const NAME: &str = "scss/selector-nest-combinators";
    const NEVER_MESSAGE: &str = "Unexpected nesting found in selector";

    #[test]
    fn configuration_requires_always_or_never() {
        let always = json!("always");
        let never = json!("never");
        let bad = json!("sometimes");
        let boolean = json!(true);
        assert!(ScssSelectorNestCombinators::from_configuration(Some(&always), None).is_some());
        assert!(ScssSelectorNestCombinators::from_configuration(Some(&never), None).is_some());
        assert!(ScssSelectorNestCombinators::from_configuration(Some(&bad), None).is_none());
        assert!(ScssSelectorNestCombinators::from_configuration(Some(&boolean), None).is_none());
        assert!(ScssSelectorNestCombinators::from_configuration(None, None).is_none());
    }

    #[test]
    fn find_chained_returns_adjacent_reportable_tokens() {
        assert_eq!(
            find_chained(".foo.bar"),
            Some((4, 8, "bar".to_string(), "class"))
        );
        assert_eq!(
            find_chained(".foo:hover"),
            Some((4, 10, ":hover".to_string(), "pseudo"))
        );
        assert_eq!(
            find_chained(":nth-child(2n - 1):last-child"),
            Some((18, 29, ":last-child".to_string(), "pseudo"))
        );
        assert_eq!(
            find_chained(".café.bar"),
            Some((6, 10, "bar".to_string(), "class"))
        );
        // Non-reportable attributes, universal selectors, tags, whitespace and lists.
        assert_eq!(find_chained(".foo[href]"), None);
        assert_eq!(find_chained("a[href]"), None);
        assert_eq!(find_chained("* + li"), None);
        assert_eq!(find_chained("* .foo"), None);
        assert_eq!(
            find_chained("li.foo"),
            Some((2, 6, "foo".to_string(), "class"))
        );
        assert_eq!(find_chained("li"), None);
        assert_eq!(find_chained(".foo, .bar"), None);
        assert_eq!(find_chained(".foo > .bar"), None);
        assert_eq!(find_chained("\"a\" .b"), None);
        assert_eq!(find_chained("'x,y'.b"), None);
        assert_eq!(find_chained(""), None);
        assert!(!is_ident_byte(b'.'));
        assert!(is_ident_byte(b'-'));
        assert!(is_ident_byte(0xC3));
        assert_eq!(skip_balanced(b"(.a)", 0), 4);
        assert_eq!(skip_balanced(b"[a=']']", 0), 7);
        assert_eq!(skip_balanced(b"(unclosed", 0), 9);
    }

    #[test]
    fn always_accepts_nested_or_ignored_combinators() {
        let pass = [
            ".foo {\n  .bar {}\n}",
            ".foo {\n  &.bar {}\n}",
            ".foo {\n  & > .bar {}\n}",
            ".foo {\n  & > {\n    .bar {}\n  }\n}",
            ".baz {\n  .foo.bar & {}\n}",
            ".foo {\n  &bar {\n    &baz {}\n  }\n}",
            ".foo {\n  &__bar {\n    &--baz {}\n  }\n}",
            ".foo {\n  &:hover {}\n}",
            ".foo {\n  &:nth-child(2n - 1) {}\n}",
            "[data-test=\"foo bar\"] {}",
            ":not([class]:last-child) {}",
            ":nth-child(2n - 1) {}",
            ".class-name {\n  #{if(&, \"&\", \"\")} {}\n}",
            "a {\n  font: {\n    size: 10px;\n    weight: 400;\n  }\n}",
            "@keyframes foo {\n  0% {\n    color: blue;\n  }\n  50.5% {\n    color: red;\n  }\n}",
            "a {\n  &[href] {}\n}",
            "* {\n  & + li {}\n}",
            ".foo, .bar {}",
        ];
        Tester::new(NAME, json!("always"), pass, [])
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn always_reports_unnested_combinators_and_chaining() {
        let fail = [
            reject(
                ".foo .bar {}",
                None,
                "Expected combinator \" \" of type \"combinator\" to be in a nested form",
                (1, 5, 1, 6),
            ),
            reject(
                ".foo.bar {}",
                None,
                "Expected combinator \"bar\" of type \"class\" to be in a nested form",
                (1, 5, 1, 9),
            ),
            reject(
                ".foo > .bar {}",
                None,
                "Expected combinator \">\" of type \"combinator\" to be in a nested form",
                (1, 5, 1, 8),
            ),
            reject(
                ".foo:hover {}",
                None,
                "Expected combinator \":hover\" of type \"pseudo\" to be in a nested form",
                (1, 5, 1, 11),
            ),
            reject(
                "* + li {}",
                None,
                "Expected combinator \"+\" of type \"combinator\" to be in a nested form",
                (1, 2, 1, 5),
            ),
            reject(
                ":nth-child(2n - 1):last-child {}",
                None,
                "Expected combinator \":last-child\" of type \"pseudo\" to be in a nested form",
                (1, 19, 1, 30),
            ),
            reject(
                ".class-name #{if(&, \"&\", \"\")} {}",
                None,
                "Expected interpolation to be in a nested form",
                (1, 12, 1, 13),
            ),
            reject_messages(
                ".foo  .bar {}",
                None,
                vec![
                    "Expected combinator \" \" of type \"combinator\" to be in a nested form"
                        .to_string(),
                ],
            ),
            reject_messages(
                "a > b {}",
                None,
                vec![
                    "Expected combinator \">\" of type \"combinator\" to be in a nested form"
                        .to_string(),
                ],
            ),
            reject_messages(
                ".foo.bar .baz {}",
                None,
                vec![
                    "Expected combinator \"bar\" of type \"class\" to be in a nested form"
                        .to_string(),
                ],
            ),
        ];
        Tester::new(NAME, json!("always"), [], fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn never_accepts_top_level_and_at_rule_nesting() {
        let pass = [
            ".foo .bar {}",
            ".foo.bar {}",
            ".foo > .bar {}",
            ".foo:hover {}",
            "@media screen {\n  .foo {}\n}",
            "@keyframes foo {\n  0% {}\n  100% {}\n}",
            "@include mixin {\n  .foo {}\n}",
            ".foo:nth-child(2n-1) {}",
            "#foo:not([class]:last-child) {}",
            ".class-name #{if(&, \"&\", \"\")} {}",
            "a {\n  font: {\n    size: 10px;\n    weight: 400;\n  }\n}",
            "@keyframes foo {\n  0% {\n    color: blue;\n  }\n  50.5% {\n    color: red;\n  }\n}",
            ".foo {\n  @media screen {\n    .bar {}\n  }\n}",
        ];
        Tester::new(NAME, json!("never"), pass, [])
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn never_reports_nested_selectors_with_spans() {
        let fail = [
            reject(".foo {\n  .bar {}\n}", None, NEVER_MESSAGE, (2, 3, 2, 7)),
            reject(".foo {\n  &.bar {}\n}", None, NEVER_MESSAGE, (2, 3, 2, 8)),
            reject(
                ".foo {\n  & > bar {}\n}",
                None,
                NEVER_MESSAGE,
                (2, 3, 2, 10),
            ),
            reject(
                ".foo {\n  &:hover {}\n}",
                None,
                NEVER_MESSAGE,
                (2, 3, 2, 10),
            ),
            reject(
                ".class-name {\n  #{if(&, \"&\", \"\")} {\n  }\n}",
                None,
                NEVER_MESSAGE,
                (2, 3, 2, 20),
            ),
            reject_warnings(
                ".foo {\n  &bar {\n    &baz {}\n  }\n}",
                None,
                vec![(NEVER_MESSAGE, (2, 3, 2, 7)), (NEVER_MESSAGE, (3, 5, 3, 9))],
            ),
            reject_messages(
                ".foo {\n  &__bar {\n    &--baz {}\n  }\n}",
                None,
                vec![NEVER_MESSAGE.to_string(), NEVER_MESSAGE.to_string()],
            ),
            reject_messages(
                ".foo {\n  &[href] {}\n}",
                None,
                vec![NEVER_MESSAGE.to_string()],
            ),
        ];
        Tester::new(NAME, json!("never"), [], fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }
}
