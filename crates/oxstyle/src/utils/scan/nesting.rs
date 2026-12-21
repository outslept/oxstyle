//! Nested selector resolution.

use super::skip::skip_escape;

/// Formats the parent selector expression for CSS Nesting substitution, wrapping in `:is(...)`
/// if there are multiple parent selectors or if the single parent selector is complex.
#[must_use]
pub(super) fn format_parent_selector_expr(parents: &[String]) -> Option<String> {
    if parents.is_empty() {
        return None;
    }
    if parents.len() > 1 {
        return Some(format!(":is({})", parents.join(", ")));
    }
    let only = &parents[0];
    if is_complex_selector_str(only) {
        Some(format!(":is({only})"))
    } else {
        Some(only.clone())
    }
}

/// Returns `true` if `selector` parses as a complex selector containing at least one combinator.
#[must_use]
pub(super) fn is_complex_selector_str(selector: &str) -> bool {
    use oxc_css_parser::{Allocator, ParserBuilder, ast::SelectorList};

    let allocator = Allocator::default();
    if let Ok(list) = ParserBuilder::new(&allocator, selector)
        .build()
        .parse::<SelectorList>()
    {
        list.selectors.len() != 1 || list.selectors[0].children.len() > 1
    } else {
        true
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SimpleKind {
    Universal,
    Tag,
    PseudoElement,
    Nesting,
    Id,
    Class,
    Attribute,
    Pseudo,
    Comment,
}

impl SimpleKind {
    /// Sort order from `@csstools/selector-resolve-nested`.
    fn order(self) -> u8 {
        match self {
            Self::Universal => 0,
            Self::Tag => 1,
            Self::PseudoElement => 2,
            Self::Nesting => 3,
            Self::Id => 4,
            Self::Class => 5,
            Self::Attribute => 6,
            Self::Pseudo => 7,
            Self::Comment => 8,
        }
    }
}

#[derive(Clone)]
struct Simple {
    kind: SimpleKind,
    raw: String,
}

#[derive(Clone)]
enum Part {
    Compound(Vec<Simple>),
    Combinator(String),
}

fn is_name_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-') || byte >= 0x80
}

fn scan_ident(raw: &str, mut i: usize) -> usize {
    let bytes = raw.as_bytes();
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            i = skip_escape(raw, i);
        } else if is_name_byte(bytes[i]) {
            i += 1;
        } else {
            break;
        }
    }
    i
}

/// Returns the offset just after the balanced block opening at `open`.
fn skip_balanced(raw: &str, open: usize, open_byte: u8, close_byte: u8) -> usize {
    use crate::utils::text::{skip_comment, skip_quoted};

    let bytes = raw.as_bytes();
    let len = bytes.len();
    let mut i = open + 1;
    let mut depth = 1usize;
    while i < len {
        let b = bytes[i];
        if b == b'\\' {
            i = skip_escape(raw, i);
        } else if b == b'"' || b == b'\'' {
            i = skip_quoted(bytes, i);
        } else if b == b'/' && bytes.get(i + 1) == Some(&b'*') {
            i = skip_comment(bytes, i);
        } else if b == open_byte {
            depth += 1;
            i += 1;
        } else if b == close_byte {
            depth -= 1;
            i += 1;
            if depth == 0 {
                return i;
            }
        } else {
            i += 1;
        }
    }
    len
}

fn scan_simple(raw: &str, start: usize) -> (SimpleKind, usize) {
    let bytes = raw.as_bytes();
    let len = bytes.len();
    match bytes[start] {
        b'&' => (SimpleKind::Nesting, start + 1),
        b'#' => (SimpleKind::Id, scan_ident(raw, start + 1)),
        b'.' => (SimpleKind::Class, scan_ident(raw, start + 1)),
        b'[' => (SimpleKind::Attribute, skip_balanced(raw, start, b'[', b']')),
        b':' => {
            let mut i = start + 1;
            let double_colon = bytes.get(i) == Some(&b':');
            if double_colon {
                i += 1;
            }
            let name_start = i;
            i = scan_ident(raw, i);
            let name = &raw[name_start..i];
            let is_element = double_colon
                || name.eq_ignore_ascii_case("before")
                || name.eq_ignore_ascii_case("after")
                || name.eq_ignore_ascii_case("first-line")
                || name.eq_ignore_ascii_case("first-letter");
            if bytes.get(i) == Some(&b'(') {
                i = skip_balanced(raw, i, b'(', b')');
            }
            (
                if is_element {
                    SimpleKind::PseudoElement
                } else {
                    SimpleKind::Pseudo
                },
                i,
            )
        }
        b'*' => {
            let mut i = start + 1;
            if bytes.get(i) == Some(&b'|') {
                i = scan_ident(raw, i + 1);
            }
            (SimpleKind::Universal, i)
        }
        b'|' => {
            let mut i = start + 1;
            if matches!(bytes.get(i).copied(), Some(b'|' | b'*')) {
                i += 1;
            } else {
                i = scan_ident(raw, i);
            }
            (SimpleKind::Tag, i.min(len))
        }
        _ => {
            let end = scan_ident(raw, start);
            if end == start {
                let step = raw[start..].chars().next().map_or(1, char::len_utf8);
                (SimpleKind::Tag, start + step)
            } else {
                (SimpleKind::Tag, end)
            }
        }
    }
}

fn parse_selector_parts(raw: &str) -> Vec<Part> {
    let bytes = raw.as_bytes();
    let len = bytes.len();
    let mut parts: Vec<Part> = Vec::new();
    let mut current: Vec<Simple> = Vec::new();
    let mut pending_ws = false;
    let mut i = 0usize;
    while i < len {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            if !current.is_empty() {
                pending_ws = true;
            }
            i += 1;
            continue;
        }
        let explicit_combinator = match b {
            b'>' | b'+' | b'~' => Some((b as char).to_string()),
            b'|' if bytes.get(i + 1) == Some(&b'|') => Some("||".to_string()),
            _ => None,
        };
        if let Some(combinator) = explicit_combinator {
            if !current.is_empty() {
                parts.push(Part::Compound(std::mem::take(&mut current)));
            }
            pending_ws = false;
            let width = if combinator == "||" { 2 } else { 1 };
            parts.push(Part::Combinator(combinator));
            i += width;
            continue;
        }
        if pending_ws && !current.is_empty() {
            parts.push(Part::Compound(std::mem::take(&mut current)));
            parts.push(Part::Combinator(" ".to_string()));
        }
        pending_ws = false;
        let (kind, end) = if b == b'/' && bytes.get(i + 1) == Some(&b'*') {
            let end = crate::utils::text::skip_comment(bytes, i).min(len);
            (SimpleKind::Comment, end)
        } else {
            scan_simple(raw, i)
        };
        let end = end.max(i + raw[i..].chars().next().map_or(1, char::len_utf8));
        current.push(Simple {
            kind,
            raw: raw[i..end.min(len)].to_string(),
        });
        i = end.min(len);
    }
    if !current.is_empty() {
        parts.push(Part::Compound(current));
    }
    parts
}

fn sort_compound(tokens: &mut Vec<Simple>) {
    let mut groups: Vec<Vec<Simple>> = Vec::new();
    let mut current: Vec<Simple> = Vec::new();
    for token in tokens.drain(..) {
        if token.kind == SimpleKind::PseudoElement {
            if !current.is_empty() {
                groups.push(std::mem::take(&mut current));
            }
            current.push(token);
            continue;
        }
        if token.kind == SimpleKind::Universal
            && current
                .iter()
                .any(|existing| existing.kind == SimpleKind::Universal)
        {
            continue;
        }
        if token.kind == SimpleKind::Tag
            && current
                .iter()
                .any(|existing| existing.kind == SimpleKind::Tag)
        {
            current.push(Simple {
                kind: SimpleKind::Pseudo,
                raw: format!(":is({})", token.raw),
            });
            continue;
        }
        current.push(token);
    }
    if !current.is_empty() {
        groups.push(current);
    }
    for group in &mut groups {
        group.sort_by_key(|token| token.kind.order());
    }
    *tokens = groups.into_iter().flatten().collect();
}

fn parent_replacement(parent_expr: &str) -> Vec<Simple> {
    let parts = parse_selector_parts(parent_expr);
    if let [Part::Compound(tokens)] = parts.as_slice()
        && !tokens
            .iter()
            .any(|token| token.kind == SimpleKind::PseudoElement)
    {
        return tokens.clone();
    }
    vec![Simple {
        kind: SimpleKind::Pseudo,
        raw: format!(":is({})", parent_expr.trim()),
    }]
}

fn join_parts(parts: &[Part]) -> String {
    let mut out = String::new();
    for part in parts {
        match part {
            Part::Compound(tokens) => {
                for token in tokens {
                    out.push_str(&token.raw);
                }
            }
            Part::Combinator(combinator) => {
                let value = combinator.trim();
                if value.is_empty() {
                    if !out.is_empty() && !out.ends_with(' ') {
                        out.push(' ');
                    }
                } else {
                    if !out.is_empty() && !out.ends_with(' ') {
                        out.push(' ');
                    }
                    out.push_str(value);
                    out.push(' ');
                }
            }
        }
    }
    out.trim().to_string()
}

/// Resolves a single child selector `raw` against `parent_expr` according to
/// CSS Nesting (`@csstools/selector-resolve-nested`), including compound
/// selector sorting and duplicate type/universal handling.
#[must_use]
pub fn resolve_single_nested_selector(raw: &str, parent_expr: &str) -> String {
    let replacement = parent_replacement(parent_expr);
    let parts = parse_selector_parts(raw);
    let has_nesting = parts.iter().any(|part| match part {
        Part::Compound(tokens) => tokens.iter().any(|token| token.kind == SimpleKind::Nesting),
        Part::Combinator(_) => false,
    });
    let mut result: Vec<Part> = Vec::new();
    if !has_nesting {
        result.push(Part::Compound(replacement));
        if !parts.is_empty() {
            let starts_explicit = matches!(
                parts.first(),
                Some(Part::Combinator(combinator)) if !combinator.trim().is_empty()
            );
            if !starts_explicit {
                result.push(Part::Combinator(" ".to_string()));
            }
            result.extend(parts);
        }
    } else {
        for part in parts {
            match part {
                Part::Combinator(combinator) => result.push(Part::Combinator(combinator)),
                Part::Compound(tokens) => {
                    let mut new_tokens = Vec::with_capacity(tokens.len());
                    for token in tokens {
                        if token.kind == SimpleKind::Nesting {
                            new_tokens.extend(replacement.iter().cloned());
                        } else {
                            new_tokens.push(token);
                        }
                    }
                    result.push(Part::Compound(new_tokens));
                }
            }
        }
    }
    for part in &mut result {
        if let Part::Compound(tokens) = part {
            sort_compound(tokens);
        }
    }
    join_parts(&result)
}

/// Resolves each selector in `rule` against `parent_selectors` according to CSS Nesting
/// (`@csstools/selector-resolve-nested`).
#[must_use]
pub fn resolve_nested_rule_selectors(
    rule: &oxc_css_parser::ast::QualifiedRule<'_>,
    parent_selectors: Option<&[String]>,
    source: &str,
) -> Vec<String> {
    let parent_expr = parent_selectors.and_then(format_parent_selector_expr);
    rule.selector
        .selectors
        .iter()
        .map(|sel| {
            let raw = source[sel.span.start as usize..sel.span.end as usize].trim();
            match &parent_expr {
                None => raw.to_string(),
                Some(parent) => resolve_single_nested_selector(raw, parent),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::resolve_single_nested_selector;

    #[test]
    fn resolves_and_sorts_compounds_like_selector_resolve_nested() {
        assert_eq!(resolve_single_nested_selector(".foo &", "a"), ".foo a");
        assert_eq!(resolve_single_nested_selector("&.foo", ".bar"), ".bar.foo");
        assert_eq!(
            resolve_single_nested_selector("&:hover", "a.b"),
            "a.b:hover"
        );
        assert_eq!(
            resolve_single_nested_selector(".x", "a > b"),
            ":is(a > b) .x"
        );
        assert_eq!(resolve_single_nested_selector("&b", "a"), "a:is(b)");
        assert_eq!(resolve_single_nested_selector("&*", "*"), "*");
    }
}
