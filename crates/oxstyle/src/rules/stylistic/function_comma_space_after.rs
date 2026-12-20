//! Requires a single space or disallows whitespace after commas in function arguments
//! (`@stylistic/function-comma-space-after`).
//!
//! This module also hosts the shared machinery for all four `function-comma-*` rules:
//! a direct port of `postcss-value-parser`, the value/comment scanners, the comma
//! checker and the `rereadsAnAddress`/`editsRereadAnAddress` fix guards copied from
//! stylelint-stylistic. The checker works on the declaration's raw value, removes
//! comments only when counting lines, and skips the run owned by the parentheses rules
//! (after the last comma for `after` rules, before the first comma for `before` rules).
//! It also preserves Stylelint's unmatched-quote masking, `/*/` comment reads, bare
//! `url(...)` tokenization, Less inline-comment rewrite when a comma fix welds `//`
//! onto the preceding token, and the guards that refuse fixes which would change how
//! `url(` parentheses parse or move a trailing comma into an inline comment.

use rustc_hash::FxHashSet;
use serde_json::Value;

use super::common::{Expectation, line_break, point, report_charset_warning, span, tree};
use super::max_line_length::{
    AddressSpan, CommentReading, CommentSpan, EscapeSpan, StringSpan, char_at, comment_spans,
    find_escape_spans, find_inline_comment_end, is_css_whitespace_char, is_identifier_code_point,
    next_char_len, read_escaped_character, read_identifier_character, reading_for_syntax,
    skip_block_comment_end, skip_string,
};
use crate::{
    context::LintContext,
    diagnostic::Fix,
    rules::CssRule,
    utils::{OptionMatcher, is_custom_property, options_matches, parse_option_matchers},
};

// ============================================================================
// postcss-value-parser port
// ============================================================================

type PendingTextReport = (usize, String, Option<(usize, usize, String)>);

#[derive(Debug, Clone)]
pub(super) enum ValueKind<'a> {
    Word {
        value: &'a str,
    },
    UnicodeRange {
        value: &'a str,
    },
    String {
        value: &'a str,
        quote: char,
        unclosed: bool,
    },
    Comment {
        value: &'a str,
        unclosed: bool,
    },
    Div {
        value: &'a str,
    },
    Space {
        value: &'a str,
    },
    Function {
        value: &'a str,
        unclosed: bool,
        nodes: Vec<ValueNode<'a>>,
    },
}

#[derive(Debug, Clone)]
pub(super) struct ValueNode<'a> {
    pub kind: ValueKind<'a>,
    pub source_index: usize,
    pub source_end_index: usize,
    pub before: &'a str,
    pub after: &'a str,
}

impl<'a> ValueNode<'a> {
    pub fn is_function(&self) -> bool {
        matches!(self.kind, ValueKind::Function { .. })
    }

    pub fn is_div(&self) -> bool {
        matches!(self.kind, ValueKind::Div { .. })
    }

    pub fn is_space(&self) -> bool {
        matches!(self.kind, ValueKind::Space { .. })
    }

    pub fn is_string(&self) -> bool {
        matches!(self.kind, ValueKind::String { .. })
    }

    pub fn function_name(&self) -> Option<&'a str> {
        match self.kind {
            ValueKind::Function { value, .. } => Some(value),
            _ => None,
        }
    }

    pub fn function_parts(&self) -> Option<(&'a str, &[ValueNode<'a>], bool)> {
        match &self.kind {
            ValueKind::Function {
                value,
                nodes,
                unclosed,
            } => Some((value, nodes, *unclosed)),
            _ => None,
        }
    }

    pub fn word_value(&self) -> Option<&'a str> {
        match self.kind {
            ValueKind::Word { value } => Some(value),
            _ => None,
        }
    }

    pub fn div_value(&self) -> Option<&'a str> {
        match self.kind {
            ValueKind::Div { value } => Some(value),
            _ => None,
        }
    }

    pub fn is_unclosed(&self) -> bool {
        match &self.kind {
            ValueKind::String { unclosed, .. }
            | ValueKind::Comment { unclosed, .. }
            | ValueKind::Function { unclosed, .. } => *unclosed,
            _ => false,
        }
    }
}

#[derive(Clone, Copy)]
enum RawKind<'a> {
    Word(&'a str),
    UnicodeRange(&'a str),
    String {
        value: &'a str,
        quote: char,
        unclosed: bool,
    },
    Comment {
        value: &'a str,
        unclosed: bool,
    },
    Div(&'a str),
    Space(&'a str),
    Function {
        value: &'a str,
        unclosed: bool,
    },
}

struct RawNode<'a> {
    kind: RawKind<'a>,
    source_index: usize,
    source_end_index: usize,
    before: &'a str,
    after: &'a str,
    children: Vec<usize>,
}

fn clamped_slice(text: &str, start: usize, end: usize) -> &str {
    let len = text.len();
    let start = start.min(len);
    let end = end.min(len);
    if start >= end {
        return "";
    }
    text.get(start..end).unwrap_or("")
}

fn is_escaped_at(text: &str, index: usize) -> bool {
    let bytes = text.as_bytes();
    let mut count = 0usize;
    let mut i = index;
    while i > 0 && bytes[i - 1] == b'\\' {
        count += 1;
        i -= 1;
    }
    count % 2 == 1
}

fn find_closing_quote(input: &str, open: usize, quote: char) -> (usize, bool) {
    let max = input.len();
    let mut search = open + 1;
    while search < max {
        let Some(ch) = char_at(input, search) else {
            break;
        };
        if ch == '\\' {
            search += 1;
            if search < max {
                search += next_char_len(input, search).max(1);
            }
            continue;
        }
        if ch == quote {
            return (search, true);
        }
        search += ch.len_utf8();
    }
    (max, false)
}

fn find_unescaped_close_paren(input: &str, from: usize) -> Option<usize> {
    let max = input.len();
    let mut search = from.min(max);
    while search < max {
        let rel = input[search..].find(')')?;
        let idx = search + rel;
        if !is_escaped_at(input, idx) {
            return Some(idx);
        }
        search = idx + 1;
    }
    None
}

/// Port of `postcss-value-parser`'s parser, retaining source spans and the parser's
/// whitespace ownership rules (whitespace before a divider belongs to the divider,
/// whitespace after it is its `after`, and an unquoted `url(...)` takes the special
/// url-token branch).
pub(super) fn parse_value<'a>(input: &'a str) -> Vec<ValueNode<'a>> {
    let max = input.len();
    let mut arena: Vec<RawNode<'a>> = Vec::new();
    let mut root_children: Vec<usize> = Vec::new();
    // First frame is the root (None); other frames hold the function node id.
    let mut stack: Vec<Option<usize>> = vec![None];
    let mut parent_ever_set = false;
    let mut pos = 0usize;
    let mut code = char_at(input, pos);
    let mut name: &'a str = "";
    let mut before: &'a str = "";
    let mut after: &'a str = "";
    let mut balanced = 0usize;

    let append_child = |arena: &mut Vec<RawNode<'a>>,
                        root_children: &mut Vec<usize>,
                        stack: &[Option<usize>],
                        id: usize| {
        match stack.last().copied().flatten() {
            Some(parent) => arena[parent].children.push(id),
            None => root_children.push(id),
        }
    };

    while pos < max {
        let c = code.unwrap_or('\0');
        let is_ws = (c as u32) <= 32;
        if is_ws {
            let mut next = pos;
            loop {
                next += 1;
                let nc = char_at(input, next);
                code = nc;
                if !nc.is_some_and(|ch| (ch as u32) <= 32) {
                    break;
                }
            }
            let token = clamped_slice(input, pos, next);
            let prev_last: Option<RawKind<'a>> = match stack.last().copied().flatten() {
                Some(parent) => arena[parent].children.last().map(|&id| arena[id].kind),
                None => root_children.last().map(|&id| arena[id].kind),
            };
            let current_is_noncalc_function = stack
                .last()
                .and_then(|frame| *frame)
                .and_then(|id| match arena[id].kind {
                    RawKind::Function { value, .. } => Some(value != "calc"),
                    _ => None,
                })
                .unwrap_or(false);
            let code_is_delimiter_before = code == Some(',')
                || code == Some(':')
                || (code == Some('/')
                    && char_at(input, next + 1) != Some('*')
                    && (!parent_ever_set || current_is_noncalc_function));
            if code == Some(')') && balanced > 0 {
                after = token;
            } else if let Some(prev_kind) = prev_last {
                if let RawKind::Div(_) = prev_kind {
                    match stack.last().copied().flatten() {
                        Some(parent) => {
                            let id = *arena[parent]
                                .children
                                .last()
                                .expect("division parent has a child");
                            arena[id].after = token;
                            arena[id].source_end_index += token.len();
                        }
                        None => {
                            let id = *root_children.last().expect("root division has a child");
                            arena[id].after = token;
                            arena[id].source_end_index += token.len();
                        }
                    }
                } else if code_is_delimiter_before {
                    before = token;
                } else {
                    let id = arena.len();
                    let prev_node_created = false;
                    let _ = prev_node_created;
                    arena.push(RawNode {
                        kind: RawKind::Space(token),
                        source_index: pos,
                        source_end_index: next,
                        before: "",
                        after: "",
                        children: Vec::new(),
                    });
                    append_child(&mut arena, &mut root_children, &stack, id);
                }
            } else if code_is_delimiter_before {
                before = token;
            } else {
                let id = arena.len();
                arena.push(RawNode {
                    kind: RawKind::Space(token),
                    source_index: pos,
                    source_end_index: next,
                    before: "",
                    after: "",
                    children: Vec::new(),
                });
                append_child(&mut arena, &mut root_children, &stack, id);
            }
            pos = next;
            code = char_at(input, pos);
        } else if c == '"' || c == '\'' {
            let quote = c;
            let (next, closed) = find_closing_quote(input, pos, quote);
            let value = clamped_slice(input, pos + 1, next);
            let source_end = if closed { next + 1 } else { max };
            let id = arena.len();
            arena.push(RawNode {
                kind: RawKind::String {
                    value,
                    quote,
                    unclosed: !closed,
                },
                source_index: pos,
                source_end_index: source_end,
                before: "",
                after: "",
                children: Vec::new(),
            });
            append_child(&mut arena, &mut root_children, &stack, id);
            pos = if closed { next + 1 } else { max + 1 };
            code = char_at(input, pos);
        } else if c == '/' && char_at(input, pos + 1) == Some('*') {
            let rel = input[pos..].find("*/");
            let id = arena.len();
            if let Some(rel) = rel {
                let next = pos + rel;
                let value = clamped_slice(input, pos + 2, next);
                arena.push(RawNode {
                    kind: RawKind::Comment {
                        value,
                        unclosed: false,
                    },
                    source_index: pos,
                    source_end_index: next + 2,
                    before: "",
                    after: "",
                    children: Vec::new(),
                });
                append_child(&mut arena, &mut root_children, &stack, id);
                pos = next + 2;
            } else {
                let value = clamped_slice(input, pos + 2, max);
                arena.push(RawNode {
                    kind: RawKind::Comment {
                        value,
                        unclosed: true,
                    },
                    source_index: pos,
                    source_end_index: max,
                    before: "",
                    after: "",
                    children: Vec::new(),
                });
                append_child(&mut arena, &mut root_children, &stack, id);
                pos = max + 2;
            }
            code = char_at(input, pos);
        } else if (c == '/' || c == '*')
            && stack
                .last()
                .and_then(|frame| *frame)
                .is_some_and(|id| matches!(arena[id].kind, RawKind::Function { value: "calc", .. }))
        {
            let id = arena.len();
            let token = clamped_slice(input, pos, pos + 1);
            arena.push(RawNode {
                kind: RawKind::Word(token),
                source_index: pos.saturating_sub(before.len()),
                source_end_index: pos + 1,
                before: "",
                after: "",
                children: Vec::new(),
            });
            append_child(&mut arena, &mut root_children, &stack, id);
            pos += 1;
            code = char_at(input, pos);
        } else if c == '/' || c == ',' || c == ':' {
            let id = arena.len();
            let token = clamped_slice(input, pos, pos + 1);
            arena.push(RawNode {
                kind: RawKind::Div(token),
                source_index: pos.saturating_sub(before.len()),
                source_end_index: pos + 1,
                before,
                after: "",
                children: Vec::new(),
            });
            append_child(&mut arena, &mut root_children, &stack, id);
            before = "";
            pos += 1;
            code = char_at(input, pos);
        } else if c == '(' {
            let paren_open_pos = pos;
            let mut next = pos + 1;
            while char_at(input, next).is_some_and(|ch| (ch as u32) <= 32) {
                next += 1;
            }
            let after_open = char_at(input, next);
            let func_before = clamped_slice(input, paren_open_pos + 1, next);
            let func_source_index = pos.saturating_sub(name.len());
            let func_name = name;
            let is_url_special =
                func_name == "url" && after_open != Some('"') && after_open != Some('\'');
            if is_url_special {
                let search = next;
                let (close, unclosed) = if let Some(idx) = find_unescaped_close_paren(input, search)
                {
                    (idx, false)
                } else {
                    (max, true)
                };
                let mut ws = close.min(max);
                loop {
                    if ws == 0 {
                        break;
                    }
                    let Some(ch) = input[..ws].chars().next_back() else {
                        break;
                    };
                    ws -= ch.len_utf8();
                    if (ch as u32) > 32 {
                        break;
                    }
                }
                let ws_end = ws + next_char_len(input, ws).max(1);
                let mut children: Vec<usize> = Vec::new();
                if paren_open_pos < ws && next != ws_end {
                    let word_id = arena.len();
                    arena.push(RawNode {
                        kind: RawKind::Word(clamped_slice(input, next, ws_end)),
                        source_index: next,
                        source_end_index: ws_end,
                        before: "",
                        after: "",
                        children: Vec::new(),
                    });
                    children.push(word_id);
                }
                let func_after = if paren_open_pos < ws {
                    if unclosed && ws_end != close {
                        let space_id = arena.len();
                        arena.push(RawNode {
                            kind: RawKind::Space(clamped_slice(input, ws_end, close)),
                            source_index: ws_end,
                            source_end_index: close,
                            before: "",
                            after: "",
                            children: Vec::new(),
                        });
                        children.push(space_id);
                        ""
                    } else {
                        clamped_slice(input, ws_end, close)
                    }
                } else {
                    ""
                };
                let new_pos = close + 1;
                let func_end = if unclosed { close } else { new_pos };
                let id = arena.len();
                arena.push(RawNode {
                    kind: RawKind::Function {
                        value: func_name,
                        unclosed,
                    },
                    source_index: func_source_index,
                    source_end_index: func_end,
                    before: func_before,
                    after: func_after,
                    children,
                });
                append_child(&mut arena, &mut root_children, &stack, id);
                // Move child ids into parent arena node? The function node is in arena; children
                // are referenced by id. `RawNode::children` already holds them.
                pos = new_pos;
                code = char_at(input, pos);
                name = "";
            } else {
                let id = arena.len();
                arena.push(RawNode {
                    kind: RawKind::Function {
                        value: func_name,
                        unclosed: false,
                    },
                    source_index: func_source_index,
                    source_end_index: next + 1,
                    before: func_before,
                    after: "",
                    children: Vec::new(),
                });
                append_child(&mut arena, &mut root_children, &stack, id);
                balanced += 1;
                stack.push(Some(id));
                parent_ever_set = true;
                pos = next;
                code = char_at(input, pos);
                name = "";
            }
        } else if c == ')' && balanced > 0 {
            pos += 1;
            code = char_at(input, pos);
            if let Some(frame) = stack.last().copied().flatten() {
                arena[frame].after = after;
                arena[frame].source_end_index += after.len();
                arena[frame].source_end_index = pos;
            }
            after = "";
            balanced -= 1;
            stack.pop();
        } else {
            let mut next = pos;
            let mut cur = code;
            loop {
                match cur {
                    Some('\\') => {
                        next += 1;
                        if next < max {
                            next += next_char_len(input, next).max(1);
                        } else {
                            next += 1;
                        }
                    }
                    Some(ch) => next += ch.len_utf8(),
                    None => next += 1,
                }
                cur = char_at(input, next);
                let calc = stack.last().and_then(|frame| *frame).is_some_and(|id| {
                    matches!(arena[id].kind, RawKind::Function { value: "calc", .. })
                });
                let stop = match cur {
                    None => true,
                    Some(ch) => {
                        (ch as u32) <= 32
                            || matches!(ch, '\'' | '"' | ',' | ':' | '/' | '(')
                            || (ch == '*' && calc)
                            || (ch == ')' && balanced > 0)
                    }
                };
                if !(next < max && !stop) {
                    break;
                }
            }
            let token = clamped_slice(input, pos, next);
            let code_after = char_at(input, next);
            code = code_after;
            if code_after == Some('(') {
                name = token;
            } else {
                let is_unicode_range = {
                    let bytes = token.as_bytes();
                    bytes.len() >= 2
                        && (bytes[0] == b'u' || bytes[0] == b'U')
                        && bytes[1] == b'+'
                        && bytes[2..]
                            .iter()
                            .all(|b| b.is_ascii_hexdigit() || matches!(b, b'?' | b'-'))
                };
                let id = arena.len();
                arena.push(RawNode {
                    kind: if is_unicode_range {
                        RawKind::UnicodeRange(token)
                    } else {
                        RawKind::Word(token)
                    },
                    source_index: pos,
                    source_end_index: next,
                    before: "",
                    after: "",
                    children: Vec::new(),
                });
                append_child(&mut arena, &mut root_children, &stack, id);
            }
            pos = next;
        }
    }

    for id in stack.iter().skip(1).flatten() {
        if let RawKind::Function { unclosed, .. } = &mut arena[*id].kind {
            *unclosed = true;
        }
        arena[*id].source_end_index = max;
    }

    fn convert<'a>(arena: &mut Vec<RawNode<'a>>, id: usize) -> ValueNode<'a> {
        let kind = arena[id].kind;
        let source_index = arena[id].source_index;
        let source_end_index = arena[id].source_end_index;
        let before = arena[id].before;
        let after = arena[id].after;
        let children_ids = std::mem::take(&mut arena[id].children);
        let kind = match kind {
            RawKind::Word(value) => ValueKind::Word { value },
            RawKind::UnicodeRange(value) => ValueKind::UnicodeRange { value },
            RawKind::String {
                value,
                quote,
                unclosed,
            } => ValueKind::String {
                value,
                quote,
                unclosed,
            },
            RawKind::Comment { value, unclosed } => ValueKind::Comment { value, unclosed },
            RawKind::Div(value) => ValueKind::Div { value },
            RawKind::Space(value) => ValueKind::Space { value },
            RawKind::Function { value, unclosed } => ValueKind::Function {
                value,
                unclosed,
                nodes: children_ids
                    .into_iter()
                    .map(|child| convert(arena, child))
                    .collect(),
            },
        };
        ValueNode {
            kind,
            source_index,
            source_end_index,
            before,
            after,
        }
    }

    root_children
        .into_iter()
        .map(|id| convert(&mut arena, id))
        .collect()
}

pub(super) fn stringify_node(node: &ValueNode<'_>) -> String {
    let mut out = String::new();
    stringify_node_into(node, &mut out);
    out
}

fn stringify_node_into(node: &ValueNode<'_>, out: &mut String) {
    match &node.kind {
        ValueKind::Word { value }
        | ValueKind::UnicodeRange { value }
        | ValueKind::Space { value } => out.push_str(value),
        ValueKind::String {
            value,
            quote,
            unclosed,
        } => {
            out.push(*quote);
            out.push_str(value);
            if !*unclosed {
                out.push(*quote);
            }
        }
        ValueKind::Comment { value, unclosed } => {
            out.push_str("/*");
            out.push_str(value);
            if !*unclosed {
                out.push_str("*/");
            }
        }
        ValueKind::Div { value } => {
            out.push_str(node.before);
            out.push_str(value);
            out.push_str(node.after);
        }
        ValueKind::Function {
            value,
            unclosed,
            nodes,
        } => {
            out.push_str(value);
            out.push('(');
            out.push_str(node.before);
            for child in nodes {
                stringify_node_into(child, out);
            }
            out.push_str(node.after);
            if !*unclosed {
                out.push(')');
            }
        }
    }
}

pub(super) fn walk_value<'a, F>(nodes: &'a [ValueNode<'a>], f: &mut F)
where
    F: FnMut(&'a ValueNode<'a>, usize, &'a [ValueNode<'a>]) -> bool,
{
    for (index, node) in nodes.iter().enumerate() {
        let descend = f(node, index, nodes);
        if descend
            && let ValueKind::Function {
                nodes: children, ..
            } = &node.kind
        {
            walk_value(children, f);
        }
    }
}

// ============================================================================
// Syntax/comment helpers shared by the stylistic function rules
// ============================================================================

pub(super) fn reading_of(syntax: oxc_css_parser::Syntax) -> CommentReading {
    reading_for_syntax(syntax)
}

pub(super) fn find_comment_span_at(index: usize, spans: &[CommentSpan]) -> Option<CommentSpan> {
    spans
        .iter()
        .copied()
        .find(|span| index >= span.start && index < span.end)
}

pub(super) fn find_comment_span_holding(
    node: &ValueNode<'_>,
    spans: &[CommentSpan],
) -> Option<CommentSpan> {
    find_comment_span_at(node.source_index, spans)
}

pub(super) fn without_comments(text: &str, spans: &[CommentSpan]) -> String {
    let mut kept = String::new();
    let mut index = 0usize;
    for span in spans {
        let Some(rest) = text.get(span.end..) else {
            continue;
        };
        if let Some(first) = rest.chars().next()
            && !crate::utils::is_js_whitespace(first)
        {
            continue;
        }
        // trailing spaces before start (only ASCII spaces)
        let prefix = &text[..span.start.min(text.len())];
        let spaces = prefix.len() - prefix.trim_end_matches(' ').len();
        let start = span.start.saturating_sub(spaces);
        if start < index {
            continue;
        }
        kept.push_str(&text[index..start]);
        index = span.end;
    }
    kept.push_str(text.get(index..).unwrap_or(""));
    kept
}

pub(super) fn hide_false_inline_comments(text: &str, spans: &[CommentSpan]) -> String {
    if !text.contains("//") {
        return text.to_owned();
    }
    let openings: FxHashSet<usize> = spans.iter().map(|span| span.start).collect();
    let bytes = text.as_bytes();
    let mut out: Option<Vec<u8>> = None;
    let mut index = 0usize;
    while index + 1 < bytes.len() {
        if bytes[index] == b'/'
            && bytes[index + 1] == b'/'
            && !openings.contains(&index)
            && !openings.contains(&(index + 1))
        {
            let vec = out.get_or_insert_with(|| bytes.to_vec());
            vec[index + 1] = b'?';
        }
        index += 1;
    }
    match out {
        Some(vec) => String::from_utf8(vec).unwrap_or_else(|_| text.to_owned()),
        None => text.to_owned(),
    }
}

pub(super) fn mask_escapes(text: &str, spans: &[EscapeSpan], terminator_stays: bool) -> String {
    if spans.is_empty() {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len());
    let mut index = 0usize;
    for span in spans {
        if span.start < index || span.end > text.len() || span.start > text.len() {
            continue;
        }
        let part = &text[span.start..span.end];
        let terminator_len = if part.len() > 2 {
            let bytes = part.as_bytes();
            let mut skip = 0usize;
            if bytes.ends_with(b"\r\n") {
                skip = 2;
            } else if bytes
                .last()
                .is_some_and(|b| matches!(*b, b' ' | b'\t' | b'\n' | b'\r' | 0x0c))
            {
                skip = 1;
            }
            skip
        } else {
            0
        };
        let terminator = &part[part.len() - terminator_len..];
        let terminator_has_break = terminator.contains('\n') || terminator.contains('\r');
        let kept = if terminator_stays || terminator_has_break {
            terminator
        } else {
            ""
        };
        out.push_str(&text[index..span.start]);
        for _ in 0..(part.len() - kept.len()) {
            out.push('x');
        }
        out.push_str(kept);
        index = span.end;
    }
    out.push_str(&text[index.min(text.len())..]);
    out
}

fn is_only_css_whitespace(input: &str) -> bool {
    input.chars().all(is_css_whitespace_char)
}

pub(super) fn names_an_address(name: &str) -> bool {
    let mut index = 0usize;
    for letter in "url".chars() {
        let (character, end) = read_identifier_character(name, index);
        match character {
            Some(c) if c.to_ascii_lowercase() == letter => index = end,
            _ => return false,
        }
    }
    index == name.len()
}

pub(super) fn joins_the_name(text: &str, reading: CommentReading) -> bool {
    let Some(last) = text.chars().next_back() else {
        return false;
    };
    if matches!(
        last,
        '\t' | '\n'
            | '\u{0c}'
            | '\r'
            | ' '
            | '"'
            | '\''
            | '('
            | ')'
            | ':'
            | ';'
            | '['
            | ']'
            | '{'
            | '}'
    ) {
        return false;
    }
    if let Some(before) = text.strip_suffix("*/") {
        // A complete block comment at the end does not join the name. Simplify the
        // upstream tokenizer check: only treat an unterminated/partial `*/` as text.
        if before.contains("/*") {
            return false;
        }
    }
    let before_last = &text[..text.len() - last.len_utf8()];
    let bytes = before_last.as_bytes();
    let mut backslashes = 0usize;
    let mut i = bytes.len();
    while i > 0 && bytes[i - 1] == b'\\' {
        backslashes += 1;
        i -= 1;
    }
    if backslashes % 2 == 1 {
        return false;
    }
    if reading.tokenizes && last == ',' {
        let mut at_word = false;
        for c in text.chars().rev() {
            if c == '@' {
                at_word = true;
                break;
            }
            if matches!(
                c,
                '\t' | '\n'
                    | '\u{0c}'
                    | '\r'
                    | ' '
                    | '"'
                    | '#'
                    | '\''
                    | '('
                    | ')'
                    | '/'
                    | ';'
                    | '['
                    | '\\'
                    | ']'
                    | '{'
                    | '}'
            ) {
                break;
            }
        }
        return at_word;
    }
    true
}

fn value_parser_word_end(c: char) -> bool {
    let allowed = c == '!'
        || matches!(c, '#'..='&')
        || matches!(c, '*' | '+' | '-' | '.')
        || c.is_ascii_digit()
        || {
            let u = c as u32;
            (59..=0xFFFF).contains(&u)
        };
    !allowed
}

pub(super) fn lengthens_the_name(text: &str, reading: CommentReading) -> bool {
    !reading.tokenizes
        && joins_the_name(text, reading)
        && text.chars().next_back().is_some_and(value_parser_word_end)
}

pub(super) fn read_call_name<'a>(
    node: &ValueNode<'a>,
    index: usize,
    siblings: &'a [ValueNode<'a>],
) -> (String, usize) {
    let mut name = node.function_name().unwrap_or("").to_owned();
    let mut source_index = node.source_index;
    let mut at = index;
    while at >= 2 {
        at -= 2;
        let space = match siblings.get(at + 1) {
            Some(space) if space.is_space() => match space.kind {
                ValueKind::Space { value } => value,
                _ => "",
            },
            _ => break,
        };
        let is_hex_terminator = space == "\r\n"
            || (space.len() == 1
                && space
                    .as_bytes()
                    .first()
                    .is_some_and(|b| matches!(*b, b' ' | b'\t' | b'\n' | b'\r' | 0x0c)));
        if !is_hex_terminator {
            break;
        }
        let Some(word) = siblings.get(at) else {
            break;
        };
        let Some(word_value) = word.word_value() else {
            break;
        };
        if !ends_in_open_hex_escape(word_value) {
            break;
        }
        name = format!("{word_value}{space}{name}");
        source_index = word.source_index;
        if at == 0 {
            break;
        }
    }
    (name, source_index)
}

fn ends_in_open_hex_escape(word: &str) -> bool {
    let Some(backslash) = word.rfind('\\') else {
        return false;
    };
    let rest = &word[backslash + 1..];
    !rest.is_empty() && rest.len() <= 6 && rest.bytes().all(|b| b.is_ascii_hexdigit())
}

fn read_name_in_word(name: &str) -> &str {
    let mut interpolations = 0usize;
    let mut ended = false;
    let mut previous = '\0';
    let mut opening = 0usize;
    let mut index = 0usize;
    while index < name.len() {
        let Some(character) = char_at(name, index) else {
            break;
        };
        if character == '\\' {
            index = read_identifier_character(name, index).1.max(index + 1);
            previous = '\0';
            continue;
        }
        if character == '}' && interpolations > 0 && !ended {
            interpolations -= 1;
        } else {
            if character == '{' && (previous == '#' || previous == '@') {
                interpolations += 1;
            }
            if character == '}' {
                ended = true;
            }
            if !is_identifier_code_point(character) && character != '#' && character != '@' {
                opening = index + character.len_utf8();
            }
        }
        previous = character;
        index += character.len_utf8();
    }
    name.get(opening..).unwrap_or("")
}

pub(super) fn opens_an_address<'a>(
    node: &ValueNode<'a>,
    index: usize,
    siblings: &'a [ValueNode<'a>],
) -> bool {
    if !node.is_function() {
        return false;
    }
    let (name, _) = read_call_name(node, index, siblings);
    names_an_address(read_name_in_word(&name))
}

pub(super) fn quotes_its_address(node: &ValueNode<'_>, opening: Option<&str>) -> bool {
    let Some((_, children, _)) = node.function_parts() else {
        return false;
    };
    let Some(first) = children.first() else {
        return false;
    };
    if !first.is_string() {
        return false;
    }
    is_only_css_whitespace(opening.unwrap_or(node.before))
}

pub(super) fn is_standard_syntax_function<'a>(
    node: &ValueNode<'a>,
    index: Option<usize>,
    siblings: Option<&'a [ValueNode<'a>]>,
) -> bool {
    let Some(name) = node.function_name() else {
        return false;
    };
    if name.is_empty() {
        return false;
    }
    if name.starts_with("#{") || name.starts_with("${") || name.starts_with('`') {
        return false;
    }
    if let (Some(index), Some(siblings)) = (index, siblings) {
        let (welded, _) = read_call_name(node, index, siblings);
        if welded.starts_with("#{") || welded.starts_with("${") || welded.starts_with('`') {
            return false;
        }
    }
    true
}

pub(super) fn split_space_nodes_at_words(nodes: &mut Vec<ValueNode<'_>>) {
    for node in nodes.iter_mut() {
        let ValueKind::Function { .. } = node.kind else {
            continue;
        };
        let ValueKind::Function {
            value,
            nodes: ref mut children,
            ..
        } = node.kind
        else {
            unreachable!()
        };
        let _ = value;
        let old_children = std::mem::take(children);
        let mut pieces: Vec<ValueNode<'_>> = Vec::new();
        for child in old_children {
            match child.kind {
                ValueKind::Space { value } => {
                    pieces.extend(split_space_value(value, child.source_index));
                }
                _ => pieces.push(child),
            }
        }
        let before_run_len = leading_css_whitespace_len(node.before);
        if before_run_len != node.before.len() {
            let _before_run = &node.before[..before_run_len];
            let before_index = node.source_index + node.name_len() + 1;
            let mut before_pieces = split_space_value(
                &node.before[before_run_len..],
                before_index + before_run_len,
            );
            if pieces.is_empty()
                && !node.is_unclosed()
                && let Some(last) = before_pieces.last()
                && let ValueKind::Space { value } = last.kind
            {
                before_pieces.pop();
                node.after = value;
            }
            before_pieces.extend(pieces);
            pieces = before_pieces;
            node.before = &node.before[..before_run_len];
        }
        let after_run_len = trailing_css_whitespace_len(node.after);
        if after_run_len != node.after.len() {
            let after_run = &node.after[node.after.len() - after_run_len..];
            let after_start = node
                .source_end_index
                .saturating_sub(1)
                .saturating_sub(node.after.len());
            let rest_len = node.after.len() - after_run_len;
            let rest = &node.after[..rest_len];
            pieces.extend(split_space_value(rest, after_start));
            node.after = after_run;
        }
        if let ValueKind::Function {
            nodes: ref mut children,
            ..
        } = node.kind
        {
            *children = pieces;
            split_space_nodes_at_words(children);
        }
    }
}

impl ValueNode<'_> {
    fn name_len(&self) -> usize {
        self.function_name().map_or(0, str::len)
    }
}

fn leading_css_whitespace_len(text: &str) -> usize {
    text.bytes()
        .take_while(|b| matches!(*b, b' ' | b'\t' | b'\n' | b'\r' | 0x0c))
        .count()
}

fn trailing_css_whitespace_len(text: &str) -> usize {
    text.bytes()
        .rev()
        .take_while(|b| matches!(*b, b' ' | b'\t' | b'\n' | b'\r' | 0x0c))
        .count()
}

fn split_space_value<'a>(text: &'a str, source_index: usize) -> Vec<ValueNode<'a>> {
    let mut pieces = Vec::new();
    let mut index = 0usize;
    while index < text.len() {
        let rest = &text[index..];
        let run = rest
            .bytes()
            .take_while(|b| matches!(*b, b' ' | b'\t' | b'\n' | b'\r' | 0x0c))
            .count();
        let start = source_index + index;
        if run == 0 {
            let word_len = rest
                .bytes()
                .take_while(|b| !matches!(*b, b' ' | b'\t' | b'\n' | b'\r' | 0x0c))
                .count();
            let word_len = if word_len == 0 {
                rest.len().min(1)
            } else {
                word_len
            };
            pieces.push(ValueNode {
                kind: ValueKind::Word {
                    value: &rest[..word_len],
                },
                source_index: start,
                source_end_index: start + word_len,
                before: "",
                after: "",
            });
            index += word_len;
        } else {
            pieces.push(ValueNode {
                kind: ValueKind::Space {
                    value: &rest[..run],
                },
                source_index: start,
                source_end_index: start + run,
                before: "",
                after: "",
            });
            index += run;
        }
    }
    pieces
}

pub(super) fn hide_quotes_in_comments(text: &str, spans: &[CommentSpan]) -> String {
    if spans.is_empty() {
        return text.to_owned();
    }
    let mut masked = text.to_owned();
    loop {
        let mut leaking: Vec<usize> = Vec::new();
        let parsed = parse_value(&masked);
        walk_value(&parsed, &mut |node, _idx, _siblings| {
            if node.is_string()
                && let Some(span) = find_comment_span_at(node.source_index, spans)
                && node.source_end_index > span.end
            {
                leaking.push(node.source_index);
            }
            true
        });
        if leaking.is_empty() {
            break;
        }
        let mut bytes = masked.into_bytes();
        for index in leaking {
            if index < bytes.len() {
                bytes[index] = b'?';
            }
        }
        masked = String::from_utf8(bytes).unwrap_or_else(|_| text.to_owned());
    }
    masked
}

fn find_url_token_end_local(
    text: &str,
    index: usize,
    previous_step: Option<usize>,
    reading: CommentReading,
) -> usize {
    let open_index = index + 3;
    if open_index >= text.len() {
        return index;
    }
    let ends_token = match previous_step {
        None => true,
        Some(step) => match char_at(text, step) {
            None => true,
            Some(ch) => {
                crate::utils::is_js_whitespace(ch)
                    || matches!(ch, ',' | '(' | ')' | '[' | ']' | '}' | '"' | '\'')
                    || (ch == '/' && char_at(text, step + 1) == Some('*'))
                    || (ch == '\\' && char_at(text, step + 1) != Some('/'))
            }
        },
    };
    let opens_url_token = reading.tokenizes
        && text[index..].starts_with("url(")
        && ends_token
        && !matches!(char_at(text, open_index + 1), Some('"' | '\''));
    if !opens_url_token {
        return index;
    }
    let mut depth = 0i32;
    let mut position = open_index;
    while position < text.len() {
        let Some(character) = char_at(text, position) else {
            break;
        };
        if character == '\\' {
            position += 2;
            continue;
        }
        if character == '"' || character == '\'' {
            position = skip_string(text, position);
            continue;
        }
        if character == '/' && char_at(text, position + 1) == Some('*') {
            position = skip_block_comment_end(text, position);
            continue;
        }
        if character == '(' {
            depth += 1;
        } else if character == ')' {
            depth -= 1;
        }
        if depth == 0 {
            break;
        }
        position += character.len_utf8();
    }
    let end = (position + 1).min(text.len());
    let slice = text.get(open_index..end).unwrap_or("");
    let holds_brace = slice.contains('{') || slice.contains('}');
    if holds_brace && depth == 0 && !has_open_interpolation_before(text, index) {
        end
    } else if holds_brace {
        index
    } else {
        end
    }
}

fn has_open_interpolation_before(text: &str, index: usize) -> bool {
    let bytes = text.as_bytes();
    let mut depth = 0usize;
    let mut at = index;
    while at > 0 {
        at -= 1;
        if bytes[at] == b'}' {
            depth += 1;
        } else if bytes[at] == b'{' && at > 0 && bytes[at - 1] == b'#' {
            if depth == 0 {
                return true;
            }
            depth -= 1;
        }
    }
    false
}

fn skip_string_in_url_token(text: &str, index: usize, url_token_end: usize) -> usize {
    let end = skip_string(text, index);
    if index < url_token_end {
        end.min(url_token_end)
    } else {
        end
    }
}

fn read_address_local(
    text: &str,
    open_index: usize,
    name: &str,
    reading: CommentReading,
) -> (
    bool,
    usize,
    Vec<CommentSpan>,
    Vec<StringSpan>,
    Vec<EscapeSpan>,
) {
    // Quoted address: JS whitespace followed by a quotation mark.
    let mut probe = open_index;
    while let Some(c) = char_at(text, probe) {
        if crate::utils::is_js_whitespace(c) {
            probe += c.len_utf8();
        } else {
            break;
        }
    }
    if matches!(char_at(text, probe), Some('"' | '\'')) {
        return (true, probe, Vec::new(), Vec::new(), Vec::new());
    }
    let is_sass_code = reading.tokenizes && !reads_as_sass_address(text, open_index, reading);
    let reads_block_comments = is_sass_code || tokenizes_as_code(text, open_index, name, reading);
    let reads_inline_comments = is_sass_code && reading.spells;
    let mut comments: Vec<CommentSpan> = Vec::new();
    let mut strings: Vec<StringSpan> = Vec::new();
    let mut escapes: Vec<EscapeSpan> = Vec::new();
    let mut index = open_index;
    while index < text.len() && char_at(text, index) != Some(')') {
        if char_at(text, index) == Some('\\') {
            let escaped = read_escaped_character(text, index, None);
            if escaped.0.is_some() {
                escapes.push(EscapeSpan {
                    start: index,
                    end: escaped.1.min(text.len()),
                });
            }
            if is_sass_code && char_at(text, index + 1) == Some(')') {
                index += 1;
            } else {
                index = escaped.1.max(index + 1);
            }
            continue;
        }
        if reading.tokenizes
            && char_at(text, index) == Some('#')
            && char_at(text, index + 1) == Some('{')
        {
            let mut local_comments: Vec<CommentSpan> = Vec::new();
            let mut local_escapes: Vec<EscapeSpan> = Vec::new();
            if let Some(next) = skip_interpolation_local(
                text,
                index,
                reading,
                reads_block_comments,
                reads_inline_comments,
                &mut local_comments,
                &mut local_escapes,
            ) {
                comments.extend(local_comments);
                escapes.extend(local_escapes);
                index = next;
            } else {
                index += 1;
            }
            continue;
        }
        let Some(character) = char_at(text, index) else {
            break;
        };
        if reads_block_comments && (character == '"' || character == '\'') {
            let end = skip_string(text, index);
            if end > text.len() {
                index += character.len_utf8();
            } else {
                strings.push(AddressSpan { start: index, end });
                index = end;
            }
        } else if reads_block_comments && character == '/' && char_at(text, index + 1) == Some('*')
        {
            let end = skip_block_comment_end(text, index);
            comments.push(CommentSpan {
                start: index,
                end,
                is_inline: false,
            });
            index = end;
        } else if reads_inline_comments && character == '/' && char_at(text, index + 1) == Some('/')
        {
            let end = find_inline_comment_end(text, index, reading);
            comments.push(CommentSpan {
                start: index,
                end,
                is_inline: true,
            });
            index = end;
        } else {
            index += character.len_utf8();
        }
    }
    (false, index.min(text.len()), comments, strings, escapes)
}

fn reads_as_sass_address(text: &str, open_index: usize, reading: CommentReading) -> bool {
    let mut index = open_index;
    while let Some(c) = char_at(text, index) {
        if crate::utils::is_js_whitespace(c) {
            index += c.len_utf8();
        } else {
            break;
        }
    }
    while index < text.len() {
        let Some(character) = char_at(text, index) else {
            break;
        };
        if character == ')' {
            return true;
        }
        if character == '\\' {
            let (_, end) = read_escaped_character(text, index, None);
            let mut next = end;
            if end >= 2 && &text.as_bytes()[end - 2..end] == b"\r\n" {
                next = end - 1;
            }
            index = next.max(index + 1);
        } else if character == '#' && char_at(text, index + 1) == Some('{') {
            index = skip_interpolation_local(
                text,
                index,
                reading,
                false,
                false,
                &mut Vec::new(),
                &mut Vec::new(),
            )
            .unwrap_or(text.len());
        } else if crate::utils::is_js_whitespace(character) {
            while let Some(c) = char_at(text, index) {
                if crate::utils::is_js_whitespace(c) {
                    index += c.len_utf8();
                } else {
                    break;
                }
            }
            return index == text.len() || char_at(text, index) == Some(')');
        } else if sass_url_code_point(character) {
            index += character.len_utf8();
        } else {
            return false;
        }
    }
    true
}

fn sass_url_code_point(c: char) -> bool {
    matches!(c, '!' | '#' | '%' | '&') || ('*'..='~').contains(&c) || c as u32 >= 0x80
}

fn tokenizes_as_code(text: &str, open_index: usize, name: &str, reading: CommentReading) -> bool {
    if char_at(text, open_index).is_some_and(is_css_whitespace_char) {
        return true;
    }
    if !reading.tokenizes && name != "url" {
        return true;
    }
    if !reading.tokenizes {
        let prefix_end = open_index.saturating_sub(1).saturating_sub(name.len());
        let prefix = text.get(..prefix_end).unwrap_or("");
        return joins_the_name(prefix, reading);
    }
    false
}

fn skip_interpolation_local(
    text: &str,
    open_index: usize,
    reading: CommentReading,
    record_block: bool,
    record_inline: bool,
    comments: &mut Vec<CommentSpan>,
    escapes: &mut Vec<EscapeSpan>,
) -> Option<usize> {
    let mut depth = 0usize;
    let mut index = open_index + 1;
    let mut found_escapes: Vec<EscapeSpan> = Vec::new();
    let mut found_comments: Vec<CommentSpan> = Vec::new();
    while index < text.len() {
        let Some(character) = char_at(text, index) else {
            break;
        };
        if character == '\\' {
            let escaped = read_escaped_character(text, index, None);
            if escaped.0.is_some() {
                found_escapes.push(EscapeSpan {
                    start: index,
                    end: escaped.1.min(text.len()),
                });
            }
            index = escaped.1.max(index + 1);
        } else if character == '"' || character == '\'' {
            let quote = character;
            index += character.len_utf8();
            while index < text.len() {
                let Some(c) = char_at(text, index) else { break };
                if c == quote {
                    index += c.len_utf8();
                    break;
                }
                if c == '\\' {
                    index += 1;
                    if index < text.len() {
                        index += next_char_len(text, index);
                    }
                } else {
                    index += c.len_utf8();
                }
            }
        } else if character == '/' && matches!(char_at(text, index + 1), Some('*' | '/')) {
            let is_inline = char_at(text, index + 1) == Some('/');
            let end = if is_inline {
                find_inline_comment_end(text, index, reading)
            } else {
                skip_block_comment_end(text, index)
            };
            if (is_inline && record_inline) || (!is_inline && record_block) {
                found_comments.push(CommentSpan {
                    start: index,
                    end,
                    is_inline,
                });
            }
            index = end;
        } else if character == '{' {
            depth += 1;
            index += 1;
        } else if character == '}' {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                comments.extend(found_comments);
                escapes.extend(found_escapes);
                return Some(index + 1);
            }
            index += 1;
        } else {
            index += character.len_utf8();
        }
    }
    None
}

fn skip_url(
    text: &str,
    open_index: usize,
    behind_identifier: bool,
    reading: CommentReading,
    comments: &mut Vec<CommentSpan>,
    addresses: &mut Vec<AddressSpan>,
    strings: &mut Vec<StringSpan>,
    escapes: &mut Vec<EscapeSpan>,
) -> usize {
    if behind_identifier || lengthens_the_name(&text[..open_index.min(text.len())], reading) {
        return open_index;
    }
    let behind_name = skip_url_name(text, open_index);
    if behind_name == open_index {
        return open_index;
    }
    let name = &text[open_index..behind_name - 1];
    let (is_quoted, index, address_comments, address_strings, address_escapes) =
        read_address_local(text, behind_name, name, reading);
    if is_quoted {
        let end = skip_string(text, index);
        strings.push(AddressSpan {
            start: index,
            end: end.min(text.len()),
        });
        push_quoted_address(text, index, end, addresses);
        return end;
    }
    let (start, end) = bare_address_room(text, behind_name, index, &address_comments);
    comments.extend(address_comments);
    strings.extend(address_strings);
    escapes.extend(address_escapes);
    push_bare_address(text, start, end, addresses);
    index + 1
}

fn skip_url_name(text: &str, open_index: usize) -> usize {
    let mut index = open_index;
    for _ in 0..3 {
        index = read_identifier_character(text, index).1;
        if index > text.len() {
            return open_index;
        }
    }
    if char_at(text, index) != Some('(') {
        return open_index;
    }
    if names_an_address(&text[open_index..index]) {
        index + 1
    } else {
        open_index
    }
}

fn bare_address_room(
    text: &str,
    open_index: usize,
    address_index: usize,
    comments: &[CommentSpan],
) -> (usize, usize) {
    let mut start = open_index;
    for comment in comments {
        if !is_only_css_whitespace(text.get(start..comment.start.min(text.len())).unwrap_or("")) {
            return (start, comment.start);
        }
        start = comment.end;
    }
    (start, address_index)
}

fn trailing_whitespace_length(text: &str) -> usize {
    let bytes = text.as_bytes();
    let mut run = 0usize;
    let mut i = bytes.len();
    while i > 0 && is_css_whitespace_char(bytes[i - 1] as char) {
        run += 1;
        i -= 1;
    }
    if run == 0 {
        return 0;
    }
    let run_start = bytes.len() - run;
    let head = &text[..run_start];
    let hb = head.as_bytes();
    let escape = {
        let mut k = hb.len();
        while k > 0 && hb[k - 1].is_ascii_hexdigit() {
            k -= 1;
        }
        let digits = hb.len() - k;
        if digits > 0 && digits <= 6 && k > 0 && hb[k - 1] == b'\\' {
            Some(k - 1)
        } else if hb.last() == Some(&b'\\') {
            Some(hb.len() - 1)
        } else {
            None
        }
    };
    let Some(open_index) = escape else {
        return run;
    };
    let mut backslashes = 0usize;
    let mut at = open_index;
    loop {
        if hb.get(at).copied() != Some(b'\\') {
            break;
        }
        backslashes += 1;
        if at == 0 {
            break;
        }
        at -= 1;
    }
    if backslashes.is_multiple_of(2) {
        return run;
    }
    let end = read_identifier_character(text, open_index).1;
    run - end.saturating_sub(run_start)
}

fn push_bare_address(
    text: &str,
    open_index: usize,
    close_index: usize,
    addresses: &mut Vec<AddressSpan>,
) {
    let held = text
        .get(open_index..close_index.min(text.len()))
        .unwrap_or("");
    let bytes = held.as_bytes();
    let mut leading = 0usize;
    while leading < bytes.len() && is_css_whitespace_char(bytes[leading] as char) {
        leading += 1;
    }
    let start = open_index + leading;
    let trailing = trailing_whitespace_length(held);
    let end = close_index.saturating_sub(trailing);
    if start < end && !text[start..end].contains('\n') {
        addresses.push(AddressSpan { start, end });
    }
}

fn push_quoted_address(
    text: &str,
    open_index: usize,
    end: usize,
    addresses: &mut Vec<AddressSpan>,
) {
    if end <= text.len() && !text[open_index..end.min(text.len())].contains('\n') {
        addresses.push(AddressSpan {
            start: open_index,
            end,
        });
    }
}

pub(super) fn scan_comments_and_addresses(
    text: &str,
    reading: CommentReading,
) -> (
    Vec<CommentSpan>,
    Vec<AddressSpan>,
    Vec<StringSpan>,
    Vec<EscapeSpan>,
) {
    let mut spans: Vec<CommentSpan> = Vec::new();
    let mut addresses: Vec<AddressSpan> = Vec::new();
    let mut strings: Vec<StringSpan> = Vec::new();
    let mut escapes: Vec<EscapeSpan> = Vec::new();
    let mut index = 0usize;
    let mut behind_identifier = false;
    let mut previous_step: Option<usize> = None;
    let mut url_token_end = 0usize;
    while index < text.len() {
        let Some(character) = char_at(text, index) else {
            break;
        };
        let next = char_at(text, index + character.len_utf8());
        let mut step = index;
        if character == '\\' {
            let behind_url = skip_url(
                text,
                index,
                behind_identifier,
                reading,
                &mut spans,
                &mut addresses,
                &mut strings,
                &mut escapes,
            );
            if behind_url == index {
                let escaped = read_escaped_character(
                    text,
                    index,
                    if index < url_token_end {
                        None
                    } else {
                        Some(reading)
                    },
                );
                if escaped.0.is_some() {
                    escapes.push(EscapeSpan {
                        start: index,
                        end: escaped.1.min(text.len()),
                    });
                }
                index = escaped.1.max(index + 1);
                behind_identifier = escaped.0.is_some();
            } else {
                step = behind_url.saturating_sub(1);
                index = behind_url;
                behind_identifier = false;
            }
        } else if character == '"' || character == '\'' {
            let end = skip_string_in_url_token(text, index, url_token_end);
            strings.push(AddressSpan {
                start: index,
                end: end.min(text.len()),
            });
            index = end;
            behind_identifier = false;
        } else if character == 'u' || character == 'U' {
            url_token_end = url_token_end.max(find_url_token_end_local(
                text,
                index,
                previous_step,
                reading,
            ));
            let behind_url = skip_url(
                text,
                index,
                behind_identifier,
                reading,
                &mut spans,
                &mut addresses,
                &mut strings,
                &mut escapes,
            );
            if behind_url == index {
                index += character.len_utf8();
                behind_identifier = true;
            } else {
                step = behind_url.saturating_sub(1);
                index = behind_url;
                behind_identifier = false;
            }
        } else if character == '/' && next == Some('*') {
            let close_index = text[index + 2..].find("*/").map(|rel| index + 2 + rel);
            let end = close_index.map_or(text.len(), |idx| idx + 2);
            spans.push(CommentSpan {
                start: index,
                end,
                is_inline: false,
            });
            index = end;
            behind_identifier = false;
        } else if character == '/' && next == Some('/') && reading.spells {
            let end = find_inline_comment_end(text, index, reading);
            spans.push(CommentSpan {
                start: index,
                end,
                is_inline: true,
            });
            index = end;
            behind_identifier = false;
        } else {
            behind_identifier = character == '}' || is_identifier_code_point(character);
            index += character.len_utf8();
        }
        previous_step = Some(step);
    }
    (spans, addresses, strings, escapes)
}

pub(super) fn ends_with_inline_comment(text: &str, reading: CommentReading) -> bool {
    if !reading.spells {
        return false;
    }
    // Trim trailing tokenizer whitespace.
    let trimmed = text.trim_end_matches([' ', '\t', '\n', '\r', '\u{0c}']);
    let spans = comment_spans(trimmed, reading);
    spans
        .last()
        .is_some_and(|span| span.is_inline && span.end == trimmed.len())
}

pub(super) fn moves_end_into_inline_comment(
    standing_text: &str,
    fixed_text: &str,
    reading: CommentReading,
) -> bool {
    !ends_with_inline_comment(standing_text, reading)
        && ends_with_inline_comment(fixed_text, reading)
}

pub(super) fn apply_relative_edits(text: &str, edits: &[(usize, usize, String)]) -> String {
    let mut sorted: Vec<(usize, usize, String)> = edits.to_vec();
    sorted.sort_by_key(|item| std::cmp::Reverse(item.0));
    let mut out = text.to_owned();
    for (start, end, replacement) in sorted {
        let start = start.min(out.len());
        let end = end.min(out.len());
        if start <= end {
            out.replace_range(start..end, &replacement);
        }
    }
    out
}

pub(super) fn edits_open_no_comment(
    text: &str,
    edits: &[(usize, usize, String)],
    reading: CommentReading,
) -> bool {
    // Use the simple comment scanner over the text; the edited text's comments must all
    // stand in the original, shifted by the edits.
    let standing_spans = scan_comments_and_addresses(text, reading).0;
    let edited = apply_relative_edits(text, edits);
    let new_spans = scan_comments_and_addresses(&edited, reading).0;
    new_spans.iter().all(|span| {
        standing_spans.iter().any(|other| {
            let shift: isize = edits
                .iter()
                .filter(|(_, end, _)| *end <= other.start)
                .map(|(start, end, replacement)| {
                    replacement.len() as isize - (*end as isize - *start as isize)
                })
                .sum();
            let os = other.start as isize + shift;
            let oe = other.end as isize + shift;
            os == span.start as isize && oe == span.end as isize
        })
    })
}

pub(super) fn break_rereads_parentheses(
    text: &str,
    open_index: usize,
    in_custom_property: bool,
) -> bool {
    let Some(rel) = text.get(open_index + 1..).and_then(|rest| rest.find(')')) else {
        return false;
    };
    let close_index = open_index + 1 + rel;
    let parentheses = &text[open_index..=close_index];
    if parentheses_read_as_code(parentheses) {
        return false;
    }
    leaves_a_group_open(&parentheses[1..parentheses.len() - 1], in_custom_property)
}

pub(super) fn parentheses_read_as_code(text: &str) -> bool {
    let chars: Vec<char> = text.chars().collect();
    for pair in chars.windows(2) {
        if pair[0] != '\n' && matches!(pair[1], '\r' | '\n' | '"' | '\'' | '(' | '/' | '\\') {
            return true;
        }
    }
    false
}

fn leaves_a_group_open(content: &str, in_custom_property: bool) -> bool {
    let mut closers: Vec<char> = Vec::new();
    for character in content.chars() {
        if character == '[' {
            closers.push(']');
        } else if character == '{' && in_custom_property {
            closers.push('}');
        } else if closers.last() == Some(&character) {
            closers.pop();
        }
    }
    !closers.is_empty()
}

// ============================================================================
// Upstream `rereadsAnAddress` / `editsRereadAnAddress` port
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AddrPlace {
    CustomProperty,
    Declaration,
    Params,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AddrOpening {
    Bare,
    Call,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AddrCallState {
    Inside,
    Outside,
    Unknown,
}

#[derive(Debug, Clone)]
struct AddrCut {
    call: AddrCallState,
    character: char,
    groups: usize,
    index: usize,
    top: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AddrOpenState {
    None,
    Group,
    Token,
}

#[derive(Debug, Clone)]
struct AddrParseReading {
    cuts: Vec<AddrCut>,
    open: AddrOpenState,
    spans: Vec<(usize, usize)>,
    tokens: Vec<(usize, usize)>,
}

struct AddrParseWalk {
    calls: Vec<AddrOpening>,
    closers: Vec<char>,
    code_end: i32,
    parentheses: i32,
    read: AddrParseReading,
    stack: Vec<AddrWord>,
}

#[derive(Debug, Clone)]
struct AddrWord {
    end: usize,
    text: String,
}

fn addr_word_end(text: &str, index: usize, reading: CommentReading) -> usize {
    let first_len = next_char_len(text, index).max(1);
    let mut i = index.saturating_add(first_len).min(text.len());
    while i < text.len() {
        let Some(ch) = char_at(text, i) else {
            break;
        };
        let ends = matches!(
            ch,
            '\t' | '\n'
                | '\u{0c}'
                | '\r'
                | ' '
                | '!'
                | '"'
                | '#'
                | '\''
                | '('
                | ')'
                | ':'
                | ';'
                | '@'
                | '['
                | '\\'
                | ']'
                | '{'
                | '}'
        ) || (ch == '/' && char_at(text, i + 1) == Some('*'))
            || (reading.tokenizes && ch == ',');
        if ends {
            return i;
        }
        i += ch.len_utf8();
    }
    text.len()
}

fn addr_skip_scss_interpolation(text: &str, open_index: usize) -> usize {
    let mut depth = 1i32;
    let mut index = open_index + 2;
    while index < text.len() {
        let Some(character) = char_at(text, index) else {
            break;
        };
        if character == '"' || character == '\'' {
            index = skip_string(text, index);
            continue;
        }
        if character == '}' {
            depth -= 1;
            if depth == 0 {
                return index + 1;
            }
        } else if character == '#' && char_at(text, index + 1) == Some('{') {
            depth += 1;
        }
        index += character.len_utf8();
    }
    text.len()
}

fn addr_skip_scss_string(text: &str, open_index: usize) -> usize {
    let Some(quote) = char_at(text, open_index) else {
        return text.len() + 1;
    };
    let mut index = open_index + quote.len_utf8();
    while index < text.len() {
        let Some(character) = char_at(text, index) else {
            break;
        };
        if character == quote {
            return index + character.len_utf8();
        }
        if character == '\\' {
            index += 1;
            if index < text.len() {
                index += next_char_len(text, index).max(1);
            }
        } else if character == '#' && char_at(text, index + 1) == Some('{') {
            index = addr_skip_scss_interpolation(text, index);
        } else {
            index += character.len_utf8();
        }
    }
    text.len() + 1
}

fn addr_leading_wordless_token_len(text: &str, index: usize) -> Option<usize> {
    let first = char_at(text, index)?;
    if is_css_whitespace_char(first) {
        let mut i = index + first.len_utf8();
        while let Some(ch) = char_at(text, i) {
            if !is_css_whitespace_char(ch) {
                break;
            }
            i += ch.len_utf8();
        }
        return Some(i - index);
    }
    if first == '@' {
        let mut i = index + first.len_utf8();
        while let Some(ch) = char_at(text, i) {
            if matches!(
                ch,
                '\t' | '\n'
                    | '\u{0c}'
                    | '\r'
                    | ' '
                    | '"'
                    | '#'
                    | '\''
                    | '('
                    | ')'
                    | '/'
                    | ';'
                    | '['
                    | '\\'
                    | ']'
                    | '{'
                    | '}'
            ) {
                break;
            }
            i += ch.len_utf8();
        }
        return Some(i - index);
    }
    if matches!(first, ':' | ';' | '[' | ']' | '{' | '}') {
        return Some(first.len_utf8());
    }
    if first == '\\' {
        let bytes = text.as_bytes();
        let mut i = index;
        while i < bytes.len() && bytes[i] == b'\\' {
            i += 1;
        }
        let count = i - index;
        if count.is_multiple_of(2) {
            return Some(count);
        }
        let after = i;
        let Some(next) = char_at(text, after) else {
            return Some(count);
        };
        if next.is_ascii_hexdigit() {
            let mut j = after;
            while let Some(ch) = char_at(text, j) {
                if !ch.is_ascii_hexdigit() {
                    break;
                }
                j += ch.len_utf8();
            }
            if char_at(text, j) == Some(' ') {
                j += 1;
            }
            return Some(j - index);
        }
        if !matches!(next, '\t' | '\n' | '\u{0c}' | '\r' | ' ' | '/')
            && !next.is_ascii_hexdigit()
            && (next as u32) < 0x10000
        {
            return Some(after + next.len_utf8() - index);
        }
        return Some(count);
    }
    None
}

enum AddrWordless {
    Word,
    Step(usize),
    Unclosed,
}

fn addr_wordless_token_end(text: &str, index: usize, reading: CommentReading) -> AddrWordless {
    let Some(character) = char_at(text, index) else {
        return AddrWordless::Step(text.len());
    };
    let rest = &text[index..];
    if character == '"' || character == '\'' {
        let end = if reading.tokenizes {
            addr_skip_scss_string(text, index)
        } else {
            skip_string(text, index)
        };
        return if end > text.len() {
            AddrWordless::Unclosed
        } else {
            AddrWordless::Step(end)
        };
    }
    if rest.starts_with("/*") {
        let Some(close_index) = text[index + 2..].find("*/") else {
            return AddrWordless::Unclosed;
        };
        return AddrWordless::Step(index + 2 + close_index + 2);
    }
    if reading.tokenizes && rest.starts_with("//") {
        let Some(rel) = text[index + 2..]
            .char_indices()
            .find(|(_, ch)| matches!(*ch, '\n' | '\r' | '\u{0c}'))
            .map(|(rel, _)| rel)
        else {
            return AddrWordless::Unclosed;
        };
        return AddrWordless::Step(index + 2 + rel);
    }
    if reading.tokenizes && rest.starts_with("#{") {
        return AddrWordless::Step(addr_skip_scss_interpolation(text, index));
    }
    if character == ')' || (reading.tokenizes && character == ',') {
        return AddrWordless::Step(index + character.len_utf8());
    }
    match addr_leading_wordless_token_len(text, index) {
        Some(len) => AddrWordless::Step(index + len),
        None => AddrWordless::Word,
    }
}

fn addr_keeps_parentheses_code(text: &str, open_index: usize, reading: CommentReading) -> bool {
    let behind = char_at(text, open_index + 1);
    if reading.tokenizes {
        matches!(behind, Some('"' | '\''))
    } else {
        matches!(
            behind,
            Some('\t' | '\n' | '\u{0c}' | '\r' | ' ' | '"' | '\'')
        )
    }
}

fn addr_parentheses_read_as_code(text: &str) -> bool {
    let chars: Vec<char> = text.chars().collect();
    for pair in chars.windows(2) {
        let first = pair[0];
        if matches!(first, '\n' | '\r' | '\u{2028}' | '\u{2029}') {
            continue;
        }
        if matches!(pair[1], '\r' | '\n' | '"' | '\'' | '(' | '/' | '\\') {
            return true;
        }
    }
    false
}

fn addr_closing_parenthesis_index(text: &str, from: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut search = from.min(text.len());
    while search < bytes.len() {
        let rel = text[search..].find(')')?;
        let index = search + rel;
        let mut backslashes = 0usize;
        let mut at = index;
        while at > 0 && bytes[at - 1] == b'\\' {
            backslashes += 1;
            at -= 1;
        }
        if backslashes.is_multiple_of(2) {
            return Some(index);
        }
        search = index + 1;
    }
    None
}

fn addr_scss_token_closing_index(text: &str, from: usize) -> Option<usize> {
    let mut depth = 1i32;
    for (index, character) in text.char_indices() {
        if index < from {
            continue;
        }
        if character == '(' {
            depth += 1;
        } else if character == ')' {
            depth -= 1;
            if depth == 0 {
                return Some(index);
            }
        }
    }
    None
}

fn addr_read_popped_parentheses(
    text: &str,
    open_index: usize,
    popped: Option<&str>,
    reading: CommentReading,
    code_end: i32,
) -> Option<(i32, usize)> {
    if popped == Some("url") && !addr_keeps_parentheses_code(text, open_index, reading) {
        let token_end = if reading.tokenizes {
            addr_scss_token_closing_index(text, open_index + 1)
        } else {
            addr_closing_parenthesis_index(text, open_index + 1)
        }?;
        return Some((code_end, token_end + 1));
    }
    let close_index = text
        .get(open_index + 1..)
        .and_then(|rest| rest.find(')'))
        .map(|rel| open_index + 1 + rel);
    let reads_as_code = (open_index as i32) <= code_end
        || close_index.is_none()
        || close_index
            .is_some_and(|close| addr_parentheses_read_as_code(&text[open_index..=close]));
    if !reads_as_code {
        return Some((code_end, close_index? + 1));
    }
    let new_code_end = if reading.tokenizes || (open_index as i32) <= code_end {
        code_end
    } else {
        close_index.map_or(text.len() as i32, |close| close as i32)
    };
    Some((new_code_end, open_index + 1))
}

fn addr_walk_to_parenthesis<F>(
    text: &str,
    reading: CommentReading,
    mut is_asked: F,
) -> Option<(usize, Option<String>)>
where
    F: FnMut(usize, Option<(&str, usize)>) -> bool,
{
    let mut stack: Vec<AddrWord> = Vec::new();
    let mut code_end: i32 = -1;
    let mut index = 0usize;
    while index < text.len() {
        if char_at(text, index) == Some('(') {
            let popped = stack.pop();
            if is_asked(
                index,
                popped.as_ref().map(|word| (word.text.as_str(), word.end)),
            ) {
                return Some((index, popped.map(|word| word.text)));
            }
            let (new_code_end, next_index) = addr_read_popped_parentheses(
                text,
                index,
                popped.as_ref().map(|word| word.text.as_str()),
                reading,
                code_end,
            )?;
            code_end = new_code_end;
            index = next_index;
            continue;
        }
        match addr_wordless_token_end(text, index, reading) {
            AddrWordless::Unclosed => return None,
            AddrWordless::Word => {
                let end = addr_word_end(text, index, reading);
                stack.push(AddrWord {
                    end,
                    text: text.get(index..end).unwrap_or("").to_owned(),
                });
                index = end;
            }
            AddrWordless::Step(step) => {
                index = if step > index {
                    step
                } else {
                    index + next_char_len(text, index).max(1)
                };
            }
        }
    }
    None
}

fn addr_opening_parenthesis_behind(
    text: &str,
    name_end: usize,
    reading: CommentReading,
) -> Option<usize> {
    addr_walk_to_parenthesis(text, reading, |_open_index, popped| {
        popped.is_some_and(|(_, end)| end == name_end)
    })
    .map(|(open_index, _)| open_index + 1)
}

fn addr_address_openings(text: &str, reading: CommentReading) -> Vec<usize> {
    let mut openings = Vec::new();
    addr_walk_to_parenthesis(text, reading, |open_index, popped| {
        if popped.is_some_and(|(name, _)| name == "url")
            && !addr_keeps_parentheses_code(text, open_index, reading)
        {
            openings.push(open_index);
        }
        false
    });
    openings
}

fn addr_ends_with_escape(text: &str) -> bool {
    let bytes = text.as_bytes();
    if bytes.is_empty() {
        return false;
    }
    let len = bytes.len();
    let mut term_stripped = len;
    if len >= 2 && &bytes[len - 2..] == b"\r\n" {
        term_stripped = len - 2;
    } else if bytes[len - 1].is_ascii() && is_css_whitespace_char(bytes[len - 1] as char) {
        term_stripped = len - 1;
    }
    let mut s = term_stripped;
    let mut digits = 0usize;
    while s > 0 && bytes[s - 1].is_ascii_hexdigit() && digits < 6 {
        s -= 1;
        digits += 1;
    }
    if digits > 0 && !(s > 0 && bytes[s - 1].is_ascii_hexdigit()) {
        let mut run = 0usize;
        let mut p = s;
        while p > 0 && bytes[p - 1] == b'\\' {
            run += 1;
            p -= 1;
        }
        if run % 2 == 1 {
            return true;
        }
    }
    let Some(last_char) = text.chars().next_back() else {
        return false;
    };
    if last_char.is_ascii_hexdigit() || matches!(last_char, '\n' | '\r' | '\u{0c}') {
        return false;
    }
    let before_len = text.len().saturating_sub(last_char.len_utf8());
    let mut run = 0usize;
    let mut p = before_len;
    while p > 0 && bytes[p - 1] == b'\\' {
        run += 1;
        p -= 1;
    }
    run % 2 == 1
}

fn addr_opens_no_identifier(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(ch) if ch.is_ascii_digit() => true,
        Some('-') => chars.next().is_none_or(|ch| ch.is_ascii_digit()),
        _ => false,
    }
}

fn addr_opening_of(text: &str, open_index: usize, place: AddrPlace) -> AddrOpening {
    let behind = text.get(..open_index).unwrap_or("");
    let mut name_start = behind.len();
    for (index, ch) in behind.char_indices().rev() {
        if is_identifier_code_point(ch) {
            name_start = index;
        } else {
            break;
        }
    }
    let name = &behind[name_start..];
    let in_front = &behind[..name_start];
    let trailing_backslashes = {
        let mut count = 0usize;
        for ch in in_front.chars().rev() {
            if ch == '\\' {
                count += 1;
            } else {
                break;
            }
        }
        count
    };
    let escape_lengthens = addr_ends_with_escape(in_front) || trailing_backslashes % 2 == 1;
    let percent_names = name.is_empty()
        && behind.ends_with('%')
        && !behind
            .get(..behind.len().saturating_sub(1))
            .and_then(|s| s.chars().next_back())
            .is_some_and(is_identifier_code_point)
        && !addr_ends_with_escape(&behind[..behind.len().saturating_sub(1)]);
    let run_names = !name.is_empty() && !addr_opens_no_identifier(name);
    let spans_arguments = escape_lengthens || percent_names || run_names;
    if place == AddrPlace::Params {
        return if spans_arguments {
            AddrOpening::Call
        } else {
            AddrOpening::Bare
        };
    }
    let lettered = behind
        .chars()
        .next_back()
        .is_some_and(|ch| ch.is_ascii_alphabetic())
        || addr_ends_with_escape(behind);
    if spans_arguments != lettered {
        return AddrOpening::Unknown;
    }
    if spans_arguments {
        AddrOpening::Call
    } else {
        AddrOpening::Bare
    }
}

fn addr_cut_at(character: char, index: usize, walk: &AddrParseWalk) -> AddrCut {
    let call = if walk.calls.contains(&AddrOpening::Call) {
        AddrCallState::Inside
    } else if walk
        .calls
        .iter()
        .all(|opening| *opening == AddrOpening::Bare)
    {
        AddrCallState::Outside
    } else {
        AddrCallState::Unknown
    };
    AddrCut {
        call,
        character,
        groups: walk.closers.len(),
        index,
        top: walk.parentheses == 0,
    }
}

fn addr_read_delimiter(
    character: char,
    index: usize,
    walk: &mut AddrParseWalk,
    place: AddrPlace,
    reading: CommentReading,
) {
    if character == '{' && place == AddrPlace::CustomProperty {
        walk.closers.push('}');
    } else if character == '}' && walk.closers.last() == Some(&'}') {
        walk.closers.pop();
    } else if matches!(character, ';' | '{' | '}') && walk.closers.is_empty() {
        let cut = addr_cut_at(character, index, walk);
        walk.read.cuts.push(cut);
    }
    if character == ':'
        && (place == AddrPlace::Params
            || (place != AddrPlace::CustomProperty && walk.parentheses == 0))
    {
        let cut = addr_cut_at(character, index, walk);
        walk.read.cuts.push(cut);
    }
    if character == ',' && reading.tokenizes {
        let cut = addr_cut_at(character, index, walk);
        walk.read.cuts.push(cut);
    }
}

fn addr_read_the_parse(text: &str, reading: CommentReading, place: AddrPlace) -> AddrParseReading {
    let mut walk = AddrParseWalk {
        calls: Vec::new(),
        closers: Vec::new(),
        code_end: -1,
        parentheses: 0,
        read: AddrParseReading {
            cuts: Vec::new(),
            open: AddrOpenState::None,
            spans: Vec::new(),
            tokens: Vec::new(),
        },
        stack: Vec::new(),
    };
    let mut index = 0usize;
    while index < text.len() {
        let Some(character) = char_at(text, index) else {
            break;
        };
        if matches!(character, '(' | '[' | ')' | ']') {
            if character == '(' {
                let popped = walk.stack.pop();
                let Some((new_code_end, pair_index)) = addr_read_popped_parentheses(
                    text,
                    index,
                    popped.as_ref().map(|word| word.text.as_str()),
                    reading,
                    walk.code_end,
                ) else {
                    walk.read.open = AddrOpenState::Token;
                    return walk.read;
                };
                if pair_index == index + 1 {
                    walk.closers.push(')');
                    walk.calls.push(addr_opening_of(text, index, place));
                    walk.parentheses += 1;
                } else {
                    walk.read.tokens.push((index, pair_index));
                }
                walk.code_end = new_code_end;
                index = pair_index;
                continue;
            }
            if character == '[' {
                walk.closers.push(']');
            } else if walk.closers.last() == Some(&character) {
                walk.closers.pop();
            }
            if character == ')' {
                walk.parentheses -= 1;
                walk.calls.pop();
            }
            index += 1;
            continue;
        }
        addr_read_delimiter(character, index, &mut walk, place, reading);
        match addr_wordless_token_end(text, index, reading) {
            AddrWordless::Unclosed => {
                walk.read.open = AddrOpenState::Token;
                return walk.read;
            }
            AddrWordless::Word => {
                let end = addr_word_end(text, index, reading);
                let word = text.get(index..end).unwrap_or("");
                for (rel, ch) in word.char_indices() {
                    if ch == ',' {
                        let cut = addr_cut_at(',', index + rel, &walk);
                        walk.read.cuts.push(cut);
                    }
                }
                walk.stack.push(AddrWord {
                    end,
                    text: word.to_owned(),
                });
                index = end;
            }
            AddrWordless::Step(step) => {
                if step > text.len() {
                    walk.read.open = AddrOpenState::Token;
                    return walk.read;
                }
                if matches!(character, '"' | '\'' | '/') {
                    walk.read.spans.push((index, step));
                }
                index = if step > index {
                    step
                } else {
                    index + character.len_utf8()
                };
            }
        }
    }
    walk.read.open = if !walk.closers.is_empty() {
        AddrOpenState::Group
    } else {
        AddrOpenState::None
    };
    walk.read
}

fn addr_index_steps(edits: &[(usize, usize, String)], is_backward: bool) -> Vec<(i64, i64)> {
    let mut sorted: Vec<&(usize, usize, String)> = edits.iter().collect();
    sorted.sort_by_key(|edit| edit.0);
    let mut steps = Vec::new();
    let mut offset: i64 = 0;
    for (start, end, text) in sorted {
        let shift = text.len() as i64 - (*end as i64 - *start as i64);
        let boundary = if is_backward {
            *start as i64 + offset + text.len() as i64
        } else {
            *end as i64
        };
        steps.push((boundary, if is_backward { -shift } else { shift }));
        offset += shift;
    }
    steps
}

fn addr_move_index(index: usize, steps: &[(i64, i64)]) -> usize {
    let original = index as i64;
    let mut moved = original;
    for &(boundary, shift) in steps {
        if original >= boundary {
            moved += shift;
        }
    }
    moved.max(0) as usize
}

fn addr_loses_a_span(
    spans: &[(usize, usize)],
    other: &AddrParseReading,
    steps: &[(i64, i64)],
    original_tokens: &[(usize, usize)],
    text: &str,
    tokenizes: bool,
) -> bool {
    spans.iter().any(|&(start, end)| {
        if end == 0 || start >= end {
            return false;
        }
        let moved_start = addr_move_index(start, steps);
        let moved_end = addr_move_index(end - 1, steps) + 1;
        let exact = other
            .spans
            .iter()
            .any(|&(s, e)| s == moved_start && e == moved_end);
        if !tokenizes {
            return !exact
                && !other
                    .tokens
                    .iter()
                    .any(|&(s, e)| s < moved_start && moved_end < e);
        }
        let inline_comment = text.get(start..).is_some_and(|rest| rest.starts_with("//"));
        if inline_comment {
            let original_contained = original_tokens.iter().any(|&(s, e)| s < start && end < e);
            let other_contained = other
                .tokens
                .iter()
                .any(|&(s, e)| s < moved_start && moved_end < e);
            !exact && !(original_contained && other_contained)
        } else {
            !exact
                && !other
                    .tokens
                    .iter()
                    .any(|&(s, e)| s < moved_start && moved_end < e)
        }
    })
}

fn addr_cuts_outside_tokens<'a>(
    read: &'a AddrParseReading,
    other: &AddrParseReading,
    steps: &[(i64, i64)],
) -> Vec<&'a AddrCut> {
    read.cuts
        .iter()
        .filter(|cut| {
            let moved = addr_move_index(cut.index, steps);
            let checked = cut.character == ',' || (cut.character == ':' && !cut.top);
            !checked
                || !other
                    .tokens
                    .iter()
                    .any(|&(start, end)| start < moved && moved < end)
        })
        .collect()
}

fn addr_reads_cut_among(
    one: &AddrCut,
    other: &AddrCut,
    place: AddrPlace,
    calls_hold: bool,
    tokenizes: bool,
) -> bool {
    if place == AddrPlace::Params && !tokenizes && matches!(one.character, ',' | ':') {
        return one.call == other.call;
    }
    if one.character == ',' {
        return one.groups == other.groups
            || (calls_hold
                && one.call == AddrCallState::Inside
                && other.call == AddrCallState::Inside);
    }
    one.character != ':' || one.top == other.top
}

fn addr_parses_part(
    text: &str,
    edited: &str,
    edits: &[(usize, usize, String)],
    reading: CommentReading,
    place: AddrPlace,
    calls_hold: bool,
) -> bool {
    let standing = addr_read_the_parse(text, reading, place);
    let rewritten = addr_read_the_parse(edited, reading, place);
    let forward = addr_index_steps(edits, false);
    let backward = addr_index_steps(edits, true);
    if standing.open == AddrOpenState::Token && rewritten.open == AddrOpenState::Token {
        return reading.tokenizes;
    }
    if standing.open != rewritten.open {
        return true;
    }
    let standing_cuts = addr_cuts_outside_tokens(&standing, &rewritten, &forward);
    let rewritten_cuts = addr_cuts_outside_tokens(&rewritten, &standing, &backward);
    if standing_cuts.len() != rewritten_cuts.len() {
        return true;
    }
    for (cut, other) in standing_cuts.iter().zip(rewritten_cuts.iter()) {
        if other.character != cut.character
            || other.index != addr_move_index(cut.index, &forward)
            || !addr_reads_cut_among(cut, other, place, calls_hold, reading.tokenizes)
        {
            return true;
        }
    }
    addr_loses_a_span(
        &standing.spans,
        &rewritten,
        &forward,
        &standing.tokens,
        text,
        reading.tokenizes,
    ) || addr_loses_a_span(
        &rewritten.spans,
        &standing,
        &backward,
        &rewritten.tokens,
        edited,
        reading.tokenizes,
    )
}

fn addr_commas_of_nodes(nodes: &[ValueNode<'_>], count: &mut usize) {
    for (index, node) in nodes.iter().enumerate() {
        if !node.is_function() {
            continue;
        }
        if opens_an_address(node, index, nodes) && !quotes_its_address(node, None) {
            continue;
        }
        let Some((_, children, _)) = node.function_parts() else {
            continue;
        };
        *count += children
            .iter()
            .filter(|child| child.is_div() && child.div_value() == Some(","))
            .count();
        addr_commas_of_nodes(children, count);
    }
}

fn addr_commas_read(text: &str) -> usize {
    let nodes = parse_value(text);
    let mut count = 0usize;
    addr_commas_of_nodes(&nodes, &mut count);
    count
}

/// Port of upstream `rereadsAnAddress`. Returns whether an edit switches the tokenizer's
/// reading of `url(` parentheses and the parser builds different nodes from the output.
pub(super) fn rereads_an_address(
    text: &str,
    start: usize,
    end: usize,
    written: &str,
    reading: CommentReading,
    is_custom_property_decl: bool,
) -> bool {
    let start = start.min(text.len());
    let end = end.min(text.len());
    if !text.get(end..).is_some_and(|rest| rest.starts_with("url")) {
        return false;
    }
    let edit_text = written.to_owned();
    let edited = format!(
        "{}{}{}",
        text.get(..start).unwrap_or(""),
        edit_text,
        text.get(end..).unwrap_or("")
    );
    let edited_end = start + edit_text.len();
    let open_index = addr_opening_parenthesis_behind(text, end + 3, reading);
    let edited_open_index = addr_opening_parenthesis_behind(&edited, edited_end + 3, reading);
    let is_last_word =
        open_index.is_some() && !joins_the_name(text.get(..end).unwrap_or(""), reading);
    let edited_is_last_word = edited_open_index.is_some()
        && !joins_the_name(edited.get(..edited_end).unwrap_or(""), reading);
    if is_last_word == edited_is_last_word {
        return false;
    }
    let open_index = match open_index {
        Some(index) => index,
        None => {
            let Some(edited_index) = edited_open_index else {
                return false;
            };
            let shifted = edited_index as i64 - (edited_end as i64 - end as i64);
            if shifted < 0 {
                return false;
            }
            shifted as usize
        }
    };
    if reading.tokenizes {
        if matches!(char_at(text, open_index), Some('"' | '\'')) {
            return false;
        }
        let Some(close) = text
            .get(open_index..)
            .and_then(|rest| rest.find(')'))
            .map(|rel| open_index + rel)
        else {
            return false;
        };
        if !addr_parentheses_read_as_code(&text[open_index..=close]) {
            return false;
        }
    } else if matches!(
        char_at(text, open_index),
        Some('\t' | '\n' | '\u{0c}' | '\r' | ' ' | '"' | '\'')
    ) {
        return false;
    }
    let end_char = text
        .get(..end)
        .and_then(|s| s.chars().next_back())
        .unwrap_or(' ');
    let edited_end_char = edited
        .get(..edited_end)
        .and_then(|s| s.chars().next_back())
        .unwrap_or(' ');
    let calls_hold = value_parser_word_end(end_char) && value_parser_word_end(edited_end_char);
    let place = if is_custom_property_decl {
        AddrPlace::CustomProperty
    } else {
        AddrPlace::Declaration
    };
    let edits = vec![(start, end, edit_text)];
    addr_parses_part(text, &edited, &edits, reading, place, calls_hold)
        || (reading.tokenizes
            && !calls_hold
            && place == AddrPlace::Declaration
            && addr_commas_read(&edited) > addr_commas_read(text))
}

/// Port of upstream `editsRereadAnAddress`. Returns whether a run of edits switches an
/// address's parentheses reading and the parser builds different nodes from the output.
pub(super) fn edits_reread_an_address(
    text: &str,
    edits: &[(usize, usize, String)],
    reading: CommentReading,
    is_custom_property_decl: bool,
) -> bool {
    if edits.is_empty() {
        return false;
    }
    let edited = apply_relative_edits(text, edits);
    let forward = addr_index_steps(edits, false);
    let standing = addr_address_openings(text, reading);
    let rewritten = addr_address_openings(&edited, reading);
    if standing.len() == rewritten.len()
        && standing
            .iter()
            .enumerate()
            .all(|(index, &open_index)| addr_move_index(open_index, &forward) == rewritten[index])
    {
        return false;
    }
    let place = if is_custom_property_decl {
        AddrPlace::CustomProperty
    } else {
        AddrPlace::Declaration
    };
    addr_parses_part(text, &edited, edits, reading, place, true)
}

// ============================================================================
// Rule
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CommaFixPosition {
    Before,
    After,
}

#[derive(Debug, Clone)]
pub(super) struct CommaConfig {
    pub expectation: Expectation,
    pub position: CommaFixPosition,
    pub ignore_functions: Vec<OptionMatcher>,
}

pub(super) fn parse_comma_secondary(
    secondary: Option<&Value>,
    allowed: &[&str],
) -> Option<Vec<OptionMatcher>> {
    let Some(secondary) = secondary else {
        return Some(Vec::new());
    };
    let obj = secondary.as_object()?;
    if obj.is_empty() {
        return Some(Vec::new());
    }
    if obj.keys().any(|key| !allowed.contains(&key.as_str())) {
        return None;
    }
    if let Some(ignore) = obj.get("ignoreFunctions") {
        match ignore {
            Value::String(_) => {}
            Value::Array(items) => {
                if !items.iter().all(Value::is_string) {
                    return None;
                }
            }
            _ => return None,
        }
    }
    Some(parse_option_matchers(Some(obj), "ignoreFunctions"))
}

fn comma_message(expectation: Expectation, position: CommaFixPosition) -> &'static str {
    match (position, expectation) {
        (CommaFixPosition::After, Expectation::Always) => "Expected single space after \",\"",
        (CommaFixPosition::After, Expectation::Never) => "Unexpected whitespace after \",\"",
        (CommaFixPosition::After, Expectation::AlwaysSingleLine) => {
            "Expected single space after \",\" in a single-line function"
        }
        (CommaFixPosition::After, Expectation::NeverSingleLine) => {
            "Unexpected whitespace after \",\" in a single-line function"
        }
        (CommaFixPosition::After, Expectation::AlwaysMultiLine) => {
            "Expected single space after \",\" in a multi-line function"
        }
        (CommaFixPosition::After, Expectation::NeverMultiLine) => {
            "Unexpected whitespace after \",\" in a multi-line function"
        }
        (CommaFixPosition::Before, Expectation::Always) => "Expected single space before \",\"",
        (CommaFixPosition::Before, Expectation::Never) => "Unexpected whitespace before \",\"",
        (CommaFixPosition::Before, Expectation::AlwaysSingleLine) => {
            "Expected single space before \",\" in a single-line function"
        }
        (CommaFixPosition::Before, Expectation::NeverSingleLine) => {
            "Unexpected whitespace before \",\" in a single-line function"
        }
        (CommaFixPosition::Before, Expectation::AlwaysMultiLine) => {
            "Expected single space before \",\" in a multi-line function"
        }
        (CommaFixPosition::Before, Expectation::NeverMultiLine) => {
            "Unexpected whitespace before \",\" in a multi-line function"
        }
    }
}

fn comma_newline_message(expectation: Expectation, position: CommaFixPosition) -> &'static str {
    match (position, expectation) {
        (CommaFixPosition::After, Expectation::Always) => "Expected newline after \",\"",
        (CommaFixPosition::After, Expectation::AlwaysMultiLine) => {
            "Expected newline after \",\" in a multi-line function"
        }
        (CommaFixPosition::After, Expectation::NeverMultiLine) => {
            "Unexpected whitespace after \",\" in a multi-line function"
        }
        (CommaFixPosition::Before, Expectation::Always) => "Expected newline before \",\"",
        (CommaFixPosition::Before, Expectation::AlwaysMultiLine) => {
            "Expected newline before \",\" in a multi-line function"
        }
        (CommaFixPosition::Before, Expectation::NeverMultiLine) => {
            "Unexpected whitespace before \",\" in a multi-line function"
        }
        _ => "",
    }
}

fn run_held_by_neighbor(
    index: usize,
    function_node: &ValueNode<'_>,
    position: CommaFixPosition,
) -> usize {
    let Some((_, nodes, _)) = function_node.function_parts() else {
        return 0;
    };
    match position {
        CommaFixPosition::Before => {
            if index == 0 {
                function_node.before.len()
            } else {
                nodes
                    .get(index - 1)
                    .filter(|prev| prev.is_div())
                    .map_or(0, |prev| prev.after.len())
            }
        }
        CommaFixPosition::After => {
            if index + 1 == nodes.len() {
                function_node.after.len()
            } else {
                0
            }
        }
    }
}

fn whitespace_edit(
    div: &ValueNode<'_>,
    index: usize,
    function_node: &ValueNode<'_>,
    position: CommaFixPosition,
    text: &str,
) -> (usize, usize, String) {
    let comma_index = div.source_index + div.before.len();
    let held = run_held_by_neighbor(index, function_node, position);
    match position {
        CommaFixPosition::Before => (
            div.source_index.saturating_sub(held),
            comma_index,
            text.to_owned(),
        ),
        CommaFixPosition::After => (
            comma_index + div.div_value().map_or(1, str::len),
            div.source_end_index + held,
            text.to_owned(),
        ),
    }
}

/// Shared checker for the four comma rules. `newline` selects the newline expectations
/// and messages; otherwise the space forms are used. Warnings are collected in value walk
/// order and reported after the walk so the whole-declaration fix guards see the same
/// context Stylelint uses.
pub(super) fn run_comma_checker(
    ctx: &mut LintContext<'_>,
    rule_name: &'static str,
    config: &CommaConfig,
    newline: bool,
) {
    let tree = tree(ctx);
    let source = tree.source;
    let syntax = ctx.syntax;
    let reading = reading_of(syntax);
    let line_break_text = line_break(ctx, source);

    for node in tree.nodes.iter().skip(1) {
        let Some(decl) = node.decl() else {
            continue;
        };
        let value = decl.value;
        if value.is_empty() {
            continue;
        }
        let value_abs = decl.value_span.start as usize;
        let prop = decl.prop;
        let decl_value = value;
        let value_comment_spans = comment_spans(decl_value, reading);
        let is_custom_prop = is_custom_property(prop);

        // Hide quotation marks comments leave open and parentheses inside url strings,
        // then parse.
        let quoted_hidden = hide_quotes_in_comments(decl_value, &value_comment_spans);
        let parsed_input = hide_parentheses_in_url_strings(
            &quoted_hidden,
            &value_comment_spans,
            CommentReading {
                spells: false,
                tokenizes: false,
                ends_on_form_feed: false,
            },
        );
        let parsed_value = parse_value(&parsed_input);

        // Stylelint-stylistic walks the parsed value left-to-right, so reports are
        // appended in walk order and fixes are only handed to `report` for that warning.
        let mut reports: Vec<PendingTextReport> = Vec::new();

        walk_value(&parsed_value, &mut |value_node, at, siblings| {
            if !value_node.is_function() {
                return true;
            }
            let function_node = value_node;
            if !is_standard_syntax_function(function_node, Some(at), Some(siblings)) {
                return true;
            }
            if opens_an_address(function_node, at, siblings)
                && !quotes_its_address(function_node, None)
            {
                return true;
            }
            let (call_name, _) = read_call_name(function_node, at, siblings);
            if !config.ignore_functions.is_empty()
                && options_matches(&config.ignore_functions, &call_name)
            {
                return false;
            }

            let (_, fn_nodes, _) = function_node
                .function_parts()
                .expect("function value node has function parts");
            // Reproduce `commasOf`: one argument copy has block/inline comments removed
            // for line counting, while the other keeps comments standing for the run
            // beside each comma. False `//` openers are masked in both copies, and escapes
            // are masked to letters so the whitespace checker does not read them as runs.
            let mut argument_strings: Vec<String> = Vec::new();
            for child in fn_nodes {
                argument_strings.push(stringify_node(child));
            }
            let mut arguments_run = String::new();
            arguments_run.push_str(function_node.before);
            for arg in &argument_strings {
                arguments_run.push_str(arg);
            }
            arguments_run.push_str(function_node.after);

            let mut argument_offsets: Vec<usize> = Vec::new();
            let mut argument_offset = function_node.before.len();
            for arg in &argument_strings {
                argument_offsets.push(argument_offset);
                argument_offset += arg.len();
            }
            let arg_comment_spans = comment_spans(&arguments_run, reading);
            let hidden_arguments = hide_false_inline_comments(&arguments_run, &arg_comment_spans);
            let comment_spans_local = arg_comment_spans;
            let function_arguments = without_comments(&hidden_arguments, &comment_spans_local);
            let run_arguments = mask_escapes(
                &function_arguments,
                &find_escape_spans(&function_arguments, reading),
                true,
            );
            let commented_arguments = mask_escapes(
                &hidden_arguments,
                &find_escape_spans(&hidden_arguments, reading),
                true,
            );

            let reads_behind = config.position != CommaFixPosition::Before;
            let mut comma_data: Vec<(usize, usize, usize)> = Vec::new(); // (node_index, commented_index)
            for (node_index, child) in fn_nodes.iter().enumerate() {
                if !child.is_div() || child.div_value() != Some(",") {
                    continue;
                }
                let value_index = child.source_index + child.before.len();
                if value_comment_spans
                    .iter()
                    .any(|span| value_index >= span.start && value_index < span.end)
                {
                    continue;
                }
                let Some(&opening_offset) = argument_offsets.get(node_index) else {
                    continue;
                };
                let comma_index = opening_offset + child.before.len();
                comma_data.push((node_index, comma_index, child.source_index));
            }

            for (node_index, commented_index, _div_source) in comma_data {
                // The run beside the opening or closing parenthesis belongs to the
                // function-parentheses rules; only interior comma sides are judged here.
                if reads_behind {
                    if node_index + 1 == fn_nodes.len() {
                        continue;
                    }
                } else if node_index == 0 {
                    continue;
                }
                let div = &fn_nodes[node_index];
                let comma_abs_in_value = div.source_index + div.before.len();
                // Location check.
                let expectation = config.expectation;
                let violation = if !newline && expectation_is_space_variant(expectation) {
                    // space rule
                    match config.position {
                        CommaFixPosition::After => super::common::whitespace_after_violates(
                            super::common::Whitespace::Space,
                            expectation,
                            &commented_arguments,
                            commented_index,
                            Some(&run_arguments),
                            false,
                        ),
                        CommaFixPosition::Before => super::common::whitespace_before_violates(
                            super::common::Whitespace::Space,
                            expectation,
                            &commented_arguments,
                            commented_index,
                            Some(&run_arguments),
                            false,
                            false,
                            None,
                        ),
                    }
                } else {
                    // newline rule
                    match config.position {
                        CommaFixPosition::After => super::common::whitespace_after_violates(
                            super::common::Whitespace::Newline,
                            expectation,
                            &commented_arguments,
                            commented_index,
                            Some(&run_arguments),
                            true,
                        ),
                        CommaFixPosition::Before => super::common::whitespace_before_violates(
                            super::common::Whitespace::Newline,
                            expectation,
                            &commented_arguments,
                            commented_index,
                            Some(&run_arguments),
                            false,
                            true,
                            None,
                        ),
                    }
                };
                if !violation {
                    continue;
                }
                let message = if newline {
                    comma_newline_message(expectation, config.position)
                } else {
                    comma_message(expectation, config.position)
                };
                // Fix candidate.
                let symb = if expectation.is_always() {
                    if newline { line_break_text } else { " " }
                } else {
                    ""
                };
                let edit = whitespace_edit(div, node_index, function_node, config.position, symb);
                let mut fixable = true;
                // A `before` fix deleting an inline comment's closing break would pull
                // the comma into the comment; Stylelint leaves the warning unfixed.
                if config.position == CommaFixPosition::Before
                    && ends_with_inline_comment(
                        decl_value
                            .get(..div.source_index.min(decl_value.len()))
                            .unwrap_or(""),
                        reading,
                    )
                {
                    fixable = false;
                }
                if fixable
                    && rereads_an_address(
                        decl_value,
                        edit.0,
                        edit.1,
                        &edit.2,
                        reading,
                        is_custom_prop,
                    )
                {
                    fixable = false;
                }
                // A line break written into parentheses PostCSS holds as one token can
                // expose an unclosed bracket or brace group and make the file unparsable.
                let has_break = edit.2.contains('\n');
                if fixable
                    && has_break
                    && break_rereads_parentheses(
                        decl_value,
                        function_node.source_index
                            + function_node.function_name().map_or(0, str::len),
                        is_custom_prop,
                    )
                {
                    fixable = false;
                }
                let fix = if fixable { Some(edit) } else { None };
                let report_abs = value_abs + comma_abs_in_value;
                reports.push((report_abs, message.to_owned(), fix));
            }
            true
        });

        for (report_abs, message, fix) in reports {
            let fix = fix.map(|(mut start, mut end, mut text)| {
                // postcss-less prints the rewritten `raw` copy once a declaration is
                // edited. When taking a space welds `//` onto the preceding token, that
                // tokenizer no longer sees an inline comment, so rewrite this comment
                // into the block form postcss-less emits.
                if syntax == oxc_css_parser::Syntax::Less
                    && text.is_empty()
                    && start <= end
                    && end <= decl_value.len()
                    && decl_value
                        .get(..start)
                        .and_then(|prefix| prefix.chars().next_back())
                        .is_some_and(|before| !is_css_whitespace_char(before))
                    && decl_value
                        .get(end..)
                        .is_some_and(|rest| rest.starts_with("//"))
                    && let Some(comment) = comment_spans(decl_value, reading)
                        .into_iter()
                        .find(|span| span.is_inline && span.start == end)
                {
                    let content = decl_value
                        .get(end + 2..comment.end.min(decl_value.len()))
                        .unwrap_or("");
                    let mut escaped = String::with_capacity(content.len());
                    let mut at = 0usize;
                    while at < content.len() {
                        let rest = content.get(at..).unwrap_or("");
                        if rest.starts_with("*/") || rest.starts_with("/*") {
                            escaped.push_str("*//*");
                            at += 2;
                        } else if let Some(ch) = rest.chars().next() {
                            escaped.push(ch);
                            at += ch.len_utf8();
                        } else {
                            break;
                        }
                    }
                    start = start.min(end);
                    end = comment.end;
                    text = format!("/*{escaped}*/");
                }
                Fix::single(span(value_abs + start, value_abs + end), text)
            });
            ctx.report_with_fix(rule_name, point(report_abs), message, fix);
        }
    }
}

fn expectation_is_space_variant(_expectation: Expectation) -> bool {
    true
}

#[derive(Clone, Copy)]
struct MaskEdit {
    index: usize,
    byte: u8,
}

fn postcss_skip_string(text: &str, open_index: usize) -> usize {
    let Some(quote) = char_at(text, open_index) else {
        return text.len();
    };
    let mut index = open_index + quote.len_utf8();
    while index < text.len() {
        let Some(ch) = char_at(text, index) else {
            break;
        };
        if ch == quote {
            return (index + ch.len_utf8()).min(text.len());
        }
        if ch == '\\' {
            index += 1;
            if index < text.len() {
                index += next_char_len(text, index).max(1);
            }
        } else {
            index += ch.len_utf8();
        }
    }
    text.len()
}

fn postcss_skip_block_comment(text: &str, open_index: usize) -> usize {
    text[open_index + 2..]
        .find("*/")
        .map_or(text.len(), |rel| open_index + 2 + rel + 2)
}

fn tokenizer_word_end_char(ch: char) -> bool {
    matches!(
        ch,
        '\t' | '\n'
            | '\u{0c}'
            | '\r'
            | ' '
            | '"'
            | '\''
            | '('
            | ')'
            | ':'
            | ';'
            | '@'
            | '['
            | '\\'
            | ']'
            | '{'
            | '}'
    )
}

fn stands_alone_as_word(text: &str, name_index: usize, spans: &[CommentSpan]) -> bool {
    if name_index == 0 {
        return true;
    }
    let before = name_index - 1;
    if find_comment_span_at(before, spans).is_some() {
        return true;
    }
    char_at(text, before).is_some_and(tokenizer_word_end_char)
}

fn find_held_in_strings_and_comments(
    masked: &str,
    open_index: usize,
    close_index: usize,
    spans: &[CommentSpan],
) -> Vec<usize> {
    let mut held = Vec::new();
    let mut index = open_index;
    while index < close_index && index < masked.len() {
        let comment = find_comment_span_at(index, spans);
        if let Some(comment) = comment {
            if comment.end >= masked.len() {
                break;
            }
            let end = comment.end;
            if end > close_index {
                for at in index..end.min(masked.len()) {
                    if masked.as_bytes().get(at) == Some(&b')') {
                        held.push(at);
                    }
                }
            }
            index = end;
            continue;
        }
        let Some(ch) = char_at(masked, index) else {
            break;
        };
        let end = if ch == '\\' {
            let mut next = index + 1;
            if next < masked.len() {
                next += next_char_len(masked, next).max(1);
            }
            next
        } else if ch == '"' || ch == '\'' {
            postcss_skip_string(masked, index)
        } else if ch == '/' && char_at(masked, index + 1) == Some('*') {
            postcss_skip_block_comment(masked, index)
        } else {
            index + ch.len_utf8()
        };
        if end > close_index {
            for at in index..end.min(masked.len()) {
                if masked.as_bytes().get(at) == Some(&b')') {
                    held.push(at);
                }
            }
        }
        if end <= index {
            break;
        }
        index = end;
    }
    held
}

fn find_first_close(text: &str, open_index: usize) -> usize {
    text.as_bytes()
        .iter()
        .enumerate()
        .skip(open_index)
        .find(|(_, b)| **b == b')')
        .map_or(text.len(), |(index, _)| index)
}

fn find_balanced_close(text: &str, open_index: usize, spans: &[CommentSpan]) -> usize {
    let mut depth = 1i32;
    let mut index = open_index;
    while index < text.len() {
        if let Some(comment) = find_comment_span_at(index, spans) {
            index = comment.end;
            continue;
        }
        let Some(character) = char_at(text, index) else {
            break;
        };
        if character == '\\' {
            index += 2;
            continue;
        }
        if character == '"' || character == '\'' {
            index = postcss_skip_string(text, index);
            continue;
        }
        if character == '/' && char_at(text, index + 1) == Some('*') {
            index = postcss_skip_block_comment(text, index);
            continue;
        }
        if character == '(' {
            depth += 1;
        } else if character == ')' {
            depth -= 1;
            if depth == 0 {
                return index;
            }
        }
        index += character.len_utf8();
    }
    text.len()
}

fn find_masked_address_parentheses(
    masked: &str,
    source: &str,
    open_index: usize,
    spans: &[CommentSpan],
) -> Vec<usize> {
    let mut held = Vec::new();
    let source_close = find_first_close(source, open_index);
    let balancing = find_balanced_close(source, open_index, spans);
    for at in source_close..balancing.min(source.len()) {
        if source.as_bytes().get(at) == Some(&b')') && masked.as_bytes().get(at) != Some(&b'?') {
            held.push(at);
        }
    }
    held
}

fn is_glued_to_preceding_word(text: &str, name_index: usize) -> bool {
    if name_index == 0 {
        return false;
    }
    let before = text.get(..name_index).and_then(|s| s.chars().next_back());
    match before {
        Some(ch) => !is_css_whitespace_char(ch) && !" ,;()[]{}:@\\\"'".contains(ch),
        None => false,
    }
}

fn find_held_parentheses(masked: &str, source: &str, spans: &[CommentSpan]) -> Vec<usize> {
    let mut held = Vec::new();
    let parsed = parse_value(masked);
    walk_value(&parsed, &mut |node, _idx, _siblings| {
        if !node.is_function() {
            return true;
        }
        let name = node.function_name().unwrap_or("");
        if name != "url" || node.is_unclosed() {
            return true;
        }
        let open_index = node.source_index + name.len() + 1;
        let close_index = node.source_end_index.saturating_sub(1);
        let space_behind_parenthesis = char_at(masked, open_index)
            .is_some_and(is_css_whitespace_char)
            && find_comment_span_at(open_index, spans).is_none();
        let alone = stands_alone_as_word(masked, node.source_index, spans);
        if !space_behind_parenthesis && alone {
            return true;
        }
        held.extend(find_held_in_strings_and_comments(
            masked,
            open_index,
            close_index,
            spans,
        ));
        if !alone && is_glued_to_preceding_word(masked, node.source_index) {
            held.extend(find_masked_address_parentheses(
                masked, source, open_index, spans,
            ));
        }
        true
    });
    held
}

fn find_nested_parentheses_in_addresses(
    masked: &str,
    text: &str,
    spans: &[CommentSpan],
    reading: CommentReading,
) -> Vec<usize> {
    if !reading.tokenizes {
        return Vec::new();
    }
    let mut nested = Vec::new();
    let parsed = parse_value(masked);
    walk_value(&parsed, &mut |node, _idx, _siblings| {
        if !node.is_function() {
            return true;
        }
        let name = node.function_name().unwrap_or("");
        if name != "url" || node.is_unclosed() {
            return true;
        }
        let Some((_, children, _)) = node.function_parts() else {
            return true;
        };
        if children.first().is_some_and(|child| child.is_string()) {
            return true;
        }
        let before = node.source_index.saturating_sub(1);
        let previous_step = if node.source_index == 0 {
            None
        } else if let Some(comment) = find_comment_span_at(before, spans) {
            Some(comment.start)
        } else {
            Some(before)
        };
        let token_end = find_url_token_end_local(text, node.source_index, previous_step, reading);
        let start = node.source_end_index.saturating_sub(1);
        let end = token_end.saturating_sub(1);
        for index in start..end {
            if masked.as_bytes().get(index) == Some(&b')') {
                nested.push(index);
            }
        }
        true
    });
    nested
}

fn find_dividers_in_url_names(text: &str, spans: &[CommentSpan]) -> Vec<MaskEdit> {
    let mut dividers = Vec::new();
    let parsed = parse_value(text);
    walk_value(&parsed, &mut |node, index, siblings| {
        if !node.is_function() {
            return true;
        }
        let name_end = node.source_index + node.function_name().map_or(0, str::len);
        if find_comment_span_at(name_end, spans).is_some() {
            return true;
        }
        let (name, source_index) = read_call_name(node, index, siblings);
        let mut found: Vec<MaskEdit> = Vec::new();
        let mut opening = 0usize;
        let mut behind_word = false;
        let mut at = 0usize;
        while at < name.len() {
            let (character, end) = read_identifier_character(&name, at);
            if character.is_some() {
                behind_word = true;
                at = end.max(at + 1);
                continue;
            }
            found.push(MaskEdit {
                index: source_index + at,
                byte: if behind_word { b' ' } else { b'?' },
            });
            at += 2;
            opening = at;
        }
        if !found.is_empty() && names_an_address(name.get(opening..).unwrap_or("")) {
            dividers.extend(found);
        }
        true
    });
    dividers
}

fn reads_the_same_call(welded: &str, name_index: usize, end_index: usize) -> bool {
    let mut same = false;
    let parsed = parse_value(welded);
    walk_value(&parsed, &mut |node, _idx, _siblings| {
        if !node.is_function()
            || node.source_index != name_index
            || node.source_end_index != end_index
            || node.is_unclosed()
        {
            return true;
        }
        let mut open = false;
        if let Some((_, children, _)) = node.function_parts() {
            walk_value(children, &mut |inner, _i, _s| {
                if (inner.is_function() || inner.is_string()) && inner.is_unclosed() {
                    open = true;
                }
                true
            });
        }
        same = !open;
        true
    });
    same
}

fn find_escapes_welded_to_url(text: &str, spans: &[CommentSpan]) -> Vec<MaskEdit> {
    let mut welds = Vec::new();
    let parsed = parse_value(text);
    walk_value(&parsed, &mut |node, index, siblings| {
        if !node.is_function() {
            return true;
        }
        let name = node.function_name().unwrap_or("");
        if name != "url" {
            return true;
        }
        let Some((_, children, _)) = node.function_parts() else {
            return true;
        };
        if children.first().is_some_and(|child| child.is_string()) {
            return true;
        }
        let (welded_name, source_index) = read_call_name(node, index, siblings);
        if welded_name == name
            || names_an_address(&welded_name)
            || find_comment_span_at(source_index, spans).is_some()
        {
            return true;
        }
        let weld = MaskEdit {
            index: node.source_index,
            byte: b'_',
        };
        if reads_the_same_call(
            &mask_at(text, &[weld]),
            node.source_index,
            node.source_end_index,
        ) {
            welds.push(weld);
        }
        true
    });
    welds
}

fn mask_at(text: &str, masks: &[MaskEdit]) -> String {
    if masks.is_empty() {
        return text.to_owned();
    }
    let mut bytes = text.as_bytes().to_vec();
    for mask in masks {
        if mask.index < bytes.len() {
            bytes[mask.index] = mask.byte;
        }
    }
    String::from_utf8(bytes).unwrap_or_else(|_| text.to_owned())
}

/// Masks `)` that `postcss-value-parser` would read inside a string or comment in a
/// `url(...)`, plus dividers/escapes that make PostCSS tokenize the address as code.
/// The masks keep byte widths so every node index still maps to the original declaration.
pub(super) fn hide_parentheses_in_url_strings(
    text: &str,
    spans: &[CommentSpan],
    reading: CommentReading,
) -> String {
    let mut masked = text.to_owned();
    let mut found = true;
    while found {
        found = false;
        let dividers = if masked.contains('\\') {
            find_dividers_in_url_names(&masked, spans)
        } else {
            Vec::new()
        };
        if !dividers.is_empty() {
            masked = mask_at(&masked, &dividers);
            found = true;
        }
        let welds = if masked.contains('\\') {
            find_escapes_welded_to_url(&masked, spans)
        } else {
            Vec::new()
        };
        if !welds.is_empty() {
            masked = mask_at(&masked, &welds);
            found = true;
        }
        let mut held = find_held_parentheses(&masked, text, spans);
        held.extend(find_nested_parentheses_in_addresses(
            &masked, text, spans, reading,
        ));
        if !held.is_empty() {
            let masks: Vec<MaskEdit> = held
                .into_iter()
                .map(|index| MaskEdit { index, byte: b'?' })
                .collect();
            masked = mask_at(&masked, &masks);
            found = true;
        }
    }
    masked
}

// ============================================================================
// Rule definition
// ============================================================================

crate::define_oxstyle_rule! {
    /// Require a single space or disallow whitespace after the commas of function arguments.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/function-comma-space-after/README.md>
    ///
    /// ### What it does
    ///
    /// Enforces `"always"`, `"never"`, `"always-single-line"` or `"never-single-line"`
    /// after commas in function arguments. `ignoreFunctions` accepts names and `/regex/`
    /// patterns and skips nested calls inside a matching function. Bare `url(...)`
    /// addresses are ignored; quoted `url("...")` addresses are checked as calls.
    ///
    /// ### Why is this bad?
    ///
    /// Uneven spacing after argument commas makes call expressions harder to read. The
    /// rule autofixes violations, leaving warnings unfixed where a write would change how
    /// `url(` parentheses or declaration comments parse.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for `"always"`:
    /// ```css
    /// a { transform: translate(1,1) }
    /// ```
    ///
    /// Examples of **correct** code for `"always"`:
    /// ```css
    /// a { transform: translate(1, 1) }
    /// ```
    "@stylistic/function-comma-space-after", style, fix = fix;
    #[derive(Debug, Clone)]
    pub struct StylisticFunctionCommaSpaceAfter {
        /// Primary expectation, comma side, and compiled `ignoreFunctions` matchers.
        config: CommaConfig,
    }
}

impl CssRule for StylisticFunctionCommaSpaceAfter {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        let expectation = Expectation::parse(primary?.as_str()?)?;
        if !matches!(
            expectation,
            Expectation::Always
                | Expectation::Never
                | Expectation::AlwaysSingleLine
                | Expectation::NeverSingleLine
        ) {
            return None;
        }
        let ignore_functions = parse_comma_secondary(secondary, &["ignoreFunctions"])?;
        Some(Self {
            config: CommaConfig {
                expectation,
                position: CommaFixPosition::After,
                ignore_functions,
            },
        })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        report_charset_warning(ctx, Self::NAME);
        run_comma_checker(ctx, Self::NAME, &self.config, false);
    }
}

crate::impl_rule_runner!(StylisticFunctionCommaSpaceAfter, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::tester::{FailCase, Tester, reject_message, reject_messages, reject_start};

    const CSS_RULE_NAME: &str = "@stylistic/function-comma-space-after";
    const SCSS_RULE_NAME: &str = "@stylistic/scss/function-comma-space-after";
    const LESS_RULE_NAME: &str = "@stylistic/less/function-comma-space-after";

    fn reject_warnings_start<'a>(
        code: &'a str,
        fixed: impl Into<Option<&'a str>>,
        warnings: Vec<(String, usize, usize)>,
    ) -> FailCase<'a> {
        let messages = warnings
            .iter()
            .map(|(message, _, _)| message.clone())
            .collect();
        let mut case = reject_messages(code, fixed, messages);
        for (warning, (_, line, column)) in case.warnings.iter_mut().zip(warnings) {
            warning.span = Some(((line, column), None));
        }
        case
    }

    #[test]
    fn stylelint_always_the_comma_behind_quoted_address_parts_arguments() {
        let pass: &[&str] = &[
            "a::before { content: \"func(foo,bar,baz)\"; }",
            "a::before { background: url('func(foo,bar,baz)'); }",
            "a { background-size: 0,0,0; }",
            "a { transform: translate(1 , 1); }",
            "a { transform: translate(1, 1); }",
            "a { transform: color(rgb(0 , 0, 0) lightness(50%)); }",
            "a { background: url(data:image/svg+xml;charset=utf8,%3Csvg%20xmlns); }",
            "a { transform: translate(1, /* comment */1); }",
            "a { background: image-set(url(//cdn/a.png) 1x, url(//cdn/b.png) 2x); }",
            "a { b: translate(1px/*k*/, /*c*/ 2px); }",
            "a { b: f(x/*/*q,w*/y); }",
            "a { b: f(1, /* c */\n2); }",
        ];
        let fail: &[FailCase] = &[
            reject_warnings_start(
                "a { b: url(\"x\",f(1,2)); }",
                "a { b: url(\"x\", f(1, 2)); }",
                vec![
                    ("Expected single space after \",\"".to_owned(), 1, 15),
                    ("Expected single space after \",\"".to_owned(), 1, 19),
                ],
            ),
            reject_start(
                "a { b: url(\"x\" /* c */,f(1)); }",
                "a { b: url(\"x\" /* c */, f(1)); }",
                "Expected single space after \",\"",
                (1, 23),
            ),
            reject_start(
                "a { b: \\61 url(a,\"b\"); }",
                "a { b: \\61 url(a, \"b\"); }",
                "Expected single space after \",\"",
                (1, 17),
            ),
            reject_start(
                "a { b: f(1,/* c */ 2); }",
                "a { b: f(1, /* c */ 2); }",
                "Expected single space after \",\"",
                (1, 11),
            ),
            reject_start(
                "a { transform: translate(1,1); }",
                "a { transform: translate(1, 1); }",
                "Expected single space after \",\"",
                (1, 27),
            ),
            reject_start(
                "a { transform: translate(1,  1); }",
                "a { transform: translate(1, 1); }",
                "Expected single space after \",\"",
                (1, 27),
            ),
            reject_start(
                "a { transform: translate(1,\n1); }",
                "a { transform: translate(1, 1); }",
                "Expected single space after \",\"",
                (1, 27),
            ),
            reject_start(
                "a { transform: translate(1,\r\n1); }",
                "a { transform: translate(1, 1); }",
                "Expected single space after \",\"",
                (1, 27),
            ),
            reject_start(
                "a { transform: translate(1,\t1); }",
                "a { transform: translate(1, 1); }",
                "Expected single space after \",\"",
                (1, 27),
            ),
            reject_start(
                "a { transform: color(rgb(0 , 0 ,0) lightness(50%)); }",
                "a { transform: color(rgb(0 , 0 , 0) lightness(50%)); }",
                "Expected single space after \",\"",
                (1, 32),
            ),
            reject_start(
                "a { transform: color(lightness(50%) rgb(0 , 0 ,0)); }",
                "a { transform: color(lightness(50%) rgb(0 , 0 , 0)); }",
                "Expected single space after \",\"",
                (1, 47),
            ),
            reject_message(
                "a { transform: translate(1,/* comment */1); }",
                "a { transform: translate(1, /* comment */1); }",
                "Expected single space after \",\"",
            ),
            reject_warnings_start(
                "a { color: rgba(0,0,0,0); }",
                "a { color: rgba(0, 0, 0, 0); }",
                vec![
                    ("Expected single space after \",\"".to_owned(), 1, 18),
                    ("Expected single space after \",\"".to_owned(), 1, 20),
                    ("Expected single space after \",\"".to_owned(), 1, 22),
                ],
            ),
            reject_warnings_start(
                "a { background: linear-gradient(45deg,rgba(0,0,0,1),red); }",
                "a { background: linear-gradient(45deg, rgba(0, 0, 0, 1), red); }",
                vec![
                    ("Expected single space after \",\"".to_owned(), 1, 38),
                    ("Expected single space after \",\"".to_owned(), 1, 52),
                    ("Expected single space after \",\"".to_owned(), 1, 45),
                    ("Expected single space after \",\"".to_owned(), 1, 47),
                    ("Expected single space after \",\"".to_owned(), 1, 49),
                ],
            ),
            reject_start(
                "a { background: image-set(url(//cdn/a.png) 1x,url(//cdn/b.png) 2x); }",
                "a { background: image-set(url(//cdn/a.png) 1x, url(//cdn/b.png) 2x); }",
                "Expected single space after \",\"",
                (1, 46),
            ),
            reject_start(
                "a { b: translate(\"a/*b\", \"c*/ d\",1px); }",
                "a { b: translate(\"a/*b\", \"c*/ d\", 1px); }",
                "Expected single space after \",\"",
                (1, 33),
            ),
            reject_start(
                "a { b: x/*/*a,b*/f(1,2)c; }",
                "a { b: x/*/*a,b*/f(1, 2)c; }",
                "Expected single space after \",\"",
                (1, 21),
            ),
            reject_start(
                "a { b: f(x/*/*q,w*/y,2); }",
                "a { b: f(x/*/*q,w*/y, 2); }",
                "Expected single space after \",\"",
                (1, 21),
            ),
            reject_start(
                "a { b: f(1,2) /*/ \" */ \"f(1,2)\"; }",
                "a { b: f(1, 2) /*/ \" */ \"f(1,2)\"; }",
                "Expected single space after \",\"",
                (1, 11),
            ),
            reject_start(
                "a { b: f(1,url(a(b)c.png)); }",
                "a { b: f(1, url(a(b)c.png)); }",
                "Expected single space after \",\"",
                (1, 11),
            ),
            reject_warnings_start(
                "a { b: f(1,url(a(b)c,d)); }",
                "a { b: f(1, url(a(b)c, d)); }",
                vec![
                    ("Expected single space after \",\"".to_owned(), 1, 11),
                    ("Expected single space after \",\"".to_owned(), 1, 21),
                ],
            ),
        ];
        Tester::new(CSS_RULE_NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_never_an_address_name_backslash_break_divide_from() {
        let pass: &[&str] = &[
            "a::before { content: \"func(foo, bar, baz)\"; }",
            "a::before { background: url('func(foo, bar, baz)'); }",
            "a { background-size: 0, 0, 0; }",
            "a { transform: translate(1 ,1); }",
            "a { transform: translate(1,1); }",
            "a { transform: color(rgb(0 ,0,0) lightness(50%)); }",
            "a { transform: translate(1,/* comment */1); }",
            "a { b: f(x/*/*q, w*/y,2); }",
        ];
        let fail: &[FailCase] = &[
            reject_start(
                "a { b: \\\nurl(c, d) f(1px, 2px); }",
                "a { b: \\\nurl(c, d) f(1px,2px); }",
                "Unexpected whitespace after \",\"",
                (2, 16),
            ),
            reject_start(
                "a { b: 1px\\\nurl(c, d) f(1px, 2px); }",
                "a { b: 1px\\\nurl(c, d) f(1px,2px); }",
                "Unexpected whitespace after \",\"",
                (2, 16),
            ),
            reject_start(
                "a { transform: translate(1, 1); }",
                "a { transform: translate(1,1); }",
                "Unexpected whitespace after \",\"",
                (1, 27),
            ),
            reject_start(
                "a { transform: translate(1,  1); }",
                "a { transform: translate(1,1); }",
                "Unexpected whitespace after \",\"",
                (1, 27),
            ),
            reject_start(
                "a { transform: translate(1,\n1); }",
                "a { transform: translate(1,1); }",
                "Unexpected whitespace after \",\"",
                (1, 27),
            ),
            reject_start(
                "a { transform: translate(1,\r\n1); }",
                "a { transform: translate(1,1); }",
                "Unexpected whitespace after \",\"",
                (1, 27),
            ),
            reject_start(
                "a { transform: translate(1,\t1); }",
                "a { transform: translate(1,1); }",
                "Unexpected whitespace after \",\"",
                (1, 27),
            ),
            reject_start(
                "a { transform: color(rgb(0 , 0 ,0) lightness(50%)); }",
                "a { transform: color(rgb(0 ,0 ,0) lightness(50%)); }",
                "Unexpected whitespace after \",\"",
                (1, 28),
            ),
            reject_start(
                "a { transform: lightness(50%) color(rgb(0 , 0 ,0) ); }",
                "a { transform: lightness(50%) color(rgb(0 ,0 ,0) ); }",
                "Unexpected whitespace after \",\"",
                (1, 43),
            ),
            reject_message(
                "a { transform: translate(1, /* comment */1); }",
                "a { transform: translate(1,/* comment */1); }",
                "Unexpected whitespace after \",\"",
            ),
            reject_message(
                "a { transform: translate(1, /* comment */ 1); }",
                "a { transform: translate(1,/* comment */ 1); }",
                "Unexpected whitespace after \",\"",
            ),
            reject_message(
                "a { transform: translate(1, /* 1 */\n/* 2 */ /* 3 */ 1); }",
                "a { transform: translate(1,/* 1 */\n/* 2 */ /* 3 */ 1); }",
                "Unexpected whitespace after \",\"",
            ),
            reject_warnings_start(
                "a { background: linear-gradient(45deg , rgba(0 , 0 , 0 , 1) , red); }",
                "a { background: linear-gradient(45deg ,rgba(0 ,0 ,0 ,1) ,red); }",
                vec![
                    ("Unexpected whitespace after \",\"".to_owned(), 1, 39),
                    ("Unexpected whitespace after \",\"".to_owned(), 1, 61),
                    ("Unexpected whitespace after \",\"".to_owned(), 1, 48),
                    ("Unexpected whitespace after \",\"".to_owned(), 1, 52),
                    ("Unexpected whitespace after \",\"".to_owned(), 1, 56),
                ],
            ),
            reject_start(
                "a { b: translate(\"a/*b\", \"c*/ d\",1px); }",
                "a { b: translate(\"a/*b\",\"c*/ d\",1px); }",
                "Unexpected whitespace after \",\"",
                (1, 24),
            ),
            reject_start(
                "a { b: f(x/*/*q, w*/y, 2); }",
                "a { b: f(x/*/*q, w*/y,2); }",
                "Unexpected whitespace after \",\"",
                (1, 22),
            ),
            reject_start(
                "a { b: f(1, url(a\"b)); }",
                None,
                "Unexpected whitespace after \",\"",
                (1, 11),
            ),
        ];
        Tester::new(CSS_RULE_NAME, json!(["never"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_always_single_line_the_last_comma_single_line_nested_call() {
        let pass: &[&str] = &[
            "a::before { content: \"func(foo,bar,baz)\"; }",
            "a::before { background: url('func(foo,bar,baz)'); }",
            "a { background-size: 0,0,0; }",
            "a { transform: translate(1 , 1); }",
            "a { transform: translate(1, 1); }",
            "a { transform: color(rgb(0 , 0, 0) lightness(50%)); }",
            "a { transform: translate(1,\n1); }",
            "a { transform: translate(1\n,1); }",
            "a { transform: translate(1,\r\n1); }",
            "a { color: rgba(0,0\n,0); }",
            "a { color: rgba(0\n,0,0); }",
            "a { background: linear-gradient(45deg\n,rgba(0, 0, 0, 1)\n,red); }",
            "a { b: f(x/*/*q,w*/y); }",
        ];
        let fail: &[FailCase] = &[
            reject_start(
                "a { transform: color(rgb(0 , 0 ,0) lightness(50%)); }",
                "a { transform: color(rgb(0 , 0 , 0) lightness(50%)); }",
                "Expected single space after \",\" in a single-line function",
                (1, 32),
            ),
            reject_start(
                "a { transform: color(lightness(50%) rgb(0 , 0 ,0)); }",
                "a { transform: color(lightness(50%) rgb(0 , 0 , 0)); }",
                "Expected single space after \",\" in a single-line function",
                (1, 47),
            ),
            reject_start(
                "a { background: linear-gradient(45deg\n,rgba(0, 0,0, 1),red); }",
                "a { background: linear-gradient(45deg\n,rgba(0, 0, 0, 1),red); }",
                "Expected single space after \",\" in a single-line function",
                (2, 11),
            ),
        ];
        Tester::new(CSS_RULE_NAME, json!(["always-single-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_never_single_line_the_last_comma_single_line_nested_call() {
        let pass: &[&str] = &[
            "a::before { content: \"func(foo, bar, baz)\"; }",
            "a::before { background: url('func(foo, bar, baz)'); }",
            "a { background-size: 0, 0, 0; }",
            "a { transform: translate(1 ,1); }",
            "a { transform: translate(1,1); }",
            "a { transform: color(rgb(0 ,0,0) lightness(50%)); }",
            "a { transform: translate(1,\n1); }",
            "a { transform: translate(1\n, 1); }",
            "a { transform: translate(1\r\n, 1); }",
            "a { color: rgba(0, 0\n, 0); }",
            "a { color: rgba(0\n, 0, 0); }",
            "a { b: f(x/*/*q, w*/y,2); }",
        ];
        let fail: &[FailCase] = &[
            reject_start(
                "a { transform: color(rgb(0 , 0 ,0) lightness(50%)); }",
                "a { transform: color(rgb(0 ,0 ,0) lightness(50%)); }",
                "Unexpected whitespace after \",\" in a single-line function",
                (1, 28),
            ),
            reject_start(
                "a { transform: lightness(50%) color(rgb(0 , 0 ,0) ); }",
                "a { transform: lightness(50%) color(rgb(0 ,0 ,0) ); }",
                "Unexpected whitespace after \",\" in a single-line function",
                (1, 43),
            ),
            reject_start(
                "a { transform: lightness(50%)\ncolor(rgb(0 , 0 ,0) ); }",
                "a { transform: lightness(50%)\ncolor(rgb(0 ,0 ,0) ); }",
                "Unexpected whitespace after \",\" in a single-line function",
                (2, 13),
            ),
        ];
        Tester::new(CSS_RULE_NAME, json!(["never-single-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_always_ignore_functions() {
        let pass: &[&str] = &[
            "a { transform: translate(1,1); }",
            "a { color: rgb(0,0,0); }",
            "a { color: rgba(0,0,0,1); }",
            "a { color: hsl(0,0%,0%); }",
            "a { transform: translate(min(1px,2px),1); }",
            "a { transform: scale(1, 1); }",
        ];
        let fail: &[FailCase] = &[
            reject_start(
                "a { transform: scale(1,1); }",
                "a { transform: scale(1, 1); }",
                "Expected single space after \",\"",
                (1, 23),
            ),
            reject_warnings_start(
                "a { background: linear-gradient(45deg,red,blue); }",
                "a { background: linear-gradient(45deg, red, blue); }",
                vec![
                    ("Expected single space after \",\"".to_owned(), 1, 38),
                    ("Expected single space after \",\"".to_owned(), 1, 42),
                ],
            ),
            reject_start(
                "a { background: linear-gradient(45deg,rgba(0,0,0,1)); }",
                "a { background: linear-gradient(45deg, rgba(0,0,0,1)); }",
                "Expected single space after \",\"",
                (1, 38),
            ),
        ];
        Tester::new(
            CSS_RULE_NAME,
            json!(["always",{"ignoreFunctions":["translate","/^rgba?$/","/^hsl$/u"]}]),
            pass,
            fail,
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn stylelint_never_ignore_functions() {
        let pass: &[&str] = &["a { transform: translate(1, 1); }"];
        let fail: &[FailCase] = &[reject_start(
            "a { transform: scale(1, 1); }",
            "a { transform: scale(1,1); }",
            "Unexpected whitespace after \",\"",
            (1, 23),
        )];
        Tester::new(
            CSS_RULE_NAME,
            json!(["never",{"ignoreFunctions":["translate"]}]),
            pass,
            fail,
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn stylelint_always_a_comma_closing_arguments_nothing_behind_one() {
        let pass: &[&str] = &[
            "a { b: f(a,); c: f(a,\n); }",
            "a { b: f(a,  ); c: var(--x,); }",
        ];
        let fail: &[FailCase] = &[];
        Tester::new(CSS_RULE_NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_never_a_comma_closing_arguments_space_behind_run() {
        let pass: &[&str] = &["a { b: f(a, ); c: f(a,\n); }"];
        let fail: &[FailCase] = &[];
        Tester::new(CSS_RULE_NAME, json!(["never"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_always_single_line_a_comma_closing_arguments_single_line_call() {
        let pass: &[&str] = &["a { b: f(a,\t\t); }"];
        let fail: &[FailCase] = &[];
        Tester::new(CSS_RULE_NAME, json!(["always-single-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_never_single_line_a_comma_closing_arguments_single_line_call() {
        let pass: &[&str] = &["a { b: f(a, ); }"];
        let fail: &[FailCase] = &[];
        Tester::new(CSS_RULE_NAME, json!(["never-single-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_never_the_empty_fallback_custom_property_no_whitespace() {
        let pass: &[&str] = &[];
        let fail: &[FailCase] = &[reject_warnings_start(
            "a { b: var(--x,); }",
            "a { b: var( --x, ); }",
            vec![
                (
                    "Expected single space after \"(\" (@stylistic/function-parentheses-space-inside)"
                        .to_owned(),
                    1,
                    12,
                ),
                (
                    "Expected single space before \")\" (@stylistic/function-parentheses-space-inside)"
                        .to_owned(),
                    1,
                    15,
                ),
            ],
        )];
        Tester::new(CSS_RULE_NAME, json!(["never"]), pass, fail)
            .with_extra_rules(json!({"@stylistic/function-parentheses-space-inside": "always"}))
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_scss_always_an_scss_map_parentheses_open_no_call() {
        let pass: &[&str] = &[
            "$map: (key: value,key2: value2)",
            "$list: (value,value2)",
            "a { b: #{$c}\\61 \\62 rl(a,b); }",
        ];
        let fail: &[FailCase] = &[];
        Tester::new(SCSS_RULE_NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn stylelint_scss_never_an_scss_map_parentheses_open_no_call() {
        let pass: &[&str] = &["$map: (key: value, key2: value2)"];
        let fail: &[FailCase] = &[];
        Tester::new(SCSS_RULE_NAME, json!(["never"]), pass, fail)
            .with_fix(true)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn stylelint_scss_always_single_line() {
        let pass: &[&str] = &["$map: (key: value,key2: value2)"];
        let fail: &[FailCase] = &[];
        Tester::new(SCSS_RULE_NAME, json!(["always-single-line"]), pass, fail)
            .with_fix(true)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn stylelint_scss_never_single_line() {
        let pass: &[&str] = &["$map: (key: value, key2: value2)"];
        let fail: &[FailCase] = &[];
        Tester::new(SCSS_RULE_NAME, json!(["never-single-line"]), pass, fail)
            .with_fix(true)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn stylelint_scss_always_a_single_space_behind_comma_end_line() {
        let pass: &[&str] = &["a {\n\tb: f(1, // c\n\t\t2);\n}"];
        let fail: &[FailCase] = &[];
        Tester::new(SCSS_RULE_NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn stylelint_scss_never_that_space_option_refuses_leaving_call_accepts() {
        let pass: &[&str] = &[];
        let fail: &[FailCase] = &[reject_start(
            "a {\n\tb: f(1, // c\n\t\t2);\n}",
            "a {\n\tb: f(1,// c\n\t\t2);\n}",
            "Unexpected whitespace after \",\"",
            (2, 8),
        )];
        Tester::new(SCSS_RULE_NAME, json!(["never"]), pass, fail)
            .with_fix(true)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn stylelint_less_never() {
        let pass: &[&str] = &["a { t: translate(1px,2px // a, b\n  ); }"];
        let fail: &[FailCase] = &[];
        Tester::new(LESS_RULE_NAME, json!(["never"]), pass, fail)
            .with_fix(true)
            .with_custom_syntax("postcss-less")
            .test();
    }

    #[test]
    fn stylelint_less_always_a_comma_inside_address_name_escape_spells() {
        let pass: &[&str] = &[
            "a { b: u\\rl(a,b); }",
            "a { b: \\75 rl(a,b); }",
            "a { t: translate(1px, 2px // a, b\n  ); }",
        ];
        let fail: &[FailCase] = &[];
        Tester::new(LESS_RULE_NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .with_custom_syntax("postcss-less")
            .test();
    }

    #[test]
    fn stylelint_less_always_a_single_space_behind_comma_end_line() {
        let pass: &[&str] = &["a {\n\tb: f(1, // c\n\t\t2);\n}"];
        let fail: &[FailCase] = &[];
        Tester::new(LESS_RULE_NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .with_custom_syntax("postcss-less")
            .test();
    }
}
