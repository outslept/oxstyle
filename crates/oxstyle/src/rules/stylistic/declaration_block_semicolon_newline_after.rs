//! Requires or disallows a line break after declaration semicolons
//! (`@stylistic/declaration-block-semicolon-newline-after`).
//!
//! # Checked Constructs
//!
//! 1. Semicolons closing declarations inside rule and at-rule blocks; the final
//!    semicolon of a block has no following node and is ignored.
//! 2. `always` requires a line break after every semicolon, `always-multi-line`
//!    asks for it inside multi-line blocks only, and `never-multi-line` forbids
//!    whitespace after semicolons in multi-line blocks.
//! 3. Comments between the semicolon and the next node follow Stylelint's
//!    end-of-line comment handling, and `declaration_semicolon` recognizes the
//!    synthetic SCSS/Less semicolon left behind an inline comment.
//! 4. Fixes preserve the file's line break style and are withheld when removing
//!    whitespace would pull the next node into an inline comment.

use serde_json::Value;

use super::common::{Node, NodeKind, Tree, line_break, point, span, tree};
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Requires or disallows a line break after declaration semicolons.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/declaration-block-semicolon-newline-after/README.md>
    ///
    /// ### What it does
    ///
    /// Enforces a line break after each declaration semicolon under `"always"`,
    /// inside multi-line blocks under `"always-multi-line"`, or no whitespace
    /// after it inside multi-line blocks under `"never-multi-line"`. An
    /// end-of-line comment may stand between the semicolon and the break, and
    /// the final semicolon of a block is ignored.
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to keep the space after semicolons consistent with the
    /// declarations' layout. `"always"` and `"always-multi-line"` place
    /// declarations on separate lines; `"never-multi-line"` keeps multi-line
    /// blocks compact.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for `"always"`:
    /// ```css
    /// a { color: pink; top: 0; }
    /// ```
    ///
    /// Examples of **correct** code for `"always"`:
    /// ```css
    /// a {
    ///   color: pink;
    ///   top: 0;
    /// }
    /// ```
    "@stylistic/declaration-block-semicolon-newline-after", style, fix = fix;
    #[derive(Debug, Clone, Copy)]
    pub struct StylisticDeclarationBlockSemicolonNewlineAfter {
        /// Configured option (`"always"`, `"always-multi-line"` or `"never-multi-line"`).
        expectation: Expectation,
    }
}

/// Primary option of [`StylisticDeclarationBlockSemicolonNewlineAfter`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Expectation {
    /// Require a line break after every semicolon.
    Always,
    /// Require a line break after semicolons in multi-line blocks.
    AlwaysMultiLine,
    /// Disallow whitespace after semicolons in multi-line blocks.
    NeverMultiLine,
}

impl Expectation {
    /// Whether the option forbids whitespace after the semicolon.
    pub(super) fn is_never(self) -> bool {
        matches!(self, Self::NeverMultiLine)
    }
}

impl CssRule for StylisticDeclarationBlockSemicolonNewlineAfter {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let expectation = match primary?.as_str()? {
            "always" => Expectation::Always,
            "always-multi-line" => Expectation::AlwaysMultiLine,
            "never-multi-line" => Expectation::NeverMultiLine,
            _ => return None,
        };
        Some(Self { expectation })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        let source = tree.source;
        let lb = line_break(ctx, source);
        for id in 1..tree.nodes.len() {
            let node = &tree.nodes[id];
            if !node.is_declaration() || node.open_brace.is_some() {
                continue;
            }
            let Some(parent_id) = node.parent else {
                continue;
            };
            if !parent_allows_declarations(ctx, &tree.nodes[parent_id]) {
                continue;
            }
            // When Less reads `//` as part of a custom property's value, the
            // first `;` after it is code and closes the declaration, so the
            // run after that semicolon is the one to check.
            if ctx.syntax == oxc_css_parser::Syntax::Less
                && node.decl().is_some_and(|d| d.prop.starts_with("--"))
                && let Some(terminator) =
                    less_custom_comment_terminator(source, node.start as usize, node.end as usize)
            {
                let bytes = source.as_bytes();
                let mut next = terminator + 1;
                while next < bytes.len() && is_css_whitespace_byte(bytes[next]) {
                    next += 1;
                }
                if next > terminator + 1 && next < bytes.len() && bytes[next] != b'}' {
                    let run = source.get(terminator + 1..next).unwrap_or("");
                    let multi_line = !block_is_single_line(&tree, parent_id);
                    if self.expectation == Expectation::Always
                        || (multi_line && self.expectation != Expectation::Always)
                    {
                        let violates = if self.expectation.is_never() {
                            is_css_whitespace_byte(bytes[terminator + 1])
                        } else {
                            !run_starts_with_line_break(run)
                        };
                        if violates {
                            let message = match self.expectation {
                                Expectation::Always => "Expected newline after \";\"".to_string(),
                                Expectation::AlwaysMultiLine => {
                                    "Expected newline after \";\" in a multi-line declaration block"
                                        .to_string()
                                }
                                Expectation::NeverMultiLine => {
                                    "Unexpected newline after \";\" in a multi-line declaration block"
                                        .to_string()
                                }
                            };
                            let written = if self.expectation.is_never() {
                                write_run_never(run)
                            } else {
                                write_run_always(run, lb)
                            };
                            ctx.report_with_fix(
                                Self::NAME,
                                point(terminator + 1),
                                message,
                                Fix::single(span(terminator + 1, next), written),
                            );
                        }
                    }
                }
                continue;
            }
            let Some(semi) = declaration_semicolon(&tree, id, ctx.syntax) else {
                continue;
            };
            if !semi.synthetic && is_last_node_without_semicolon(&tree, id) {
                continue;
            }
            if self.expectation != Expectation::Always
                && self.expectation != Expectation::AlwaysMultiLine
                && self.expectation != Expectation::NeverMultiLine
            {
                continue;
            }
            let multi_line = !block_is_single_line(&tree, parent_id);
            if self.expectation != Expectation::Always && !multi_line {
                continue;
            }
            let Some((next_node, first_start_override)) = logical_next_node(&tree, id, &semi)
            else {
                continue;
            };
            // `never-multi-line` judges the run before the next non-comment
            // node. The `always*` options allow an end-of-line comment and
            // judge the run that reaches the node behind it.
            let next_node_pos = next_node;
            let node_to_check = if self.expectation.is_never() {
                next_non_comment_node(&tree, next_node_pos)
            } else {
                node_behind_end_of_line_comments(&tree, next_node_pos, first_start_override)
            };
            let Some(target_id) = node_to_check else {
                continue;
            };
            let run_range = if target_id == next_node_pos && Some(target_id) == Some(next_node) {
                (first_start_override, tree.nodes[target_id].start as usize)
            } else {
                raw_range_before(&tree, target_id)
            };
            let run = source.get(run_range.0..run_range.1).unwrap_or("");
            let written = if self.expectation.is_never() {
                write_run_never(run)
            } else {
                write_run_always(run, lb)
            };
            let violates = if self.expectation.is_never() {
                run.as_bytes()
                    .first()
                    .is_some_and(|b| is_css_whitespace_byte(*b))
            } else {
                !run_starts_with_line_break(run)
            };
            if !violates {
                continue;
            }
            let message = match self.expectation {
                Expectation::Always => "Expected newline after \";\"".to_string(),
                Expectation::AlwaysMultiLine => {
                    "Expected newline after \";\" in a multi-line declaration block".to_string()
                }
                Expectation::NeverMultiLine => {
                    "Unexpected newline after \";\" in a multi-line declaration block".to_string()
                }
            };
            // Removing the run's line break would pull the next node onto the
            // closing line of a `//` comment, so keep the warning unfixed.
            let fixable = if self.expectation.is_never() {
                !removing_breaks_inline_comment(&tree, target_id, run_range.0, written.as_str())
            } else {
                true
            };
            let fix = fixable.then(|| Fix::single(span(run_range.0, run_range.1), written.clone()));
            ctx.report_with_fix(Self::NAME, point(semi.pos + 1), message, fix);
        }
    }
}

crate::impl_rule_runner!(StylisticDeclarationBlockSemicolonNewlineAfter, run_once);

/// Finds the semicolon Less reads as code inside a `//` comment following a
/// custom property's non-bare value.
fn less_custom_comment_terminator(source: &str, start: usize, end: usize) -> Option<usize> {
    let raw = source.get(start..end)?;
    let colon = raw.find(':')?;
    let line_comment = raw[colon + 1..].find("//")? + colon + 1;
    let value = raw[colon + 1..line_comment].trim();
    let reads_comment = is_less_bare_entity_like(value);
    if reads_comment {
        return None;
    }
    let after = &raw[line_comment + 2..];
    let line_end = after.find(['\n', '\r']).unwrap_or(after.len());
    let semi = after[..line_end].find(';')?;
    Some(start + line_comment + 2 + semi)
}

/// Whether Less reads a bare value as the whole value, which keeps a following
/// `//` an actual comment.
fn is_less_bare_entity_like(value: &str) -> bool {
    if value.is_empty() {
        return false;
    }
    if value
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return true;
    }
    if (value.starts_with('"') && value.ends_with('"'))
        || (value.starts_with('\'') && value.ends_with('\''))
    {
        return true;
    }
    if value.starts_with('[') && value.ends_with(']') {
        return true;
    }
    if let Some(open) = value.find('(')
        && open > 0
        && value.ends_with(')')
        && value[..open]
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return true;
    }
    false
}

/// Whether the whitespace after a semicolon is a line break at the head of `run`.
pub(super) fn run_starts_with_line_break(run: &str) -> bool {
    run.as_bytes().first().is_some_and(|b| *b == b'\n')
        || (run.starts_with('\r') && run.as_bytes().get(1) == Some(&b'\n'))
}

/// CSS whitespace, including the form feed.
pub(super) fn is_css_whitespace_byte(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0c)
}

/// Only rules, at-rules, and an inline `style` attribute's root are declaration blocks.
pub(super) fn parent_allows_declarations(ctx: &LintContext<'_>, parent: &Node<'_>) -> bool {
    parent.is_rule()
        || parent.is_at_rule()
        || (ctx.inline_style_root() && matches!(parent.kind, NodeKind::Root))
}

pub(super) fn child_position(tree: &Tree<'_>, id: usize) -> Option<(usize, usize)> {
    let parent = tree.nodes[id].parent?;
    let pos = tree.nodes[parent]
        .children
        .iter()
        .position(|&child| child == id)?;
    Some((parent, pos))
}

pub(super) fn next_sibling(tree: &Tree<'_>, id: usize) -> Option<usize> {
    let (parent, pos) = child_position(tree, id)?;
    tree.nodes[parent].children.get(pos + 1).copied()
}

pub(super) fn prev_sibling(tree: &Tree<'_>, id: usize) -> Option<usize> {
    let (parent, pos) = child_position(tree, id)?;
    pos.checked_sub(1)
        .and_then(|index| tree.nodes[parent].children.get(index).copied())
}

pub(super) fn last_non_comment_child(tree: &Tree<'_>, parent: usize) -> Option<usize> {
    tree.nodes[parent]
        .children
        .iter()
        .rev()
        .copied()
        .find(|&child| !tree.nodes[child].is_comment())
}

pub(super) fn first_non_comment_child(tree: &Tree<'_>, parent: usize) -> Option<usize> {
    tree.nodes[parent]
        .children
        .iter()
        .copied()
        .find(|&child| !tree.nodes[child].is_comment())
}

/// Whether no line feed appears between the block's opening and closing brace.
pub(super) fn block_is_single_line(tree: &Tree<'_>, parent: usize) -> bool {
    let node = &tree.nodes[parent];
    if let (Some(open), Some(close)) = (node.open_brace, node.close_brace) {
        let start = open as usize;
        let end = (close as usize + 1).min(tree.source.len());
        !tree
            .source
            .get(start..end)
            .is_some_and(|text| text.contains('\n'))
    } else {
        !tree
            .source
            .get(node.inner_start as usize..node.inner_end as usize)
            .is_some_and(|text| text.contains('\n'))
    }
}

/// Start of the raw run before a node, beginning at the previous sibling's end.
pub(super) fn raw_start_before(tree: &Tree<'_>, id: usize) -> usize {
    let Some((parent, pos)) = child_position(tree, id) else {
        return tree.nodes[id]
            .start
            .saturating_sub(tree.nodes[id].before.len() as u32) as usize;
    };
    if pos == 0 {
        tree.nodes[parent].inner_start as usize
    } else {
        let prev = tree.nodes[parent].children[pos - 1];
        tree.nodes[prev].range.end as usize
    }
}

pub(super) fn raw_range_before(tree: &Tree<'_>, id: usize) -> (usize, usize) {
    (raw_start_before(tree, id), tree.nodes[id].start as usize)
}

/// Mirrors Stylelint's `isLastNodeWithoutSemicolon`: the block's final node
/// when PostCSS did not mark the block as ending in a semicolon.
pub(super) fn is_last_node_without_semicolon(tree: &Tree<'_>, id: usize) -> bool {
    let node = &tree.nodes[id];
    if node.open_brace.is_some() {
        return true;
    }
    let Some(parent) = node.parent else {
        return true;
    };
    if tree.nodes[parent].original_semicolon {
        return false;
    }
    last_non_comment_child(tree, parent) == Some(id)
}

#[derive(Debug, Clone, Copy)]
pub(super) struct SemicolonInfo {
    pub pos: usize,
    pub synthetic: bool,
}

/// Byte offset of the semicolon closing a declaration, including a SCSS/Less
/// semicolon that stands behind a line comment which ended the declaration's
/// value. A parser fallback that drops the comment still leaves the semicolon
/// on the line after it, so the raw source is scanned for that shape.
pub(super) fn declaration_semicolon(
    tree: &Tree<'_>,
    id: usize,
    syntax: oxc_css_parser::Syntax,
) -> Option<SemicolonInfo> {
    let node = &tree.nodes[id];
    if !node.is_declaration() || node.open_brace.is_some() || !node.semicolon_node {
        return None;
    }
    if node.has_semicolon {
        return Some(SemicolonInfo {
            pos: node.range.end as usize - 1,
            synthetic: false,
        });
    }
    if node.range.end == u32::MAX {
        return None;
    }
    let parent = node.parent?;
    let limit = tree.nodes[parent].inner_end as usize;
    let bytes = tree.source.as_bytes();
    let mut pos = if let Some(next) = next_sibling(tree, id) {
        let next_node = &tree.nodes[next];
        if !next_node.is_line_comment() {
            return None;
        }
        next_node.range.end as usize
    } else if matches!(
        syntax,
        oxc_css_parser::Syntax::Scss | oxc_css_parser::Syntax::Less
    ) {
        // A parser fallback may drop the inline comment that ends the
        // declaration, leaving only the semicolon after its line break.
        let mut start = node.range.end as usize;
        while start < limit && is_css_whitespace_byte(bytes[start]) {
            start += 1;
        }
        if bytes.get(start) != Some(&b'/') || bytes.get(start + 1) != Some(&b'/') {
            return None;
        }
        let mut end = start + 2;
        while end < limit && !matches!(bytes[end], b'\n' | b'\r') {
            end += 1;
        }
        end
    } else {
        return None;
    };
    while pos < limit {
        let b = *bytes.get(pos)?;
        if is_css_whitespace_byte(b) {
            pos += 1;
            continue;
        }
        if b == b';' {
            return Some(SemicolonInfo {
                pos,
                synthetic: true,
            });
        }
        break;
    }
    None
}

/// The next logical sibling after a declaration's semicolon, together with the
/// start offset of the raw run in front of it. For a synthetic semicolon the
/// line-comment sibling belongs to the declaration and is skipped.
pub(super) fn logical_next_node(
    tree: &Tree<'_>,
    id: usize,
    semi: &SemicolonInfo,
) -> Option<(usize, usize)> {
    if !semi.synthetic {
        let next = next_sibling(tree, id)?;
        return Some((next, raw_start_before(tree, next)));
    }
    let comment = next_sibling(tree, id)?;
    let next = next_sibling(tree, comment)?;
    Some((next, semi.pos + 1))
}

pub(super) fn next_non_comment_node(tree: &Tree<'_>, start: usize) -> Option<usize> {
    let mut node = Some(start);
    while let Some(id) = node {
        if !tree.nodes[id].is_comment() {
            return Some(id);
        }
        node = next_sibling(tree, id);
    }
    None
}

pub(super) fn whitespace_without_break_only(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b' ' | b'\t' | 0x0c => i += 1,
            b'\r' => {
                if bytes.get(i + 1) == Some(&b'\n') {
                    return false;
                }
                i += 1;
            }
            _ => return false,
        }
    }
    true
}

pub(super) fn node_behind_end_of_line_comments(
    tree: &Tree<'_>,
    start: usize,
    first_run_start: usize,
) -> Option<usize> {
    let mut judged: Option<usize> = None;
    let mut node = Some(start);
    let mut first = true;
    while let Some(id) = node {
        if !tree.nodes[id].is_comment() {
            return judged.or(Some(id));
        }
        let run_start = if first {
            first_run_start
        } else {
            raw_start_before(tree, id)
        };
        first = false;
        let run_end = tree.nodes[id].start as usize;
        let run = tree.source.get(run_start..run_end).unwrap_or("");
        if judged.is_none() && !whitespace_without_break_only(run) {
            judged = Some(id);
        }
        node = next_sibling(tree, id);
    }
    judged
}

pub(super) fn leading_whitespace_len(text: &str) -> usize {
    text.as_bytes()
        .iter()
        .take_while(|b| is_css_whitespace_byte(**b))
        .count()
}

/// Start of the first line break in `text`, including the `\r` of `\r\n`.
pub(super) fn find_line_break_start(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let idx = bytes.iter().position(|b| *b == b'\n')?;
    if idx > 0 && bytes[idx - 1] == b'\r' {
        Some(idx - 1)
    } else {
        Some(idx)
    }
}

/// Writes a run that must start with a line break: an existing break's leading
/// indentation is kept, while other leading whitespace moves behind the new
/// break so an end-of-line comment stays on the semicolon's line.
pub(super) fn write_run_always(run: &str, line_break: &str) -> String {
    let lead_len = leading_whitespace_len(run);
    let leading = &run[..lead_len];
    let rest = &run[lead_len..];
    if let Some(idx) = find_line_break_start(leading) {
        format!("{}{}", &leading[idx..], rest)
    } else {
        format!("{line_break}{leading}{rest}")
    }
}

/// Writes a run that must carry no leading whitespace.
pub(super) fn write_run_never(run: &str) -> String {
    let lead_len = leading_whitespace_len(run);
    run[lead_len..].to_owned()
}

/// Whether removing the run's leading whitespace would join the next node to
/// the line of an immediately preceding `//` comment.
fn removing_breaks_inline_comment(
    tree: &Tree<'_>,
    target_id: usize,
    run_start: usize,
    written: &str,
) -> bool {
    if written.starts_with('\n') || written.starts_with("\r\n") {
        return false;
    }
    let Some(prev) = prev_sibling(tree, target_id) else {
        return false;
    };
    if !tree.nodes[prev].is_line_comment() {
        return false;
    }
    if tree.nodes[prev].range.end as usize != run_start {
        return false;
    }
    let run_end = tree.nodes[target_id].start as usize;
    let run = tree.source.get(run_start..run_end).unwrap_or("");
    run.contains('\n')
}

/// Replaces ASCII escapes of a CSS text with `x`, preserving byte length.
/// A backslash before a line break is left untouched.
pub(super) fn mask_escapes(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = bytes.to_vec();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'\\' {
            i += 1;
            continue;
        }
        if i + 1 >= bytes.len() {
            break;
        }
        let next = bytes[i + 1];
        if next == b'\n' || next == b'\r' {
            i += 1;
            continue;
        }
        if next.is_ascii_hexdigit() {
            out[i] = b'x';
            i += 1;
            let mut count = 0;
            while i < bytes.len() && count < 6 && bytes[i].is_ascii_hexdigit() {
                out[i] = b'x';
                i += 1;
                count += 1;
            }
            if i < bytes.len() && matches!(bytes[i], b' ' | b'\t' | 0x0c) {
                out[i] = b'x';
                i += 1;
            }
            continue;
        }
        out[i] = b'x';
        out[i + 1] = b'x';
        i += 2;
    }
    // Every replaced byte was ASCII, so the result remains valid UTF-8.
    String::from_utf8(out).unwrap_or_else(|_| text.to_owned())
}

/// Length of the trailing CSS whitespace run after masking escapes, so `\ `
/// counts as a value character rather than whitespace.
pub(super) fn trailing_css_whitespace_len(text: &str) -> usize {
    mask_escapes(text)
        .as_bytes()
        .iter()
        .rev()
        .take_while(|b| is_css_whitespace_byte(**b))
        .count()
}

/// Whether the text ends in an odd number of backslashes, which escapes the
/// character written after it.
pub(super) fn has_odd_trailing_backslashes(text: &str) -> bool {
    text.as_bytes()
        .iter()
        .rev()
        .take_while(|b| **b == b'\\')
        .count()
        % 2
        == 1
}

pub(super) fn opens_alike(one: &str, other: &str) -> bool {
    let Some(a) = one.chars().next() else {
        return false;
    };
    let Some(b) = other.chars().next() else {
        return false;
    };
    if a == b {
        return true;
    }
    let line = |c: char| matches!(c, '\n' | '\r' | '\x0c');
    line(a) && line(b)
}

/// Whether `text` contains an unquoted, non-address `//` comment opener that
/// runs to the semicolon. Bare `url(...)` addresses are skipped, but a solidus
/// glued to the name leaves its parentheses as code and its comments visible.
pub(super) fn has_line_comment_before_semicolon(
    source: &str,
    start: usize,
    end: usize,
    line_comments: bool,
) -> bool {
    if !line_comments {
        return false;
    }
    let bytes = source.as_bytes();
    let end = end.min(bytes.len());
    let mut i = start.min(end);
    let mut last_comment: Option<(usize, usize)> = None;
    while i + 1 < end {
        let b = bytes[i];
        if b == b'"' || b == b'\'' {
            let q = b;
            i += 1;
            while i < end {
                if bytes[i] == b'\\' {
                    i += 2;
                    continue;
                }
                if bytes[i] == q {
                    i += 1;
                    break;
                }
                i += 1;
            }
            continue;
        }
        if b == b'/' && bytes[i + 1] == b'*' {
            if let Some(rel) = source[i + 2..end].find("*/") {
                i += 2 + rel + 2;
                continue;
            }
            return false;
        }
        if (b == b'u' || b == b'U')
            && bytes.get(i + 1).is_some_and(|c| *c == b'r' || *c == b'R')
            && bytes.get(i + 2).is_some_and(|c| *c == b'l' || *c == b'L')
            && bytes.get(i + 3) == Some(&b'(')
            && (i == 0 || (!bytes[i - 1].is_ascii_alphanumeric() && bytes[i - 1] != b'/'))
        {
            // Skip a bare url() token, whose address may contain `//`.
            let mut j = i + 4;
            let mut quote: Option<u8> = None;
            while j < end {
                let c = bytes[j];
                if let Some(q) = quote {
                    if c == b'\\' {
                        j += 2;
                        continue;
                    }
                    if c == q {
                        quote = None;
                    }
                } else if c == b'"' || c == b'\'' {
                    quote = Some(c);
                } else if c == b')' {
                    j += 1;
                    break;
                }
                j += 1;
            }
            i = j;
            continue;
        }
        if b == b'/' && bytes[i + 1] == b'/' {
            let mut j = i + 2;
            while j < end && bytes[j] != b'\n' && bytes[j] != b'\r' {
                j += 1;
            }
            last_comment = Some((i, j));
            i = if j < end { j + 1 } else { j };
            continue;
        }
        i += 1;
    }
    let Some((_, break_end)) = last_comment else {
        return false;
    };
    source.get(break_end..end).is_some_and(|suffix| {
        suffix
            .bytes()
            .all(|b| matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0c))
    })
}

/// Tests whether writing `whitespace` before the semicolon keeps the character
/// behind a backslash that ends the declaration's code. Line-break characters
/// are interchangeable because each closes an escape the same way.
pub(super) fn keeps_escaped_character(
    original_before_semicolon: &str,
    masked_before_semicolon: &str,
    whitespace: &str,
) -> bool {
    let run_len = masked_before_semicolon
        .as_bytes()
        .iter()
        .rev()
        .take_while(|b| is_css_whitespace_byte(**b))
        .count();
    let code = &masked_before_semicolon[..masked_before_semicolon.len() - run_len];
    if !has_odd_trailing_backslashes(code) {
        return true;
    }
    let standing = &original_before_semicolon[original_before_semicolon.len() - run_len..];
    let one = format!("{standing};");
    let written = format!("{whitespace};");
    opens_alike(&one, &written)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::StylisticDeclarationBlockSemicolonNewlineAfter;
    use crate::tester::{Tester, reject, reject_start};

    const NAME: &str = StylisticDeclarationBlockSemicolonNewlineAfter::NAME;

    const EXPECTEDAFTER: &str = "Expected newline after \";\"";
    const EXPECTEDAFTERMULTILINE: &str =
        "Expected newline after \";\" in a multi-line declaration block";
    const REJECTEDAFTERMULTILINE: &str =
        "Unexpected newline after \";\" in a multi-line declaration block";

    #[test]
    fn stylelint_always_declarations_without_a_run() {
        let pass: &[&str] = &["a {\ncolor: pink;\ntop: 0; }"];
        let fail: &[crate::tester::FailCase<'_>] = &[];
        Tester::new(NAME, json!(["always"]), pass, fail).test();
    }

    #[test]
    fn stylelint_always_multi_line_declarations_without_a_run() {
        let pass: &[&str] = &["a {\ncolor: pink;\ntop: 0; }"];
        let fail: &[crate::tester::FailCase<'_>] = &[];
        Tester::new(NAME, json!(["always-multi-line"]), pass, fail).test();
    }

    #[test]
    fn stylelint_always() {
        let pass: &[&str] = &[
            "a { color: pink /* c */ }",
            "a { color: pink;\n}",
            "a { color: pink;\r\n}",
            "a { color: pink;\n\n}",
            "a { color: pink;\r\n\r\n}",
            "a::before { content: \";a\";\n}",
            "a {\ncolor: pink;\n top:0;\n}",
            "a {\ncolor: pink;\n  top:0;\n}",
            "a {\ncolor: pink;\n\ttop:0;\n}",
            "a {\r\ncolor: pink;\r\n\ttop:0;\r\n}",
            "a { color: pink;\ntop: 0; }",
            "a { color: pink;\ntop: 0;}",
            "a { color: pink;\r\ntop: 0;}",
            "a { color: pink;\ntop: 0}",
            "a {\n  color: pink; /* 1 */\n  top: 0\n}",
            "a {\n  color: pink;    /* 1 */\n  top: 0\n}",
            "a {\r\n  color: pink;\t/* 1 */\r\n  top: 0\r\n}",
            "a {\n  color: pink;\n  /* 1 */\n  top: 0\n}",
            "a {\n  color: pink;\n  /* 1 */; top: 0\n}",
            "a {\r\n  color: pink;\r\n  /* 1 */; top: 0\r\n}",
            "a {\n  color: pink;\n  /* 1 */ top: 0\n}",
            "a {\n  color: pink; /* 1 */\n  /* 2 */ top: 0\n}",
            "a {\n  color: pink;\n  ;\n  /* 1 */\n  top: 0\n}",
            "a,\nb { color: pink;\ntop: 0}",
            "a,\r\nb { color: pink;\r\ntop: 0}",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a { color: pink;  \u{c}top: 0; }",
                "a { color: pink;\n  \u{c}top: 0; }",
                EXPECTEDAFTER,
                (1, 17),
            ),
            reject_start(
                "a { color: pink;top: 0; }",
                "a { color: pink;\ntop: 0; }",
                EXPECTEDAFTER,
                (1, 17),
            ),
            reject_start(
                "a { color: pink; top: 0; }",
                "a { color: pink;\n top: 0; }",
                EXPECTEDAFTER,
                (1, 17),
            ),
            reject_start(
                "a { color: pink;\ttop: 0; }",
                "a { color: pink;\n\ttop: 0; }",
                EXPECTEDAFTER,
                (1, 17),
            ),
            reject_start(
                "a {\n  color: pink; /* 1 */ top: 0\n}",
                "a {\n  color: pink; /* 1 */\n top: 0\n}",
                EXPECTEDAFTER,
                (2, 15),
            ),
            reject_start(
                "a {\r\n  color: pink; /* 1 */ top: 0\r\n}",
                "a {\r\n  color: pink; /* 1 */\r\n top: 0\r\n}",
                EXPECTEDAFTER,
                (2, 15),
            ),
            reject_start(
                "a { color: pink; \n top: 0; }",
                "a { color: pink;\n top: 0; }",
                EXPECTEDAFTER,
                (1, 17),
            ),
            reject_start(
                "a {\n  color: pink; /* 1 */ /* 2 */ top: 0\n}",
                "a {\n  color: pink; /* 1 */ /* 2 */\n top: 0\n}",
                EXPECTEDAFTER,
                (2, 15),
            ),
            reject_start(
                "a {\n  color: pink; /* 1 */ \n top: 0\n}",
                "a {\n  color: pink; /* 1 */\n top: 0\n}",
                EXPECTEDAFTER,
                (2, 15),
            ),
            reject_start(
                "a { color: pink; ;\n top: 0; }",
                "a { color: pink;\n ;\n top: 0; }",
                EXPECTEDAFTER,
                (1, 17),
            ),
            reject_start(
                "a { color: pink;;\n top: 0; }",
                "a { color: pink;\n;\n top: 0; }",
                EXPECTEDAFTER,
                (1, 17),
            ),
            reject_start(
                "a {\n  color: pink;;\n  /* 1 */\n  top: 0\n}",
                "a {\n  color: pink;\n;\n  /* 1 */\n  top: 0\n}",
                EXPECTEDAFTER,
                (2, 15),
            ),
            reject_start(
                "a {\r\n  color: pink;;\r\n  /* 1 */\r\n  top: 0\r\n}",
                "a {\r\n  color: pink;\r\n;\r\n  /* 1 */\r\n  top: 0\r\n}",
                EXPECTEDAFTER,
                (2, 15),
            ),
            reject_start(
                "a {\n  color: pink;;\n  /* 1 */ top: 0\n}",
                "a {\n  color: pink;\n;\n  /* 1 */ top: 0\n}",
                EXPECTEDAFTER,
                (2, 15),
            ),
            reject_start(
                "a {\n  color: pink; \n  /* 1 */\n  top: 0\n}",
                "a {\n  color: pink;\n  /* 1 */\n  top: 0\n}",
                EXPECTEDAFTER,
                (2, 15),
            ),
            reject_start(
                "a {\n  color: pink;;/* 1 */\n  top: 0\n}",
                "a {\n  color: pink;\n;/* 1 */\n  top: 0\n}",
                EXPECTEDAFTER,
                (2, 15),
            ),
            reject_start(
                "a {\n  color: pink;;\n  /* 1 */\n}",
                "a {\n  color: pink;\n;\n  /* 1 */\n}",
                EXPECTEDAFTER,
                (2, 15),
            ),
        ];
        Tester::new(NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_always_multi_line() {
        let pass: &[&str] = &[
            "a {\ncolor: pink;\n}",
            "a::before {\ncontent: \";a\";\n}",
            "a::before {\r\ncontent: \";a\";\r\n}",
            "a {\ncolor: pink;\n top:0;\n}",
            "a {\ncolor: pink;\n  top:0;\n}",
            "a {\r\ncolor: pink;\r\n  top:0;\r\n}",
            "a {\ncolor: pink;\n\ttop:0;\n}",
            "a {\ncolor: pink;\ntop: 0; }",
            "a {\ncolor: pink;\ntop: 0;}",
            "a { color: pink; top: 0; }",
            "a { color: pink; /* 1 */ top: 0; }",
            "a {\n  color: pink;\n  /* 1 */ top: 0\n}",
            "a,\nb { color: pink; top: 0}",
            "a,\r\nb { color: pink; top: 0}",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a {\n  color: pink;;\n  /* 1 */\n  top: 0\n}",
                "a {\n  color: pink;\n;\n  /* 1 */\n  top: 0\n}",
                EXPECTEDAFTERMULTILINE,
                (2, 15),
            ),
            reject_start(
                "a {\ncolor: pink;top: 0;\n}",
                "a {\ncolor: pink;\ntop: 0;\n}",
                EXPECTEDAFTERMULTILINE,
                (2, 13),
            ),
            reject_start(
                "a {\ncolor: pink; top: 0;\n}",
                "a {\ncolor: pink;\n top: 0;\n}",
                EXPECTEDAFTERMULTILINE,
                (2, 13),
            ),
            reject_start(
                "a {\r\ncolor: pink; top: 0;\r\n}",
                "a {\r\ncolor: pink;\r\n top: 0;\r\n}",
                EXPECTEDAFTERMULTILINE,
                (2, 13),
            ),
            reject_start(
                "a {\ncolor: pink;\ttop: 0;\n}",
                "a {\ncolor: pink;\n\ttop: 0;\n}",
                EXPECTEDAFTERMULTILINE,
                (2, 13),
            ),
            reject_start(
                "a {\r\ncolor: pink;\ttop: 0;\r\n}",
                "a {\r\ncolor: pink;\r\n\ttop: 0;\r\n}",
                EXPECTEDAFTERMULTILINE,
                (2, 13),
            ),
        ];
        Tester::new(NAME, json!(["always-multi-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_never_multi_line() {
        let pass: &[&str] = &[
            "a {\ncolor: pink;\n}",
            "a {\r\ncolor: pink;\r\n}",
            "a::before {\ncontent: \";\na\";\n}",
            "a {\ncolor: pink;top: 0; }",
            "a {\ncolor: pink;top: 0;}",
            "a { color: pink; top: 0; }",
            "a,\nb { color: pink; top: 0}",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a {\ncolor: pink; top: 0;\n}",
                "a {\ncolor: pink;top: 0;\n}",
                REJECTEDAFTERMULTILINE,
                (2, 13),
            ),
            reject_start(
                "a {\ncolor: pink;  top: 0;\n}",
                "a {\ncolor: pink;top: 0;\n}",
                REJECTEDAFTERMULTILINE,
                (2, 13),
            ),
            reject_start(
                "a {\ncolor: pink;\ntop: 0;\n}",
                "a {\ncolor: pink;top: 0;\n}",
                REJECTEDAFTERMULTILINE,
                (2, 13),
            ),
            reject_start(
                "a {\r\ncolor: pink;\r\ntop: 0;\r\n}",
                "a {\r\ncolor: pink;top: 0;\r\n}",
                REJECTEDAFTERMULTILINE,
                (2, 13),
            ),
            reject_start(
                "a {\ncolor: pink;\ttop: 0;\n}",
                "a {\ncolor: pink;top: 0;\n}",
                REJECTEDAFTERMULTILINE,
                (2, 13),
            ),
            reject_start(
                "a {\ncolor: pink; /*comment*/ top: 0;\n}",
                "a {\ncolor: pink; /*comment*/top: 0;\n}",
                REJECTEDAFTERMULTILINE,
                (2, 13),
            ),
            reject_start(
                "a {\n  color: pink; /* 1 */ /* 2 */\ntop: 0\n}",
                "a {\n  color: pink; /* 1 */ /* 2 */top: 0\n}",
                REJECTEDAFTERMULTILINE,
                (2, 15),
            ),
            reject_start(
                "a {\n  color: pink; /* 1 */ \n top: 0\n}",
                "a {\n  color: pink; /* 1 */top: 0\n}",
                REJECTEDAFTERMULTILINE,
                (2, 15),
            ),
            reject_start(
                "a {\n  color: pink;\n  /* 1 */ top: 0\n}",
                "a {\n  color: pink;\n  /* 1 */top: 0\n}",
                REJECTEDAFTERMULTILINE,
                (2, 15),
            ),
            reject_start(
                "a {\ncolor: pink; ;\ntop: 0;\n}",
                "a {\ncolor: pink;;\ntop: 0;\n}",
                REJECTEDAFTERMULTILINE,
                (2, 13),
            ),
        ];
        Tester::new(NAME, json!(["never-multi-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_always_html() {
        let pass: &[&str] = &[
            "<div style=\"color: pink;\ntop: 0;\">x</div>",
            "<div style=\"color: pink\">x</div>",
            "<div style=\"\">x</div>",
            "<span :style=\"{ color: 'pink' }\">x</span>",
            "<style>a { color: pink;\ntop: 0; }</style>",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[reject_start(
            "<div style=\"color: pink;top: 0;\">x</div>",
            "<div style=\"color: pink;\ntop: 0;\">x</div>",
            EXPECTEDAFTER,
            (1, 25),
        )];
        Tester::new(NAME, json!(["always"]), pass, fail)
            .with_custom_syntax("postcss-html")
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_always_scss() {
        let pass: &[&str] = &[
            "a {\n\tfont: 12px\n\t{ family: serif; }\n\ttop: 0;\n}",
            "a { font: 12px { family: serif; }; top: 0; }",
            "$a: 1;$b: 2;",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[];
        Tester::new(
            "@stylistic/scss/declaration-block-semicolon-newline-after",
            json!(["always"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }

    #[test]
    fn stylelint_never_multi_line_scss() {
        let pass: &[&str] = &["a {\n\tfont: 12px\n\t{ family: serif; }\n\ttop: 0;\n}"];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a { color: pink;// c\ntop: 0;\n}",
                None,
                REJECTEDAFTERMULTILINE,
                (1, 17),
            ),
            reject_start(
                "a { color: pink;\n// c\ntop: 0;\n}",
                None,
                REJECTEDAFTERMULTILINE,
                (1, 17),
            ),
            reject_start(
                "a { color: red // c\n;\ntop: 0;\n}",
                "a { color: red // c\n;top: 0;\n}",
                REJECTEDAFTERMULTILINE,
                (2, 2),
            ),
            reject_start(
                "a { color: pink;\n/* b */\ntop: 0;\n}",
                "a { color: pink;\n/* b */top: 0;\n}",
                REJECTEDAFTERMULTILINE,
                (1, 17),
            ),
        ];
        Tester::new(
            "@stylistic/scss/declaration-block-semicolon-newline-after",
            json!(["never-multi-line"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }

    #[test]
    fn stylelint_always_scss_html() {
        let pass: &[&str] = &["<style lang=\"scss\">$a: 1;$b: 2;</style>"];
        let fail: &[crate::tester::FailCase<'_>] = &[];
        Tester::new(
            "@stylistic/scss/declaration-block-semicolon-newline-after",
            json!(["always"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-html")
        .test();
    }

    #[test]
    fn stylelint_never_multi_line_less() {
        let pass: &[&str] = &[];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject(
                "a {\n\tcolor: pink // ; /* c */\n\t;\n\ttop: 0;\n}",
                "a {\n\tcolor: pink // ; /* c */\n\t;top: 0;\n}",
                REJECTEDAFTERMULTILINE,
                (3, 3, 3, 4),
            ),
            reject_start(
                "a { color: pink;// c\ntop: 0;\n}",
                None,
                REJECTEDAFTERMULTILINE,
                (1, 17),
            ),
            reject_start(
                "a { color: pink;\n// c\ntop: 0;\n}",
                None,
                REJECTEDAFTERMULTILINE,
                (1, 17),
            ),
            reject_start(
                "a { color: red // c\n;\ntop: 0;\n}",
                "a { color: red // c\n;top: 0;\n}",
                REJECTEDAFTERMULTILINE,
                (2, 2),
            ),
            reject_start(
                "a { color: pink;\n/* b */\ntop: 0;\n}",
                "a { color: pink;\n/* b */top: 0;\n}",
                REJECTEDAFTERMULTILINE,
                (1, 17),
            ),
        ];
        Tester::new(
            "@stylistic/less/declaration-block-semicolon-newline-after",
            json!(["never-multi-line"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-less")
        .with_fix(true)
        .test();
    }

    #[test]
    fn stylelint_always_less() {
        let pass: &[&str] = &["a {\n\tcolor: pink // ; top: 0; left: 0\n}"];
        let fail: &[crate::tester::FailCase<'_>] = &[reject_start(
            "a {\n\t--x: pink !important // ; top: 0;\n\tright: 0;\n}",
            "a {\n\t--x: pink !important // ;\n top: 0;\n\tright: 0;\n}",
            EXPECTEDAFTER,
            (2, 27),
        )];
        Tester::new(
            "@stylistic/less/declaration-block-semicolon-newline-after",
            json!(["always"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-less")
        .with_fix(true)
        .test();
    }
}
