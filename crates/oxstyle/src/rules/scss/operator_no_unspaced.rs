//! Requires single spaces around Sass operators (`scss/operator-no-unspaced`).

use std::sync::Arc;

use serde_json::Value;

use super::common::{NodeKind, OperatorSite, Tree, tree};
use super::operator_parser::find_operators;
use crate::{context::LintContext, rules::CssRule, utils::is_js_whitespace};

const IGNORED_AT_RULES: &[&str] = &[
    "forward",
    "use",
    "at-root",
    "scope",
    "apply",
    "custom-variant",
    "reference",
    "source",
    "theme",
    "utility",
    "variant",
];

crate::define_oxstyle_rule! {
    /// Require single spaces around operators.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/operator-no-unspaced/README.md>
    ///
    /// ### What it does
    ///
    /// Disallow unspaced operators in Sass operations. This rule checks math operators (`+`,
    /// `-`, `/`, `*`, `%`) and comparison operators (`>`, `<`, `!=`, `==`, `>=`, `<=`).
    ///
    /// ### Why is this bad?
    ///
    /// Spacing around operators makes arithmetic expressions easier to read and keeps adjacent
    /// tokens from being misread.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// a { width: 10+1; }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// a { width: 10 * 1; }
    /// ```
    "scss/operator-no-unspaced", style;
    #[derive(Debug, Clone)]
    pub struct ScssOperatorNoUnspaced;
}

impl CssRule for ScssOperatorNoUnspaced {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        (primary?.as_bool() == Some(true)).then_some(Self)
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        let sites = operator_sites(ctx, &tree);
        for site in sites.iter() {
            if !site.before_ok {
                ctx.report(
                    Self::NAME,
                    oxc_css_parser::Span {
                        start: site.start,
                        end: site.end,
                    },
                    format!("Expected single space before \"{}\"", site.symbol),
                );
            }
            if !site.after_ok {
                ctx.report(
                    Self::NAME,
                    oxc_css_parser::Span {
                        start: site.start,
                        end: site.end,
                    },
                    format!("Expected single space after \"{}\"", site.symbol),
                );
            }
        }
    }
}

fn is_ws(byte: u8) -> bool {
    is_js_whitespace(byte as char)
}

fn before_ok(source: &str, segment_start: u32, start: usize) -> bool {
    let bytes = source.as_bytes();
    if start > segment_start as usize
        && bytes[start - 1] == b' '
        && (start < segment_start as usize + 2 || !is_ws(bytes[start - 2]))
    {
        return true;
    }
    let mut index = start;
    while index > segment_start as usize && is_ws(bytes[index - 1]) {
        if bytes[index - 1] == b'\n' {
            return true;
        }
        index -= 1;
    }
    false
}

fn after_ok(source: &str, segment_end: u32, end: usize) -> bool {
    let bytes = source.as_bytes();
    let limit = segment_end as usize;
    if end >= limit || end >= bytes.len() {
        return false;
    }
    let byte = bytes[end];
    if byte == b' ' && (end + 1 >= limit || bytes.get(end + 1).is_none_or(|b| !is_ws(*b))) {
        return true;
    }
    byte == b'\n' || source[end..limit].starts_with("\r\n")
}

pub(super) fn operator_sites<'a>(
    ctx: &mut LintContext<'a>,
    tree: &Tree<'a>,
) -> Arc<[OperatorSite<'a>]> {
    ctx.cached_operator_sites(|| Arc::from(compute_operator_sites(tree)))
}

fn compute_operator_sites<'a>(tree: &Tree<'a>) -> Vec<OperatorSite<'a>> {
    let source = tree.source;
    let mut out = Vec::new();
    for (id, _) in tree.nodes.iter().enumerate().skip(1) {
        match tree.nodes[id].kind {
            NodeKind::Declaration {
                prop,
                prop_span,
                value,
                value_span,
                ..
            } => {
                if prop != "unicode-range" && !is_data_uri(value) {
                    add_span(
                        source,
                        value_span.start,
                        value_span.end,
                        prop.starts_with('$'),
                        &mut out,
                    );
                }
                add_interpolations(source, prop_span.start, prop_span.end, &mut out);
            }
            NodeKind::Rule { selector_span, .. } => {
                add_interpolations(source, selector_span.start, selector_span.end, &mut out);
            }
            NodeKind::AtRule {
                name,
                name_span,
                params_span,
                ..
            } => {
                if IGNORED_AT_RULES.contains(&name) {
                    continue;
                }
                if name == "import" || name == "media" {
                    add_span_masking_urls(
                        source,
                        params_span.start,
                        params_span.end,
                        true,
                        &mut out,
                    );
                } else {
                    add_span(source, params_span.start, params_span.end, true, &mut out);
                }
                add_interpolations(source, name_span.start, name_span.end, &mut out);
            }
            _ => {}
        }
    }
    // Interpolation inside CSS comments.
    let mut pos = 0usize;
    while let Some(rel) = source[pos..].find("/*") {
        let start = pos + rel;
        let Some(end_rel) = source[start + 2..].find("*/") else {
            break;
        };
        let end = start + 2 + end_rel;
        add_interpolations(source, start as u32 + 2, end as u32, &mut out);
        pos = end + 2;
    }
    out.sort_by_key(|site| (site.start, site.end));
    out.dedup_by(|a, b| a.start == b.start && a.end == b.end);
    out
}

fn add_span_masking_urls<'a>(
    source: &'a str,
    start: u32,
    end: u32,
    is_after_colon: bool,
    out: &mut Vec<OperatorSite<'a>>,
) {
    let start_usize = start as usize;
    let end_usize = (end as usize).min(source.len());
    let Some(segment) = source.get(start_usize..end_usize) else {
        return;
    };
    let bytes = segment.as_bytes();
    let mut masked = bytes.to_vec();
    let mut pos = 0usize;
    while pos + 4 <= bytes.len() {
        if bytes[pos..pos + 4].eq_ignore_ascii_case(b"url(") {
            let open = pos + 4;
            let Some(close_rel) = bytes[open..].iter().position(|&b| b == b')') else {
                break;
            };
            let close = open + close_rel;
            let content = &bytes[open..close];
            let quoted = content.first().is_some_and(|b| *b == b'"' || *b == b'\'');
            let has_ws = content.iter().any(|b| b.is_ascii_whitespace());
            if !quoted && !has_ws {
                for byte in &mut masked[open..close] {
                    *byte = b' ';
                }
            }
            pos = close + 1;
        } else {
            pos += 1;
        }
    }
    if masked == bytes {
        add_span(source, start, end, is_after_colon, out);
        return;
    }
    let masked_string = String::from_utf8(masked).unwrap_or_else(|_| segment.to_string());
    for op in find_operators(&masked_string, is_after_colon) {
        let abs_start = start_usize + op.start;
        let abs_end = start_usize + op.end;
        let symbol = &source[abs_start..abs_end];
        out.push(OperatorSite {
            start: abs_start as u32,
            end: abs_end as u32,
            symbol,
            segment_start: start,
            segment_end: end,
            before_ok: before_ok(source, start, abs_start),
            after_ok: after_ok(source, end, abs_end),
        });
    }
}

fn is_data_uri(value: &str) -> bool {
    let bytes = value.as_bytes();
    let Some(pos) = bytes
        .windows(4)
        .position(|window| window.eq_ignore_ascii_case(b"url("))
    else {
        return false;
    };
    let rest = value[pos + 4..].trim_start_matches([' ', '\t', '\n', '\r', '"', '\'']);
    rest.as_bytes()
        .get(..5)
        .is_some_and(|head| head.eq_ignore_ascii_case(b"data:"))
}

fn mask_comments(segment: &str) -> std::borrow::Cow<'_, str> {
    let bytes = segment.as_bytes();
    if !bytes.windows(2).any(|pair| pair == b"/*" || pair == b"//") {
        return std::borrow::Cow::Borrowed(segment);
    }
    let mut masked = bytes.to_vec();
    let mut i = 0usize;
    let mut quote = None;
    while i < bytes.len() {
        let byte = bytes[i];
        if let Some(active_quote) = quote {
            if byte == b'\\' {
                i = (i + 2).min(bytes.len());
                continue;
            }
            if byte == active_quote {
                quote = None;
            }
            i += 1;
            continue;
        }
        if matches!(byte, b'"' | b'\'') {
            quote = Some(byte);
            i += 1;
            continue;
        }
        if byte == b'/' && bytes.get(i + 1) == Some(&b'*') {
            masked[i] = b' ';
            masked[i + 1] = b' ';
            i += 2;
            while i < bytes.len() {
                if bytes[i] == b'*' && bytes.get(i + 1) == Some(&b'/') {
                    masked[i] = b' ';
                    masked[i + 1] = b' ';
                    i += 2;
                    break;
                }
                masked[i] = b' ';
                i += 1;
            }
            continue;
        }
        if byte == b'/'
            && bytes.get(i + 1) == Some(&b'/')
            && i.checked_sub(1)
                .and_then(|prev| bytes.get(prev))
                .is_none_or(|prev| !matches!(prev, b':' | b'('))
        {
            masked[i] = b' ';
            masked[i + 1] = b' ';
            i += 2;
            while i < bytes.len() && bytes[i] != b'\n' && bytes[i] != b'\r' {
                masked[i] = b' ';
                i += 1;
            }
            continue;
        }
        i += 1;
    }
    std::borrow::Cow::Owned(String::from_utf8(masked).unwrap_or_else(|_| segment.to_string()))
}

fn add_span<'a>(
    source: &'a str,
    start: u32,
    end: u32,
    is_after_colon: bool,
    out: &mut Vec<OperatorSite<'a>>,
) {
    let start_usize = start as usize;
    let end_usize = (end as usize).min(source.len());
    if start_usize > end_usize {
        return;
    }
    let Some(segment) = source.get(start_usize..end_usize) else {
        return;
    };
    let masked = mask_comments(segment);
    for op in find_operators(masked.as_ref(), is_after_colon) {
        let abs_start = start_usize + op.start;
        let abs_end = start_usize + op.end;
        let symbol = &source[abs_start..abs_end];
        out.push(OperatorSite {
            start: abs_start as u32,
            end: abs_end as u32,
            symbol,
            segment_start: start,
            segment_end: end,
            before_ok: before_ok(source, start, abs_start),
            after_ok: after_ok(source, end, abs_end),
        });
    }
}

fn add_interpolations<'a>(source: &'a str, start: u32, end: u32, out: &mut Vec<OperatorSite<'a>>) {
    let start_usize = start as usize;
    let end_usize = (end as usize).min(source.len());
    if start_usize >= end_usize {
        return;
    }
    let Some(segment) = source.get(start_usize..end_usize) else {
        return;
    };
    let mut pos = 0usize;
    while let Some(rel) = segment[pos..].find("#{") {
        let open = pos + rel;
        let content_start = open + 2;
        let line_end = segment[content_start..]
            .find(['\n', '\r'])
            .map_or(segment.len(), |rel| content_start + rel);
        let Some(close_rel) = segment[content_start..line_end].find('}') else {
            pos = open + 2;
            continue;
        };
        let close = content_start + close_rel;
        let match_start = start_usize + open;
        let match_end = start_usize + close + 1;
        add_span(source, match_start as u32, match_end as u32, false, out);
        pos = close + 1;
    }
}

crate::impl_rule_runner!(ScssOperatorNoUnspaced, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::mask_comments;
    use crate::tester::{Tester, reject, reject_message};

    const NAME: &str = "scss/operator-no-unspaced";

    #[test]
    fn masks_line_comments_but_keeps_protocol_slashes() {
        let source = "value // 1+2";
        let masked = mask_comments(source);
        assert_eq!(masked.len(), source.len());
        assert!(!masked.contains('+'));
        assert_eq!(
            mask_comments("url(https://example.com/a+b)"),
            "url(https://example.com/a+b)"
        );
        assert_eq!(
            mask_comments("a { /* 1+2 */ color: red; }"),
            "a {           color: red; }"
        );
        assert_eq!(mask_comments("a { color: red; }"), "a { color: red; }");
        let masked = mask_comments("\"// not a comment\" /* x+1 */");
        assert_eq!(masked.len(), "\"// not a comment\" /* x+1 */".len());
        assert!(!masked.contains('+'));
        assert!(!masked.contains("/*"));
        assert_eq!(
            mask_comments("\"escaped \\\" // still string\""),
            "\"escaped \\\" // still string\""
        );
    }

    #[test]
    fn operators_inside_comments_and_urls_are_ignored() {
        Tester::new(
            NAME,
            json!(true),
            [
                "a { width: calc(1px + 2px); // comment 1+2\n }",
                "a { width: 1px + 2px; /* comment 1+2 */ }",
                "a { width: 1px + 2px; }",
                "a { width: 1px + 2px; } /* trailing */",
            ],
            [],
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }

    #[test]
    fn accepted_spacing_and_contexts() {
        let pass = [
            "a { width: 1 +1; }",
            "a { width: s1- +1; }",
            "a { width: 1px +1px; }",
            "a { width: 1px- +1px; }",
            "a { width: #{$var} +1; }",
            ":root { --foo: '{{}}'; }",
            "@font-face { unicode-range: U+26; }",
            "a { width: 1 -1; }",
            "a { width: (1 -1); }",
            "a { width: 1px -1px; }",
            "a { width: 1px - 1px; }",
            "a { width: 10%; }",
            "a { width: 10% 2; }",
            "a { width: 10% -2; }",
            "a { width: 10% - 2; }",
            "a { width: #{$var} %2; }",
            "a { width: $var %#{2}; }",
            "a { width: $var-1; }",
            "a { width: #{$var-1px}; }",
            "a { width: \"10*1\"; }",
            "a { width: '10* 1'; }",
            "@forward \"src/list\" as list-*;",
            "@use \"src/corners\" as *;",
            ".container { @at-root * { color: red; } }",
            ".element { @supports selector(:has(*)) { opacity: 0; } }",
            "@scope([class*=\"my-selector-\"]) { :scope { --d-font-size-base: 14; } }",
            "p>p { color: red; }",
            "p+p { color: red; }",
            "a { background-color: red; }",
            ".class#{1 + 1}name { color: red; }",
            "a { width: 1 --a; }",
            "a { width: 1--a; }",
            "a { width: 1px-- 1px; }",
            "a { width: #fac --#365; }",
            "a { width: $var---; }",
            "a { width: 8px/2px; }",
            "a { width: 8px/2px -5px; }",
            "a { width: 8px/2px -ss; }",
            "a { width: (8px/2px -5); }",
            "a { width: 8px/2px-#{$var}; }",
            "a { width: 8px/2px- $var; }",
            "a { transform: translate(-50%, -$no-ui-slider-height); }",
            "a { width: \"10 \\\" 10*1\"; }",
            "a { width: 1 -\n  a; }",
            "a { width: 1\n- a; }",
            "a { color: attr(data-color type(<color>)); }",
            "a { width: attr(data-size type(<length> | <percentage>)); }",
            "a { width: 10% /2; }",
            "a { width: 10 -1px; }",
        ];
        Tester::new(NAME, json!(true), pass, [])
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn unspaced_operators_are_reported() {
        let fail = [
            reject(
                "a { width: 1+ 1; }",
                None,
                "Expected single space before \"+\"",
                (1, 13, 1, 14),
            ),
            reject_message(
                "a { width: 10px -(1 + 1); }",
                None,
                "Expected single space after \"-\"",
            ),
            reject_message(
                "a { width: (10px)- 1; }",
                None,
                "Expected single space before \"-\"",
            ),
            reject_message(
                "a { width: (10px)/ 1; }",
                None,
                "Expected single space before \"/\"",
            ),
            reject_message(
                "a { width: 10px /(1 + 1); }",
                None,
                "Expected single space after \"/\"",
            ),
            reject_message(
                "a { width: 10* 1; }",
                None,
                "Expected single space before \"*\"",
            ),
            reject_message(
                "a { width: 10 *1; }",
                None,
                "Expected single space after \"*\"",
            ),
            reject_message(
                "a { width: 10 %2; }",
                None,
                "Expected single space after \"%\"",
            ),
            reject_message(
                "a { width: $var% 2; }",
                None,
                "Expected single space before \"%\"",
            ),
            reject_message(
                "a { width: fn()% 2; }",
                None,
                "Expected single space before \"%\"",
            ),
            reject_message(
                "a { width: (10 + 1)% 2; }",
                None,
                "Expected single space before \"%\"",
            ),
            reject_message(
                "a { width: 1  - 1; }",
                None,
                "Expected single space before \"-\"",
            ),
            reject_message(
                "a { width: 1 -  1; }",
                None,
                "Expected single space after \"-\"",
            ),
            reject_message(
                "a { width: $var !=1; }",
                None,
                "Expected single space after \"!=\"",
            ),
            reject_message(
                "a { width: $var< 1; }",
                None,
                "Expected single space before \"<\"",
            ),
            reject_message(
                "a { width: $var >1; }",
                None,
                "Expected single space after \">\"",
            ),
            reject_message(
                "a { width: $var ==1; }",
                None,
                "Expected single space after \"==\"",
            ),
            reject_message(
                "a { width: string== string; }",
                None,
                "Expected single space before \"==\"",
            ),
            reject_message(
                "a { width: string >=1; }",
                None,
                "Expected single space after \">=\"",
            ),
            reject_message(
                "a { width: string <=1; }",
                None,
                "Expected single space after \"<=\"",
            ),
            reject_message(
                "a { width: type($var)< 1; }",
                None,
                "Expected single space before \"<\"",
            ),
            reject_message(
                ".class#{1 +1}name { color: red; }",
                None,
                "Expected single space after \"+\"",
            ),
            reject_message(
                "p { background-#{\"col\" +\"or\"}: red; }",
                None,
                "Expected single space after \"+\"",
            ),
            reject_message(
                "a { width: \"#{10 %1}\"; }",
                None,
                "Expected single space after \"%\"",
            ),
            reject_message(
                "a { width: 1 -\n\n  a+ 1; }",
                None,
                "Expected single space before \"+\"",
            ),
            reject_message(
                "a { width: $var/ 1; }",
                None,
                "Expected single space before \"/\"",
            ),
            reject_message(
                "a { width: 2px/ fn(); }",
                None,
                "Expected single space before \"/\"",
            ),
        ];
        Tester::new(NAME, json!(true), [], fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn at_rule_params_and_media_urls_are_checked() {
        let fail = [
            reject_message(
                "@if $a ==1 { a { color: red; } }",
                None,
                "Expected single space after \"==\"",
            ),
            reject_message(
                "@include foo(1+ 2);",
                None,
                "Expected single space before \"+\"",
            ),
        ];
        Tester::new(NAME, json!(true), [], fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn data_uris_and_ignored_at_rules_are_skipped() {
        let pass = [
            "div { background: url(data:image/png;base64,iVBOR////+LBpLMAA); }",
            "@forward \"foo\" as list-*;",
            "@use \"foo\" as *;",
            "@at-root * { color: red; }",
            "@scope ([class*=\"x\"]) { a { color: red; } }",
            "@apply *:w-full;",
            "@custom-variant dark (&:where(.dark, .dark *));",
            "@reference \"foo\";",
            "@source \"foo\";",
            "@theme(--color-red-500: #ef4444);",
            "@utility foo-*;",
            "@variant foo;",
            "@media screen and (min-width: 10px) { a { color: red; } }",
        ];
        let fail = [reject_message(
            "@media (min-width: calc(1px+ 2px)) { a { color: red; } }",
            None,
            "Expected single space before \"+\"",
        )];
        Tester::new(NAME, json!(true), pass, fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }
}
