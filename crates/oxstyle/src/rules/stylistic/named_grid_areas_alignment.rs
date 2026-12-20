//! Aligns the cells of the rows of grid area strings (`@stylistic/named-grid-areas-alignment`).
//!
//! Aligns every top-level string of `grid-template-areas`, `grid-template` and `grid`
//! as a row of cells; optional `gap`, `alignQuotes` and `alignColumns` shape the
//! spacing and table layout without rewriting anything outside the rows.

use std::collections::HashMap;

use serde_json::Value;

use super::{
    common::{NodeKind, report_charset_warning, span, tree},
    max_line_length::{blank_comments, comment_spans, reading_for_syntax},
};
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Aligns the cells of the rows of `grid-template-areas`, `grid-template` and `grid`.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/named-grid-areas-alignment/README.md>
    ///
    /// ### What it does
    ///
    /// Lays the top-level strings of `grid-template-areas`, `grid-template` and `grid`
    /// out as a table so cells line up across rows, keeping sizes, line names, the
    /// solidus and comments as written. `gap` sets the spaces between cells (default
    /// `1`); `alignQuotes` pads shorter rows inside their closing quotes; and
    /// `alignColumns` lays the line names and sizes beside shorthand rows out as
    /// columns. A declaration spanning lines pads cells to the widest cell; one-line
    /// declarations only normalize each row's spacing.
    ///
    /// ### Why is this bad?
    ///
    /// Misaligned grid rows are hard to read and edit.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a {
    ///   grid-template-areas:
    ///     'a a a'
    ///     'bb bb bb';
    /// }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a {
    ///   grid-template-areas:
    ///     'a  a  a'
    ///     'bb bb bb';
    /// }
    /// ```
    "@stylistic/named-grid-areas-alignment", style, fix = fix;
    #[derive(Debug, Clone)]
    pub struct StylisticNamedGridAreasAlignment {
        /// Spaces between cells, and between the columns of a shorthand table.
        gap: usize,
        /// Whether closing quotes of rows are padded to the widest row.
        align_quotes: bool,
        /// Whether line names and sizes beside shorthand rows are aligned as columns.
        align_columns: bool,
    }
}

impl CssRule for StylisticNamedGridAreasAlignment {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        if primary != Some(&Value::Bool(true)) {
            return None;
        }
        let mut gap = 1usize;
        let mut align_quotes = false;
        let mut align_columns = false;
        // Validate the same option shapes as Stylelint's `validateOptions`: any number
        // for `gap` (converted to a repeat count) and booleans for the switches.
        if let Some(secondary) = secondary
            && !secondary.is_null()
        {
            let obj = secondary.as_object()?;
            for (key, value) in obj {
                match key.as_str() {
                    "gap" => {
                        let n = value.as_f64()?;
                        if !n.is_finite() {
                            return None;
                        }
                        gap = n.max(0.0).trunc() as usize;
                    }
                    "alignQuotes" => align_quotes = value.as_bool()?,
                    "alignColumns" => align_columns = value.as_bool()?,
                    _ => return None,
                }
            }
        }
        Some(Self {
            gap,
            align_quotes,
            align_columns,
        })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        report_charset_warning(ctx, Self::NAME);
        let tree = tree(ctx);
        let source = tree.source;
        let reading = reading_for_syntax(ctx.syntax);

        for node in tree.nodes.iter().skip(1) {
            let NodeKind::Declaration {
                prop,
                prop_span,
                between,
                ..
            } = node.kind
            else {
                continue;
            };
            if !is_grid_areas_property(prop) {
                continue;
            }
            // Match Stylelint's `syntax.read(declaration)` value range; offsets in the
            // checks and fixes below are relative to this original source slice.
            let Some((value_start, value_end)) =
                declaration_value_region(source, prop_span.end, between, ctx.syntax)
            else {
                continue;
            };
            if value_start >= value_end {
                continue;
            }
            let declaration_value = &source[value_start..value_end];
            let comments = comment_spans(declaration_value, reading);
            // Blank comments to spaces, not remove them, so every parse index is an
            // index of the original declaration value.
            let blanked_value = blank_comments(declaration_value, &comments);
            let parsed_nodes = parse_value(&blanked_value);
            // A break inside a row is written over, so only breaks outside rows make
            // the declaration multiline and ask for cell padding.
            let is_multiline = spans_lines_outside_rows(declaration_value, &parsed_nodes);

            let grid_rows: Vec<&VNode> = parsed_nodes
                .iter()
                .filter(|node| matches!(node.kind, VKind::String { .. }))
                .collect();

            // Row text is trimmed of CSS whitespace and runs are collapsed to a single
            // space; JS `trim`/`\s` would also take a no-break space out of a cell name.
            let rows: Vec<String> = grid_rows
                .iter()
                .map(|node| {
                    let VKind::String { value, .. } = &node.kind else {
                        return String::new();
                    };
                    normalize_row(value)
                })
                .collect();

            let mut max_cells_count = 0usize;
            let mut table: Vec<Vec<String>> = Vec::with_capacity(rows.len());
            for row in &rows {
                let cells: Vec<String> = row.split(' ').map(str::to_owned).collect();
                max_cells_count = max_cells_count.max(cells.len());
                table.push(cells);
            }

            // Column widths count code points, as upstream `countCharacters`; UTF-16 code
            // units would make an astral character widen its column twice.
            let mut max_cell_widths = Vec::with_capacity(max_cells_count);
            for index in 0..max_cells_count {
                let max = table
                    .iter()
                    .map(|row| count_characters(row.get(index).map_or("", String::as_str)))
                    .max()
                    .unwrap_or(0);
                max_cell_widths.push(max);
            }

            let reference_gap = " ".repeat(self.gap);
            let mut max_row_width = 0usize;
            let mut formatted: Vec<String> = table
                .iter()
                .map(|row| {
                    let formatted_row = row
                        .iter()
                        .enumerate()
                        .map(|(index, cell)| {
                            if is_multiline {
                                pad_to_width(cell, max_cell_widths.get(index).copied().unwrap_or(0))
                            } else {
                                cell.clone()
                            }
                        })
                        .collect::<Vec<_>>()
                        .join(&reference_gap);
                    max_row_width = max_row_width.max(count_characters(&formatted_row));
                    if self.align_quotes {
                        formatted_row
                    } else {
                        trim_end_css_ws(&formatted_row).to_owned()
                    }
                })
                .collect();

            // Under `alignQuotes` in a multiline declaration each short row is padded
            // inside its closing quote to the widest formatted row, so quotes line up.
            if self.align_quotes && is_multiline {
                formatted = formatted
                    .into_iter()
                    .map(|row| {
                        if count_characters(&row) == max_row_width {
                            row
                        } else {
                            let clean_row = trim_end_css_ws(&row).to_owned();
                            pad_to_width(&clean_row, max_row_width)
                        }
                    })
                    .collect();
            }

            let mut row_texts: HashMap<usize, String> = HashMap::new();
            for (index, node) in grid_rows.iter().enumerate() {
                let VKind::String { quote, .. } = &node.kind else {
                    continue;
                };
                let text = formatted.get(index).map_or("", String::as_str);
                row_texts.insert(node.start, format!("{quote}{text}{quote}"));
            }

            let padding = if self.align_columns {
                let lines = grid_table_lines(declaration_value, &parsed_nodes);
                column_padding(&lines, declaration_value, &row_texts, self.gap)
            } else {
                HashMap::new()
            };

            // Rebuild the value from top-level parse nodes: rows take their formatted
            // text, table gaps their column padding, and everything else its original
            // source slice so comments, calls and odd spacing stay byte-for-byte.
            let mut formatted_value = String::with_capacity(declaration_value.len());
            for node in &parsed_nodes {
                if let Some(text) = row_texts.get(&node.start) {
                    formatted_value.push_str(text);
                } else if let Some(text) = padding.get(&node.start) {
                    formatted_value.push_str(text);
                } else {
                    let end = node.end.min(declaration_value.len());
                    if node.start <= end {
                        formatted_value.push_str(&declaration_value[node.start..end]);
                    }
                }
            }

            if formatted_value == declaration_value {
                continue;
            }

            // Report the value's own non-whitespace range: leading/trailing whitespace
            // and comments (blanked to spaces) are outside the Stylelint range. The
            // lengths come from the blanked copy so comments count as outer whitespace.
            let value_head = blanked_value
                .bytes()
                .take_while(|b| is_css_ws_byte(*b))
                .count();
            let value_length = trim_end_css_ws(&blanked_value).len();
            let report_span = span(value_start + value_head, value_start + value_length);
            ctx.report_with_fix(
                Self::NAME,
                report_span,
                format!("Expected `{prop}` value to be aligned"),
                Fix::single(span(value_start, value_end), formatted_value),
            );
        }
    }
}

/// Property names read by the rule, in any ASCII case as `GRID_AREAS_PROPERTY` does.
fn is_grid_areas_property(prop: &str) -> bool {
    prop.eq_ignore_ascii_case("grid-template-areas")
        || prop.eq_ignore_ascii_case("grid-template")
        || prop.eq_ignore_ascii_case("grid")
}

fn is_css_ws_byte(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0c)
}

fn trim_start_css_ws(text: &str) -> &str {
    let bytes = text.as_bytes();
    let mut start = 0usize;
    while start < bytes.len() && is_css_ws_byte(bytes[start]) {
        start += 1;
    }
    &text[start..]
}

fn trim_end_css_ws(text: &str) -> &str {
    let bytes = text.as_bytes();
    let mut end = bytes.len();
    while end > 0 && is_css_ws_byte(bytes[end - 1]) {
        end -= 1;
    }
    &text[..end]
}

/// Trims CSS whitespace and collapses every run of it inside a row to one space.
fn normalize_row(value: &str) -> String {
    let trimmed = trim_end_css_ws(trim_start_css_ws(value));
    let mut out = String::with_capacity(trimmed.len());
    let mut in_ws = false;
    for ch in trimmed.chars() {
        if matches!(ch, ' ' | '\t' | '\n' | '\r' | '\u{0c}') {
            if !in_ws {
                out.push(' ');
                in_ws = true;
            }
        } else {
            out.push(ch);
            in_ws = false;
        }
    }
    out
}

/// Counts Unicode scalar values, matching upstream `[...text].length` rather than
/// UTF-16 code units.
fn count_characters(text: &str) -> usize {
    text.chars().count()
}

/// Pads with spaces to `width` characters, clamping when already wider as `padEnd`.
fn pad_to_width(text: &str, width: usize) -> String {
    let count = count_characters(text);
    let mut out = String::with_capacity(text.len() + width.saturating_sub(count));
    out.push_str(text);
    for _ in count..width {
        out.push(' ');
    }
    out
}

/// Whether a byte can continue a CSS identifier, matching scanner identifier bytes.
fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-') || b >= 0x80
}

fn is_whitespace_or_nothing(text: &str) -> bool {
    text.bytes().all(is_css_ws_byte)
}

fn has_line_break(text: &str) -> bool {
    text.as_bytes().contains(&b'\n')
}

// ---------------------------------------------------------------------------------------------
// A postcss-value-parser compatible top-level parser.
// ---------------------------------------------------------------------------------------------

/// Top-level node kinds needed from `postcss-value-parser`.
#[derive(Debug, Clone)]
enum VKind {
    /// Quoted string with its quote character and raw inner text.
    String {
        quote: char,
        value: String,
    },
    /// Whitespace run (`code <= 32`, matching the parser's whitespace rule).
    Space,
    /// `,`, `/` or `:` divider; its span also holds surrounding whitespace.
    Div,
    Word,
    /// Function call or parenthesized group covering its full balanced extent.
    Function,
    Comment,
}

/// A top-level value node with byte spans into the parsed text.
#[derive(Debug, Clone)]
struct VNode {
    kind: VKind,
    start: usize,
    end: usize,
}

/// Parses `postcss-value-parser` top-level nodes with matching spans.
///
/// Spans must partition the text and match the parser's quirks because formatting
/// slices every non-row node back from the original value and keys padding by node
/// start: dividers absorb adjacent whitespace, strings honor backslash parity, and a
/// bare `url(...)` reads to its first unescaped `)` as one node.
fn parse_value(text: &str) -> Vec<VNode> {
    let parser = Parser {
        text,
        bytes: text.as_bytes(),
    };
    let mut pos = 0usize;
    parser.parse_sequence(&mut pos, false, false)
}

struct Parser<'a> {
    text: &'a str,
    bytes: &'a [u8],
}

impl Parser<'_> {
    /// Parses one sequence, stopping before `)` when inside a function.
    ///
    /// Recursion only locates the matching close for non-url functions; nested nodes
    /// are discarded because the rule works on top-level nodes only.
    fn parse_sequence(&self, pos: &mut usize, inside_function: bool, in_calc: bool) -> Vec<VNode> {
        let bytes = self.bytes;
        let len = bytes.len();
        let mut nodes: Vec<VNode> = Vec::new();
        let mut pending_name: Option<String> = None;
        let mut pending_before: Option<usize> = None;

        while *pos < len {
            let start = *pos;
            let b = bytes[start];

            if inside_function && b == b')' {
                break;
            }

            if b <= 32 {
                let mut next = start;
                while next < len && bytes[next] <= 32 {
                    next += 1;
                }
                let next_byte = bytes.get(next).copied();
                if next_byte == Some(b')') && inside_function {
                    // Whitespace before a closing parenthesis belongs to the function,
                    // not to a child node.
                    *pos = next;
                    continue;
                }
                // A divider owns the whitespace after it in its span; upstream
                // `postcss-value-parser` extends `div.sourceEndIndex` by that run.
                if let Some(last) = nodes.last_mut()
                    && matches!(last.kind, VKind::Div)
                {
                    last.end = next;
                    *pos = next;
                    continue;
                }
                // Whitespace before a divider becomes its leading `before` run, except a
                // slash in `calc()` or a comment opener, which the parser treats as code.
                let before_div = match next_byte {
                    Some(b',' | b':') => true,
                    Some(b'/') => bytes.get(next + 1).copied() != Some(b'*') && !in_calc,
                    _ => false,
                };
                if before_div {
                    pending_before = Some(start);
                } else {
                    nodes.push(VNode {
                        kind: VKind::Space,
                        start,
                        end: next,
                    });
                }
                *pos = next;
                continue;
            }

            if b == b'\'' || b == b'"' {
                // A closing quote is escaped by an odd run of backslashes; an unclosed
                // string runs to the end of the value and keeps that extent as its span.
                let quote = char::from(b);
                let mut search = start;
                let mut closed = false;
                let mut close_pos = len;
                while let Some(rel) = self.text[search + 1..].find(quote) {
                    let candidate = search + 1 + rel;
                    let mut escape_pos = candidate;
                    let mut escaped = false;
                    while escape_pos > 0 && bytes[escape_pos - 1] == b'\\' {
                        escape_pos -= 1;
                        escaped = !escaped;
                    }
                    if escaped {
                        search = candidate;
                        continue;
                    }
                    close_pos = candidate;
                    closed = true;
                    break;
                }
                let end = if closed { close_pos + 1 } else { len };
                let value = self.text[start + 1..if closed { close_pos } else { len }].to_owned();
                nodes.push(VNode {
                    kind: VKind::String { quote, value },
                    start,
                    end,
                });
                *pos = if closed { close_pos + 1 } else { len };
                pending_name = None;
                pending_before = None;
                continue;
            }

            // Block comments are normally blanked before parsing; keep this branch for
            // parity with the parser when one survives inside a value.
            if b == b'/' && bytes.get(start + 1) == Some(&b'*') {
                let close = self.text[start..].find("*/");
                let end = match close {
                    Some(rel) => start + rel + 2,
                    None => len,
                };
                nodes.push(VNode {
                    kind: VKind::Comment,
                    start,
                    end: end.min(len),
                });
                *pos = end.min(len);
                pending_name = None;
                pending_before = None;
                continue;
            }

            if in_calc && (b == b'/' || b == b'*') {
                nodes.push(VNode {
                    kind: VKind::Word,
                    start,
                    end: start + 1,
                });
                *pos = start + 1;
                pending_name = None;
                pending_before = None;
                continue;
            }

            if b == b'/' || b == b',' || b == b':' {
                let node_start = pending_before.take().unwrap_or(start);
                nodes.push(VNode {
                    kind: VKind::Div,
                    start: node_start,
                    end: start + 1,
                });
                *pos = start + 1;
                pending_name = None;
                continue;
            }

            if b == b'(' {
                let name = pending_name.take().unwrap_or_default();
                let open_pos = start;
                let mut p = open_pos + 1;
                while p < len && bytes[p] <= 32 {
                    p += 1;
                }
                let mut node_start = open_pos.saturating_sub(name.len());
                if node_start > open_pos {
                    node_start = open_pos;
                }
                // `postcss-value-parser` special-cases lowercase `url(` followed by no
                // quote: it reads to the first unescaped `)` as one function node.
                if name == "url" && !matches!(bytes.get(p), Some(b'\'' | b'"')) {
                    let mut close = None;
                    let mut scan = p;
                    while scan < len {
                        if bytes[scan] == b')' {
                            let mut before = scan;
                            let mut backslashes = 0usize;
                            while before > 0 && bytes[before - 1] == b'\\' {
                                before -= 1;
                                backslashes += 1;
                            }
                            if backslashes.is_multiple_of(2) {
                                close = Some(scan);
                                break;
                            }
                        }
                        scan += 1;
                    }
                    let end = close.map_or(len, |c| c + 1);
                    nodes.push(VNode {
                        kind: VKind::Function,
                        start: node_start,
                        end,
                    });
                    *pos = end;
                    pending_before = None;
                    continue;
                }
                let mut inner_pos = p;
                let _inner = self.parse_sequence(&mut inner_pos, true, name == "calc");
                let closed = inner_pos < len && bytes[inner_pos] == b')';
                let end = if closed { inner_pos + 1 } else { len };
                nodes.push(VNode {
                    kind: VKind::Function,
                    start: node_start,
                    end,
                });
                *pos = end;
                pending_before = None;
                continue;
            }

            // Word tokens skip the character behind a backslash and stop at whitespace,
            // quotes, dividers, `(`, `*` in `calc()` and `)` inside a function.
            let mut next = start;
            loop {
                if next >= len {
                    break;
                }
                let ch = bytes[next];
                if ch == b'\\' {
                    next += 1;
                    if next < len {
                        next += utf8_width(bytes[next]);
                    }
                } else {
                    next += utf8_width(ch);
                }
                if next >= len {
                    break;
                }
                let stop = bytes[next];
                if stop <= 32
                    || matches!(stop, b'\'' | b'"' | b',' | b':' | b'/' | b'(')
                    || (in_calc && stop == b'*')
                    || (inside_function && stop == b')')
                {
                    break;
                }
            }
            let word = &self.text[start..next];
            if next < len && bytes[next] == b'(' {
                pending_name = Some(word.to_owned());
                *pos = next;
                pending_before = None;
                continue;
            }
            nodes.push(VNode {
                kind: VKind::Word,
                start,
                end: next,
            });
            *pos = next;
            pending_name = None;
            pending_before = None;
        }

        nodes
    }
}

fn utf8_width(first: u8) -> usize {
    if first < 0x80 {
        1
    } else if first < 0xE0 {
        2
    } else if first < 0xF0 {
        3
    } else {
        4
    }
}

// ---------------------------------------------------------------------------------------------
// Grid table lines and column padding.
// ---------------------------------------------------------------------------------------------

/// Columns of a shorthand table line, in source order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum GridColumn {
    Names,
    Row,
    Size,
    Trailing,
}

/// Byte range in the original declaration value.
#[derive(Debug, Clone, Copy)]
struct Span {
    start: usize,
    end: usize,
}

struct GridToken {
    span: Span,
    column: GridColumn,
}

/// One shorthand line holding exactly one top-level row string.
struct GridTableLine {
    tokens: Vec<GridToken>,
    gaps: Vec<Span>,
}

/// Whether a line break stands in a non-row node of the original value.
///
/// Slices come from the original text because a blanked comment holds spaces in the
/// parse copy while its source still contains line breaks.
fn spans_lines_outside_rows(value: &str, nodes: &[VNode]) -> bool {
    nodes.iter().any(|node| {
        !matches!(node.kind, VKind::String { .. })
            && has_line_break(&value[node.start.min(value.len())..node.end.min(value.len())])
    })
}

/// Splits a multiline shorthand into row lines and their column tokens.
///
/// A line is the stretch between break-holding whitespace nodes and is read only if
/// it holds exactly one top-level string and does not open on a comment. Tokens run
/// to the first divider or comment; line names before the row, the size behind it
/// unless it opens on `[`, then trailing names. Gaps hold whitespace runs between
/// tokens, which `column_padding` replaces.
fn grid_table_lines(value: &str, nodes: &[VNode]) -> Vec<GridTableLine> {
    if !spans_lines_outside_rows(value, nodes) {
        return Vec::new();
    }
    let mut lines: Vec<GridTableLine> = Vec::new();
    let mut segment: Vec<&VNode> = Vec::new();
    let mut opens_on_comment = false;

    let close_segment =
        |segment: &mut Vec<&VNode>, lines: &mut Vec<GridTableLine>, skipped_initial: &mut bool| {
            let nodes_of_line = std::mem::take(segment);
            let skipped = *skipped_initial;
            *skipped_initial = false;
            if skipped
                || nodes_of_line
                    .iter()
                    .filter(|node| matches!(node.kind, VKind::String { .. }))
                    .count()
                    != 1
            {
                return;
            }
            let mut tokens: Vec<GridToken> = Vec::new();
            let mut gaps: Vec<Span> = Vec::new();
            let mut row_seen = false;
            let mut pending: Option<Span> = None;
            for node in nodes_of_line {
                let start = node.start.min(value.len());
                let end = node.end.min(value.len());
                let slice = &value[start..end];
                if matches!(node.kind, VKind::Space) {
                    // A comment blanked to spaces is text in the original slice; the
                    // tokens end there instead of treating it as a run.
                    if !is_whitespace_or_nothing(slice) {
                        break;
                    }
                    if !tokens.is_empty() {
                        pending = Some(Span { start, end });
                    }
                    continue;
                }
                if matches!(node.kind, VKind::Div | VKind::Comment) {
                    break;
                }
                let column = if row_seen {
                    if tokens
                        .last()
                        .is_some_and(|token| token.column == GridColumn::Row)
                        && !slice.starts_with('[')
                    {
                        GridColumn::Size
                    } else {
                        GridColumn::Trailing
                    }
                } else if matches!(node.kind, VKind::String { .. }) {
                    GridColumn::Row
                } else {
                    GridColumn::Names
                };
                if matches!(node.kind, VKind::String { .. }) {
                    row_seen = true;
                }
                if let Some(gap) = pending.take() {
                    gaps.push(gap);
                }
                tokens.push(GridToken {
                    span: Span { start, end },
                    column,
                });
            }
            if tokens.iter().any(|token| token.column == GridColumn::Row) {
                lines.push(GridTableLine { tokens, gaps });
            }
        };

    for node in nodes {
        let start = node.start.min(value.len());
        let end = node.end.min(value.len());
        let slice = &value[start..end];
        if matches!(node.kind, VKind::Space) && has_line_break(slice) {
            close_segment(&mut segment, &mut lines, &mut opens_on_comment);
            // A comment right behind the break is folded into this whitespace node;
            // text after the last newline means the next line opens on a comment.
            let last_line = slice.rsplit_once('\n').map_or(slice, |(_, last)| last);
            opens_on_comment = !is_whitespace_or_nothing(last_line);
            continue;
        }
        segment.push(node);
    }
    close_segment(&mut segment, &mut lines, &mut opens_on_comment);
    lines
}

/// Computes the padding for every gap between tokens of each table line.
///
/// A column is as wide as its widest text (tokens of one column on a line joined by
/// one space); columns stand `gap` apart where a line has them. Two tokens of the
/// same column on one line stay a single space apart. Nothing is written before the
/// first token of a line, so indentation stays where the author put it.
fn column_padding(
    lines: &[GridTableLine],
    declaration_value: &str,
    row_texts: &HashMap<usize, String>,
    gap: usize,
) -> HashMap<usize, String> {
    let line_texts: Vec<Vec<(GridColumn, String)>> = lines
        .iter()
        .map(|line| {
            line.tokens
                .iter()
                .map(|token| {
                    let text = if token.column == GridColumn::Row {
                        row_texts.get(&token.span.start).cloned()
                    } else {
                        None
                    }
                    .unwrap_or_else(|| {
                        let start = token.span.start.min(declaration_value.len());
                        let end = token.span.end.min(declaration_value.len());
                        declaration_value[start..end].to_owned()
                    });
                    (token.column, text)
                })
                .collect()
        })
        .collect();

    let columns = [
        GridColumn::Names,
        GridColumn::Row,
        GridColumn::Size,
        GridColumn::Trailing,
    ];
    let mut widths: HashMap<GridColumn, usize> = HashMap::new();
    for tokens in &line_texts {
        for column in columns {
            let text = tokens
                .iter()
                .filter(|(token_column, _)| *token_column == column)
                .map(|(_, text)| text.as_str())
                .collect::<Vec<_>>()
                .join(" ");
            let width = count_characters(&text);
            let entry = widths.entry(column).or_insert(0);
            *entry = (*entry).max(width);
        }
    }
    let width = |column: GridColumn| widths.get(&column).copied().unwrap_or(0);
    let row_offset = if width(GridColumn::Names) > 0 {
        width(GridColumn::Names) + gap
    } else {
        0
    };
    let size_offset = row_offset + width(GridColumn::Row) + gap;
    let trailing_offset = size_offset
        + if width(GridColumn::Size) > 0 {
            width(GridColumn::Size) + gap
        } else {
            0
        };
    let offsets = |column: GridColumn| match column {
        GridColumn::Names => 0,
        GridColumn::Row => row_offset,
        GridColumn::Size => size_offset,
        GridColumn::Trailing => trailing_offset,
    };

    let mut writes: HashMap<usize, String> = HashMap::new();
    for (at, line) in lines.iter().enumerate() {
        let tokens = &line_texts[at];
        let mut written = tokens
            .first()
            .map_or_else(String::new, |(_, text)| text.clone());
        for index in 1..tokens.len() {
            let (previous_column, _) = &tokens[index - 1];
            let (token_column, token_text) = &tokens[index];
            let Some(run) = line.gaps.get(index - 1) else {
                continue;
            };
            let padding = if previous_column == token_column {
                " ".to_owned()
            } else {
                let offset = offsets(*token_column);
                " ".repeat(offset.saturating_sub(count_characters(&written)))
            };
            writes.insert(run.start, padding.clone());
            written.push_str(&padding);
            written.push_str(token_text);
        }
    }
    writes
}

// ---------------------------------------------------------------------------------------------
// Declaration value region.
// ---------------------------------------------------------------------------------------------

fn trim_css_ws_end_len(text: &str) -> usize {
    let bytes = text.as_bytes();
    let mut end = bytes.len();
    while end > 0 && is_css_ws_byte(bytes[end - 1]) {
        end -= 1;
    }
    end
}

/// Returns the declaration value range as Stylelint's `syntax.read` spells it.
///
/// Leading whitespace and comments belong to `raws.between`, not the value; trailing
/// whitespace before a semicolon is kept, while whitespace before a block close is
/// not; `!important` and the whitespace before it are excluded.
fn declaration_value_region(
    source: &str,
    prop_end: u32,
    between: &str,
    syntax: oxc_css_parser::Syntax,
) -> Option<(usize, usize)> {
    let colon_rel = between.find(':')?;
    let colon_end = prop_end as usize + colon_rel + 1;
    let (mut limit, terminated_by_semicolon) = scan_declaration_end(source, colon_end, syntax);
    if limit < colon_end {
        limit = colon_end;
    }
    let base_start = colon_end;
    let body = &source[base_start..limit];
    if let Some(important_start) = find_important_start(body) {
        limit = base_start + important_start;
        limit = base_start + trim_css_ws_end_len(&source[base_start..limit]);
    } else if !terminated_by_semicolon {
        limit = base_start + trim_css_ws_end_len(body);
    }
    let spells_inline = syntax != oxc_css_parser::Syntax::Css;
    let ends_on_form_feed = matches!(
        syntax,
        oxc_css_parser::Syntax::Scss | oxc_css_parser::Syntax::Sass
    );
    let mut start = base_start;
    let bytes = source.as_bytes();
    loop {
        while start < limit && is_css_ws_byte(bytes[start]) {
            start += 1;
        }
        if start + 1 < limit && bytes[start] == b'/' && bytes[start + 1] == b'*' {
            match source[start + 2..limit].find("*/") {
                Some(rel) => {
                    start = start + 2 + rel + 2;
                    continue;
                }
                None => {
                    start = limit;
                    break;
                }
            }
        }
        if spells_inline && start + 1 < limit && bytes[start] == b'/' && bytes[start + 1] == b'/' {
            start += 2;
            while start < limit
                && bytes[start] != b'\n'
                && bytes[start] != b'\r'
                && !(ends_on_form_feed && bytes[start] == 0x0c)
            {
                start += 1;
            }
            continue;
        }
        break;
    }
    if start > limit {
        start = limit;
    }
    Some((start, limit))
}

/// Finds the byte where a declaration value ends, before `;` or the closing `}`.
///
/// Scans independently of parser declaration spans because oxc can truncate values
/// holding literal line breaks inside strings or quotes in a bare `url()`. Strings,
/// comments, escapes and bare url addresses are skipped as units, and a delimiter
/// ends the value only outside parentheses/brackets/braces. Returns whether a
/// semicolon terminated it.
fn scan_declaration_end(
    source: &str,
    start: usize,
    syntax: oxc_css_parser::Syntax,
) -> (usize, bool) {
    let bytes = source.as_bytes();
    let len = bytes.len();
    let spells_inline = syntax != oxc_css_parser::Syntax::Css;
    let ends_on_form_feed = matches!(
        syntax,
        oxc_css_parser::Syntax::Scss | oxc_css_parser::Syntax::Sass
    );
    let mut i = start;
    let mut paren_depth = 0usize;
    let mut bracket_depth = 0usize;
    let mut brace_depth = 0usize;
    while i < len {
        let b = bytes[i];
        if b == b'"' || b == b'\'' {
            i = skip_quoted_bytes(source, i);
            continue;
        }
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            i = skip_block_comment_bytes(source, i);
            continue;
        }
        if spells_inline && b == b'/' && i + 1 < len && bytes[i + 1] == b'/' {
            i += 2;
            while i < len
                && bytes[i] != b'\n'
                && bytes[i] != b'\r'
                && !(ends_on_form_feed && bytes[i] == 0x0c)
            {
                i += 1;
            }
            continue;
        }
        if b == b'\\' {
            i += 1;
            if i < len {
                i += utf8_width(bytes[i]);
            }
            continue;
        }
        if (b == b'u' || b == b'U')
            && i + 3 < len
            && bytes[i + 1].eq_ignore_ascii_case(&b'r')
            && bytes[i + 2].eq_ignore_ascii_case(&b'l')
            && bytes[i + 3] == b'('
            && (i == 0 || !is_ident_byte(bytes[i - 1]))
        {
            let mut p = i + 4;
            while p < len && is_css_ws_byte(bytes[p]) {
                p += 1;
            }
            if p < len && (bytes[p] == b'"' || bytes[p] == b'\'') {
                i = skip_quoted_bytes(source, p);
                continue;
            }
            let mut close = None;
            let mut scan = p;
            while scan < len {
                if bytes[scan] == b')' {
                    let mut before = scan;
                    let mut backslashes = 0usize;
                    while before > 0 && bytes[before - 1] == b'\\' {
                        before -= 1;
                        backslashes += 1;
                    }
                    if backslashes.is_multiple_of(2) {
                        close = Some(scan);
                        break;
                    }
                }
                scan += 1;
            }
            i = close.map_or(len, |c| c + 1);
            continue;
        }
        match b {
            b'(' => {
                paren_depth += 1;
                i += 1;
            }
            b')' => {
                paren_depth = paren_depth.saturating_sub(1);
                i += 1;
            }
            b'[' => {
                bracket_depth += 1;
                i += 1;
            }
            b']' => {
                bracket_depth = bracket_depth.saturating_sub(1);
                i += 1;
            }
            b'{' => {
                brace_depth += 1;
                i += 1;
            }
            b'}' if brace_depth == 0 && paren_depth == 0 && bracket_depth == 0 => {
                return (i, false);
            }
            b'}' => {
                brace_depth = brace_depth.saturating_sub(1);
                i += 1;
            }
            b';' if paren_depth == 0 && bracket_depth == 0 && brace_depth == 0 => {
                return (i, true);
            }
            _ => {
                i += utf8_width(b);
            }
        }
    }
    (len, false)
}

/// Skips a CSS string to behind its closing quote, or to the source end if unclosed.
fn skip_quoted_bytes(source: &str, open: usize) -> usize {
    let bytes = source.as_bytes();
    let quote = bytes[open];
    let mut i = open + 1;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\\' {
            i += 1;
            if i < bytes.len() {
                i += utf8_width(bytes[i]);
            }
            continue;
        }
        if b == quote {
            return i + 1;
        }
        i += utf8_width(b);
    }
    bytes.len()
}

/// Skips a block comment to behind its closing `*/`, or to the source end.
fn skip_block_comment_bytes(source: &str, open: usize) -> usize {
    source[open + 2..]
        .find("*/")
        .map_or(source.len(), |rel| open + 2 + rel + 2)
}

/// Returns the byte offset of the `!` opening a trailing `!important` annotation, if
/// any; only whitespace is skipped around the `!` and the keyword.
fn find_important_start(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let end = trim_css_ws_end_len(text);
    if end < 9 || !bytes[end - 9..end].eq_ignore_ascii_case(b"important") {
        return None;
    }
    let mut cut = end - 9;
    while cut > 0 && is_css_ws_byte(bytes[cut - 1]) {
        cut -= 1;
    }
    if cut == 0 || bytes[cut - 1] != b'!' {
        return None;
    }
    Some(cut - 1)
}

crate::impl_rule_runner!(StylisticNamedGridAreasAlignment, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::StylisticNamedGridAreasAlignment;
    use crate::tester::{FailCase, Tester, reject};

    const NAME: &str = StylisticNamedGridAreasAlignment::NAME;

    fn expected(property: &str) -> String {
        format!("Expected `{property}` value to be aligned")
    }

    /// Builds a reject case whose upstream `fixed` field is omitted. The upstream
    /// testing library skips the fix assertion in that case; clearing `unfixable`
    /// makes the tester do the same instead of asserting no change.
    fn reject_without_fix_check<'a>(
        code: &'a str,
        message: impl Into<String>,
        (line, col, end_line, end_col): (usize, usize, usize, usize),
    ) -> FailCase<'a> {
        let mut case = reject(code, None, message, (line, col, end_line, end_col));
        case.unfixable = false;
        case
    }

    #[test]
    fn default_options_align_cells_and_quotes() {
        let pass: &[&str] = &[
            "a { grid-template-areas: }",
            "a { GrId-TeMpLaTe-ArEaS: }",
            "a { GRID-TEMPLATE-AREAS: 'a a a' }",
            "a { grid-template-areas: none; }",
            "a { grid-template-areas: /* \"comment\" */none; }",
            "a { grid-template-areas: ''; }",
            "a { grid-template-areas: '' ''; }",
            "a { grid-template-areas: '' 'a a' 'b b'; }",
            "a { grid-template-areas: 'a a a'; }",
            "a { grid-template-areas: 'a a a' 'b b b'; }",
            "a {\n\tgrid-template-areas:\n\t\t'a aa aaa aaaa'\n\t\t'b b  b   b';\n}",
            "a {\n\tgrid-template-areas:\n\t\t'a aa aaa b'\n\t\t'b b  b   b';\n}",
            "a {\n\tgrid-template-areas: 'aaa aaa'\n\t                     'b   b   b b'\n\t\t\t\t\t\t\t\t\t\t\t 'c';\n}",
            "a\n\n{ grid-template-areas:\n\t\t\t'a aa aaa aaaa'\n\t\t\t'b b  b   b'\n\n\t\t\t'c cc ccc c'\n}",
            "a {\n\tgrid-template-areas:\n\n\t\t'a aa aaa aaaa'\n\t\t/* example comment with \"double\", 'single' brackets or `backticks` */\n\t\t'b b  b   b'\n\t\t'c cc ccc c' }",
            "a {\n\tgrid-template-areas: \"a a\" var(--x) \"b b\";\n}",
            "a { grid-template-areas: \"a  \" \"bb b\"; }",
            "a {\n\tgrid-template-areas:\n\t\t\"𝐚   bb\"\n\t\t\"ccc d\";\n}",
        ];
        let fail: &[FailCase<'_>] = &[
            reject(
                "a {\r\n\tgrid-template-areas:\r\n\t\t\"a  b\"\r\n\t\t\"c d\";\r\n}",
                Some("a {\r\n\tgrid-template-areas:\r\n\t\t\"a b\"\r\n\t\t\"c d\";\r\n}"),
                expected("grid-template-areas"),
                (3, 3, 4, 8),
            ),
            reject(
                "a {\ngrid-template-areas:\n\"a  b\"\n\"c d\";\n}",
                Some("a {\ngrid-template-areas:\n\"a b\"\n\"c d\";\n}"),
                expected("grid-template-areas"),
                (3, 1, 4, 6),
            ),
            reject(
                "a {\n\tgrid-template-areas:\n\t\t\"a  b\"\n\t\t\"c d\"\n}",
                Some("a {\n\tgrid-template-areas:\n\t\t\"a b\"\n\t\t\"c d\"\n}"),
                expected("grid-template-areas"),
                (3, 3, 4, 8),
            ),
            reject(
                "a {\n\tgrid-template-areas:\n\t\t\"a  b\"\n\t\t\"c d\" !important\n}",
                Some("a {\n\tgrid-template-areas:\n\t\t\"a b\"\n\t\t\"c d\" !important\n}"),
                expected("grid-template-areas"),
                (3, 3, 4, 8),
            ),
            reject(
                "a { grid-template-areas: \"a  b\" \"c d\" /* c */ ; }",
                Some("a { grid-template-areas: \"a b\" \"c d\" /* c */ ; }"),
                expected("grid-template-areas"),
                (1, 26, 1, 38),
            ),
            reject(
                "a {\n\tgrid-template-areas:\r\t\t\"a  b\"\r\t\t\"c d\";\n}",
                Some("a {\n\tgrid-template-areas:\r\t\t\"a b\"\r\t\t\"c d\";\n}"),
                expected("grid-template-areas"),
                (2, 25, 2, 39),
            ),
            reject(
                "a {\n\tgrid-template-areas:\n\r\t\t\"a  b\"\n\r\t\t\"c d\";\n}",
                Some("a {\n\tgrid-template-areas:\n\r\t\t\"a b\"\n\r\t\t\"c d\";\n}"),
                expected("grid-template-areas"),
                (3, 4, 4, 9),
            ),
            reject(
                "a {\n\tgrid-template-areas:\n\t\t'   a a a'\n\t\t'bb bb bb'\n}",
                Some("a {\n\tgrid-template-areas:\n\t\t'a  a  a'\n\t\t'bb bb bb'\n}"),
                expected("grid-template-areas"),
                (3, 3, 4, 13),
            ),
            reject(
                "a {\n\tgrid-template-areas:\n\t\t'a a a'\n\t\t/* comment */\n\t\t'bb bbbb bb'\n\t\t\t\t/*\"another\" comment*/\n\t\t\"cccc ccc cc\"\n}",
                Some(
                    "a {\n\tgrid-template-areas:\n\t\t'a    a    a'\n\t\t/* comment */\n\t\t'bb   bbbb bb'\n\t\t\t\t/*\"another\" comment*/\n\t\t\"cccc ccc  cc\"\n}",
                ),
                expected("grid-template-areas"),
                (3, 3, 7, 16),
            ),
            reject(
                "a {\n\tgrid-template-areas: 'a  a  a' 'bb bb bb';\n}",
                Some("a {\n\tgrid-template-areas: 'a a a' 'bb bb bb';\n}"),
                expected("grid-template-areas"),
                (2, 23, 2, 43),
            ),
            reject(
                "a {\n\tgrid-template-areas: 'a a a   ' 'bb bb bb';\n}",
                Some("a {\n\tgrid-template-areas: 'a a a' 'bb bb bb';\n}"),
                expected("grid-template-areas"),
                (2, 23, 2, 44),
            ),
            reject(
                "a {\n\tgrid-template-areas:\n\t\t'a'\n\t\t'bb bbbb bb'\n\t\t'cccc ccc'\n}",
                Some("a {\n\tgrid-template-areas:\n\t\t'a'\n\t\t'bb   bbbb bb'\n\t\t'cccc ccc'\n}"),
                expected("grid-template-areas"),
                (3, 3, 5, 13),
            ),
            reject(
                "a {\n\tgrid-template-areas:\n\t\t'a  a            a' // inline SASS-style comment\n\t\t// some comment\n\t\t'b     b b'\n\t\t  /* and a CSS one with extra spaces */\n}",
                Some(
                    "a {\n\tgrid-template-areas:\n\t\t'a a a' // inline SASS-style comment\n\t\t// some comment\n\t\t'b b b'\n\t\t  /* and a CSS one with extra spaces */\n}",
                ),
                expected("grid-template-areas"),
                (3, 3, 5, 14),
            ),
            reject(
                "a {\n\tgrid-template-areas: \"a  a\" // \"x   x\"\n\t\t\"b b\";\n}",
                Some("a {\n\tgrid-template-areas: \"a a\" // \"x x\"\n\t\t\"b b\";\n}"),
                expected("grid-template-areas"),
                (2, 23, 3, 8),
            ),
            reject(
                "a {\n\tgrid-template-areas: \"a  a\" /* \"x   x\" */ \"b b\";\n}",
                Some("a {\n\tgrid-template-areas: \"a a\" /* \"x   x\" */ \"b b\";\n}"),
                expected("grid-template-areas"),
                (2, 23, 2, 49),
            ),
            reject(
                "a {\n\tgrid-template-areas: var(--x) \"a  a\" \"b b\";\n}",
                Some("a {\n\tgrid-template-areas: var(--x) \"a a\" \"b b\";\n}"),
                expected("grid-template-areas"),
                (2, 23, 2, 44),
            ),
            reject(
                "a {\n\tgrid-template-areas: \"a  a\" f(1) \"b b\";\n}",
                Some("a {\n\tgrid-template-areas: \"a a\" f(1) \"b b\";\n}"),
                expected("grid-template-areas"),
                (2, 23, 2, 40),
            ),
            reject(
                "a {\n\tgrid-template-areas: \"a  a\" f( 1 , 2 ) \"b b\";\n}",
                Some("a {\n\tgrid-template-areas: \"a a\" f( 1 , 2 ) \"b b\";\n}"),
                expected("grid-template-areas"),
                (2, 23, 2, 46),
            ),
            reject(
                "a {\n\tgrid-template-areas: \"a  a\" f(g(1), h(2)) \"b b\";\n}",
                Some("a {\n\tgrid-template-areas: \"a a\" f(g(1), h(2)) \"b b\";\n}"),
                expected("grid-template-areas"),
                (2, 23, 2, 49),
            ),
            reject(
                "a {\n\tgrid-template-areas: \"a  a\" f(\"x  y\") \"b b\";\n}",
                Some("a {\n\tgrid-template-areas: \"a a\" f(\"x  y\") \"b b\";\n}"),
                expected("grid-template-areas"),
                (2, 23, 2, 45),
            ),
            reject(
                "a {\n\tgrid-template-areas: \"a  a\" f(/* c */1) \"b b\";\n}",
                Some("a {\n\tgrid-template-areas: \"a a\" f(/* c */1) \"b b\";\n}"),
                expected("grid-template-areas"),
                (2, 23, 2, 47),
            ),
            reject(
                "a {\n\tgrid-template-areas: \"a  a\" f() \"b b\";\n}",
                Some("a {\n\tgrid-template-areas: \"a a\" f() \"b b\";\n}"),
                expected("grid-template-areas"),
                (2, 23, 2, 39),
            ),
            reject(
                "a {\n\tgrid-template-areas: \"a  a\" none \"b b\";\n}",
                Some("a {\n\tgrid-template-areas: \"a a\" none \"b b\";\n}"),
                expected("grid-template-areas"),
                (2, 23, 2, 40),
            ),
            reject(
                "a {\n\tgrid-template-areas: \"a  a\" , \"b b\";\n}",
                Some("a {\n\tgrid-template-areas: \"a a\" , \"b b\";\n}"),
                expected("grid-template-areas"),
                (2, 23, 2, 37),
            ),
            reject(
                "a {\n\tgrid-template-areas: '' 'a  a' 'b b';\n}",
                Some("a {\n\tgrid-template-areas: '' 'a a' 'b b';\n}"),
                expected("grid-template-areas"),
                (2, 23, 2, 38),
            ),
            reject(
                "a {\n\tgrid-template-areas: 'a  a' '' 'b b';\n}",
                Some("a {\n\tgrid-template-areas: 'a a' '' 'b b';\n}"),
                expected("grid-template-areas"),
                (2, 23, 2, 38),
            ),
            reject(
                "a {\n\tgrid-template-areas: 'a  a' 'b b' '';\n}",
                Some("a {\n\tgrid-template-areas: 'a a' 'b b' '';\n}"),
                expected("grid-template-areas"),
                (2, 23, 2, 38),
            ),
            reject(
                "a {\n\tgrid-template-areas: '   ' 'a  a' 'b b';\n}",
                Some("a {\n\tgrid-template-areas: '' 'a a' 'b b';\n}"),
                expected("grid-template-areas"),
                (2, 23, 2, 41),
            ),
            reject(
                "a {\n\tgrid-template-areas: '   ';\n}",
                Some("a {\n\tgrid-template-areas: '';\n}"),
                expected("grid-template-areas"),
                (2, 23, 2, 28),
            ),
            reject(
                "a {\n\tgrid-template-areas: '' /* c */ 'a  a';\n}",
                Some("a {\n\tgrid-template-areas: '' /* c */ 'a a';\n}"),
                expected("grid-template-areas"),
                (2, 23, 2, 40),
            ),
            reject(
                "a { grid-template-areas: \"c   c\" /*/ \"a  a\" */ \"b b\"; }",
                Some("a { grid-template-areas: \"c c\" /*/ \"a  a\" */ \"b b\"; }"),
                expected("grid-template-areas"),
                (1, 26, 1, 53),
            ),
            reject(
                "a { grid-template-areas: \"c   c\" /*/ \" */ \"a  a\" \"b b\"; }",
                Some("a { grid-template-areas: \"c c\" /*/ \" */ \"a a\" \"b b\"; }"),
                expected("grid-template-areas"),
                (1, 26, 1, 55),
            ),
            reject(
                "a { grid-template-areas: \"c   c\" /*/ ' */ \"a  a\" \"b b\"; }",
                Some("a { grid-template-areas: \"c c\" /*/ ' */ \"a a\" \"b b\"; }"),
                expected("grid-template-areas"),
                (1, 26, 1, 55),
            ),
            reject(
                "a { grid-template-areas: url(a\"b)c\"/*\" \"d  d\"; }",
                Some("a { grid-template-areas: url(a\"b)c\"/*\" \"d d\"; }"),
                expected("grid-template-areas"),
                (1, 26, 1, 46),
            ),
            reject(
                "a { grid-template-areas: \"   \" \"b  b\"; }",
                Some("a { grid-template-areas: \"   \" \"b b\"; }"),
                expected("grid-template-areas"),
                (1, 26, 1, 38),
            ),
            reject(
                "a { grid-template-areas: \"a b c\" \"d   e\"; }",
                Some("a { grid-template-areas: \"a b c\" \"d e\"; }"),
                expected("grid-template-areas"),
                (1, 26, 1, 41),
            ),
            reject(
                "a { grid-template-areas: \"a\x0bb c\" \"d   e\"; }",
                Some("a { grid-template-areas: \"a\x0bb c\" \"d e\"; }"),
                expected("grid-template-areas"),
                (1, 26, 1, 41),
            ),
            reject(
                "a { grid-template-areas: \"a\tb\x0cc\" \"d   e\"; }",
                Some("a { grid-template-areas: \"a b c\" \"d e\"; }"),
                expected("grid-template-areas"),
                (1, 26, 1, 41),
            ),
            reject(
                "a { grid-template-areas: \"a\n\t\ta\" \"bb bb\"; }",
                Some("a { grid-template-areas: \"a a\" \"bb bb\"; }"),
                expected("grid-template-areas"),
                (1, 26, 2, 13),
            ),
            reject(
                "a { grid-template-areas: \"aaa\naaa\" \"b b\"; }",
                Some("a { grid-template-areas: \"aaa aaa\" \"b b\"; }"),
                expected("grid-template-areas"),
                (1, 26, 2, 11),
            ),
            reject(
                "a { grid-template-areas: \"a\na\"\n\"bb bb\"; }",
                Some("a { grid-template-areas: \"a  a\"\n\"bb bb\"; }"),
                expected("grid-template-areas"),
                (1, 26, 3, 8),
            ),
            reject(
                "a { grid-template-areas: \"a\na\" /*\n*/ \"bb bb\"; }",
                Some("a { grid-template-areas: \"a  a\" /*\n*/ \"bb bb\"; }"),
                expected("grid-template-areas"),
                (1, 26, 3, 11),
            ),
            reject(
                "a { grid-template-areas: \"a\na\" var(--x\n) \"bb bb\"; }",
                Some("a { grid-template-areas: \"a  a\" var(--x\n) \"bb bb\"; }"),
                expected("grid-template-areas"),
                (1, 26, 3, 10),
            ),
            reject(
                "a { grid-template-areas: var(--x\n) \"a\na\" \"bb bb\"; }",
                Some("a { grid-template-areas: var(--x\n) \"a  a\" \"bb bb\"; }"),
                expected("grid-template-areas"),
                (1, 26, 3, 11),
            ),
            reject(
                "a { grid-template-areas: x\\\na \"a\na\" \"bb bb\"; }",
                Some("a { grid-template-areas: x\\\na \"a  a\" \"bb bb\"; }"),
                expected("grid-template-areas"),
                (1, 26, 3, 11),
            ),
            reject(
                "a { grid-template-areas: \"a\na\" \"bb bb\"\n; }",
                Some("a { grid-template-areas: \"a  a\" \"bb bb\"\n; }"),
                expected("grid-template-areas"),
                (1, 26, 2, 11),
            ),
            reject(
                "a { grid-template-areas: \"a  b\"\r\"cc  c\"; }",
                Some("a { grid-template-areas: \"a b\"\r\"cc c\"; }"),
                expected("grid-template-areas"),
                (1, 26, 1, 40),
            ),
            reject(
                "a {\n\tgrid-template-areas:\n\t\t\"𝐚 bb\"\n\t\t\"ccc  d\";\n}",
                Some("a {\n\tgrid-template-areas:\n\t\t\"𝐚   bb\"\n\t\t\"ccc d\";\n}"),
                expected("grid-template-areas"),
                (3, 3, 4, 11),
            ),
            reject(
                "a {\n\tgrid-template-areas:\n\t\t\"𝐚 xx yy\"\n\t\t\"ccc 𝐚𝐚 y\";\n}",
                Some("a {\n\tgrid-template-areas:\n\t\t\"𝐚   xx yy\"\n\t\t\"ccc 𝐚𝐚 y\";\n}"),
                expected("grid-template-areas"),
                (3, 3, 4, 15),
            ),
        ];
        Tester::new(NAME, json!([true]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn report_ranges_for_various_formatting() {
        let pass: &[&str] = &[];
        let fail: &[FailCase<'_>] = &[
            reject_without_fix_check(
                "a { grid-template-areas: 'a  a  a' }",
                expected("grid-template-areas"),
                (1, 26, 1, 35),
            ),
            reject(
                "a { GRID-TEMPLATE-AREAS: 'a  a  a' }",
                Some("a { GRID-TEMPLATE-AREAS: 'a a a' }"),
                expected("GRID-TEMPLATE-AREAS"),
                (1, 26, 1, 35),
            ),
            reject(
                "a { GrId-TeMpLaTe-ArEaS: 'a  a  a' }",
                Some("a { GrId-TeMpLaTe-ArEaS: 'a a a' }"),
                expected("GrId-TeMpLaTe-ArEaS"),
                (1, 26, 1, 35),
            ),
            reject_without_fix_check(
                "a {\n\n\n\tgrid-template-areas:\n\n\t\t\t\t\t   'a  a  a'\n}",
                expected("grid-template-areas"),
                (6, 9, 6, 18),
            ),
            reject_without_fix_check(
                "a {\n\tgrid-template-areas: 'a  a  a'\n\t                     'bb  bb  bb'\n\t                     'ccc  ccc  ccc'\n}",
                expected("grid-template-areas"),
                (2, 23, 4, 38),
            ),
            reject_without_fix_check(
                "a {\n\tgrid-template-areas: 'a  a  a'\n\t   'bb  bb  bb'\n\t        'ccc  ccc  ccc'\n}",
                expected("grid-template-areas"),
                (2, 23, 4, 25),
            ),
            reject_without_fix_check(
                "a {\n\tgrid-template-areas:\n\t\t'a  a  a'\n\t\t'bb  bb  bb'\n\t\t'ccc  ccc  ccc'\n}",
                expected("grid-template-areas"),
                (3, 3, 5, 18),
            ),
            reject_without_fix_check(
                "a {\n\tgrid-template-areas:\n\n\t\t  'a  a  a' /* comment */\n\t\t'bb  bb  bb'\n\t\t/* comment */\n\t\t'ccc  ccc  ccc     '\n}",
                expected("grid-template-areas"),
                (4, 5, 7, 23),
            ),
            reject_without_fix_check(
                "@media (width >= 320px) {\n\ta {\n\t\tgrid-template-areas:\n\t\t\t'a  a  a'\n\t\t\t'bb  bb  bb'\n\t\t\t'ccc  ccc  ccc'\n\t}\n}",
                expected("grid-template-areas"),
                (4, 4, 6, 19),
            ),
            reject_without_fix_check(
                "@media (width >= 320px) {\n\ta {\n\t\t\t\ta {\n\t\t\t\t\tgrid-template-areas:\n\t\t\t\t\t\t'a  a  a'\n\t\t\t\t\t\t'bb  bb  bb'\n\t\t\t\t\t\t'ccc  ccc  ccc'\n\t\t\t\t}\n\t}\n}",
                expected("grid-template-areas"),
                (5, 7, 7, 22),
            ),
        ];
        Tester::new(NAME, json!([true]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn gap_option_spaces_cells_by_configured_gap() {
        let pass: &[&str] = &[
            "a { grid-template-areas: 'a  a  a'; }",
            "a { grid-template-areas: 'a  a  a' 'bb  bb  bb'; }",
            "a {\n\tgrid-template-areas:\n\t'a  a  a'\n\t'b  b  b';\n}",
            "a {\n\tgrid-template-areas:\n\t\t'a  aa  aaa  aaaa'\n\t\t'b  b   b    b';\n}",
            "a {\n\tgrid-template-areas:\n\t'a  aa  aaa  aaaa'\n\t\t'b  b   b    b'\n\t'c  cc  ccc  c'\n}",
        ];
        let fail: &[FailCase<'_>] = &[
            reject(
                "a { grid-template-areas: 'a a a' }",
                Some("a { grid-template-areas: 'a  a  a' }"),
                expected("grid-template-areas"),
                (1, 26, 1, 33),
            ),
            reject(
                "a { grid-template-areas: 'a a a'   'bb bb bb' }",
                Some("a { grid-template-areas: 'a  a  a'   'bb  bb  bb' }"),
                expected("grid-template-areas"),
                (1, 26, 1, 46),
            ),
            reject(
                "a {\n\tgrid-template-areas:\n\t\t'a a a'\n\t\t'bb bb bb'\n}",
                Some("a {\n\tgrid-template-areas:\n\t\t'a   a   a'\n\t\t'bb  bb  bb'\n}"),
                expected("grid-template-areas"),
                (3, 3, 4, 13),
            ),
            reject(
                "a {\n\tgrid-template-areas:\n\t\t'a a a'\n\t\t'bb bbbb bb'\n\t\t\t/* comment */\n\t\t\"cccc ccc cc\"  }",
                Some(
                    "a {\n\tgrid-template-areas:\n\t\t'a     a     a'\n\t\t'bb    bbbb  bb'\n\t\t\t/* comment */\n\t\t\"cccc  ccc   cc\"  }",
                ),
                expected("grid-template-areas"),
                (3, 3, 6, 16),
            ),
            reject(
                "a {\n\tgrid-template-areas:\n\t'a'\n\t'bb bbbb bb'\n\t'cccc ccc'\n}",
                Some("a {\n\tgrid-template-areas:\n\t'a'\n\t'bb    bbbb  bb'\n\t'cccc  ccc'\n}"),
                expected("grid-template-areas"),
                (3, 2, 5, 12),
            ),
            reject(
                "a {\n\tgrid-template-areas:\n\t\t'a a'\n\t\t''\n\t\t'bb bb';\n}",
                Some("a {\n\tgrid-template-areas:\n\t\t'a   a'\n\t\t''\n\t\t'bb  bb';\n}"),
                expected("grid-template-areas"),
                (3, 3, 5, 10),
            ),
        ];
        Tester::new(NAME, json!([true,{"gap":2}]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn align_quotes_aligns_closing_quotes() {
        let pass: &[&str] = &[
            "a {\n\tgrid-template-areas:\n\t\t'a aa aaa aaaa'\n\t\t'b b  b   b   ';\n}",
            "a {\ngrid-template-areas:\n\n\t\t'a aa aaa aaaa'\n\t\t 'b b  b   b   '\n\t\t'c cc ccc c   '\n}",
            "a { grid-template-areas: 'a a a' 'bb bb bb' }",
            "a {\n\tgrid-template-areas:\n\t\t'a  a '\n\t\t'     '\n\t\t'bb bb';\n}",
            "a {\n\tgrid-template-areas:\n\t\t\"𝐚𝐚 ccc\"\n\t\t\"b  d  \";\n}",
            "a {\n\tgrid-template-areas:\n\t\t\"aaaa b\"\n\t\t\"𝐚𝐚bb  \";\n}",
        ];
        let fail: &[FailCase<'_>] = &[
            reject(
                "a {\n\tgrid-template-areas:\n\t\t'a   a   a'\n\t\t'bbb bbb bbb'\n\t}",
                Some("a {\n\tgrid-template-areas:\n\t\t'a   a   a  '\n\t\t'bbb bbb bbb'\n\t}"),
                expected("grid-template-areas"),
                (3, 3, 4, 16),
            ),
            reject(
                "a {\n\tgrid-template-areas:\n\t\t'a    a    a'\n\t\t'bb   bbbb bbbb'\n\t\t/* comment */\n\t\t\"cccc ccc  cc\"/* ending comment */\n}",
                Some(
                    "a {\n\tgrid-template-areas:\n\t\t'a    a    a   '\n\t\t'bb   bbbb bbbb'\n\t\t/* comment */\n\t\t\"cccc ccc  cc  \"/* ending comment */\n}",
                ),
                expected("grid-template-areas"),
                (3, 3, 6, 17),
            ),
            reject(
                "a {\n\tgrid-template-areas:\n\t\t'a'\n\t\t'bb   bbbb bb'\n\t\t'cccc ccc'\n\t}",
                Some(
                    "a {\n\tgrid-template-areas:\n\t\t'a           '\n\t\t'bb   bbbb bb'\n\t\t'cccc ccc    '\n\t}",
                ),
                expected("grid-template-areas"),
                (3, 3, 5, 13),
            ),
            reject(
                "a {\n\tgrid-template-areas: 'a a a   ' 'bb bb bb';\n}",
                Some("a {\n\tgrid-template-areas: 'a a a' 'bb bb bb';\n}"),
                expected("grid-template-areas"),
                (2, 23, 2, 44),
            ),
            reject(
                "a {\n\tgrid-template-areas:\n\t\t'a  a'\n\t\t''\n\t\t'bb bb';\n}",
                Some("a {\n\tgrid-template-areas:\n\t\t'a  a '\n\t\t'     '\n\t\t'bb bb';\n}"),
                expected("grid-template-areas"),
                (3, 3, 5, 10),
            ),
            reject(
                "a {\n\tgrid-template-areas:\n\t\t'a  a '\n\t\t''\n\t\t'bb bb';\n}",
                Some("a {\n\tgrid-template-areas:\n\t\t'a  a '\n\t\t'     '\n\t\t'bb bb';\n}"),
                expected("grid-template-areas"),
                (3, 3, 5, 10),
            ),
            reject(
                "a {\n\tgrid-template-areas:\n\t\t\"a  \"\n\t\t\"bb  b\";\n}",
                Some("a {\n\tgrid-template-areas:\n\t\t\"a   \"\n\t\t\"bb b\";\n}"),
                expected("grid-template-areas"),
                (3, 3, 4, 10),
            ),
            reject(
                "a { grid-template-areas: \"a\n\t\ta\" \"bb bb\"; }",
                Some("a { grid-template-areas: \"a a\" \"bb bb\"; }"),
                expected("grid-template-areas"),
                (1, 26, 2, 13),
            ),
            reject(
                "a { grid-template-areas: \"\n\" \"bb bb\"; }",
                Some("a { grid-template-areas: \"\" \"bb bb\"; }"),
                expected("grid-template-areas"),
                (1, 26, 2, 10),
            ),
            reject(
                "a {\n\tgrid-template-areas:\n\t\t\"𝐚 bb\"\n\t\t\"ccc d ee\";\n}",
                Some("a {\n\tgrid-template-areas:\n\t\t\"𝐚   bb   \"\n\t\t\"ccc d  ee\";\n}"),
                expected("grid-template-areas"),
                (3, 3, 4, 13),
            ),
        ];
        Tester::new(NAME, json!([true,{"alignQuotes":true}]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn gap_and_align_quotes_combine() {
        let pass: &[&str] = &[
            "a {\n\tgrid-template-areas:\n\t\t'a   aa   aaa   aaaa'\n\t\t'b   b    b     b   ';\n\t}",
            "a {\n\tgrid-template-areas: 'a   a   a'  'bb   bb   bb';\n\t}",
            "a {\n\tgrid-template-areas:\n\t\t'a   aa   aaa   aaaa'\n\t\t'b   b    b     b   '\n\n\t\t'c   cc   ccc   c   '}",
        ];
        let fail: &[FailCase<'_>] = &[
            reject(
                "a {\n\tgrid-template-areas:\n\t\t'a a aaaa'\n\t\t'bb bb bb'\n\t}",
                Some(
                    "a {\n\tgrid-template-areas:\n\t\t'a    a    aaaa'\n\t\t'bb   bb   bb  '\n\t}",
                ),
                expected("grid-template-areas"),
                (3, 3, 4, 13),
            ),
            reject(
                "a {\n\tgrid-template-areas:\n\t\t'a a a'\n\t\t'bb bbbb bb'\n\t\t/* comment */\n\t\t\"cccc ccc cc\";\n}",
                Some(
                    "a {\n\tgrid-template-areas:\n\t\t'a      a      a '\n\t\t'bb     bbbb   bb'\n\t\t/* comment */\n\t\t\"cccc   ccc    cc\";\n}",
                ),
                expected("grid-template-areas"),
                (3, 3, 6, 16),
            ),
            reject(
                "a {\n\tgrid-template-areas:\n\t\t'a'\n\t\t'bb bbbb bb'\n\t\t'cccc ccc';\n}",
                Some(
                    "a {\n\tgrid-template-areas:\n\t\t'a               '\n\t\t'bb     bbbb   bb'\n\t\t'cccc   ccc      ';\n}",
                ),
                expected("grid-template-areas"),
                (3, 3, 5, 13),
            ),
            reject(
                "a {\n\tgrid-template-areas: 'a            a  a' 'bb bb bb'\n}",
                Some("a {\n\tgrid-template-areas: 'a   a   a' 'bb   bb   bb'\n}"),
                expected("grid-template-areas"),
                (2, 23, 2, 53),
            ),
            reject(
                "a {\n\tgrid-template-areas: 'a   a   a   ' 'bb   bb   bb'\n}",
                Some("a {\n\tgrid-template-areas: 'a   a   a' 'bb   bb   bb'\n}"),
                expected("grid-template-areas"),
                (2, 23, 2, 52),
            ),
        ];
        Tester::new(NAME, json!([true,{"gap":3,"alignQuotes":true}]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn shorthand_rows_are_aligned_like_longhand() {
        let pass: &[&str] = &[
            "a { grid-template: \"a a\" 1fr \"b b\" auto / 1fr 1fr; }",
            "a {\n\tgrid-template:\n\t\t\"a   a   a   a\" auto\n\t\t\"bb  bb  bb  bb\" minmax(0, 1fr)\n\t\t\"ccc ccc ccc ccc\" fit-content(0)\n\t\t/ 1fr minmax(0, 1fr) 100px 100px;\n}",
            "a {\n\tgrid-template:\n\t\t[header-left] \"head head\" minmax(30px, 1fr) [header-right]\n\t\t\"nav  main\" 1fr [main-right]\n\t\t[footer] \"nav  foot\" 30px\n\t\t/ 120px 1fr;\n}",
            "a {\n\tgrid:\n\t\t\"a  a\" 1fr\n\t\t\"bb b\" auto\n\t\t/ auto-flow 1fr;\n}",
            "a { grid: auto-flow / 1fr 1fr; }",
            "a { grid-template: \"a a\" repeat(2, \"b  b\") / 1fr; }",
            "a {\n\tgrid-template:\n\t\t\"a  a\" 1fr\n\t\t\"bb b\" auto / 1fr 1fr;\n}",
        ];
        let fail: &[FailCase<'_>] = &[
            reject(
                "a { grid-template: \"a  a\" 1fr \"b b\" auto / 1fr 1fr; }",
                Some("a { grid-template: \"a a\" 1fr \"b b\" auto / 1fr 1fr; }"),
                expected("grid-template"),
                (1, 20, 1, 51),
            ),
            reject(
                "a { GRID-TEMPLATE: \"a  a\" 1fr \"b b\" auto / 1fr 1fr; }",
                Some("a { GRID-TEMPLATE: \"a a\" 1fr \"b b\" auto / 1fr 1fr; }"),
                expected("GRID-TEMPLATE"),
                (1, 20, 1, 51),
            ),
            reject(
                "a { GRID: \"a  a\" 1fr / 1fr; }",
                Some("a { GRID: \"a a\" 1fr / 1fr; }"),
                expected("GRID"),
                (1, 11, 1, 27),
            ),
            reject(
                "a {\n\tgrid-template:\n\t\t\"a a a a\" auto\n\t\t\"bb bb bb bb\" minmax(0, 1fr)\n\t\t\"ccc ccc ccc ccc\" fit-content(0)\n\t\t/ 1fr minmax(0, 1fr) 100px 100px;\n}",
                Some(
                    "a {\n\tgrid-template:\n\t\t\"a   a   a   a\" auto\n\t\t\"bb  bb  bb  bb\" minmax(0, 1fr)\n\t\t\"ccc ccc ccc ccc\" fit-content(0)\n\t\t/ 1fr minmax(0, 1fr) 100px 100px;\n}",
                ),
                expected("grid-template"),
                (3, 3, 6, 35),
            ),
            reject(
                "a {\n\tgrid-template:\n\t\t[header-left] \"head head\" minmax(30px, 1fr) [header-right]\n\t\t\"nav main\" 1fr [main-right]\n\t\t[footer] \"nav foot\" 30px\n\t\t/ 120px 1fr;\n}",
                Some(
                    "a {\n\tgrid-template:\n\t\t[header-left] \"head head\" minmax(30px, 1fr) [header-right]\n\t\t\"nav  main\" 1fr [main-right]\n\t\t[footer] \"nav  foot\" 30px\n\t\t/ 120px 1fr;\n}",
                ),
                expected("grid-template"),
                (3, 3, 6, 14),
            ),
            reject(
                "a {\n\tgrid:\n\t\t\"a a\" 1fr\n\t\t\"bb b\" auto\n\t\t/ auto-flow 1fr;\n}",
                Some("a {\n\tgrid:\n\t\t\"a  a\" 1fr\n\t\t\"bb b\" auto\n\t\t/ auto-flow 1fr;\n}"),
                expected("grid"),
                (3, 3, 5, 18),
            ),
            reject(
                "a {\n\tgrid-template:\n\t\t\"a\n\t\t a\" 1fr\n\t\t\"bb bb\" auto\n\t\t/ 1fr 1fr;\n}",
                Some(
                    "a {\n\tgrid-template:\n\t\t\"a  a\" 1fr\n\t\t\"bb bb\" auto\n\t\t/ 1fr 1fr;\n}",
                ),
                expected("grid-template"),
                (3, 3, 6, 12),
            ),
        ];
        Tester::new(NAME, json!([true]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn shorthand_with_align_quotes_pads_rows_inside_quotes() {
        let pass: &[&str] = &[];
        let fail: &[FailCase<'_>] = &[reject(
            "a {\n\tgrid-template:\n\t\t\"a a a a\" auto\n\t\t\"bb bb bb bb\" minmax(0, 1fr)\n\t\t\"ccc ccc ccc ccc\" fit-content(0)\n\t\t/ 1fr minmax(0, 1fr) 100px 100px;\n}",
            Some(
                "a {\n\tgrid-template:\n\t\t\"a   a   a   a  \" auto\n\t\t\"bb  bb  bb  bb \" minmax(0, 1fr)\n\t\t\"ccc ccc ccc ccc\" fit-content(0)\n\t\t/ 1fr minmax(0, 1fr) 100px 100px;\n}",
            ),
            expected("grid-template"),
            (3, 3, 6, 35),
        )];
        Tester::new(NAME, json!([true,{"alignQuotes":true}]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn shorthand_with_gap_spaces_cells_by_configured_gap() {
        let pass: &[&str] = &[];
        let fail: &[FailCase<'_>] = &[reject(
            "a { grid: \"a a\" 1fr / 1fr; }",
            Some("a { grid: \"a  a\" 1fr / 1fr; }"),
            expected("grid"),
            (1, 11, 1, 26),
        )];
        Tester::new(NAME, json!([true,{"gap":2}]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn align_columns_lays_shorthand_rows_out_as_table() {
        let pass: &[&str] = &[
            "a {\n\tgrid-template:\n\t\t[header-left] \"head head\" minmax(30px, 1fr) [header-right]\n\t\t[]            \"nav  main\" 1fr               [main-right]\n\t\t[footer]      \"nav  foot\" 30px\n\t\t/ 120px 1fr;\n}",
            "a {\n\tgrid-template:\n\t\t[header-left] \"head head\" 30px [header-right]\n\t\t\"nav  main\"               1fr  [main-right]\n\t\t/ 120px 1fr;\n}",
            "a {\n\tgrid-template-areas:\n\t\t\"x  x\"\n\t\t\"yy y\";\n}",
            "a { grid-template: [a] \"x x\" 1fr [bbb] \"y y\" 2fr / 1fr; }",
            "a { grid-template: [a]  \"x x\" 1fr / 1fr; }",
            "a {\n\tgrid-template:\n\t\t[a] \"x x\" 1fr [b] \"y y\" 2fr\n\t\t/ 1fr;\n}",
            "a {\n\tgrid-template:\n\t\t[a]   \"x x\" 1fr\n\t\t[bbb] \"y y\" 2fr / 1fr  1fr;\n}",
            "a {\r\n\tgrid-template:\r\n\t\t[a]   \"x x\" 1fr\r\n\t\t[bbb] \"y y\" 2fr\r\n\t\t/ 1fr;\r\n}",
        ];
        let fail: &[FailCase<'_>] = &[
            reject(
                "a {\n\tgrid-template-areas:\n\t\t\"a b\" 1fr\n\t\t/* c */\r\"ccc  ddd\" 2fr;\n}",
                Some(
                    "a {\n\tgrid-template-areas:\n\t\t\"a   b\" 1fr\n\t\t/* c */\r\"ccc ddd\" 2fr;\n}",
                ),
                expected("grid-template-areas"),
                (3, 3, 4, 25),
            ),
            reject(
                "a {\n\tgrid-template:\n\t\t[header-left] \"head head\" minmax(30px, 1fr) [header-right]\n\t\t[] \"nav main\" 1fr [main-right]\n\t\t[footer] \"nav foot\" 30px\n\t\t/ 120px 1fr;\n}",
                Some(
                    "a {\n\tgrid-template:\n\t\t[header-left] \"head head\" minmax(30px, 1fr) [header-right]\n\t\t[]            \"nav  main\" 1fr               [main-right]\n\t\t[footer]      \"nav  foot\" 30px\n\t\t/ 120px 1fr;\n}",
                ),
                expected("grid-template"),
                (3, 3, 6, 14),
            ),
            reject(
                "a {\n\tgrid-template:\n\t\t[header-left] \"head head\" 30px [header-right]\n\t\t\"nav main\" 1fr [main-right]\n\t\t/ 120px 1fr;\n}",
                Some(
                    "a {\n\tgrid-template:\n\t\t[header-left] \"head head\" 30px [header-right]\n\t\t\"nav  main\"               1fr  [main-right]\n\t\t/ 120px 1fr;\n}",
                ),
                expected("grid-template"),
                (3, 3, 5, 14),
            ),
            reject(
                "a {\n\tgrid-template:\n\t\t[a] \"x x\" [b]\n\t\t[ccc] \"yy y\" 1fr [d]\n\t\t/ 1fr;\n}",
                Some(
                    "a {\n\tgrid-template:\n\t\t[a]   \"x  x\"     [b]\n\t\t[ccc] \"yy y\" 1fr [d]\n\t\t/ 1fr;\n}",
                ),
                expected("grid-template"),
                (3, 3, 5, 8),
            ),
            reject(
                "a {\n\tgrid-template:\n\t\t[a   b] \"x x\" 1fr\n\t\t[c] \"y y\" 2fr\n\t\t/ 1fr;\n}",
                Some(
                    "a {\n\tgrid-template:\n\t\t[a b] \"x x\" 1fr\n\t\t[c]   \"y y\" 2fr\n\t\t/ 1fr;\n}",
                ),
                expected("grid-template"),
                (3, 3, 5, 8),
            ),
            reject(
                "a {\n\tgrid-template:\n\t\t[a] \"x x\" 1fr /* c */\n\t\t[bbb] \"y y\" 2fr\n\t\t/ 1fr;\n}",
                Some(
                    "a {\n\tgrid-template:\n\t\t[a]   \"x x\" 1fr /* c */\n\t\t[bbb] \"y y\" 2fr\n\t\t/ 1fr;\n}",
                ),
                expected("grid-template"),
                (3, 3, 5, 8),
            ),
            reject(
                "a {\n\tgrid-template:\n\t\t[a] \"x\n\t\t x\" 1fr\n\t\t[bbb] \"y y\" 2fr\n\t\t/ 1fr;\n}",
                Some(
                    "a {\n\tgrid-template:\n\t\t[a]   \"x x\" 1fr\n\t\t[bbb] \"y y\" 2fr\n\t\t/ 1fr;\n}",
                ),
                expected("grid-template"),
                (3, 3, 6, 8),
            ),
            reject(
                "a {\n\tgrid-template:\n\t\t[a] \"x x\" 1fr\n\t\t[bbb] \"y y\" 2fr / 1fr  1fr;\n}",
                Some(
                    "a {\n\tgrid-template:\n\t\t[a]   \"x x\" 1fr\n\t\t[bbb] \"y y\" 2fr / 1fr  1fr;\n}",
                ),
                expected("grid-template"),
                (3, 3, 4, 29),
            ),
            reject(
                "a {\n\tgrid-template:\n\t\t[a] \"x x\" 1fr\n\t\t[bbb] \"yy yy\" 2fr\n\t\t/ 1fr;\n}",
                Some(
                    "a {\n\tgrid-template:\n\t\t[a]   \"x  x\"  1fr\n\t\t[bbb] \"yy yy\" 2fr\n\t\t/ 1fr;\n}",
                ),
                expected("grid-template"),
                (3, 3, 5, 8),
            ),
        ];
        Tester::new(NAME, json!([true,{"alignColumns":true}]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn align_columns_and_align_quotes_combine() {
        let pass: &[&str] = &[];
        let fail: &[FailCase<'_>] = &[reject(
            "a {\n\tgrid-template:\n\t\t[a] \"x x\" 1fr\n\t\t[bbb] \"yy yy\" 2fr\n\t\t/ 1fr;\n}",
            Some(
                "a {\n\tgrid-template:\n\t\t[a]   \"x  x \" 1fr\n\t\t[bbb] \"yy yy\" 2fr\n\t\t/ 1fr;\n}",
            ),
            expected("grid-template"),
            (3, 3, 5, 8),
        )];
        Tester::new(
            NAME,
            json!([true,{"alignColumns":true,"alignQuotes":true}]),
            pass,
            fail,
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn align_columns_and_gap_combine() {
        let pass: &[&str] = &[];
        let fail: &[FailCase<'_>] = &[reject(
            "a {\n\tgrid-template:\n\t\t[header-left] \"head head\" minmax(30px, 1fr) [header-right]\n\t\t[] \"nav main\" 1fr [main-right]\n\t\t[footer] \"nav foot\" 30px\n\t\t/ 120px 1fr;\n}",
            Some(
                "a {\n\tgrid-template:\n\t\t[header-left]  \"head  head\"  minmax(30px, 1fr)  [header-right]\n\t\t[]             \"nav   main\"  1fr                [main-right]\n\t\t[footer]       \"nav   foot\"  30px\n\t\t/ 120px 1fr;\n}",
            ),
            expected("grid-template"),
            (3, 3, 6, 14),
        )];
        Tester::new(
            NAME,
            json!([true,{"alignColumns":true,"gap":2}]),
            pass,
            fail,
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn scss_inline_comments_are_not_rows() {
        let pass: &[&str] =
            &["a {\n\tgrid-template-areas: \"a a\"\n\t\t// \"bbb bbb\"\n\t\t\"c c\";\n}"];
        let fail: &[FailCase<'_>] = &[
            reject(
                "a {\n\tgrid-template-areas: \"a  a\" // \"x   x\"\n\t\t\"b b\";\n}",
                Some("a {\n\tgrid-template-areas: \"a a\" // \"x   x\"\n\t\t\"b b\";\n}"),
                expected("grid-template-areas"),
                (2, 23, 3, 8),
            ),
            reject(
                "a {\n\tgrid-template-areas: \"a   a\"\n\t\t// \"bbb bbb\"\n\t\t\"c   c\";\n}",
                Some("a {\n\tgrid-template-areas: \"a a\"\n\t\t// \"bbb bbb\"\n\t\t\"c c\";\n}"),
                expected("grid-template-areas"),
                (2, 23, 4, 10),
            ),
            reject(
                "a {\n\tgrid-template-areas: \"a  a\"\n\t\t// /*/ x\n\t\t\"b b\";\n}",
                Some("a {\n\tgrid-template-areas: \"a a\"\n\t\t// /*/ x\n\t\t\"b b\";\n}"),
                expected("grid-template-areas"),
                (2, 23, 4, 8),
            ),
            reject(
                "a {\n\tgrid-template-areas: \"c   c\" // \"\n\t\t\"a  a\" \"b b\";\n}",
                Some("a {\n\tgrid-template-areas: \"c c\" // \"\n\t\t\"a a\" \"b b\";\n}"),
                expected("grid-template-areas"),
                (2, 23, 3, 15),
            ),
        ];
        Tester::new(
            "@stylistic/scss/named-grid-areas-alignment",
            json!([true]),
            pass,
            fail,
        )
        .with_fix(true)
        .with_custom_syntax("postcss-scss")
        .test();
    }

    #[test]
    fn scss_shorthand_inline_comment_keeps_run() {
        let pass: &[&str] = &[];
        let fail: &[FailCase<'_>] = &[reject(
            "a {\n\tgrid-template: \"a  a\" 1fr // \"x   x\"\n\t\t\"b b\" auto / 1fr 1fr;\n}",
            Some("a {\n\tgrid-template: \"a a\" 1fr // \"x   x\"\n\t\t\"b b\" auto / 1fr 1fr;\n}"),
            expected("grid-template"),
            (2, 17, 3, 23),
        )];
        Tester::new(
            "@stylistic/scss/named-grid-areas-alignment",
            json!([true]),
            pass,
            fail,
        )
        .with_fix(true)
        .with_custom_syntax("postcss-scss")
        .test();
    }

    #[test]
    fn scss_align_columns_ends_line_at_inline_comment() {
        let pass: &[&str] = &[];
        let fail: &[FailCase<'_>] = &[reject(
            "a {\n\tgrid-template:\n\t\t[a] \"x x\" 1fr // c\n\t\t[bbb] \"y y\" 2fr\n\t\t/ 1fr;\n}",
            Some(
                "a {\n\tgrid-template:\n\t\t[a]   \"x x\" 1fr // c\n\t\t[bbb] \"y y\" 2fr\n\t\t/ 1fr;\n}",
            ),
            expected("grid-template"),
            (3, 3, 5, 8),
        )];
        Tester::new(
            "@stylistic/scss/named-grid-areas-alignment",
            json!([true,{"alignColumns":true}]),
            pass,
            fail,
        )
        .with_fix(true)
        .with_custom_syntax("postcss-scss")
        .test();
    }

    #[test]
    fn less_inline_comments_are_handled() {
        let pass: &[&str] = &[
            "a {\n\tgrid-template-areas: // \"a  a\"\n\t\t\"b b\"\n\t\t\"c c\";\n}",
            "a {\n\tgrid-template-areas: \"a a\"\n\t\t// \"bbb bbb\"\n\t\t\"c c\";\n}",
            "a { grid-template-areas: \"a a\" // x\x0c\"b   b\"\n\"c c\"; }",
            "a {\n\tgrid-template-areas: \"a//a a\"\n\t\t\"b    b\";\n}",
        ];
        let fail: &[FailCase<'_>] = &[
            reject(
                "a {\n\tgrid-template-areas: // it's here\n\t\t'a  a'\n\t\t// don't\n\t\t'b b';\n}",
                Some(
                    "a {\n\tgrid-template-areas: // it's here\n\t\t'a a'\n\t\t// don't\n\t\t'b b';\n}",
                ),
                expected("grid-template-areas"),
                (3, 3, 5, 8),
            ),
            reject(
                "a {\n\tgrid-template-areas: // \"a  a\"\n\t\t\"b b\"\n\t\t\"c   c\";\n}",
                Some("a {\n\tgrid-template-areas: // \"a  a\"\n\t\t\"b b\"\n\t\t\"c c\";\n}"),
                expected("grid-template-areas"),
                (3, 3, 4, 10),
            ),
            reject(
                "a {\n\tgrid-template-areas:\n\t\t// \"a  a\"\n\t\t\"b b\"\n\t\t\"c   c\";\n}",
                Some("a {\n\tgrid-template-areas:\n\t\t// \"a  a\"\n\t\t\"b b\"\n\t\t\"c c\";\n}"),
                expected("grid-template-areas"),
                (4, 3, 5, 10),
            ),
            reject(
                "a {\n\tgrid-template-areas: \"a   a\"\n\t\t// \"bbb bbb\"\n\t\t\"c   c\";\n}",
                Some("a {\n\tgrid-template-areas: \"a a\"\n\t\t// \"bbb bbb\"\n\t\t\"c c\";\n}"),
                expected("grid-template-areas"),
                (2, 23, 4, 10),
            ),
            reject(
                "a {\n\tgrid-template-areas: \"a  a\"\n\t\t// f(1)\n\t\t\"b b\";\n}",
                Some("a {\n\tgrid-template-areas: \"a a\"\n\t\t// f(1)\n\t\t\"b b\";\n}"),
                expected("grid-template-areas"),
                (2, 23, 4, 8),
            ),
            reject(
                "a {\n\tgrid-template-areas: \"a  a\" f(1 // z\n\t\t) \"b b\";\n}",
                Some("a {\n\tgrid-template-areas: \"a a\" f(1 // z\n\t\t) \"b b\";\n}"),
                expected("grid-template-areas"),
                (2, 23, 3, 10),
            ),
            reject(
                "a {\n\tgrid-template-areas: \"a  a\"\n\t\t/*///*/\"bbb bbb\";\n}",
                Some("a {\n\tgrid-template-areas: \"a   a\"\n\t\t/*///*/\"bbb bbb\";\n}"),
                expected("grid-template-areas"),
                (2, 23, 3, 19),
            ),
            reject(
                "a {\n\tgrid-template-areas: \"a//a a\"\n\t\t\"b   b\";\n}",
                Some("a {\n\tgrid-template-areas: \"a//a a\"\n\t\t\"b    b\";\n}"),
                expected("grid-template-areas"),
                (2, 23, 3, 10),
            ),
            reject(
                "a {\n\tgrid-template-areas: \"\"\n\t\t// \"b   b\"\n\t\t\"c  c\";\n}",
                Some("a {\n\tgrid-template-areas: \"\"\n\t\t// \"b   b\"\n\t\t\"c c\";\n}"),
                expected("grid-template-areas"),
                (2, 23, 4, 9),
            ),
        ];
        Tester::new(
            "@stylistic/less/named-grid-areas-alignment",
            json!([true]),
            pass,
            fail,
        )
        .with_fix(true)
        .with_custom_syntax("postcss-less")
        .test();
    }

    #[test]
    fn less_align_quotes_measures_rows_without_comments() {
        let pass: &[&str] = &[];
        let fail: &[FailCase<'_>] = &[reject(
            "a {\n\tgrid-template-areas: \"a  a\" // \"x   x\"\n\t\t\"bb bb\";\n}",
            Some("a {\n\tgrid-template-areas: \"a  a \" // \"x   x\"\n\t\t\"bb bb\";\n}"),
            expected("grid-template-areas"),
            (2, 23, 3, 10),
        )];
        Tester::new(
            "@stylistic/less/named-grid-areas-alignment",
            json!([true,{"alignQuotes":true}]),
            pass,
            fail,
        )
        .with_fix(true)
        .with_custom_syntax("postcss-less")
        .test();
    }

    #[test]
    fn less_shorthand_inline_comment_keeps_run() {
        let pass: &[&str] = &[];
        let fail: &[FailCase<'_>] = &[reject(
            "a {\n\tgrid-template: \"a  a\" 1fr // \"x   x\"\n\t\t\"b b\" auto / 1fr 1fr;\n}",
            Some("a {\n\tgrid-template: \"a a\" 1fr // \"x   x\"\n\t\t\"b b\" auto / 1fr 1fr;\n}"),
            expected("grid-template"),
            (2, 17, 3, 23),
        )];
        Tester::new(
            "@stylistic/less/named-grid-areas-alignment",
            json!([true]),
            pass,
            fail,
        )
        .with_fix(true)
        .with_custom_syntax("postcss-less")
        .test();
    }

    #[test]
    fn less_align_columns_ends_line_at_inline_comment() {
        let pass: &[&str] = &[];
        let fail: &[FailCase<'_>] = &[reject(
            "a {\n\tgrid-template:\n\t\t[a] \"x x\" 1fr // c\n\t\t[bbb] \"y y\" 2fr\n\t\t/ 1fr;\n}",
            Some(
                "a {\n\tgrid-template:\n\t\t[a]   \"x x\" 1fr // c\n\t\t[bbb] \"y y\" 2fr\n\t\t/ 1fr;\n}",
            ),
            expected("grid-template"),
            (3, 3, 5, 8),
        )];
        Tester::new(
            "@stylistic/less/named-grid-areas-alignment",
            json!([true,{"alignColumns":true}]),
            pass,
            fail,
        )
        .with_fix(true)
        .with_custom_syntax("postcss-less")
        .test();
    }
}
