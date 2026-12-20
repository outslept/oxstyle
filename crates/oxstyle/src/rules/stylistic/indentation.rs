//! Specifies indentation (`@stylistic/indentation`).
//!
//! # Checked constructs
//!
//! 1. The line each node opens: rules, at-rules, declarations, comments, and nodes filed
//!    behind a stray semicolon or a rule's free semicolon in the parser's leading run.
//! 2. The closing brace of every block (rules, at-rules and Sass nested properties).
//! 3. Lines inside selector lists, declaration values (including property interpolation,
//!    `raws.between` and `!important`), and at-rule preludes.
//! 4. The line a statement's semicolon opens and lines holding only a stray semicolon.
//! 5. Parentheses and braces opened at the end of a line raise the following lines; a
//!    closing bracket unwinds its own line. `indentInsideParens`, `indentClosingBrace`,
//!    `except` and `ignore` mirror the Stylelint-stylistic options.
//!
//! Comments are blanked and strings, escapes, false `//` pairs and bare `url(...)`
//! addresses are masked over same-length copies, so bracket scanning sees code only and
//! positions still address the original source. `@charset` reports the shared hint before
//! the rule's own warnings.

use oxc_css_parser::Syntax;
use serde_json::Value;

use super::common::{point, report_charset_warning, span, tree};
use super::max_line_length::{
    comment_spans, find_escape_spans, find_string_spans, reading_for_syntax,
};
use crate::{
    context::LintContext,
    diagnostic::Fix,
    rules::{CssRule, scss::common::Tree},
};

/// How many extra levels lines inside parentheses ask for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IndentInsideParens {
    /// One level, the closing parenthesis one level out.
    Default,
    /// Two levels, the closing parenthesis one extra level.
    Twice,
    /// One level directly under the root, two levels inside a block.
    OnceAtRootTwiceInBlock,
}

crate::define_oxstyle_rule! {
    /// Specifies indentation for CSS, SCSS, Sass and Less stylesheets.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/indentation/README.md>
    ///
    /// ### What it does
    ///
    /// Requires a consistent indentation width (`int` spaces or `"tab"`) for rules,
    /// at-rules, declarations, comments, closing braces, selectors, values, at-rule
    /// preludes, semicolon-only lines and lines inside parentheses and braces.
    ///
    /// ### Why is this bad?
    ///
    /// Mixed indentation obscures block nesting and makes diffs noisy. Use `except`,
    /// `ignore`, `indentInsideParens` and `indentClosingBrace` to relax particular
    /// constructs.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule with `2`:
    /// ```css
    /// @media print {
    /// a {
    /// background-position: top left,
    /// top right;
    /// }
    /// }
    /// ```
    ///
    /// Examples of **correct** code for this rule with `2`:
    /// ```css
    /// @media print {
    ///   a {
    ///     background-position: top left,
    ///       top right;
    ///   }
    /// }
    /// ```
    "@stylistic/indentation", style, fix = fix;
    #[derive(Debug, Clone)]
    pub struct StylisticIndentation {
        /// `Some(n)` for `n` spaces per level, `None` for `"tab"`.
        space_count: Option<i64>,
        /// `except: ["block"]`: nested blocks do not add a level.
        except_block: bool,
        /// `except: ["value"]`: value lines stay at the declaration's level.
        except_value: bool,
        /// `except: ["param"]`: parameter lines stay at the at-rule's level.
        except_param: bool,
        /// `ignore: ["value"]`: skip declaration value lines.
        ignore_value: bool,
        /// `ignore: ["param"]`: skip at-rule prelude lines.
        ignore_param: bool,
        /// `ignore: ["inside-parens"]`: skip lines inside parentheses.
        ignore_inside_parens: bool,
        /// Quantity of levels lines inside parentheses ask for.
        indent_inside_parens: IndentInsideParens,
        /// `indentClosingBrace`: the closing brace stands one level inside its block.
        indent_closing_brace: bool,
        /// Numeric `baseIndentLevel`; `None` is `auto`/unset.
        base_indent_level: Option<i64>,
    }
}

impl StylisticIndentation {
    /// The indentation text for `level` levels, clamped at zero as upstream does.
    fn expected_indentation(&self, level: i64) -> String {
        match self.space_count {
            Some(count) => " ".repeat((level.max(0) * count.max(0)) as usize),
            None => "\t".repeat(level.max(0) as usize),
        }
    }

    /// Words a level for the warning message (`2 spaces`, `1 tab`, ...).
    fn legible(&self, level: i64) -> String {
        match self.space_count {
            Some(count) => {
                let total = level * count;
                let word = if total == 1 { "space" } else { "spaces" };
                format!("{total} {word}")
            }
            None => {
                let word = if level == 1 { "tab" } else { "tabs" };
                format!("{level} {word}")
            }
        }
    }
}

impl CssRule for StylisticIndentation {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        let primary = primary?;
        let space_count = match primary {
            Value::String(s) if s == "tab" => None,
            Value::Number(n) => Some(n.as_i64()?),
            _ => return None,
        };

        let mut except_block = false;
        let mut except_value = false;
        let mut except_param = false;
        let mut ignore_value = false;
        let mut ignore_param = false;
        let mut ignore_inside_parens = false;
        let mut indent_inside_parens = IndentInsideParens::Default;
        let mut indent_closing_brace = false;
        let mut base_indent_level = None;

        if let Some(sec) = secondary
            && !sec.is_null()
        {
            let obj = sec.as_object()?;
            for (key, value) in obj {
                match key.as_str() {
                    "baseIndentLevel" => match value {
                        Value::String(text) if text == "auto" => base_indent_level = None,
                        Value::Number(number) => {
                            base_indent_level = Some(number.as_i64()?);
                        }
                        _ => return None,
                    },
                    "except" => {
                        let mut apply = |item: &str| -> bool {
                            match item {
                                "block" => except_block = true,
                                "value" => except_value = true,
                                "param" => except_param = true,
                                _ => return false,
                            }
                            true
                        };
                        match value {
                            Value::String(s) => {
                                if !apply(s) {
                                    return None;
                                }
                            }
                            Value::Array(items) => {
                                for item in items {
                                    if !apply(item.as_str()?) {
                                        return None;
                                    }
                                }
                            }
                            _ => return None,
                        }
                    }
                    "ignore" => {
                        let mut apply = |item: &str| -> bool {
                            match item {
                                "value" => ignore_value = true,
                                "param" => ignore_param = true,
                                "inside-parens" => ignore_inside_parens = true,
                                _ => return false,
                            }
                            true
                        };
                        match value {
                            Value::String(s) => {
                                if !apply(s) {
                                    return None;
                                }
                            }
                            Value::Array(items) => {
                                for item in items {
                                    if !apply(item.as_str()?) {
                                        return None;
                                    }
                                }
                            }
                            _ => return None,
                        }
                    }
                    "indentInsideParens" => match value.as_str()? {
                        "twice" => indent_inside_parens = IndentInsideParens::Twice,
                        "once-at-root-twice-in-block" => {
                            indent_inside_parens = IndentInsideParens::OnceAtRootTwiceInBlock;
                        }
                        _ => return None,
                    },
                    "indentClosingBrace" => {
                        indent_closing_brace = value.as_bool()?;
                    }
                    _ => return None,
                }
            }
        }

        Some(Self {
            space_count,
            except_block,
            except_value,
            except_param,
            ignore_value,
            ignore_param,
            ignore_inside_parens,
            indent_inside_parens,
            indent_closing_brace,
            base_indent_level,
        })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        report_charset_warning(ctx, Self::NAME);
        let tree = tree(ctx);
        let source = tree.source;
        let count = tree.nodes.len();
        if count <= 1 {
            return;
        }

        // Start of each node's leading run (`raws.before`): from the previous sibling's
        // end, or the parent's opening brace. The gap includes stray semicolons the AST
        // drops but upstream files in the next node's raw.
        let mut gap_start = vec![0usize; count];
        for parent in 0..count {
            let mut previous_end = tree.nodes[parent].inner_start as usize;
            for &child in &tree.nodes[parent].children {
                let child_start = tree.nodes[child].start as usize;
                gap_start[child] = previous_end.min(child_start).min(source.len());
                previous_end = (tree.nodes[child].range.end as usize).min(source.len());
            }
        }

        // A blockless at-rule without a semicolon (and a Less mixin call, which the tree
        // models as a rule) swallows following comments into its raw upstream. Those
        // comments are checked with the at-rule's prelude, before its parameter lines.
        let mut swallowed = vec![false; count];
        let mut swallowed_of: Vec<Vec<usize>> = vec![Vec::new(); count];
        for id in 1..count {
            let node = &tree.nodes[id];
            if node_has_block(node) || node.has_semicolon {
                continue;
            }
            let eligible = node.is_at_rule()
                || (ctx.syntax == Syntax::Less && node.is_rule() && node.semicolon_node);
            if !eligible {
                continue;
            }
            let Some(parent) = node.parent else {
                continue;
            };
            let siblings = &tree.nodes[parent].children;
            let Some(position) = siblings.iter().position(|&child| child == id) else {
                continue;
            };
            for &sibling in &siblings[position + 1..] {
                if tree.nodes[sibling].is_comment() {
                    swallowed[sibling] = true;
                    swallowed_of[id].push(sibling);
                } else {
                    break;
                }
            }
        }

        let base_level = root_base_indent_level(ctx, &tree, self, &gap_start, &swallowed);

        // Levels are fixed up front: every check below only reads the tree and source.
        let mut levels = vec![0i64; count];
        for (id, level) in levels.iter_mut().enumerate().skip(1) {
            *level = indentation_level(&tree, self, id, 0, base_level);
        }

        let root_last = tree.nodes[0].children.last().copied();
        for id in 1..count {
            if swallowed[id] {
                continue;
            }
            process_node(
                ctx,
                self,
                &tree,
                id,
                levels[id],
                &levels,
                &gap_start,
                &swallowed_of,
                base_level,
            );
        }

        if let Some(last) = root_last
            && swallowed[last]
            && let Some(level) = statement_in(&tree, self, 0, base_level)
        {
            let raw_start = (tree.nodes[last].range.end as usize).min(source.len());
            check_free_semicolons(
                ctx,
                self,
                source,
                raw_start,
                &source[raw_start..],
                level,
                FreeMode::RootAfter,
                false,
            );
        }
    }
}

crate::impl_rule_runner!(StylisticIndentation, run_once);

#[inline]
fn node_has_block(node: &crate::rules::scss::common::Node<'_>) -> bool {
    node.open_brace.is_some()
}

/// Mirrors upstream `indentationLevel`: one level per ancestor, and under
/// `except: ["block"]` one less for each nested node carrying a block. A direct child of
/// the root returns before that adjustment, so a top-level block does not lose a level.
fn indentation_level(
    tree: &Tree<'_>,
    rule: &StylisticIndentation,
    id: usize,
    initial: i64,
    base_level: i64,
) -> i64 {
    let mut level = initial;
    let mut node = id;
    let mut subtract = 0i64;
    loop {
        let current = &tree.nodes[node];
        let Some(parent) = current.parent else {
            return level - subtract + base_level;
        };
        if parent == 0 {
            return level - subtract + base_level;
        }
        level += 1;
        if rule.except_block && node_has_block(current) {
            subtract += 1;
        }
        node = parent;
    }
}

/// The level a statement with no block stands at in `container`: the first root child's
/// level at the root, and one level inside a block (upstream passes the container to
/// `indentationLevel` with an initial level of 1).
fn statement_in(
    tree: &Tree<'_>,
    rule: &StylisticIndentation,
    container: usize,
    base_level: i64,
) -> Option<i64> {
    if container == 0 {
        let first = *tree.nodes[0].children.first()?;
        Some(indentation_level(tree, rule, first, 0, base_level))
    } else {
        Some(indentation_level(tree, rule, container, 1, base_level))
    }
}

/// `lastLineIndentation` from upstream: the leading CSS whitespace of the last line.
fn last_line_indentation(text: &str) -> &str {
    let start = text.rfind('\n').map_or(0, |index| index + 1);
    leading_css_whitespace(&text[start..])
}

fn indent_level_of(indent: &str, indent_size: i64) -> i64 {
    let bytes = indent.as_bytes();
    let tabs = bytes.iter().filter(|&&byte| byte == b'\t').count() as i64;
    let spaces = bytes.iter().filter(|&&byte| byte == b' ').count() as f64;
    let size = if indent_size > 0 {
        indent_size as f64
    } else {
        2.0
    };
    tabs + (spaces / size).round() as i64
}

fn leading_spaces_tabs(text: &str) -> &str {
    let bytes = text.as_bytes();
    let mut end = 0usize;
    while end < bytes.len() && matches!(bytes[end], b' ' | b'\t') {
        end += 1;
    }
    &text[..end]
}

fn is_js_whitespace(ch: char) -> bool {
    ch.is_whitespace() || ch == '\u{feff}'
}

/// Infers the document's space indent width the way upstream `inferDocIndentSize` does.
fn infer_doc_indent_size(document: &str) -> i64 {
    let mut indents: Vec<i64> = Vec::new();
    for raw_line in document.split('\n') {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        let bytes = line.as_bytes();
        let mut spaces = 0usize;
        while spaces < bytes.len() && bytes[spaces] == b' ' {
            spaces += 1;
        }
        let Some(rest) = line.get(spaces..) else {
            continue;
        };
        let Some(first) = rest.chars().next() else {
            continue;
        };
        if !is_js_whitespace(first) {
            indents.push(spaces as i64);
        }
    }
    let mut scores: Vec<(i64, i64)> = Vec::new();
    let mut last_indent_size = 0i64;
    let mut last_len = 0i64;
    for len in &indents {
        if *len > 0 {
            let diff = (*len - last_len).abs();
            if diff != 0 {
                last_indent_size = diff;
            }
            if last_indent_size > 1 {
                if let Some((_, score)) = scores
                    .iter_mut()
                    .find(|(size, _)| *size == last_indent_size)
                {
                    *score += 1;
                } else {
                    scores.push((last_indent_size, 1));
                }
            }
        } else {
            last_indent_size = 0;
        }
        last_len = *len;
    }
    let mut indent_size = 0i64;
    let mut best_score = 0i64;
    for (size, score) in &scores {
        if *score > best_score {
            best_score = *score;
            indent_size = *size;
        }
    }
    if indent_size == 0 {
        indent_size = indents.first().copied().unwrap_or(0);
    }
    if indent_size == 0 {
        indent_size = 2;
    }
    indent_size
}

fn root_raw_after<'a>(tree: &Tree<'_>, source: &'a str, swallowed: &[bool]) -> &'a str {
    let last = tree.nodes[0]
        .children
        .iter()
        .rev()
        .find(|&&id| !swallowed[id]);
    let start = last.map_or(0, |&id| {
        (tree.nodes[id].range.end as usize).min(source.len())
    });
    source.get(start..).unwrap_or("")
}

fn opens_a_comment_left_open(line: &str, inside: bool) -> bool {
    let mut open = inside;
    let mut index = 0usize;
    while index < line.len() {
        if open {
            match line[index..].find("*/") {
                Some(offset) => {
                    open = false;
                    index += offset + 2;
                }
                None => return true,
            }
            continue;
        }
        let opening = line[index..].find("/*");
        let inline_comment = line[index..].find("//");
        match opening {
            None => return false,
            Some(offset) => {
                if inline_comment.is_some_and(|inline| inline < offset) {
                    return false;
                }
                open = true;
                index += offset + 2;
            }
        }
    }
    open
}

fn is_css_whitespace_only(line: &str) -> bool {
    line.bytes()
        .all(|byte| matches!(byte, b' ' | b'\t' | b'\n' | b'\r' | 0x0c))
}

/// Reads the indentation of root-level lines the way upstream `rootLevelIndents` does.
fn root_level_indents(
    tree: &Tree<'_>,
    code_before: &str,
    gap_start: &[usize],
    swallowed: &[bool],
    indent_closing_brace: bool,
) -> (Vec<String>, Vec<String>) {
    let source = tree.source;
    let mut own: Vec<String> = Vec::new();
    let mut tag_line: Vec<String> = Vec::new();
    let mut first_child = true;
    for &child in &tree.nodes[0].children {
        if swallowed[child] {
            continue;
        }
        let node = &tree.nodes[child];
        let start = (node.start as usize).min(source.len());
        let before_start = gap_start.get(child).copied().unwrap_or(0).min(start);
        let before = &source[before_start..start];
        if has_line_break(before) {
            let indent = last_line_indentation(before);
            if !(node.is_comment() && indent.is_empty()) {
                own.push(indent.to_owned());
            }
        } else if first_child {
            let code_before_tail = code_before.rsplit('\n').next().unwrap_or("");
            let line_before = format!("{code_before_tail}{before}");
            let indentation = leading_css_whitespace(&line_before);
            if indentation == line_before {
                own.push(indentation.to_owned());
            } else {
                tag_line.push(indentation.to_owned());
            }
        }
        first_child = false;
        if !indent_closing_brace
            && (node.is_rule() || node.is_at_rule())
            && node_has_block(node)
            && let Some(close) = node.close_brace
        {
            let close = (close as usize).min(source.len());
            let tail_start = node
                .children
                .last()
                .map_or(node.inner_start as usize, |&last| {
                    tree.nodes[last].range.end as usize
                })
                .min(close)
                .min(source.len());
            let block_after = &source[tail_start..close];
            if has_line_break(block_after) {
                own.push(last_line_indentation(block_after).to_owned());
            }
        }
    }
    let raw_after = root_raw_after(tree, source, swallowed);
    let mut lines = raw_after
        .split('\n')
        .map(|line| line.strip_suffix('\r').unwrap_or(line));
    let first = lines.next().unwrap_or("");
    let mut inside_comment = opens_a_comment_left_open(first, false);
    for line in lines {
        if !inside_comment && !is_css_whitespace_only(line) {
            own.push(last_line_indentation(line).to_owned());
        }
        inside_comment = opens_a_comment_left_open(line, inside_comment);
    }
    (own, tag_line)
}

/// Computes the root's base indent level for an embedded markup section, mirroring
/// upstream `getRootBaseIndentLevel`/`inferRootIndentLevel`.
fn root_base_indent_level(
    ctx: &LintContext<'_>,
    tree: &Tree<'_>,
    rule: &StylisticIndentation,
    gap_start: &[usize],
    swallowed: &[bool],
) -> i64 {
    let Some(embedded) = ctx.embedded() else {
        return 0;
    };
    let source = tree.source;
    let indent_size = if let Some(space_count) = rule.space_count {
        space_count
    } else {
        let mut document = String::with_capacity(
            embedded.code_before.len() + source.len() + embedded.code_after.len(),
        );
        document.push_str(&embedded.code_before);
        document.push_str(source);
        document.push_str(&embedded.code_after);
        infer_doc_indent_size(&document)
    };

    let new_base = if let Some(level) = rule.base_indent_level {
        level
    } else {
        let (own, tag_line) = root_level_indents(
            tree,
            &embedded.code_before,
            gap_start,
            swallowed,
            rule.indent_closing_brace,
        );
        let indents = if !own.is_empty() { own } else { tag_line };
        if !indents.is_empty() {
            return indents
                .iter()
                .map(|indent| indent_level_of(indent, indent_size))
                .min()
                .unwrap_or(0);
        }
        1
    };

    let mut levels: Vec<i64> = Vec::new();
    let mut tag_indent: Option<&str> = None;
    for raw_line in embedded.code_before.split('\n') {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        let bytes = line.as_bytes();
        let mut end = 0usize;
        while end < bytes.len() && matches!(bytes[end], b' ' | b'\t') {
            end += 1;
        }
        if end < bytes.len() && bytes[end] == b'<' {
            tag_indent = Some(&line[..end]);
        }
    }
    if let Some(indent) = tag_indent {
        levels.push(indent_level_of(indent, indent_size));
    }
    let raw_after = root_raw_after(tree, source, swallowed);
    if !raw_after.is_empty() {
        let after_end = if raw_after.ends_with('\n') {
            embedded.code_after.as_str()
        } else {
            raw_after
        };
        if !after_end.is_empty() {
            levels.push(indent_level_of(leading_spaces_tabs(after_end), indent_size));
        }
    }
    if let Some(max_level) = levels.into_iter().max() {
        max_level + new_base
    } else {
        new_base
    }
}

fn is_css_whitespace(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | b'\r' | 0x0c)
}

fn has_line_break(text: &str) -> bool {
    text.as_bytes().contains(&b'\n')
}

fn leading_css_whitespace(text: &str) -> &str {
    let bytes = text.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() && is_css_whitespace(bytes[i]) {
        i += 1;
    }
    &text[..i]
}

fn last_line_start(text: &str) -> usize {
    text.rfind('\n').map_or(0, |index| index + 1)
}

/// Reports one indentation expectation at `at`, with the rule's shared message.
fn report(
    ctx: &mut LintContext<'_>,
    rule: &StylisticIndentation,
    at: oxc_css_parser::Span,
    level: i64,
    fix: Option<Fix>,
) {
    let message = format!("Expected indentation of {}", rule.legible(level));
    ctx.report_with_fix(StylisticIndentation::NAME, at, message, fix);
}

/// Checks the leading tokenizer whitespace of the last line of a raw. `raw` may include
/// stray semicolons after that run, which stay on the line rather than counting as
/// indentation; only the whitespace before them is rewritten.
fn check_raw_line(
    ctx: &mut LintContext<'_>,
    rule: &StylisticIndentation,
    raw: &str,
    raw_abs_start: usize,
    report_span: oxc_css_parser::Span,
    expected_level: i64,
    message_level: i64,
) {
    let line_start = last_line_start(raw);
    let indentation = leading_css_whitespace(&raw[line_start..]);
    let expected = rule.expected_indentation(expected_level);
    if indentation == expected {
        return;
    }
    let abs_line_start = raw_abs_start + line_start;
    let fix = Fix::single(
        span(abs_line_start, abs_line_start + indentation.len()),
        expected,
    );
    report(ctx, rule, report_span, message_level, Some(fix));
}

/// Checks one node in upstream walk order: its opening line, closing brace, swallowed
/// comments, value/selector/prelude, semicolon line, then free-semicolon lines in its
/// leading run, block tail and (for the root's last child) the root's trailing raw.
#[allow(clippy::too_many_arguments)]
fn process_node(
    ctx: &mut LintContext<'_>,
    rule: &StylisticIndentation,
    tree: &Tree<'_>,
    id: usize,
    node_level: i64,
    _levels: &[i64],
    gap_start: &[usize],
    swallowed_of: &[Vec<usize>],
    base_level: i64,
) {
    let source = tree.source;
    let node = &tree.nodes[id];
    let start = node.start as usize;
    let raw_before_start = gap_start[id].min(start).min(source.len());
    let raw_before = &source[raw_before_start..start];
    let is_root_first = tree.nodes[0].children.first() == Some(&id);
    let check_opening_line = has_line_break(raw_before)
        || (is_root_first
            && match ctx.embedded() {
                Some(embedded) => embedded.code_before.ends_with('\n'),
                None => true,
            });

    if check_opening_line {
        check_raw_line(
            ctx,
            rule,
            raw_before,
            raw_before_start,
            node.range,
            node_level,
            node_level,
        );
    }

    if node_has_block(node) {
        check_closing_brace(ctx, rule, tree, id, node_level);
    }

    let swallowed = &swallowed_of[id];
    if !swallowed.is_empty() {
        for &comment_id in swallowed {
            let comment = &tree.nodes[comment_id];
            let comment_start = comment.start as usize;
            let comment_gap_start = gap_start[comment_id].min(comment_start).min(source.len());
            let comment_before = &source[comment_gap_start..comment_start];
            if has_line_break(comment_before) {
                check_raw_line(
                    ctx,
                    rule,
                    comment_before,
                    comment_gap_start,
                    comment.range,
                    node_level,
                    node_level,
                );
            }
        }
    }

    if node.is_declaration() {
        check_declaration_value(ctx, rule, tree, id, node_level);
    }
    if node.is_rule() {
        check_selector(ctx, rule, tree, id, node_level);
    }
    if node.is_at_rule() {
        check_at_rule_params(ctx, rule, tree, id, node_level);
    }

    if (node.is_declaration() || node.is_at_rule()) && !node_has_block(node) {
        check_semicolon_line(ctx, rule, source, node, node_level);
    }

    if let Some(parent) = node.parent
        && let Some(container_level) = statement_in(tree, rule, parent, base_level)
    {
        let head = parent == 0 && tree.nodes[0].children.first() == Some(&id);
        check_free_semicolons(
            ctx,
            rule,
            source,
            raw_before_start,
            raw_before,
            container_level,
            if head {
                FreeMode::BeforeHead
            } else {
                FreeMode::Before
            },
            false,
        );
    }

    if node_has_block(node)
        && let Some(container_level) = statement_in(tree, rule, id, base_level)
    {
        let close = node.close_brace.unwrap_or(source.len() as u32) as usize;
        let tail_start = node
            .children
            .last()
            .map_or(node.inner_start as usize, |&child| {
                tree.nodes[child].range.end as usize
            })
            .min(close)
            .min(source.len());
        let tail = &source[tail_start..close];
        check_free_semicolons(
            ctx,
            rule,
            source,
            tail_start,
            tail,
            container_level,
            FreeMode::BlockAfter,
            false,
        );
    }

    if tree.nodes[0].children.last() == Some(&id)
        && let Some(container_level) = statement_in(tree, rule, 0, base_level)
    {
        let raw_start = (node.range.end as usize).min(source.len());
        check_free_semicolons(
            ctx,
            rule,
            source,
            raw_start,
            &source[raw_start..],
            container_level,
            FreeMode::RootAfter,
            false,
        );
    }
}

/// Checks the line a block's closing brace opens. The run between the last child and the
/// brace is read from source, so it includes whitespace and stray semicolons whichever
/// raw the parser filed them in; without a line break the brace shares the child's line.
fn check_closing_brace(
    ctx: &mut LintContext<'_>,
    rule: &StylisticIndentation,
    tree: &Tree<'_>,
    id: usize,
    node_level: i64,
) {
    let source = tree.source;
    let node = &tree.nodes[id];
    let Some(close) = node.close_brace else {
        return;
    };
    let close = (close as usize).min(source.len());
    let Some(open_brace) = node.open_brace else {
        return;
    };
    let _ = open_brace;
    let tail_start = node
        .children
        .last()
        .map_or(node.inner_start as usize, |&child| {
            tree.nodes[child].range.end as usize
        })
        .min(close)
        .min(source.len());
    let tail = &source[tail_start..close];
    if !has_line_break(tail) {
        return;
    }
    let closing_level = node_level + i64::from(rule.indent_closing_brace);
    let line_start = last_line_start(tail);
    let indentation = leading_css_whitespace(&tail[line_start..]);
    let expected = rule.expected_indentation(closing_level);
    if indentation == expected {
        return;
    }
    let abs_line_start = tail_start + line_start;
    let fix = Fix::single(
        span(abs_line_start, abs_line_start + indentation.len()),
        expected,
    );
    report(ctx, rule, point(close), closing_level, Some(fix));
}

/// Checks lines of a declaration's printed text from property through `!important`.
/// Property interpolation and `raws.between` lines are included, matching upstream's
/// `declarationString`; a Sass nested property excludes its block.
fn check_declaration_value(
    ctx: &mut LintContext<'_>,
    rule: &StylisticIndentation,
    tree: &Tree<'_>,
    id: usize,
    node_level: i64,
) {
    if rule.ignore_value {
        return;
    }
    let source = tree.source;
    let node = &tree.nodes[id];
    let start = node.start as usize;
    let mut end = node.end as usize;
    if let Some(open_brace) = node.open_brace {
        end = (open_brace as usize).min(end);
        while end > start && is_css_whitespace(source.as_bytes()[end - 1]) {
            end -= 1;
        }
    }
    if start >= end || end > source.len() {
        return;
    }
    let text = &source[start..end];
    if !has_line_break(text) {
        return;
    }
    let value_level = if rule.except_value {
        node_level
    } else {
        node_level + 1
    };
    check_multiline(ctx, rule, tree, text, start, value_level, id, node_level);
}

/// Mirrors the Less namespace's mixin-definition head pattern: `.name(` or `#name(`
/// with identifier characters or CSS escapes, optional whitespace, then `(`.
fn is_less_mixin_definition_head(text: &str) -> bool {
    let bytes = text.as_bytes();
    if bytes.is_empty() || !matches!(bytes[0], b'.' | b'#') {
        return false;
    }
    let mut i = 1usize;
    let mut count = 0usize;
    while i < bytes.len() {
        let byte = bytes[i];
        if byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-') {
            i += 1;
            count += 1;
            continue;
        }
        if byte == b'\\' {
            i += 1;
            let mut hex = 0usize;
            while i < bytes.len() && hex < 6 && bytes[i].is_ascii_hexdigit() {
                i += 1;
                hex += 1;
            }
            if hex > 0 {
                if i < bytes.len() && bytes[i] == b' ' {
                    i += 1;
                }
            } else if i < bytes.len() {
                let width = text[i..].chars().next().map_or(1, char::len_utf8);
                i += width;
            }
            count += 1;
            continue;
        }
        if byte >= 0x80 {
            let width = text[i..].chars().next().map_or(1, char::len_utf8);
            i += width;
            count += 1;
            continue;
        }
        break;
    }
    if count == 0 {
        return false;
    }
    while i < bytes.len() && matches!(bytes[i], b' ' | b'\t' | b'\n' | b'\r' | 0x0c) {
        i += 1;
    }
    bytes.get(i) == Some(&b'(')
}

/// Checks selector lines. A Less mixin definition's head is measured like an at-rule's
/// parameters (`ignore`/`except` of `param` apply), while a Less mixin call keeps the
/// rule's level and its trailing `!important` line is not measured.
fn check_selector(
    ctx: &mut LintContext<'_>,
    rule: &StylisticIndentation,
    tree: &Tree<'_>,
    id: usize,
    node_level: i64,
) {
    let source = tree.source;
    let node = &tree.nodes[id];
    let Some((selector, selector_span)) = node.rule_selector() else {
        return;
    };
    if selector.is_empty() {
        return;
    }
    let raw_start = selector_span.start as usize;
    let raw_end = selector_span.end as usize;
    let raw = source.get(raw_start..raw_end).unwrap_or("");
    let lead = raw.len() - raw.trim_start().len();
    let selector_start = raw_start + lead;
    let selector_end = selector_start + selector.len();
    if selector_end > source.len() || selector_start > selector_end {
        return;
    }

    let is_mixin_call = ctx.syntax == Syntax::Less
        && node.is_rule()
        && node.semicolon_node
        && !node_has_block(node);
    let reads_params = ctx.syntax == Syntax::Less
        && node_has_block(node)
        && is_less_mixin_definition_head(selector);
    if reads_params && rule.ignore_param {
        return;
    }
    let selector_level = if reads_params && !rule.except_param {
        node_level + 1
    } else {
        node_level
    };

    let mut check_end = selector_end;
    if is_mixin_call {
        let text = &source[selector_start..selector_end];
        if let Some(newline) = text.rfind('\n') {
            let after = &text[newline + 1..];
            if after
                .trim_start()
                .to_ascii_lowercase()
                .starts_with("!important")
            {
                check_end = selector_start + newline;
            }
        }
    }
    if selector_start >= check_end {
        return;
    }
    let text = &source[selector_start..check_end];
    check_multiline(
        ctx,
        rule,
        tree,
        text,
        selector_start,
        selector_level,
        id,
        node_level,
    );
}

/// Checks at-rule prelude lines. The head runs from `@` through the params and any
/// non-whitespace in `raws.between` (a comment before the brace or semicolon), with CSS
/// trailing whitespace trimmed as upstream's `atRuleHead` does. `@nest` and `@at-root`
/// preludes are selectors and stay at the at-rule's level.
fn check_at_rule_params(
    ctx: &mut LintContext<'_>,
    rule: &StylisticIndentation,
    tree: &Tree<'_>,
    id: usize,
    node_level: i64,
) {
    if rule.ignore_param {
        return;
    }
    let source = tree.source;
    let node = &tree.nodes[id];
    let Some(at_rule) = node.at_rule() else {
        return;
    };
    let param_level = if rule.except_param || at_rule.name == "nest" || at_rule.name == "at-root" {
        node_level
    } else {
        node_level + 1
    };
    let start = node.start as usize;
    let params_end = (at_rule.params_span.end as usize).min(source.len());
    let between = node.block_between;
    let trimmed = between.trim_end_matches([' ', '\t', '\n', '\r', '\u{0c}']);
    let end = (params_end + trimmed.len()).min(source.len()).max(start);
    if start >= end {
        return;
    }
    let text = &source[start..end];
    if !has_line_break(text) {
        return;
    }
    check_multiline(ctx, rule, tree, text, start, param_level, id, node_level);
}

/// Checks the line a declaration or bodiless at-rule's own semicolon opens. Only the
/// whitespace run immediately before the semicolon is considered, and only when it
/// contains a line break; a vertical tab or no-break space is content, not indentation.
fn check_semicolon_line(
    ctx: &mut LintContext<'_>,
    rule: &StylisticIndentation,
    source: &str,
    node: &crate::rules::scss::common::Node<'_>,
    node_level: i64,
) {
    if node_has_block(node) || !node.has_semicolon {
        return;
    }
    let end = (node.range.end as usize).min(source.len());
    let Some(semi) = end.checked_sub(1) else {
        return;
    };
    let bytes = source.as_bytes();
    if bytes.get(semi) != Some(&b';') {
        return;
    }
    let mut i = semi;
    while i > 0 && is_css_whitespace(bytes[i - 1]) {
        i -= 1;
    }
    let run = &source[i..semi];
    if !has_line_break(run) {
        return;
    }
    let line_start = i + last_line_start(run);
    let indentation = &source[line_start..semi];
    let expected = rule.expected_indentation(node_level);
    if indentation == expected {
        return;
    }
    let fix = Fix::single(span(line_start, semi), expected);
    report(ctx, rule, point(semi), node_level, Some(fix));
}

/// Which raw's line starts are checked for free semicolons.
#[derive(Clone, Copy)]
enum FreeMode {
    /// A node's leading run, with its own first line included when it opens the file.
    BeforeHead,
    /// A node's leading run; the last line belongs to the node.
    Before,
    /// A block's trailing run; the last line belongs to the closing brace.
    BlockAfter,
    /// The root's trailing run; its last line still belongs to the file.
    RootAfter,
}

/// Checks lines whose first non-indentation character is `;` in a raw. The line holding
/// the following node or brace is skipped except in the root's trailing raw; upstream's
/// free-semicolon check only reports the semicolon's position and rewrites its indent.
fn check_free_semicolons(
    ctx: &mut LintContext<'_>,
    rule: &StylisticIndentation,
    _source: &str,
    abs_base: usize,
    raw: &str,
    expected_level: i64,
    mode: FreeMode,
    _unused: bool,
) {
    let mut starts: Vec<usize> = Vec::new();
    if matches!(mode, FreeMode::BeforeHead) {
        starts.push(0);
    }
    for (index, byte) in raw.bytes().enumerate() {
        if byte == b'\n' {
            starts.push(index + 1);
        }
    }
    match mode {
        FreeMode::BeforeHead | FreeMode::Before | FreeMode::BlockAfter => {
            starts.pop();
        }
        FreeMode::RootAfter => {}
    }
    let expected = rule.expected_indentation(expected_level);
    let bytes = raw.as_bytes();
    for start in starts {
        if start > bytes.len() {
            continue;
        }
        let mut i = start;
        while i < bytes.len() && matches!(bytes[i], b' ' | b'\t' | b'\r' | 0x0c) {
            i += 1;
        }
        if bytes.get(i) != Some(&b';') {
            continue;
        }
        let indentation = &raw[start..i];
        if indentation == expected {
            continue;
        }
        let semicolon_abs = abs_base + i;
        let fix = Fix::single(span(abs_base + start, semicolon_abs), expected.clone());
        report(ctx, rule, point(semicolon_abs), expected_level, Some(fix));
    }
}

/// Builds the same-length copy bracketing scans read instead of the raw text. Comments
/// become spaces (including their breaks), escapes become `x` except a kept line-break
/// terminator, strings become `?`, false `//` pairs get `?` on the second slash, and bare
/// `url(...)` addresses are blanked entirely so their lines are not measured.
fn build_search_bytes(text: &str, syntax: Syntax) -> Vec<u8> {
    let reading = reading_for_syntax(syntax);
    let comments = comment_spans(text, reading);
    let mut bytes = text.as_bytes().to_vec();
    let len = bytes.len();

    for comment in &comments {
        let start = comment.start.min(len);
        let end = comment.end.min(len);
        if start >= end {
            continue;
        }
        for byte in &mut bytes[start..end] {
            *byte = b' ';
        }
    }

    for escape in find_escape_spans(text, reading) {
        let start = escape.start.min(len);
        let end = escape.end.min(len);
        if start >= end {
            continue;
        }
        let span_text = &text[start..end];
        let trimmed = span_text.trim_end_matches([' ', '\t', '\n', '\r', '\u{0c}']);
        let terminator = &span_text[trimmed.len()..];
        let keep = if terminator.as_bytes().contains(&b'\n') {
            terminator.len()
        } else {
            0
        };
        for byte in &mut bytes[start..end - keep] {
            *byte = b'x';
        }
    }

    for string_span in find_string_spans(text, reading) {
        let start = string_span.start.min(len);
        let end = string_span.end.min(len);
        if start >= end {
            continue;
        }
        for byte in &mut bytes[start..end] {
            *byte = b'?';
        }
    }

    let mut i = 0usize;
    while i + 1 < len {
        if bytes[i] == b'/' && bytes[i + 1] == b'/' {
            bytes[i + 1] = b'?';
            i += 2;
        } else {
            i += 1;
        }
    }

    let mut blanked = text.as_bytes().to_vec();
    for comment in &comments {
        let start = comment.start.min(len);
        let end = comment.end.min(len);
        if start >= end {
            continue;
        }
        for byte in &mut blanked[start..end] {
            *byte = b' ';
        }
    }
    let blanked_text = String::from_utf8_lossy(&blanked).into_owned();
    for (start, end) in bare_address_spans(&blanked_text) {
        let start = start.min(len);
        let end = end.min(len);
        if start >= end {
            continue;
        }
        for byte in &mut bytes[start..end] {
            *byte = b' ';
        }
    }

    bytes
}

/// End of a Sass `#{...}` interpolation, skipping quoted strings and nested braces.
fn skip_scss_interpolation(text: &str, open: usize) -> usize {
    let bytes = text.as_bytes();
    let mut i = open + 2;
    let mut depth = 1i32;
    let mut quote: Option<u8> = None;
    while i < bytes.len() {
        let byte = bytes[i];
        if let Some(q) = quote {
            if byte == b'\\' {
                i += 2;
                continue;
            }
            if byte == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        match byte {
            b'"' | b'\'' => quote = Some(byte),
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return i + 1;
                }
            }
            _ => {}
        }
        i += 1;
    }
    text.len()
}

/// Whether `prefix` ends in a CSS escape (with an optional whitespace terminator), so a
/// following `url(` belongs to a longer identifier or an escaped name instead.
fn ends_with_escape(prefix: &str) -> bool {
    let bytes = prefix.as_bytes();
    if bytes.is_empty() {
        return false;
    }
    let mut trimmed = bytes.len();
    let had_terminator = matches!(bytes[trimmed - 1], b' ' | b'\t' | b'\n' | b'\r' | 0x0c);
    if had_terminator {
        if bytes[trimmed - 1] == b'\n' && trimmed >= 2 && bytes[trimmed - 2] == b'\r' {
            trimmed -= 2;
        } else {
            trimmed -= 1;
        }
    }
    let mut j = trimmed;
    let mut count = 0usize;
    while j > 0 && bytes[j - 1].is_ascii_hexdigit() && count < 6 {
        j -= 1;
        count += 1;
    }
    if count > 0 && j > 0 && bytes[j - 1] == b'\\' {
        return true;
    }
    bytes.last() == Some(&b'\\')
}

/// Finds every bare `url(...)` span in comment-blanked text: `url` must not be joined to
/// a longer identifier, `#`, `@` or escape, the parentheses must not start with a quoted
/// address, and the span runs to the first unescaped `)` or the end. Spans are split
/// around Sass interpolations, whose whitespace is code.
fn bare_address_spans(text: &str) -> Vec<(usize, usize)> {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut spans = Vec::new();
    let mut i = 0usize;
    while i + 4 <= len {
        let is_url = bytes[i].eq_ignore_ascii_case(&b'u')
            && bytes[i + 1].eq_ignore_ascii_case(&b'r')
            && bytes[i + 2].eq_ignore_ascii_case(&b'l')
            && bytes[i + 3] == b'(';
        if !is_url {
            i += 1;
            continue;
        }
        let blocked = i > 0 && {
            let prev = bytes[i - 1];
            prev.is_ascii_alphanumeric()
                || matches!(prev, b'_' | b'-' | b'#' | b'@' | b'\\')
                || prev >= 0x80
        };
        let after = i + 4;
        let mut probe = after;
        while probe < len && is_css_whitespace(bytes[probe]) {
            probe += 1;
        }
        let quoted = probe < len && matches!(bytes[probe], b'"' | b'\'');
        if blocked || quoted || ends_with_escape(&text[..i]) {
            i += 1;
            continue;
        }
        let start = i + 3;
        let mut end = start + 1;
        let mut closed = false;
        while end < len {
            if bytes[end] == b')' {
                let mut backslashes = 0usize;
                let mut k = end;
                while k > start && bytes[k - 1] == b'\\' {
                    backslashes += 1;
                    k -= 1;
                }
                if backslashes.is_multiple_of(2) {
                    closed = true;
                    break;
                }
            }
            end += 1;
        }
        let span_end = if closed { end + 1 } else { len };
        let mut index = start;
        let mut search = start;
        while search < span_end {
            let Some(relative) = text[search..span_end].find("#{") else {
                break;
            };
            let at = search + relative;
            let interpolation_end = skip_scss_interpolation(text, at).min(span_end);
            if at > index {
                spans.push((index, at));
            }
            if interpolation_end <= at {
                index = at + 2;
            } else {
                index = interpolation_end;
            }
            search = interpolation_end.max(at + 2);
        }
        if index < span_end {
            spans.push((index, span_end));
        }
        i = span_end.max(i + 4);
    }
    spans
}

/// Counts `}` at the end of a line (before only space, comma, semicolon, `)` or `]`),
/// but not for a line that already opens with `}`: upstream unwinds a leading closing
/// brace separately. Both the masked copy and the source line are consulted for that guard.
fn trailing_closing_brace_count(search: &[u8], source: &[u8]) -> usize {
    let last_source_start = source
        .iter()
        .rposition(|&byte| byte == b'\n')
        .map_or(0, |index| index + 1);
    let mut s = last_source_start;
    while s < source.len() && matches!(source[s], b' ' | b'\t' | b'\r' | 0x0c | 0x0b) {
        s += 1;
    }
    if source.get(s) == Some(&b'}') {
        return 0;
    }

    let mut i = search.len();
    while i > 0
        && matches!(
            search[i - 1],
            b' ' | b'\t' | b'\r' | 0x0c | b',' | b';' | b')' | b']'
        )
    {
        i -= 1;
    }
    let mut count = 0usize;
    while i > 0 && search[i - 1] == b'}' {
        count += 1;
        i -= 1;
    }
    count
}

/// Checks every line after the first of a selector, value or prelude. Bracket levels use
/// upstream's counts rather than a stack: brackets opened at the end of a line raise the
/// following lines, trailing `}` lower the following line, a leading `}` lowers its own
/// line, and a leading `)` unwinds a parenthesis opened at a line end. Counts only update
/// on line breaks inside parentheses, matching `levelsInsideParens` being called only there.
fn check_multiline(
    ctx: &mut LintContext<'_>,
    rule: &StylisticIndentation,
    tree: &Tree<'_>,
    text: &str,
    abs_start: usize,
    newline_level: i64,
    node_id: usize,
    node_level: i64,
) {
    let search = build_search_bytes(text, ctx.syntax);
    if search.len() != text.len() {
        return;
    }
    let source_bytes = text.as_bytes();
    let node_parent_not_root = tree.nodes[node_id].parent != Some(0);

    let mut opened_parentheses = 0i64;
    let mut opened_braces = 0i64;
    let mut first_line_discount = 0i64;
    let mut match_count = 0usize;
    let mut paren_depth = 0i64;

    for i in 0..search.len() {
        let byte = search[i];
        if byte == b'(' {
            paren_depth += 1;
        } else if byte == b')' {
            paren_depth -= 1;
        }
        if byte != b'\n' {
            continue;
        }
        let inside_parens = paren_depth > 0;
        match_count += 1;
        let is_first = match_count == 1;

        let after = &source_bytes[i + 1..];
        let mut k = 0usize;
        while k < after.len() && matches!(after[k], b' ' | b'\t' | b'\r' | 0x0c) {
            k += 1;
        }
        let precedes_closing_parenthesis = after.get(k) == Some(&b')');
        let starting_closing_brace = after.get(k) == Some(&b'}');

        if rule.ignore_inside_parens && (precedes_closing_parenthesis || inside_parens) {
            continue;
        }

        let extra = if !rule.ignore_inside_parens && inside_parens {
            // A measuring level already one above the node pays for the first line's
            // parentheses, matching upstream's `firstLineParenthesesArePaidFor`.
            if is_first && newline_level > node_level {
                first_line_discount = -1;
            }
            // A Windows pair's line ends before the carriage return, so a bracket before
            // the pair is still read as ending the line.
            let line_end = if i > 0 && source_bytes[i - 1] == b'\r' && source_bytes[i] == b'\n' {
                i - 1
            } else {
                i
            };

            // Comments are already blanked in `search`, so only tokenizer whitespace may
            // follow the opening bracket at the line's end.
            let mut q = line_end;
            while q > 0 && matches!(search[q - 1], b' ' | b'\t' | b'\r' | 0x0c) {
                q -= 1;
            }
            if q > 0 && search[q - 1] == b'(' {
                opened_parentheses += 1;
            }
            let mut q2 = line_end;
            while q2 > 0 && matches!(search[q2 - 1], b' ' | b'\t' | b'\r' | 0x0c) {
                q2 -= 1;
            }
            if q2 > 0 && search[q2 - 1] == b'{' {
                opened_braces += 1;
            }

            // A brace closing its line lowers the lines behind it. A brace opening its line
            // is unwound below for its own line only.
            let closing_brace_count =
                trailing_closing_brace_count(&search[..line_end], &source_bytes[..line_end]);
            if closing_brace_count > 0 && opened_braces > 0 {
                opened_braces = (opened_braces - closing_brace_count as i64).max(0);
            }
            if starting_closing_brace && opened_braces > 0 {
                opened_braces -= 1;
            }

            let mut levels = first_line_discount + opened_parentheses + opened_braces;
            let unwinds_parenthesis = precedes_closing_parenthesis && opened_parentheses > 0;
            if unwinds_parenthesis {
                opened_parentheses -= 1;
            }
            let indents_twice = rule.indent_inside_parens == IndentInsideParens::Twice
                || (rule.indent_inside_parens == IndentInsideParens::OnceAtRootTwiceInBlock
                    && node_parent_not_root);
            if indents_twice {
                if !precedes_closing_parenthesis || rule.indent_closing_brace {
                    levels += 1;
                }
            } else if unwinds_parenthesis && !rule.indent_closing_brace {
                levels -= 1;
            }
            levels
        } else {
            0
        };
        let expected_level = newline_level + extra;

        // Only tokenizer whitespace of the line counts as indentation: a vertical tab or
        // no-break space is content, and a line holding just whitespace/break is skipped.
        let line_bytes = &source_bytes[i + 1..];
        let mut j = 0usize;
        while j < line_bytes.len() && matches!(line_bytes[j], b' ' | b'\t' | b'\r' | 0x0c) {
            j += 1;
        }
        if j >= line_bytes.len() || matches!(line_bytes[j], b' ' | b'\t' | b'\n' | b'\r' | 0x0c) {
            continue;
        }
        let current = &line_bytes[..j];
        let expected = rule.expected_indentation(expected_level);
        if current != expected.as_bytes() {
            let content_abs = abs_start + i + 1 + j;
            let fix_start = abs_start + i + 1;
            let fix_end = fix_start + j;
            report(
                ctx,
                rule,
                point(content_abs),
                expected_level,
                Some(Fix::single(span(fix_start, fix_end), expected)),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::StylisticIndentation;
    use crate::tester::{FailCase, Tester, reject_message, reject_messages};

    const NAME: &str = StylisticIndentation::NAME;
    const LESS_NAME: &str = "@stylistic/less/indentation";
    const SCSS_NAME: &str = "@stylistic/scss/indentation";

    /// Builds a fail case whose warnings assert only the upstream line/column start.
    fn reject_starts<'a>(
        code: &'a str,
        fixed: impl Into<Option<&'a str>>,
        warnings: Vec<(&str, (usize, usize))>,
    ) -> FailCase<'a> {
        let positions: Vec<(usize, usize)> = warnings.iter().map(|(_, pos)| *pos).collect();
        let messages: Vec<String> = warnings
            .into_iter()
            .map(|(message, _)| message.to_owned())
            .collect();
        let mut case = reject_messages(code, fixed, messages);
        for (warning, position) in case.warnings.iter_mut().zip(positions) {
            warning.span = Some((position, None));
        }
        case
    }

    /// Builds a single-warning fail case asserting only the upstream start position.
    fn reject_line<'a>(
        code: &'a str,
        fixed: impl Into<Option<&'a str>>,
        message: &str,
        position: (usize, usize),
    ) -> FailCase<'a> {
        let mut case = reject_message(code, fixed, message);
        case.warnings[0].span = Some((position, None));
        case
    }

    // ---- lib/rules/indentation/*.test.ts ----

    // Upstream: lib/rules/indentation/at-rules.test.ts (group 0), config [2].
    #[test]
    fn at_rules_group_0() {
        let pass: &[&str] = &[
            "@media print {\n  a {\n    color: pink;\n  }\n}",
            "@media\n  print {\n  a {\n    color: pink;\n  }\n}",
            "@media print {\n  a {\n    color: pink;\n  }\n}\n\n@media screen {\n  b { color: orange; }\n}",
            "@media print {\r\n  a {\r\n    color: pink;\r\n  }\r\n}",
            "@media\r\n  print {\r\n  a {\r\n    color: pink;\r\n  }\r\n}",
            "@media print {\r\n  a {\r\n    color: pink;\r\n  }\r\n}\r\n\r\n@media screen {\r\n  b { color: orange; }\r\n}",
        ];
        let fail: Vec<FailCase> = vec![
            reject_line(
                "  @media print {\n  a {\n    color: pink;\n  }\n}",
                Some("@media print {\n  a {\n    color: pink;\n  }\n}"),
                "Expected indentation of 0 spaces",
                (1, 3),
            ),
            reject_line(
                "@media print {\na {\n    color: pink;\n  }\n}",
                Some("@media print {\n  a {\n    color: pink;\n  }\n}"),
                "Expected indentation of 2 spaces",
                (2, 1),
            ),
            reject_line(
                "@media print {\n  a {\n  color: pink;\n  }\n}",
                Some("@media print {\n  a {\n    color: pink;\n  }\n}"),
                "Expected indentation of 4 spaces",
                (3, 3),
            ),
            reject_line(
                "@media print {\n  a {\n    color: pink;\n}\n}",
                Some("@media print {\n  a {\n    color: pink;\n  }\n}"),
                "Expected indentation of 2 spaces",
                (4, 1),
            ),
            reject_line(
                "@media print {\n  a {\n    color: pink;\n  }\n\t}",
                Some("@media print {\n  a {\n    color: pink;\n  }\n}"),
                "Expected indentation of 0 spaces",
                (5, 2),
            ),
            reject_line(
                "  @media print {\r\n  a {\r\n    color: pink;\r\n  }\r\n}",
                Some("@media print {\r\n  a {\r\n    color: pink;\r\n  }\r\n}"),
                "Expected indentation of 0 spaces",
                (1, 3),
            ),
            reject_line(
                "@media print {\r\na {\r\n    color: pink;\r\n  }\r\n}",
                Some("@media print {\r\n  a {\r\n    color: pink;\r\n  }\r\n}"),
                "Expected indentation of 2 spaces",
                (2, 1),
            ),
            reject_line(
                "@media print {\r\n  a {\r\n  color: pink;\r\n  }\r\n}",
                Some("@media print {\r\n  a {\r\n    color: pink;\r\n  }\r\n}"),
                "Expected indentation of 4 spaces",
                (3, 3),
            ),
            reject_line(
                "@media print {\r\n  a {\r\n    color: pink;\r\n}\r\n}",
                Some("@media print {\r\n  a {\r\n    color: pink;\r\n  }\r\n}"),
                "Expected indentation of 2 spaces",
                (4, 1),
            ),
            reject_line(
                "@media print {\r\n  a {\r\n    color: pink;\r\n  }\r\n\t}",
                Some("@media print {\r\n  a {\r\n    color: pink;\r\n  }\r\n}"),
                "Expected indentation of 0 spaces",
                (5, 2),
            ),
            reject_line(
                "@media\n print {\n  a {\n    color: pink;\n  }\n}",
                Some("@media\n  print {\n  a {\n    color: pink;\n  }\n}"),
                "Expected indentation of 2 spaces",
                (2, 2),
            ),
            reject_line(
                "@media\r\n print {\r\n  a {\r\n    color: pink;\r\n  }\r\n}",
                Some("@media\r\n  print {\r\n  a {\r\n    color: pink;\r\n  }\r\n}"),
                "Expected indentation of 2 spaces",
                (2, 2),
            ),
            reject_starts(
                "a {\n\t@extend .b\n\t/* c */\n}",
                Some("a {\n  @extend .b\n  /* c */\n}"),
                vec![
                    ("Expected indentation of 2 spaces", (2, 2)),
                    ("Expected indentation of 2 spaces", (3, 2)),
                ],
            ),
        ];
        let mut tester = Tester::new(NAME, json!([2]), pass, fail);
        tester = tester.with_fix(true);
        tester.test();
    }

    // Upstream: lib/rules/indentation/at-rules.test.ts (group 1), config ["tab",{"except":["block"]}].
    #[test]
    fn at_rules_group_1() {
        let pass: &[&str] = &[
            "@media print {\n\na {\n\tcolor: pink;\n}\n\n}",
            "@media print,\n\t(-webkit-min-device-pixel-ratio: 1.25),\n\t(min-resolution: 120dpi) {}",
        ];
        let fail: Vec<FailCase> = vec![
            reject_line(
                "a {\n\t@extend .b\n\t\t/* c */\n}",
                Some("a {\n\t@extend .b\n\t/* c */\n}"),
                "Expected indentation of 1 tab",
                (3, 3),
            ),
            reject_line(
                "@media print {\n\n\ta {\n\tcolor: pink;\n}\n\n}",
                Some("@media print {\n\na {\n\tcolor: pink;\n}\n\n}"),
                "Expected indentation of 0 tabs",
                (3, 2),
            ),
            reject_line(
                "@media print {\n\na {\ncolor: pink;\n}\n\n}",
                Some("@media print {\n\na {\n\tcolor: pink;\n}\n\n}"),
                "Expected indentation of 1 tab",
                (4, 1),
            ),
            reject_line(
                "@media print,\n  (-webkit-min-device-pixel-ratio: 1.25),\n\t(min-resolution: 120dpi) {}",
                Some(
                    "@media print,\n\t(-webkit-min-device-pixel-ratio: 1.25),\n\t(min-resolution: 120dpi) {}",
                ),
                "Expected indentation of 1 tab",
                (2, 3),
            ),
            reject_line(
                "@media print,\r\n  (-webkit-min-device-pixel-ratio: 1.25),\r\n\t(min-resolution: 120dpi) {}",
                Some(
                    "@media print,\r\n\t(-webkit-min-device-pixel-ratio: 1.25),\r\n\t(min-resolution: 120dpi) {}",
                ),
                "Expected indentation of 1 tab",
                (2, 3),
            ),
        ];
        let mut tester = Tester::new(NAME, json!(["tab", { "except": ["block"] }]), pass, fail);
        tester = tester.with_fix(true);
        tester.test();
    }

    // Upstream: lib/rules/indentation/at-rules.test.ts (group 2), config [4,{"except":["param"]}].
    #[test]
    fn at_rules_group_2() {
        let pass: &[&str] = &[
            "@media print,\n(-webkit-min-device-pixel-ratio: 1.25),\n(min-resolution: 120dpi) {}",
        ];
        let fail: Vec<FailCase> = vec![
            reject_line(
                "a {\n    @extend .b\n        /* c */\n}",
                Some("a {\n    @extend .b\n    /* c */\n}"),
                "Expected indentation of 4 spaces",
                (3, 9),
            ),
            reject_line(
                "@media print,\n  (-webkit-min-device-pixel-ratio: 1.25),\n(min-resolution: 120dpi) {}",
                Some(
                    "@media print,\n(-webkit-min-device-pixel-ratio: 1.25),\n(min-resolution: 120dpi) {}",
                ),
                "Expected indentation of 0 spaces",
                (2, 3),
            ),
            reject_line(
                "@media print,\r\n  (-webkit-min-device-pixel-ratio: 1.25),\r\n(min-resolution: 120dpi) {}",
                Some(
                    "@media print,\r\n(-webkit-min-device-pixel-ratio: 1.25),\r\n(min-resolution: 120dpi) {}",
                ),
                "Expected indentation of 0 spaces",
                (2, 3),
            ),
            reject_line(
                "@media (min-width: 100px\n    ) {}",
                Some("@media (min-width: 100px\n) {}"),
                "Expected indentation of 0 spaces",
                (2, 5),
            ),
            reject_starts(
                "@media (\n\"a\",\n\"b\"\n) {}",
                Some("@media (\n    \"a\",\n    \"b\"\n) {}"),
                vec![
                    ("Expected indentation of 4 spaces", (2, 1)),
                    ("Expected indentation of 4 spaces", (3, 1)),
                ],
            ),
        ];
        let mut tester = Tester::new(NAME, json!([4, { "except": ["param"] }]), pass, fail);
        tester = tester.with_fix(true);
        tester.test();
    }

    // Upstream: lib/rules/indentation/at-rules.test.ts (group 3), config [2,{"ignore":["param"]}].
    #[test]
    fn at_rules_group_3() {
        let pass: &[&str] = &[
            "@media print,\n(-webkit-min-device-pixel-ratio: 1.25),\n(min-resolution: 120dpi) {}",
            "@media print,\n  (-webkit-min-device-pixel-ratio: 1.25),\n(min-resolution: 120dpi) {}",
        ];
        let fail: Vec<FailCase> = vec![
            reject_line(
                "a {\n  @extend .b\n    /* c */\n}",
                Some("a {\n  @extend .b\n  /* c */\n}"),
                "Expected indentation of 2 spaces",
                (3, 5),
            ),
            reject_line(
                "  @media print {\n  a {\n    color: pink;\n  }\n}",
                Some("@media print {\n  a {\n    color: pink;\n  }\n}"),
                "Expected indentation of 0 spaces",
                (1, 3),
            ),
        ];
        let mut tester = Tester::new(NAME, json!([2, { "ignore": ["param"] }]), pass, fail);
        tester = tester.with_fix(true);
        tester.test();
    }

    // Upstream: lib/rules/indentation/at-rules.test.ts (group 4), config [2,{"indentClosingBrace":true}].
    #[test]
    fn at_rules_group_4() {
        let pass: &[&str] = &[
            "@media print {\n  a {\n    color: pink;\n    }\n  }",
            "@media print {\n  a {\n    color: pink;\n    }\n  }\n\n@media screen {\n  b { color: orange; }\n  }",
            "a {\n  @extend .b\n  }",
        ];
        let fail: Vec<FailCase> = vec![
            reject_line(
                "@media print {\n  a {\n    color: pink;\n    }\n }",
                Some("@media print {\n  a {\n    color: pink;\n    }\n  }"),
                "Expected indentation of 2 spaces",
                (5, 2),
            ),
            reject_line(
                "@media print {\n  a {\n    color: pink;\n   }\n  }",
                Some("@media print {\n  a {\n    color: pink;\n    }\n  }"),
                "Expected indentation of 4 spaces",
                (4, 4),
            ),
            reject_line(
                "a {\n  @extend .b\n}",
                Some("a {\n  @extend .b\n  }"),
                "Expected indentation of 2 spaces",
                (3, 1),
            ),
        ];
        let mut tester = Tester::new(NAME, json!([2, { "indentClosingBrace": true }]), pass, fail);
        tester = tester.with_fix(true);
        tester.test();
    }

    // Upstream: lib/rules/indentation/at-rules.test.ts (group 5), config [1].
    #[test]
    fn at_rules_group_5() {
        let pass: &[&str] = &[];
        let fail: Vec<FailCase> = vec![
            reject_starts(
                "@media (min-width: 1px),\n\t\t\t(max-width: 2px),\n\t\t\t(min-height: 3px) {}",
                Some("@media (min-width: 1px),\n (max-width: 2px),\n (min-height: 3px) {}"),
                vec![
                    ("Expected indentation of 1 space", (2, 4)),
                    ("Expected indentation of 1 space", (3, 4)),
                ],
            ),
            reject_starts(
                "@media\n\t\tprint,\n\t\tscreen {}",
                Some("@media\n print,\n screen {}"),
                vec![
                    ("Expected indentation of 1 space", (2, 3)),
                    ("Expected indentation of 1 space", (3, 3)),
                ],
            ),
            reject_starts(
                "@media\n\t\t/* a */\n\t\t/* b */\n\t\tprint {}",
                Some("@media\n /* a */\n /* b */\n print {}"),
                vec![
                    ("Expected indentation of 1 space", (2, 3)),
                    ("Expected indentation of 1 space", (3, 3)),
                    ("Expected indentation of 1 space", (4, 3)),
                ],
            ),
        ];
        let mut tester = Tester::new(NAME, json!([1]), pass, fail);
        tester = tester.with_fix(true);
        tester.test();
    }

    // Upstream: lib/rules/indentation/at-rules.test.ts (group 6), config ["tab"].
    #[test]
    fn at_rules_group_6() {
        let pass: &[&str] = &[
            "@media (min-width: 100px\n) { a { color: pink; } }",
            "@media (min-width: calc(\n\t100px\n)) { a { color: pink; } }",
            "@media (\n\ta: (\n\t\tb: 1\n\t)) {}",
            "a {\n\t@extend .b\n}",
            "a {\n\t@extend .b\n\t/* c */\n}",
            "a {\n\t@extend .b\n\t/* c */\n\t/* d */\n}",
            "a {\r\n\t@extend .b\r\n\t/* c */\r\n}",
            "a {\n\t@include m(\n\t\t1px)\n\t/* c */\n}",
        ];
        let fail: Vec<FailCase> = vec![
            reject_line(
                "@media (min-width: 100px\n\t) { a { color: pink; } }",
                Some("@media (min-width: 100px\n) { a { color: pink; } }"),
                "Expected indentation of 0 tabs",
                (2, 2),
            ),
            reject_line(
                "a {\n\t@media (min-width: 100px\n\t\t) { color: pink; }\n}",
                Some("a {\n\t@media (min-width: 100px\n\t) { color: pink; }\n}"),
                "Expected indentation of 1 tab",
                (3, 3),
            ),
            reject_line(
                "@media (\n\ta: (\n\t\tb: 1\n)) {}",
                Some("@media (\n\ta: (\n\t\tb: 1\n\t)) {}"),
                "Expected indentation of 1 tab",
                (4, 1),
            ),
            reject_line(
                "a {\n\t@nest :is(&, .foo\n\t\t) { color: pink; }\n}",
                Some("a {\n\t@nest :is(&, .foo\n\t) { color: pink; }\n}"),
                "Expected indentation of 1 tab",
                (3, 3),
            ),
            reject_starts(
                "@media (min-width: calc(\n\t100px\n\t)\n\t) { a { color: pink; } }",
                Some("@media (min-width: calc(\n\t100px\n)\n) { a { color: pink; } }"),
                vec![
                    ("Expected indentation of 0 tabs", (3, 2)),
                    ("Expected indentation of 0 tabs", (4, 2)),
                ],
            ),
            reject_line(
                "a {\n\t@extend .b\n\t\t/* c */\n}",
                Some("a {\n\t@extend .b\n\t/* c */\n}"),
                "Expected indentation of 1 tab",
                (3, 3),
            ),
            reject_line(
                "a {\n\t@extend .b\n/* c */\n}",
                Some("a {\n\t@extend .b\n\t/* c */\n}"),
                "Expected indentation of 1 tab",
                (3, 1),
            ),
            reject_starts(
                "a {\n\t@extend .b\n\t\t/* c */\n\t\t/* d */\n}",
                Some("a {\n\t@extend .b\n\t/* c */\n\t/* d */\n}"),
                vec![
                    ("Expected indentation of 1 tab", (3, 3)),
                    ("Expected indentation of 1 tab", (4, 3)),
                ],
            ),
            reject_line(
                "a {\r\n\t@extend .b\r\n\t\t/* c */\r\n}",
                Some("a {\r\n\t@extend .b\r\n\t/* c */\r\n}"),
                "Expected indentation of 1 tab",
                (3, 3),
            ),
            reject_line(
                "a {\n\t@extend .b\n\n\t\t/* c */\n}",
                Some("a {\n\t@extend .b\n\n\t/* c */\n}"),
                "Expected indentation of 1 tab",
                (4, 3),
            ),
            reject_line(
                "a {\n\t@extend .b /* x */\n\t\t/* c */\n}",
                Some("a {\n\t@extend .b /* x */\n\t/* c */\n}"),
                "Expected indentation of 1 tab",
                (3, 3),
            ),
            reject_line(
                "@media x {\n\ta {\n\t\t@extend .b\n\t\t\t/* c */\n\t}\n}",
                Some("@media x {\n\ta {\n\t\t@extend .b\n\t\t/* c */\n\t}\n}"),
                "Expected indentation of 2 tabs",
                (4, 4),
            ),
            reject_line(
                "a {\n\t@include m(\n\t1px)\n\t/* c */\n}",
                Some("a {\n\t@include m(\n\t\t1px)\n\t/* c */\n}"),
                "Expected indentation of 2 tabs",
                (3, 2),
            ),
            reject_starts(
                "a {\n\t@include m(\n\t1px)\n\t\t/* c */\n}",
                Some("a {\n\t@include m(\n\t\t1px)\n\t/* c */\n}"),
                vec![
                    ("Expected indentation of 1 tab", (4, 3)),
                    ("Expected indentation of 2 tabs", (3, 2)),
                ],
            ),
            reject_line(
                "a {\n\t@extend .b\n\t/* c */;\n}",
                Some("a {\n\t@extend .b\n\t\t/* c */;\n}"),
                "Expected indentation of 2 tabs",
                (3, 2),
            ),
            reject_line(
                "a {\n\t@media x\n\t/* c */\n\t{}\n}",
                Some("a {\n\t@media x\n\t\t/* c */\n\t{}\n}"),
                "Expected indentation of 2 tabs",
                (3, 2),
            ),
            reject_line(
                "a {\n\t@extend .b\n\t\t}",
                Some("a {\n\t@extend .b\n}"),
                "Expected indentation of 0 tabs",
                (3, 3),
            ),
            reject_line(
                "a {\n\t@extend .b\n\n\t\t}",
                Some("a {\n\t@extend .b\n\n}"),
                "Expected indentation of 0 tabs",
                (4, 3),
            ),
            reject_line(
                "a {\r\n\t@extend .b\r\n\t\t}",
                Some("a {\r\n\t@extend .b\r\n}"),
                "Expected indentation of 0 tabs",
                (3, 3),
            ),
            reject_line(
                "@media x {\n\ta {\n\t\t@extend .b\n\t\t\t}\n}",
                Some("@media x {\n\ta {\n\t\t@extend .b\n\t}\n}"),
                "Expected indentation of 1 tab",
                (4, 4),
            ),
            reject_line(
                "a {\n\t@extend .b\n\t/* c */\n\t\t}",
                Some("a {\n\t@extend .b\n\t/* c */\n}"),
                "Expected indentation of 0 tabs",
                (4, 3),
            ),
        ];
        let mut tester = Tester::new(NAME, json!(["tab"]), pass, fail);
        tester = tester.with_fix(true);
        tester.test();
    }

    // Upstream: lib/rules/indentation/at-rules.test.ts (group 7), config ["tab"].
    #[test]
    fn at_rules_group_7() {
        let pass: &[&str] = &[
            "a {\n\t@extend .b\n\t;\n}",
            "@import 'x'\n;\na {}",
            "a {}\n@import 'x'\n/* c */",
        ];
        let fail: Vec<FailCase> = vec![
            reject_line(
                "a {\n\t@extend .b\n\t\t\t;\n}",
                Some("a {\n\t@extend .b\n\t;\n}"),
                "Expected indentation of 1 tab",
                (3, 4),
            ),
            reject_line(
                "a {\n\t@extend .b\n;\n\ttop: 0;\n}",
                Some("a {\n\t@extend .b\n\t;\n\ttop: 0;\n}"),
                "Expected indentation of 1 tab",
                (3, 1),
            ),
            reject_line(
                "@import 'x'\n\t;\na {}",
                Some("@import 'x'\n;\na {}"),
                "Expected indentation of 0 tabs",
                (2, 2),
            ),
            reject_line(
                "a {}\n@import 'x'\n\t\t/* c */",
                Some("a {}\n@import 'x'\n/* c */"),
                "Expected indentation of 0 tabs",
                (3, 3),
            ),
            reject_starts(
                "@import 'x' /* c */\n\t/* d */\n\t\t/* e */",
                Some("@import 'x' /* c */\n/* d */\n/* e */"),
                vec![
                    ("Expected indentation of 0 tabs", (2, 2)),
                    ("Expected indentation of 0 tabs", (3, 3)),
                ],
            ),
            reject_line(
                "a {}\r\n@import 'x'\r\n\t/* c */",
                Some("a {}\r\n@import 'x'\r\n/* c */"),
                "Expected indentation of 0 tabs",
                (3, 2),
            ),
        ];
        let mut tester = Tester::new(NAME, json!(["tab"]), pass, fail);
        tester = tester.with_fix(true);
        tester.test();
    }

    // Upstream: lib/rules/indentation/at-rules.test.ts (group 8), config [2,{"ignore":["param"]}].
    #[test]
    fn at_rules_group_8() {
        let pass: &[&str] = &[];
        let fail: Vec<FailCase> = vec![
            reject_line(
                "@import\n'x'\n  ;\na {}",
                Some("@import\n'x'\n;\na {}"),
                "Expected indentation of 0 spaces",
                (3, 3),
            ),
            reject_line(
                "@import\n'x'\n  /* c */",
                Some("@import\n'x'\n/* c */"),
                "Expected indentation of 0 spaces",
                (3, 3),
            ),
        ];
        let mut tester = Tester::new(NAME, json!([2, { "ignore": ["param"] }]), pass, fail);
        tester = tester.with_fix(true);
        tester.test();
    }

    // Upstream: lib/rules/indentation/comments.test.ts (group 0), config ["tab"].
    #[test]
    fn comments_group_0() {
        let pass: &[&str] = &[
            "/* blergh */",
            ".foo {\n\t/* blergh */\n\ttop: 0;\n}",
            "@media print {\n\t.foo {\n\t\t/* blergh */\n\t\ttop: 0;\n\t}\n}",
            ".foo {\r\n\t/* blergh */\r\n\ttop: 0;\r\n}",
            "@media print {\r\n\t.foo {\r\n\t\t/* blergh */\r\n\t\ttop: 0;\r\n\t}\r\n}",
        ];
        let fail: Vec<FailCase> = vec![
            reject_line(
                " /* blergh */",
                Some("/* blergh */"),
                "Expected indentation of 0 tabs",
                (1, 2),
            ),
            reject_line(
                ".foo {\n\t\t/* blergh */\n\ttop: 0;\n}",
                Some(".foo {\n\t/* blergh */\n\ttop: 0;\n}"),
                "Expected indentation of 1 tab",
                (2, 3),
            ),
            reject_line(
                "@media print {\n\t.foo {\n\t/* blergh */\n\t\ttop: 0;\n\t}\n}",
                Some("@media print {\n\t.foo {\n\t\t/* blergh */\n\t\ttop: 0;\n\t}\n}"),
                "Expected indentation of 2 tabs",
                (3, 2),
            ),
            reject_line(
                ".foo {\r\n\t\t/* blergh */\r\n\ttop: 0;\r\n}",
                Some(".foo {\r\n\t/* blergh */\r\n\ttop: 0;\r\n}"),
                "Expected indentation of 1 tab",
                (2, 3),
            ),
            reject_line(
                "@media print {\r\n\t.foo {\r\n\t/* blergh */\r\n\t\ttop: 0;\r\n\t}\r\n}",
                Some("@media print {\r\n\t.foo {\r\n\t\t/* blergh */\r\n\t\ttop: 0;\r\n\t}\r\n}"),
                "Expected indentation of 2 tabs",
                (3, 2),
            ),
        ];
        let mut tester = Tester::new(NAME, json!(["tab"]), pass, fail);
        tester = tester.with_fix(true);
        tester.test();
    }

    // Upstream: lib/rules/indentation/declaration-without-a-run.test.ts (group 0), config ["tab"].
    // Upstream uses a custom syntax object here; Tester only accepts syntax names,
    // so the exact fixtures run under the default CSS parser.
    #[test]
    fn declaration_without_a_run_group_0() {
        let pass: &[&str] = &["b {\n\tcolor: red }\na {color: pink;top: 0 }"];
        let fail: Vec<FailCase> = Vec::new();
        let tester = Tester::new(NAME, json!(["tab"]), pass, fail);
        tester.test();
    }

    // Upstream: lib/rules/indentation/document-with-roots.test.ts (group 0), config [2].
    // Upstream uses a custom syntax object here; Tester only accepts syntax names,
    // so the exact fixtures run under the default CSS parser.
    #[test]
    fn document_with_roots_group_0() {
        let pass: &[&str] = &[
            ".foo {\n  color: hotpink;\n}",
            ".foo {\n  color: hotpink; }",
        ];
        let fail: Vec<FailCase> = Vec::new();
        let tester = Tester::new(NAME, json!([2]), pass, fail);
        tester.test();
    }

    // Upstream: lib/rules/indentation/functions.test.ts (group 0), config [2].
    #[test]
    fn functions_group_0() {
        let pass: &[&str] = &[
            "a {\n  b: url(c\nd) 1px;\n}",
            "a {\n  b: url(x(y),c,\n    d;\n}",
            "a {\n  b: fn({ /* c */\n    c: d\n  });\n}",
            "a {\n  b: fn({/* c\n  d */\n    c: d\n  });\n}",
            "a {\n  b: fn(\"{\"\n  c);\n}",
            ".foo {\n  color: rgb(0, 0, 0);\n}",
            ".foo {\n  color: rgb(\n    0,\n    0,\n    0\n  );\n  top: 0;\n}",
            "$some-list: (\n  0,\n  0,\n  0\n);",
            "$colors: (\n  primary: (\n    base: $route;\n    contrast: $white\n  )\n);",
            "background:\n  linear-gradient(\n    to bottom,\n    transparentize($gray-dark, 1) 0%,\n    transparentize($gray-dark, 0.1) 100%\n  );",
            ".foo {\r\n  color: rgb(0, 0, 0);\r\n}",
            ".foo {\r\n  color: rgb(\r\n    0,\r\n    0,\r\n    0\r\n  );\r\n  top: 0;\r\n}",
            "$some-list: (\r\n  0,\r\n  0,\r\n  0\r\n);",
            "$colors: (\r\n  primary: (\r\n    base: $route;\r\n    contrast: $white\r\n  )\r\n);",
            "background:\r\n  linear-gradient(\r\n    to bottom,\r\n    transparentize($gray-dark, 1) 0%,\r\n    transparentize($gray-dark, 0.1) 100%\r\n  );",
        ];
        let fail: Vec<FailCase> = vec![
            reject_line(
                "a {\n  b: 1url(c\nd) 1px;\n}",
                Some("a {\n  b: 1url(c\n  d) 1px;\n}"),
                "Expected indentation of 2 spaces",
                (3, 1),
            ),
            reject_line(
                ".foo {\n  color: rgb(\n    0,\n0,\n    0\n  );\n  top: 0;\n}",
                Some(".foo {\n  color: rgb(\n    0,\n    0,\n    0\n  );\n  top: 0;\n}"),
                "Expected indentation of 4 spaces",
                (4, 1),
            ),
            reject_line(
                ".foo {\n  color: rgb(\n    0,\n    0,\n    0\n    );\n  top: 0;\n}",
                Some(".foo {\n  color: rgb(\n    0,\n    0,\n    0\n  );\n  top: 0;\n}"),
                "Expected indentation of 2 spaces",
                (6, 5),
            ),
            reject_line(
                "$some-list: (\n  0,\n  0,\n 0\n);",
                Some("$some-list: (\n  0,\n  0,\n  0\n);"),
                "Expected indentation of 2 spaces",
                (4, 2),
            ),
            reject_line(
                "$some-list: (\n  0,\n  0,\n  0\n  );",
                Some("$some-list: (\n  0,\n  0,\n  0\n);"),
                "Expected indentation of 0 spaces",
                (5, 3),
            ),
            reject_line(
                ".foo {\r\n  color: rgb(\r\n    0,\r\n0,\r\n    0\r\n  );\r\n  top: 0;\r\n}",
                Some(
                    ".foo {\r\n  color: rgb(\r\n    0,\r\n    0,\r\n    0\r\n  );\r\n  top: 0;\r\n}",
                ),
                "Expected indentation of 4 spaces",
                (4, 1),
            ),
            reject_line(
                ".foo {\r\n  color: rgb(\r\n    0,\r\n    0,\r\n    0\r\n    );\r\n  top: 0;\r\n}",
                Some(
                    ".foo {\r\n  color: rgb(\r\n    0,\r\n    0,\r\n    0\r\n  );\r\n  top: 0;\r\n}",
                ),
                "Expected indentation of 2 spaces",
                (6, 5),
            ),
            reject_line(
                "$some-list: (\r\n  0,\r\n  0,\r\n 0\r\n);",
                Some("$some-list: (\r\n  0,\r\n  0,\r\n  0\r\n);"),
                "Expected indentation of 2 spaces",
                (4, 2),
            ),
            reject_line(
                "$some-list: (\r\n  0,\r\n  0,\r\n  0\r\n  );",
                Some("$some-list: (\r\n  0,\r\n  0,\r\n  0\r\n);"),
                "Expected indentation of 0 spaces",
                (5, 3),
            ),
            reject_line(
                "background:\nlinear-gradient(\n    to bottom,\n    transparentize($gray-dark, 1) 0%,\n    transparentize($gray-dark, 0.1) 100%\n  );",
                Some(
                    "background:\n  linear-gradient(\n    to bottom,\n    transparentize($gray-dark, 1) 0%,\n    transparentize($gray-dark, 0.1) 100%\n  );",
                ),
                "Expected indentation of 2 spaces",
                (2, 1),
            ),
        ];
        let mut tester = Tester::new(NAME, json!([2]), pass, fail);
        tester = tester.with_fix(true);
        tester.test();
    }

    // Upstream: lib/rules/indentation/functions.test.ts (group 1), config [2,{"ignore":["inside-parens"]}].
    #[test]
    fn functions_group_1() {
        let pass: &[&str] = &[
            ".foo {\n  color: rgb(\n    0,\n    0,\n    0\n  );\n}",
            ".foo {\n  color: rgb(\n      0,\n      0,\n      0\n    );\n}",
            ".foo {\n  color: rgb(\n0,\n0,\n0\n    );\n}",
            ".foo {\n  color: bar(\n    rgb(\n      0,\n      0,\n      0\n    )\n  );\n}",
            ".foo {\n  color: bar(\n      rgb(\n        0,\n        0,\n        0\n      )\n    );\n}",
            "$tooltip-default-settings: (\n    tooltip-gutter: 8px 10px,\n  tooltip-border: 1px solid,\n);",
        ];
        let fail: Vec<FailCase> = Vec::new();
        let tester = Tester::new(
            NAME,
            json!([2, { "ignore": ["inside-parens"] }]),
            pass,
            fail,
        );
        tester.test();
    }

    // Upstream: lib/rules/indentation/functions.test.ts (group 2), config ["tab",{"indentClosingBrace":false}].
    #[test]
    fn functions_group_2() {
        let pass: &[&str] = &["$some-list: (\n\tvar: value,\n\tvar: value,\n\tvar: value\n);"];
        let fail: Vec<FailCase> = vec![reject_line(
            "$some-list: (\n\tvar: value,\n\tvar: value,\n\t\tvar: value\n);",
            Some("$some-list: (\n\tvar: value,\n\tvar: value,\n\tvar: value\n);"),
            "Expected indentation of 1 tab",
            (4, 3),
        )];
        let mut tester = Tester::new(
            NAME,
            json!(["tab", { "indentClosingBrace": false }]),
            pass,
            fail,
        );
        tester = tester.with_fix(true);
        tester.test();
    }

    // Upstream: lib/rules/indentation/functions.test.ts (group 3), config [2,{"indentInsideParens":"twice"}].
    #[test]
    fn functions_group_3() {
        let pass: &[&str] = &[
            ".foo {\n  color: rgb(\n      0,\n      0,\n      0\n    );\n  top: 0;\n}",
            "$some-list: (\n    0,\n    0,\n    0\n  );",
            ".foo {\r\n  color: rgb(\r\n      0,\r\n      0,\r\n      0\r\n    );\r\n  top: 0;\r\n}",
            "$some-list: (\r\n    0,\r\n    0,\r\n    0\r\n  );",
        ];
        let fail: Vec<FailCase> = vec![
            reject_line(
                ".foo {\n  color: rgb(\n      0,\n    0,\n      0\n    );\n  top: 0;\n}",
                Some(".foo {\n  color: rgb(\n      0,\n      0,\n      0\n    );\n  top: 0;\n}"),
                "Expected indentation of 6 spaces",
                (4, 5),
            ),
            reject_line(
                ".foo {\n  color: rgb(\n      0,\n      0,\n      0\n     );\n  top: 0;\n}",
                Some(".foo {\n  color: rgb(\n      0,\n      0,\n      0\n    );\n  top: 0;\n}"),
                "Expected indentation of 4 spaces",
                (6, 6),
            ),
            reject_line(
                "$some-list: (\n    0,\n    0,\n   0\n  );",
                Some("$some-list: (\n    0,\n    0,\n    0\n  );"),
                "Expected indentation of 4 spaces",
                (4, 4),
            ),
            reject_line(
                "$some-list: (\n    0,\n    0,\n    0\n );",
                Some("$some-list: (\n    0,\n    0,\n    0\n  );"),
                "Expected indentation of 2 spaces",
                (5, 2),
            ),
            reject_line(
                "$some-list: (\r\n    0,\r\n    0,\r\n   0\r\n  );",
                Some("$some-list: (\r\n    0,\r\n    0,\r\n    0\r\n  );"),
                "Expected indentation of 4 spaces",
                (4, 4),
            ),
            reject_line(
                "$some-list: (\r\n    0,\r\n    0,\r\n    0\r\n );",
                Some("$some-list: (\r\n    0,\r\n    0,\r\n    0\r\n  );"),
                "Expected indentation of 2 spaces",
                (5, 2),
            ),
        ];
        let mut tester = Tester::new(
            NAME,
            json!([2, { "indentInsideParens": "twice" }]),
            pass,
            fail,
        );
        tester = tester.with_fix(true);
        tester.test();
    }

    // Upstream: lib/rules/indentation/functions.test.ts (group 4), config [2,{"indentInsideParens":"once-at-root-twice-in-block"}].
    #[test]
    fn functions_group_4() {
        let pass: &[&str] = &[
            ".foo {\n  color: rgb(\n      0,\n      0,\n      0\n    );\n  top: 0;\n}",
            "$some-list: (\n  0,\n  0,\n  0\n);",
            ".foo {\r\n  color: rgb(\r\n      0,\r\n      0,\r\n      0\r\n    );\r\n  top: 0;\r\n}",
            "$some-list: (\r\n  0,\r\n  0,\r\n  0\r\n);",
        ];
        let fail: Vec<FailCase> = vec![
            reject_line(
                ".foo {\n  color: rgb(\n      0,\n    0,\n      0\n    );\n  top: 0;\n}",
                Some(".foo {\n  color: rgb(\n      0,\n      0,\n      0\n    );\n  top: 0;\n}"),
                "Expected indentation of 6 spaces",
                (4, 5),
            ),
            reject_line(
                ".foo {\n  color: rgb(\n      0,\n      0,\n      0\n     );\n  top: 0;\n}",
                Some(".foo {\n  color: rgb(\n      0,\n      0,\n      0\n    );\n  top: 0;\n}"),
                "Expected indentation of 4 spaces",
                (6, 6),
            ),
            reject_line(
                "$some-list: (\n  0,\n  0,\n  0\n  );",
                Some("$some-list: (\n  0,\n  0,\n  0\n);"),
                "Expected indentation of 0 spaces",
                (5, 3),
            ),
            reject_line(
                ".foo {\r\n  color: rgb(\r\n      0,\r\n    0,\r\n      0\r\n    );\r\n  top: 0;\r\n}",
                Some(
                    ".foo {\r\n  color: rgb(\r\n      0,\r\n      0,\r\n      0\r\n    );\r\n  top: 0;\r\n}",
                ),
                "Expected indentation of 6 spaces",
                (4, 5),
            ),
            reject_line(
                ".foo {\r\n  color: rgb(\r\n      0,\r\n      0,\r\n      0\r\n     );\r\n  top: 0;\r\n}",
                Some(
                    ".foo {\r\n  color: rgb(\r\n      0,\r\n      0,\r\n      0\r\n    );\r\n  top: 0;\r\n}",
                ),
                "Expected indentation of 4 spaces",
                (6, 6),
            ),
            reject_line(
                "$some-list: (\r\n  0,\r\n  0,\r\n  0\r\n  );",
                Some("$some-list: (\r\n  0,\r\n  0,\r\n  0\r\n);"),
                "Expected indentation of 0 spaces",
                (5, 3),
            ),
        ];
        let mut tester = Tester::new(
            NAME,
            json!([2, { "indentInsideParens": "once-at-root-twice-in-block" }]),
            pass,
            fail,
        );
        tester = tester.with_fix(true);
        tester.test();
    }

    // Upstream: lib/rules/indentation/functions.test.ts (group 5), config [2,{"indentInsideParens":"once-at-root-twice-in-block","indentClosingBrace":true}].
    #[test]
    fn functions_group_5() {
        let pass: &[&str] = &[
            ".foo {\n  color: rgb(\n      0,\n      0,\n      0\n      );\n  top: 0;\n  }",
            "$some-list: (\n  0,\n  0,\n  0\n  );",
            "$some-list: (\r\n  0,\r\n  0\r\n  );",
        ];
        let fail: Vec<FailCase> = vec![
            reject_line(
                ".foo {\n  color: rgb(\n      0,\n    0,\n      0\n      );\n  top: 0;\n  }",
                Some(
                    ".foo {\n  color: rgb(\n      0,\n      0,\n      0\n      );\n  top: 0;\n  }",
                ),
                "Expected indentation of 6 spaces",
                (4, 5),
            ),
            reject_line(
                ".foo {\n  color: rgb(\n      0,\n      0,\n      0\n     );\n  top: 0;\n  }",
                Some(
                    ".foo {\n  color: rgb(\n      0,\n      0,\n      0\n      );\n  top: 0;\n  }",
                ),
                "Expected indentation of 6 spaces",
                (6, 6),
            ),
            reject_line(
                "$some-list: (\n  0,\n  0,\n 0\n  );",
                Some("$some-list: (\n  0,\n  0,\n  0\n  );"),
                "Expected indentation of 2 spaces",
                (4, 2),
            ),
            reject_line(
                "$some-list: (\n  0,\n  0,\n  0\n);",
                Some("$some-list: (\n  0,\n  0,\n  0\n  );"),
                "Expected indentation of 2 spaces",
                (5, 1),
            ),
            reject_line(
                ".foo {\r\n  color: rgb(\r\n      0,\r\n    0,\r\n      0\r\n      );\r\n  top: 0;\r\n  }",
                Some(
                    ".foo {\r\n  color: rgb(\r\n      0,\r\n      0,\r\n      0\r\n      );\r\n  top: 0;\r\n  }",
                ),
                "Expected indentation of 6 spaces",
                (4, 5),
            ),
            reject_line(
                ".foo {\r\n  color: rgb(\r\n      0,\r\n      0,\r\n      0\r\n     );\r\n  top: 0;\r\n  }",
                Some(
                    ".foo {\r\n  color: rgb(\r\n      0,\r\n      0,\r\n      0\r\n      );\r\n  top: 0;\r\n  }",
                ),
                "Expected indentation of 6 spaces",
                (6, 6),
            ),
            reject_line(
                "$some-list: (\r\n  0,\r\n  0,\r\n 0\r\n  );",
                Some("$some-list: (\r\n  0,\r\n  0,\r\n  0\r\n  );"),
                "Expected indentation of 2 spaces",
                (4, 2),
            ),
            reject_line(
                "$some-list: (\r\n  0,\r\n  0,\r\n  0\r\n);",
                Some("$some-list: (\r\n  0,\r\n  0,\r\n  0\r\n  );"),
                "Expected indentation of 2 spaces",
                (5, 1),
            ),
        ];
        let mut tester = Tester::new(
            NAME,
            json!([2, { "indentInsideParens": "once-at-root-twice-in-block", "indentClosingBrace": true }]),
            pass,
            fail,
        );
        tester = tester.with_fix(true);
        tester.test();
    }

    // Upstream: lib/rules/indentation/functions.test.ts (group 6), config [2].
    #[test]
    fn functions_group_6() {
        let pass: &[&str] = &[];
        let fail: Vec<FailCase> = vec![reject_line(
            "a {\n  b: map(\n    c: #{\n    d}\n  );\n}",
            Some("a {\n  b: map(\n    c: #{\n      d}\n  );\n}"),
            "Expected indentation of 6 spaces",
            (4, 5),
        )];
        let mut tester = Tester::new(NAME, json!([2]), pass, fail);
        tester = tester.with_fix(true);
        tester.test();
    }

    // Upstream: lib/rules/indentation/html.test.ts (group 0), config ["tab"].
    #[test]
    fn html_group_0() {
        let pass: &[&str] = &[
            "\n<style>\n\ta {\n\t\tdisplay:block;\n\t}\n</style>",
            "\n<style>\na {\n\tdisplay:block;\n}\n</style>",
            "\n<style>a {\n\tdisplay:block;\n}\n</style>",
            "<a style=\"display:block; color:red;\"></a>",
            "<a style=\"@import url(\n\t'x')\"></a>",
            "<div style=\"\n\t; color: red\"></div>",
        ];
        let fail: Vec<FailCase> = vec![
            reject_line(
                "<div style=\"\n\t; color: red;\n\t\t; top: 0\"></div>",
                Some("<div style=\"\n\t; color: red;\n\t; top: 0\"></div>"),
                "Expected indentation of 1 tab",
                (3, 5),
            ),
            reject_line(
                "<a style=\"color:\npink\"></a>",
                Some("<a style=\"color:\n\tpink\"></a>"),
                "Expected indentation of 1 tab",
                (2, 1),
            ),
            reject_line(
                "<a style=\"@import url(\n'x')\"></a>",
                Some("<a style=\"@import url(\n\t'x')\"></a>"),
                "Expected indentation of 1 tab",
                (2, 1),
            ),
            reject_line(
                "<style>a {\n\t\tb: c; }</style>",
                Some("<style>a {\n\tb: c; }</style>"),
                "Expected indentation of 1 tab",
                (2, 3),
            ),
            reject_line(
                "\t<style>a {\n\tb: c; }\n\t</style>",
                Some("\t<style>a {\n\t\tb: c; }\n\t</style>"),
                "Expected indentation of 2 tabs",
                (2, 2),
            ),
            reject_line(
                "\n<style>\na {\n\t@extend .b\n\t\t/* c */\n}\n</style>",
                Some("\n<style>\na {\n\t@extend .b\n\t/* c */\n}\n</style>"),
                "Expected indentation of 1 tab",
                (5, 3),
            ),
            reject_line(
                "\n<style>\n\ta {\n\tdisplay:block;\n\t}\n</style>",
                Some("\n<style>\n\ta {\n\t\tdisplay:block;\n\t}\n</style>"),
                "Expected indentation of 2 tabs",
                (4, 2),
            ),
            reject_starts(
                "\n<style>\n  a {\n      display:block;\n    }\n</style>",
                Some("\n<style>\n\ta {\n\t\tdisplay:block;\n\t}\n</style>"),
                vec![
                    ("Expected indentation of 1 tab", (3, 3)),
                    ("Expected indentation of 1 tab", (5, 5)),
                    ("Expected indentation of 2 tabs", (4, 7)),
                ],
            ),
            reject_line(
                "\n<style>\na {\ndisplay:block;\n}\n</style>",
                Some("\n<style>\na {\n\tdisplay:block;\n}\n</style>"),
                "Expected indentation of 1 tab",
                (4, 1),
            ),
            reject_starts(
                "\n<style>\n  a {\n  display:block;\n  }\n</style>",
                Some("\n<style>\n\ta {\n\t\tdisplay:block;\n\t}\n</style>"),
                vec![
                    ("Expected indentation of 1 tab", (3, 3)),
                    ("Expected indentation of 1 tab", (5, 3)),
                    ("Expected indentation of 2 tabs", (4, 3)),
                ],
            ),
            reject_starts(
                "\n\t<style>\n    a {\n        display:block;\n    }\n    b {\n      display:block;\n    }\n\t</style>",
                Some(
                    "\n\t<style>\n\ta {\n\t\tdisplay:block;\n\t}\n\tb {\n\t\tdisplay:block;\n\t}\n\t</style>",
                ),
                vec![
                    ("Expected indentation of 1 tab", (3, 5)),
                    ("Expected indentation of 1 tab", (5, 5)),
                    ("Expected indentation of 2 tabs", (4, 9)),
                    ("Expected indentation of 1 tab", (6, 5)),
                    ("Expected indentation of 1 tab", (8, 5)),
                    ("Expected indentation of 2 tabs", (7, 7)),
                ],
            ),
        ];
        let mut tester = Tester::new(NAME, json!(["tab"]), pass, fail);
        tester = tester.with_custom_syntax("postcss-html");
        tester = tester.with_fix(true);
        tester.test();
    }

    // Upstream: lib/rules/indentation/html.test.ts (group 1), config [2].
    #[test]
    fn html_group_1() {
        let pass: &[&str] = &[
            "<style>a {\n      b: c;\n    }</style>",
            "\n<style>\n  a {\n    display:block;\n  }\n</style>",
            "\n<style>\na {\n  display:block;\n}\n</style>",
            "\n<style>a {\n  display:block;\n}\n</style>",
            "<div style=\"\n  ; color: red\"></div>",
        ];
        let fail: Vec<FailCase> = vec![
            reject_line(
                "<style>\n    a {\n        b: c;\n    }\n</style>",
                Some("<style>\n    a {\n      b: c;\n    }\n</style>"),
                "Expected indentation of 6 spaces",
                (3, 9),
            ),
            reject_line(
                "\n<style>a {\n display:block;\n}\n</style>",
                Some("\n<style>a {\n  display:block;\n}\n</style>"),
                "Expected indentation of 2 spaces",
                (3, 2),
            ),
        ];
        let mut tester = Tester::new(NAME, json!([2]), pass, fail);
        tester = tester.with_custom_syntax("postcss-html");
        tester = tester.with_fix(true);
        tester.test();
    }

    // Upstream: lib/rules/indentation/html.test.ts (group 2), config ["tab",{"baseIndentLevel":0}].
    #[test]
    fn html_group_2() {
        let pass: &[&str] = &[
            "\n<style>\na {\n\tdisplay:block;\n}\n</style>",
            "\n\t<style>\n\ta {\n\t\tdisplay:block;\n\t}\n\t</style>",
        ];
        let fail: Vec<FailCase> = vec![
            reject_starts(
                "\n<style>\n\ta {\n\t\tdisplay:block;\n\t}\n</style>",
                Some("\n<style>\na {\n\tdisplay:block;\n}\n</style>"),
                vec![
                    ("Expected indentation of 0 tabs", (3, 2)),
                    ("Expected indentation of 0 tabs", (5, 2)),
                    ("Expected indentation of 1 tab", (4, 3)),
                ],
            ),
            reject_starts(
                "\n\t<style>\n\t\ta {\n\t\t\tdisplay:block;\n\t\t}\n\t</style>",
                Some("\n\t<style>\n\ta {\n\t\tdisplay:block;\n\t}\n\t</style>"),
                vec![
                    ("Expected indentation of 1 tab", (3, 3)),
                    ("Expected indentation of 1 tab", (5, 3)),
                    ("Expected indentation of 2 tabs", (4, 4)),
                ],
            ),
        ];
        let mut tester = Tester::new(NAME, json!(["tab", { "baseIndentLevel": 0 }]), pass, fail);
        tester = tester.with_custom_syntax("postcss-html");
        tester = tester.with_fix(true);
        tester.test();
    }

    // Upstream: lib/rules/indentation/html.test.ts (group 3), config [2,{"baseIndentLevel":1}].
    #[test]
    fn html_group_3() {
        let pass: &[&str] = &[
            "<html>\n  <head>\n    <style>\n      a {\n        display: block;\n      }\n    </style>\n  </head>\n</html>",
            "<div>\n  <style>\n    a {\n      color: pink;\n    }\n  </style>\n</div>",
        ];
        let fail: Vec<FailCase> = vec![
            reject_starts(
                "<html>\n  <head>\n    <style>\n    a {\n\tdisplay: block;\n      }\n    </style>\n  </head>\n</html>",
                Some(
                    "<html>\n  <head>\n    <style>\n      a {\n        display: block;\n      }\n    </style>\n  </head>\n</html>",
                ),
                vec![
                    ("Expected indentation of 6 spaces", (4, 5)),
                    ("Expected indentation of 8 spaces", (5, 2)),
                ],
            ),
            reject_starts(
                "<div>\n  <style>\na {\n  color: pink;\n\t}\n  </style>\n</div>",
                Some("<div>\n  <style>\n    a {\n      color: pink;\n    }\n  </style>\n</div>"),
                vec![
                    ("Expected indentation of 4 spaces", (3, 1)),
                    ("Expected indentation of 4 spaces", (5, 2)),
                    ("Expected indentation of 6 spaces", (4, 3)),
                ],
            ),
        ];
        let mut tester = Tester::new(NAME, json!([2, { "baseIndentLevel": 1 }]), pass, fail);
        tester = tester.with_custom_syntax("postcss-html");
        tester = tester.with_fix(true);
        tester.test();
    }

    // Upstream: lib/rules/indentation/html.test.ts (group 4), config ["tab",{"baseIndentLevel":1}].
    #[test]
    fn html_group_4() {
        let pass: &[&str] = &[
            "<html>\n\t<head>\n\t\t<style>\n\t\t\ta {\n\t\t\t\tdisplay: block;\n\t\t\t}\n\t\t</style>\n\t</head>\n</html>",
            "<div>\n\t<style>\n\t\ta {\n\t\t\tcolor: pink;\n\t\t}\n\t</style>\n</div>",
        ];
        let fail: Vec<FailCase> = vec![reject_starts(
            "<html>\n\t<head>\n\t\t<style>\n\t\ta {\n\t\tdisplay: block;\n\t     }\n\t\t</style>\n\t</head>\n</html>",
            Some(
                "<html>\n\t<head>\n\t\t<style>\n\t\t\ta {\n\t\t\t\tdisplay: block;\n\t\t\t}\n\t\t</style>\n\t</head>\n</html>",
            ),
            vec![
                ("Expected indentation of 3 tabs", (4, 3)),
                ("Expected indentation of 3 tabs", (6, 7)),
                ("Expected indentation of 4 tabs", (5, 3)),
            ],
        )];
        let mut tester = Tester::new(NAME, json!(["tab", { "baseIndentLevel": 1 }]), pass, fail);
        tester = tester.with_custom_syntax("postcss-html");
        tester = tester.with_fix(true);
        tester.test();
    }

    // Upstream: lib/rules/indentation/html.test.ts (group 5), config ["tab",{"baseIndentLevel":3}].
    #[test]
    fn html_group_5() {
        let pass: &[&str] = &[
            "<html>\n\t<head>\n\t\t<style>\n\t\t\t\t\ta {\n\t\t\t\t\t\tdisplay: block;\n\t\t\t\t\t}\n\t\t</style>\n\t</head>\n</html>",
            "<style>\n\t\t\ta {\n\t\t\t\tcolor: pink;\n\t\t\t}\n</style>",
        ];
        let fail: Vec<FailCase> = vec![reject_starts(
            "<style>\na {\ncolor: pink;\n}\n</style>",
            Some("<style>\n\t\t\ta {\n\t\t\t\tcolor: pink;\n\t\t\t}\n</style>"),
            vec![
                ("Expected indentation of 3 tabs", (2, 1)),
                ("Expected indentation of 3 tabs", (4, 1)),
                ("Expected indentation of 4 tabs", (3, 1)),
            ],
        )];
        let mut tester = Tester::new(NAME, json!(["tab", { "baseIndentLevel": 3 }]), pass, fail);
        tester = tester.with_custom_syntax("postcss-html");
        tester = tester.with_fix(true);
        tester.test();
    }

    // Upstream: lib/rules/indentation/html.test.ts (group 6), config ["tab",{"indentClosingBrace":true}].
    #[test]
    fn html_group_6() {
        let pass: &[&str] = &["<style>a {\n\tb: c;\n\t}</style>"];
        let fail: Vec<FailCase> = vec![reject_starts(
            "<style>a {\nb: c;\n}</style>",
            Some("<style>a {\n\tb: c;\n\t}</style>"),
            vec![
                ("Expected indentation of 1 tab", (3, 1)),
                ("Expected indentation of 1 tab", (2, 1)),
            ],
        )];
        let mut tester = Tester::new(
            NAME,
            json!(["tab", { "indentClosingBrace": true }]),
            pass,
            fail,
        );
        tester = tester.with_custom_syntax("postcss-html");
        tester = tester.with_fix(true);
        tester.test();
    }

    // Upstream: lib/rules/indentation/html.test.ts (group 7), config ["tab"].
    #[test]
    fn html_group_7() {
        let pass: &[&str] = &[
            "<a style=\"@import 'x'\n\t/* c */\"></a>",
            "<a style=\"@import 'x';\n\t/* c */\"></a>",
        ];
        let fail: Vec<FailCase> = vec![
            reject_line(
                "<style>\n\ta {\n\t\tcolor: pink\n\t\t\t\t;\n\t}\n</style>",
                Some("<style>\n\ta {\n\t\tcolor: pink\n\t\t;\n\t}\n</style>"),
                "Expected indentation of 2 tabs",
                (4, 5),
            ),
            reject_line(
                "<a style=\"color: pink\n\t\t;\"></a>",
                Some("<a style=\"color: pink\n;\"></a>"),
                "Expected indentation of 0 tabs",
                (2, 3),
            ),
            reject_line(
                "<style>\n\t@import 'x'\n\t\t/* c */\n</style>",
                Some("<style>\n\t@import 'x'\n\t/* c */\n</style>"),
                "Expected indentation of 1 tab",
                (3, 3),
            ),
            reject_line(
                "<style>\n\t@import 'x'\n/* c */\n</style>",
                Some("<style>\n@import 'x'\n/* c */\n</style>"),
                "Expected indentation of 0 tabs",
                (2, 2),
            ),
            reject_line(
                "<style>\n\t@import 'x';\n/* c */\n</style>",
                Some("<style>\n\t@import 'x';\n\t/* c */\n</style>"),
                "Expected indentation of 1 tab",
                (3, 1),
            ),
            reject_starts(
                "<a style=\"font-#{\n$s}: 1px\n2px\"></a>",
                Some("<a style=\"font-#{\n\t$s}: 1px\n\t2px\"></a>"),
                vec![
                    ("Expected indentation of 1 tab", (2, 1)),
                    ("Expected indentation of 1 tab", (3, 1)),
                ],
            ),
            reject_line(
                "<a style=\"font-#{\n$s}: 1px\"></a>",
                Some("<a style=\"font-#{\n\t$s}: 1px\"></a>"),
                "Expected indentation of 1 tab",
                (2, 1),
            ),
        ];
        let mut tester = Tester::new(NAME, json!(["tab"]), pass, fail);
        tester = tester.with_custom_syntax("postcss-html");
        tester = tester.with_fix(true);
        tester.test();
    }

    // Upstream: lib/rules/indentation/html.test.ts (group 8), config [4].
    #[test]
    fn html_group_8() {
        let pass: &[&str] = &[];
        let fail: Vec<FailCase> = vec![reject_starts(
            "<html>\n  <body>\n    <style>\n      a {\n        b: c;\n      }\n    </style>\n  </body>\n</html>",
            Some(
                "<html>\n  <body>\n    <style>\n        a {\n            b: c;\n        }\n    </style>\n  </body>\n</html>",
            ),
            vec![
                ("Expected indentation of 8 spaces", (4, 7)),
                ("Expected indentation of 8 spaces", (6, 7)),
                ("Expected indentation of 12 spaces", (5, 9)),
            ],
        )];
        let mut tester = Tester::new(NAME, json!([4]), pass, fail);
        tester = tester.with_custom_syntax("postcss-html");
        tester = tester.with_fix(true);
        tester.test();
    }

    // Upstream: lib/rules/indentation/html.test.ts (group 9), config ["tab"].
    #[test]
    fn html_group_9() {
        let pass: &[&str] = &[];
        let fail: Vec<FailCase> = vec![reject_line(
            "<style>\n\t@foo;\n/* c */\n</style>",
            Some("<style>\n\t@foo;\n\t/* c */\n</style>"),
            "Expected indentation of 1 tab",
            (3, 1),
        )];
        let mut tester = Tester::new(NAME, json!(["tab"]), pass, fail);
        tester = tester.with_custom_syntax("postcss-html");
        tester = tester.with_fix(true);
        tester.test();
    }

    // Upstream: lib/rules/indentation/html.test.ts (group 10), config [4,{"baseIndentLevel":1}].
    #[test]
    fn html_group_10() {
        let pass: &[&str] = &[
            "<html>\n    <body>\n        <style>\n            a {\n                b: c;\n            }\n        </style>\n    </body>\n</html>",
        ];
        let fail: Vec<FailCase> = vec![reject_starts(
            "<html>\n    <body>\n        <style>\n        a {\n            b: c;\n        }\n        </style>\n    </body>\n</html>",
            Some(
                "<html>\n    <body>\n        <style>\n            a {\n                b: c;\n            }\n        </style>\n    </body>\n</html>",
            ),
            vec![
                ("Expected indentation of 12 spaces", (4, 9)),
                ("Expected indentation of 12 spaces", (6, 9)),
                ("Expected indentation of 16 spaces", (5, 13)),
            ],
        )];
        let mut tester = Tester::new(NAME, json!([4, { "baseIndentLevel": 1 }]), pass, fail);
        tester = tester.with_custom_syntax("postcss-html");
        tester = tester.with_fix(true);
        tester.test();
    }

    // Upstream: lib/rules/indentation/html.test.ts (group 11), config [4,{"baseIndentLevel":0}].
    #[test]
    fn html_group_11() {
        let pass: &[&str] = &[
            "<html>\n    <body>\n        <style>\n        a {\n            b: c;\n        }\n        </style>\n    </body>\n</html>",
        ];
        let fail: Vec<FailCase> = vec![reject_starts(
            "<html>\n    <body>\n        <style>\n            a {\n                b: c;\n            }\n        </style>\n    </body>\n</html>",
            Some(
                "<html>\n    <body>\n        <style>\n        a {\n            b: c;\n        }\n        </style>\n    </body>\n</html>",
            ),
            vec![
                ("Expected indentation of 8 spaces", (4, 13)),
                ("Expected indentation of 8 spaces", (6, 13)),
                ("Expected indentation of 12 spaces", (5, 17)),
            ],
        )];
        let mut tester = Tester::new(NAME, json!([4, { "baseIndentLevel": 0 }]), pass, fail);
        tester = tester.with_custom_syntax("postcss-html");
        tester = tester.with_fix(true);
        tester.test();
    }

    // Upstream: lib/rules/indentation/html.test.ts (group 12), config ["tab"].
    #[test]
    fn html_group_12() {
        let pass: &[&str] = &[];
        let fail: Vec<FailCase> = vec![reject_line(
            "<style>\n\t@foo;\n/* c */\n</style>",
            Some("<style>\n\t@foo;\n\t/* c */\n</style>"),
            "Expected indentation of 1 tab",
            (3, 1),
        )];
        let mut tester = Tester::new(NAME, json!(["tab"]), pass, fail);
        tester = tester.with_custom_syntax("postcss-html");
        tester = tester.with_fix(true);
        tester.test();
    }

    // Upstream: lib/rules/indentation/inline-comments.test.ts (group 0), config [2].
    #[test]
    fn inline_comments_group_0() {
        let pass: &[&str] = &["a {\n  b: translate(\n    1px\n    /* c */);\n}"];
        let fail: Vec<FailCase> = vec![
            reject_line(
                "a {\n  background: url(http://x/y.png)\n  no-repeat;\n}",
                Some("a {\n  background: url(http://x/y.png)\n    no-repeat;\n}"),
                "Expected indentation of 4 spaces",
                (3, 3),
            ),
            reject_line(
                "a:not( //x\n  b) { c: d; }",
                Some("a:not( //x\nb) { c: d; }"),
                "Expected indentation of 0 spaces",
                (2, 3),
            ),
            reject_line(
                "a {\n  b: 1px//c\n  2px;\n}",
                Some("a {\n  b: 1px//c\n    2px;\n}"),
                "Expected indentation of 4 spaces",
                (3, 3),
            ),
        ];
        let mut tester = Tester::new(NAME, json!([2]), pass, fail);
        tester = tester.with_fix(true);
        tester.test();
    }

    // Upstream: lib/rules/indentation/line-breaks.test.ts (group 0), config "tab".
    #[test]
    fn line_breaks_group_0() {
        let pass: &[&str] = &[
            "a {\r\n\tcolor: pink;\r\n}",
            "a {\u{c}color: pink;\u{c}}",
            "a {\n\tmargin: 0\n\u{c}\n\t\t1px;\n}",
            "a {\n\tb: (\u{c}\n\t\t1px\n\t);\n}",
            "a {\r\n\tb: (\r\r\r\n\t\t1px\r\n\t);\r\n}",
            "a {\n\tb: fn({\u{c}\n\t\tc: d\n\t});\n}",
        ];
        let fail: Vec<FailCase> = vec![
            reject_line(
                "a {\r\ncolor: pink;\r\n}",
                Some("a {\r\n\tcolor: pink;\r\n}"),
                "Expected indentation of 1 tab",
                (2, 1),
            ),
            reject_line(
                "a {\n\r\t\tcolor: pink;\n}",
                Some("a {\n\tcolor: pink;\n}"),
                "Expected indentation of 1 tab",
                (2, 4),
            ),
            reject_line(
                "a {\n\u{c}\tcolor: pink;\n}",
                Some("a {\n\tcolor: pink;\n}"),
                "Expected indentation of 1 tab",
                (2, 3),
            ),
            reject_line(
                "a {\n\tcolor: pink;\n\r\t}",
                Some("a {\n\tcolor: pink;\n}"),
                "Expected indentation of 0 tabs",
                (3, 3),
            ),
            reject_line(
                "a {\n\r\t*color: pink;\n}",
                Some("a {\n\t*color: pink;\n}"),
                "Expected indentation of 1 tab",
                (2, 3),
            ),
            reject_line(
                "a {\n\tmargin: 0\n\r\t1px;\n}",
                Some("a {\n\tmargin: 0\n\t\t1px;\n}"),
                "Expected indentation of 2 tabs",
                (3, 3),
            ),
            reject_line(
                "a {\n\tmargin: 0\n\u{c}\t\t1px;\n}",
                Some("a {\n\tmargin: 0\n\t\t1px;\n}"),
                "Expected indentation of 2 tabs",
                (3, 4),
            ),
            reject_line(
                "a {\n\tmargin: 0\n\t\u{b}1px;\n}",
                Some("a {\n\tmargin: 0\n\t\t\u{b}1px;\n}"),
                "Expected indentation of 2 tabs",
                (3, 2),
            ),
            reject_line(
                "a,\n\r\tb {}",
                Some("a,\nb {}"),
                "Expected indentation of 0 tabs",
                (2, 3),
            ),
            reject_line(
                "@media\n\r\t\tscreen {}",
                Some("@media\n\tscreen {}"),
                "Expected indentation of 1 tab",
                (2, 4),
            ),
            reject_line(
                "a {\n\tb: fn(\n\t\tc\n\r\t\t);\n}",
                Some("a {\n\tb: fn(\n\t\tc\n\t);\n}"),
                "Expected indentation of 1 tab",
                (4, 4),
            ),
            reject_line(
                "a {\n\tb: fn(\n\t\tc\n\u{c}\t\t);\n}",
                Some("a {\n\tb: fn(\n\t\tc\n\t);\n}"),
                "Expected indentation of 1 tab",
                (4, 4),
            ),
            reject_line(
                "a {\n\tmargin: 0\n\t\u{a0}1px;\n}",
                Some("a {\n\tmargin: 0\n\t\t\u{a0}1px;\n}"),
                "Expected indentation of 2 tabs",
                (3, 2),
            ),
            reject_line(
                "a {\n\t@media print,\n\u{b} {}\n}",
                Some("a {\n\t@media print,\n\t\t\u{b} {}\n}"),
                "Expected indentation of 2 tabs",
                (3, 1),
            ),
            reject_line(
                "a {\n\t@media print,\n\u{a0} {}\n}",
                Some("a {\n\t@media print,\n\t\t\u{a0} {}\n}"),
                "Expected indentation of 2 tabs",
                (3, 1),
            ),
            reject_line(
                "a {\n\t@include print,\n\u{b}\n}",
                Some("a {\n\t@include print,\n\t\t\u{b}\n}"),
                "Expected indentation of 2 tabs",
                (3, 1),
            ),
            reject_line(
                "a {\n\tb: fn({\n\t\tc: d\n\r\t\t});\n}",
                Some("a {\n\tb: fn({\n\t\tc: d\n\t});\n}"),
                "Expected indentation of 1 tab",
                (4, 4),
            ),
            reject_line(
                "a {\r\n \r\n\t\tcolor: pink;\r\n}",
                Some("a {\r\n \r\n\tcolor: pink;\r\n}"),
                "Expected indentation of 1 tab",
                (3, 3),
            ),
        ];
        let mut tester = Tester::new(NAME, json!("tab"), pass, fail);
        tester = tester.with_fix(true);
        tester.test();
    }

    // Upstream: lib/rules/indentation/line-breaks.test.ts (group 1), config 2.
    #[test]
    fn line_breaks_group_1() {
        let pass: &[&str] = &[];
        let fail: Vec<FailCase> = vec![
            reject_line(
                "\r\ta{}",
                Some("a{}"),
                "Expected indentation of 0 spaces",
                (1, 3),
            ),
            reject_line(
                "\u{c}\ta{}",
                Some("a{}"),
                "Expected indentation of 0 spaces",
                (1, 3),
            ),
            reject_line(
                "\ra{}",
                Some("a{}"),
                "Expected indentation of 0 spaces",
                (1, 2),
            ),
            reject_line(
                "a{}\n\r\tb{}",
                Some("a{}\nb{}"),
                "Expected indentation of 0 spaces",
                (2, 3),
            ),
        ];
        let mut tester = Tester::new(NAME, json!(2), pass, fail);
        tester = tester.with_fix(true);
        tester.test();
    }

    // Upstream: lib/rules/indentation/line-breaks.test.ts (group 2), config "tab".
    #[test]
    fn line_breaks_group_2() {
        let pass: &[&str] =
            &["<div>\n\t<style>\n\ta {\n\t\tb: c; /* x\u{2028}y */\n\t}\n\t</style>\n</div>"];
        let fail: Vec<FailCase> = Vec::new();
        let mut tester = Tester::new(NAME, json!("tab"), pass, fail);
        tester = tester.with_custom_syntax("postcss-html");
        tester.test();
    }

    // Upstream: lib/rules/indentation/multiline-pseudo.test.ts (group 0), config [2].
    #[test]
    fn multiline_pseudo_group_0() {
        let pass: &[&str] = &[
            "a:has(\n  .foo\n) {}",
            ".foo:is(a):has(\n  .foo\n) {}",
            "a:where(\n  :not(\n    .bar:has(\n      .foo, .baz,\n      .bar\n    ),\n    .baz:has(.foo)\n  )\n) {}",
            ".foo,\n:where(\n  .bar,\n  .baz\n) {\n  margin-top: 0;\n}",
            ":where(\n  .bar,\n  .baz\n),\n.foo {\n  margin-top: 0;\n}",
            ".foo,\n.baz,\n:where(\n  .bar\n) {\n  margin-top: 0;\n}",
            ".foo,\n:not(:where(\n  .bar\n)) {\n  margin-top: 0;\n}",
            ".foo,\n:where(\n  .bar\n),\n.baz {\n  margin-top: 0;\n}",
        ];
        let fail: Vec<FailCase> = vec![
            reject_starts(
                ".foo:where(\n\t\t:not(\n\t\t\t\t  .bar,\n\t\t\t\t.baz\n\t\t)\n) {\n\t\tcolor: red\n}",
                Some(".foo:where(\n  :not(\n    .bar,\n    .baz\n  )\n) {\n  color: red\n}"),
                vec![
                    ("Expected indentation of 2 spaces", (2, 3)),
                    ("Expected indentation of 4 spaces", (3, 7)),
                    ("Expected indentation of 4 spaces", (4, 5)),
                    ("Expected indentation of 2 spaces", (5, 3)),
                    ("Expected indentation of 2 spaces", (7, 3)),
                ],
            ),
            reject_starts(
                ".foo,\n:where(\n.bar,\n    .baz\n) {\n  margin-top: 0;\n}",
                Some(".foo,\n:where(\n  .bar,\n  .baz\n) {\n  margin-top: 0;\n}"),
                vec![
                    ("Expected indentation of 2 spaces", (3, 1)),
                    ("Expected indentation of 2 spaces", (4, 5)),
                ],
            ),
            reject_line(
                ".parent {\n  a:has(.foo,\n.bar) {\n    color: red;\n  }\n}",
                Some(".parent {\n  a:has(.foo,\n  .bar) {\n    color: red;\n  }\n}"),
                "Expected indentation of 2 spaces",
                (3, 1),
            ),
        ];
        let mut tester = Tester::new(NAME, json!([2]), pass, fail);
        tester = tester.with_fix(true);
        tester.test();
    }

    // Upstream: lib/rules/indentation/multiline-pseudo.test.ts (group 1), config ["tab"].
    #[test]
    fn multiline_pseudo_group_1() {
        let pass: &[&str] = &[
            "a:has(\n\t.foo\n) {}",
            "a:where(\n\t:not(\n\t\t.bar:has(\n\t\t\t.foo, .baz,\n\t\t\t.bar\n\t\t),\n\t\t.baz:has(.foo)\n\t)\n) {}",
            ".foo,\n:where(\n\t.bar,\n\t.baz\n) {\n\tmargin-top: 0;\n}",
            "a:not(.foo\n) {}",
        ];
        let fail: Vec<FailCase> = vec![
            reject_line(
                "a:not(.foo\n\t) {}",
                Some("a:not(.foo\n) {}"),
                "Expected indentation of 0 tabs",
                (2, 2),
            ),
            reject_starts(
                ".foo:where(\n\t\t:not(\n\t\t\t\t  .bar,\n\t\t\t\t.baz\n\t\t)\n) {\n\t\tcolor: red\n}",
                Some(".foo:where(\n\t:not(\n\t\t.bar,\n\t\t.baz\n\t)\n) {\n\tcolor: red\n}"),
                vec![
                    ("Expected indentation of 1 tab", (2, 3)),
                    ("Expected indentation of 2 tabs", (3, 7)),
                    ("Expected indentation of 2 tabs", (4, 5)),
                    ("Expected indentation of 1 tab", (5, 3)),
                    ("Expected indentation of 1 tab", (7, 3)),
                ],
            ),
        ];
        let mut tester = Tester::new(NAME, json!(["tab"]), pass, fail);
        tester = tester.with_fix(true);
        tester.test();
    }

    // Upstream: lib/rules/indentation/multiline-pseudo.test.ts (group 2), config ["tab",{"indentInsideParens":"twice"}].
    #[test]
    fn multiline_pseudo_group_2() {
        let pass: &[&str] = &[
            "a:has(\n\t\t.foo\n\t) {}",
            "a:where(\n\t\t:not(\n\t\t\t.bar:has(\n\t\t\t\t.foo, .baz,\n\t\t\t\t.bar\n\t\t\t),\n\t\t\t.baz:has(.foo)\n\t\t)\n\t) {}",
        ];
        let fail: Vec<FailCase> = vec![reject_starts(
            ".foo:where(\n\t\t:not(\n\t\t\t\t  .bar,\n\t\t\t\t.baz\n\t\t)\n) {\n\t\tcolor: red\n}",
            Some(".foo:where(\n\t\t:not(\n\t\t\t.bar,\n\t\t\t.baz\n\t\t)\n\t) {\n\tcolor: red\n}"),
            vec![
                ("Expected indentation of 3 tabs", (3, 7)),
                ("Expected indentation of 3 tabs", (4, 5)),
                ("Expected indentation of 1 tab", (6, 1)),
                ("Expected indentation of 1 tab", (7, 3)),
            ],
        )];
        let mut tester = Tester::new(
            NAME,
            json!(["tab", { "indentInsideParens": "twice" }]),
            pass,
            fail,
        );
        tester = tester.with_fix(true);
        tester.test();
    }

    // Upstream: lib/rules/indentation/rules.test.ts (group 0), config [2].
    #[test]
    fn rules_group_0() {
        let pass: &[&str] = &[
            "/* anything\n    goes\n\t\t\twithin a comment */",
            "a { top: 0; } b { top: 1px; }",
            "a {\n  top: 0;\n}\nb { top: 1px; bottom: 4px; }",
            "a {\n  top: 0;\n} b { top: 1px; }",
            "a {\n  color: pink;\n}",
            "a { color: pink;\n}",
            "a {\n  color: pink;\n} b { top: 0; }",
            "a { color: pink;\n  top: 0; background: orange;\n}",
            "a {\n  color: pink;\n}\n\n\nb {\n  color: orange\n}",
            "a {\n  color: pink;}",
            "a {\n  background-position: top left,\n    top right,\n    bottom left;\n  color: pink;\n}",
            "a {\n  background-position: top left,\n    top right,\n    bottom left\n  ;\n}",
            "a {\n  background-position: top left,\n    top right,\n\n    bottom left\n  ;\n}",
            "a {\n  *top: 1px;\n}",
            "a {\n  _top: 1px;\n}",
            "a {\n  color: pink;\n  ; top: 1px;\n}",
            "a {\n  b {}\n  ; c {}\n}",
            "a {\n  b {}\n  ;\n  color: pink;\n  ;\n}\n;",
            "a {\n  color: pink;\n;}",
            "a {\n  b {\n    color: pink;\n  ;}\n}",
            "a {\n  b {}\n;}",
            "* { top: 0; }",
            "@media print {\n  * { color: pink; }\n}",
            "a {\n  @media print { color: pink; }\n}",
            "/* anything\r\n    goes\r\n\t\t\twithin a comment */",
            "a {\r\n  top: 0;\r\n}\r\nb { top: 1px; bottom: 4px; }",
            "a {\r\n  top: 0;\r\n} b { top: 1px; }",
            "a {\r\n  color: pink;\r\n}",
            "a { color: pink;\r\n}",
            "a {\r\n  color: pink;\r\n} b { top: 0; }",
            "a { color: pink;\r\n  top: 0; background: orange;\r\n}",
            "a {\r\n  color: pink;\r\n}\r\n\r\n\r\nb {\r\n  color: orange\r\n}",
            "a {\r\n  color: pink;}",
            "a {\r\n  background-position: top left,\r\n    top right,\r\n    bottom left;\r\n  color: pink;\r\n}",
            "a {\r\n  background-position: top left,\r\n    top right,\r\n    bottom left\r\n  ;\r\n}",
            "a {\r\n  background-position: top left,\r\n    top right,\r\n\r\n    bottom left\r\n  ;\r\n}",
            "a {\r\n  *top: 1px;\r\n}",
            "a {\r\n  _top: 1px;\r\n}",
            "@media print {\r\n  * { color: pink; }\r\n}",
            ".a[disabled],\n.b {\n  color: pink;\n}",
            ":not(.enabled\n) {\n  color: pink;\n}",
        ];
        let fail: Vec<FailCase> = vec![
            reject_line(
                "\ta {\n  color: pink;\n}",
                Some("a {\n  color: pink;\n}"),
                "Expected indentation of 0 spaces",
                (1, 2),
            ),
            reject_line(
                "a {\n  color: pink;\n    ; top: 1px;\n}",
                Some("a {\n  color: pink;\n  ; top: 1px;\n}"),
                "Expected indentation of 2 spaces",
                (3, 7),
            ),
            reject_line(
                "a {\n  b {}\n    ; c {}\n}",
                Some("a {\n  b {}\n  ; c {}\n}"),
                "Expected indentation of 2 spaces",
                (3, 7),
            ),
            reject_line(
                "a {\n  color: pink;\n    ;\n}",
                Some("a {\n  color: pink;\n  ;\n}"),
                "Expected indentation of 2 spaces",
                (3, 5),
            ),
            reject_line(
                "a {\n  color: pink;\n    ;\n  top: 1px;\n}",
                Some("a {\n  color: pink;\n  ;\n  top: 1px;\n}"),
                "Expected indentation of 2 spaces",
                (3, 5),
            ),
            reject_line(
                "a {\n  b {}\n;\n  c {}\n}",
                Some("a {\n  b {}\n  ;\n  c {}\n}"),
                "Expected indentation of 2 spaces",
                (3, 1),
            ),
            reject_line(
                "@import \"a\";\n  ;",
                Some("@import \"a\";\n;"),
                "Expected indentation of 0 spaces",
                (2, 3),
            ),
            reject_line(
                "a {}\n  ;b {}",
                Some("a {}\n;b {}"),
                "Expected indentation of 0 spaces",
                (2, 4),
            ),
            reject_line(
                "a {\n  color: pink;\n  ;}",
                Some("a {\n  color: pink;\n;}"),
                "Expected indentation of 0 spaces",
                (3, 4),
            ),
            reject_line(
                "a {\n  b {}\n    ;}",
                Some("a {\n  b {}\n;}"),
                "Expected indentation of 0 spaces",
                (3, 6),
            ),
            reject_line(
                "a {\n  b {\n    c {}\n      ;;}\n}",
                Some("a {\n  b {\n    c {}\n  ;;}\n}"),
                "Expected indentation of 2 spaces",
                (4, 9),
            ),
            reject_line(
                "a {\n  b {}\r\n    ;}",
                Some("a {\n  b {}\r\n;}"),
                "Expected indentation of 0 spaces",
                (3, 6),
            ),
            reject_line(
                "a {\n  color: pink;\n  }",
                Some("a {\n  color: pink;\n}"),
                "Expected indentation of 0 spaces",
                (3, 3),
            ),
            reject_line(
                "a,\nb {\n  color: pink;\n  }",
                Some("a,\nb {\n  color: pink;\n}"),
                "Expected indentation of 0 spaces",
                (4, 3),
            ),
            reject_line(
                "a { color: pink;\n  }",
                Some("a { color: pink;\n}"),
                "Expected indentation of 0 spaces",
                (2, 3),
            ),
            reject_line(
                "a {\n  color: pink\n}\n b {\n  color: orange\n}",
                Some("a {\n  color: pink\n}\nb {\n  color: orange\n}"),
                "Expected indentation of 0 spaces",
                (4, 2),
            ),
            reject_line(
                "a {\n  color: pink\n}\nb {\n  color: orange\n }",
                Some("a {\n  color: pink\n}\nb {\n  color: orange\n}"),
                "Expected indentation of 0 spaces",
                (6, 2),
            ),
            reject_line(
                "a {\ncolor: pink;\n}",
                Some("a {\n  color: pink;\n}"),
                "Expected indentation of 2 spaces",
                (2, 1),
            ),
            reject_line(
                "a {\n\tcolor: pink;\n}",
                Some("a {\n  color: pink;\n}"),
                "Expected indentation of 2 spaces",
                (2, 2),
            ),
            reject_line(
                "a {\n  color: pink;\n background: orange;\n}",
                Some("a {\n  color: pink;\n  background: orange;\n}"),
                "Expected indentation of 2 spaces",
                (3, 2),
            ),
            reject_line(
                "a {\n  background-position: top left,\n  top right,\n    bottom left;\n  color: pink;\n}",
                Some(
                    "a {\n  background-position: top left,\n    top right,\n    bottom left;\n  color: pink;\n}",
                ),
                "Expected indentation of 4 spaces",
                (3, 3),
            ),
            reject_line(
                "a {\n  background-position: top left,\n    top right,\n  bottom left;\n  color: pink;\n}",
                Some(
                    "a {\n  background-position: top left,\n    top right,\n    bottom left;\n  color: pink;\n}",
                ),
                "Expected indentation of 4 spaces",
                (4, 3),
            ),
            reject_line(
                "@media print {\n   * { color: pink; }\n}",
                Some("@media print {\n  * { color: pink; }\n}"),
                "Expected indentation of 2 spaces",
                (2, 4),
            ),
            reject_line(
                "a {\n @media print { color: pink; }\n}",
                Some("a {\n  @media print { color: pink; }\n}"),
                "Expected indentation of 2 spaces",
                (2, 2),
            ),
            reject_line(
                "\ta {\r\n  color: pink;\r\n}",
                Some("a {\r\n  color: pink;\r\n}"),
                "Expected indentation of 0 spaces",
                (1, 2),
            ),
            reject_line(
                "a {\r\n  color: pink;\r\n  }",
                Some("a {\r\n  color: pink;\r\n}"),
                "Expected indentation of 0 spaces",
                (3, 3),
            ),
            reject_line(
                "a,\r\nb {\r\n  color: pink;\r\n  }",
                Some("a,\r\nb {\r\n  color: pink;\r\n}"),
                "Expected indentation of 0 spaces",
                (4, 3),
            ),
            reject_line(
                "a { color: pink;\r\n  }",
                Some("a { color: pink;\r\n}"),
                "Expected indentation of 0 spaces",
                (2, 3),
            ),
            reject_line(
                "a {\r\n  color: pink\r\n}\r\n b {\r\n  color: orange\r\n}",
                Some("a {\r\n  color: pink\r\n}\r\nb {\r\n  color: orange\r\n}"),
                "Expected indentation of 0 spaces",
                (4, 2),
            ),
            reject_line(
                "a {\r\n  color: pink\r\n}\r\nb {\r\n  color: orange\r\n }",
                Some("a {\r\n  color: pink\r\n}\r\nb {\r\n  color: orange\r\n}"),
                "Expected indentation of 0 spaces",
                (6, 2),
            ),
            reject_line(
                "a {\r\ncolor: pink;\r\n}",
                Some("a {\r\n  color: pink;\r\n}"),
                "Expected indentation of 2 spaces",
                (2, 1),
            ),
            reject_line(
                "a {\r\n\tcolor: pink;\r\n}",
                Some("a {\r\n  color: pink;\r\n}"),
                "Expected indentation of 2 spaces",
                (2, 2),
            ),
            reject_line(
                "a {\r\n  color: pink;\r\n background: orange;\r\n}",
                Some("a {\r\n  color: pink;\r\n  background: orange;\r\n}"),
                "Expected indentation of 2 spaces",
                (3, 2),
            ),
            reject_line(
                "a {\r\n  background-position: top left,\r\n  top right,\r\n    bottom left;\r\n  color: pink;\r\n}",
                Some(
                    "a {\r\n  background-position: top left,\r\n    top right,\r\n    bottom left;\r\n  color: pink;\r\n}",
                ),
                "Expected indentation of 4 spaces",
                (3, 3),
            ),
            reject_line(
                "a {\r\n  background-position: top left,\r\n    top right,\r\n  bottom left;\r\n  color: pink;\r\n}",
                Some(
                    "a {\r\n  background-position: top left,\r\n    top right,\r\n    bottom left;\r\n  color: pink;\r\n}",
                ),
                "Expected indentation of 4 spaces",
                (4, 3),
            ),
            reject_line(
                "@media print {\r\n   * { color: pink; }\r\n}",
                Some("@media print {\r\n  * { color: pink; }\r\n}"),
                "Expected indentation of 2 spaces",
                (2, 4),
            ),
        ];
        let mut tester = Tester::new(NAME, json!([2]), pass, fail);
        tester = tester.with_fix(true);
        tester.test();
    }

    // Upstream: lib/rules/indentation/rules.test.ts (group 1), config ["tab"].
    #[test]
    fn rules_group_1() {
        let pass: &[&str] = &[
            "",
            "a {color: pink;}",
            "a {\n\tcolor: pink;\n}",
            "a {\n\tcolor: pink;\n}\n\nb {\n\tcolor: orange\n}",
            "a {\n\tcolor: pink;}",
        ];
        let fail: Vec<FailCase> = vec![
            reject_line(
                "a {\n\tcolor: pink;\n\t\t};",
                Some("a {\n\tcolor: pink;\n};"),
                "Expected indentation of 0 tabs",
                (3, 3),
            ),
            reject_line(
                "a {\n\t@include m\n\t\t};",
                Some("a {\n\t@include m\n};"),
                "Expected indentation of 0 tabs",
                (3, 3),
            ),
            reject_line(
                "a {\n\tb: 1\\2c\nc;\n}",
                Some("a {\n\tb: 1\\2c\n\t\tc;\n}"),
                "Expected indentation of 2 tabs",
                (3, 1),
            ),
            reject_line(
                "\ta {\n\tcolor: pink;\n}",
                Some("a {\n\tcolor: pink;\n}"),
                "Expected indentation of 0 tabs",
                (1, 2),
            ),
            reject_line(
                "a {\n\tcolor: pink;\n  }",
                Some("a {\n\tcolor: pink;\n}"),
                "Expected indentation of 0 tabs",
                (3, 3),
            ),
            reject_line(
                "a {\n\tcolor: pink\n}\n b {\n\tcolor: orange\n}",
                Some("a {\n\tcolor: pink\n}\nb {\n\tcolor: orange\n}"),
                "Expected indentation of 0 tabs",
                (4, 2),
            ),
            reject_line(
                "a {\n\tcolor: pink\n}\nb {\n\tcolor: orange\n }",
                Some("a {\n\tcolor: pink\n}\nb {\n\tcolor: orange\n}"),
                "Expected indentation of 0 tabs",
                (6, 2),
            ),
            reject_line(
                "a {\ncolor: pink;\n}",
                Some("a {\n\tcolor: pink;\n}"),
                "Expected indentation of 1 tab",
                (2, 1),
            ),
            reject_line(
                "a {\n  color: pink;\n}",
                Some("a {\n\tcolor: pink;\n}"),
                "Expected indentation of 1 tab",
                (2, 3),
            ),
            reject_line(
                "a {\n\tcolor: pink;\n background: orange;\n}",
                Some("a {\n\tcolor: pink;\n\tbackground: orange;\n}"),
                "Expected indentation of 1 tab",
                (3, 2),
            ),
            reject_line(
                "a { color: pink;\ntop: 0; background: orange;\n}",
                Some("a { color: pink;\n\ttop: 0; background: orange;\n}"),
                "Expected indentation of 1 tab",
                (2, 1),
            ),
            reject_line(
                "a {\n\t--b: red\n  }",
                Some("a {\n\t--b: red\n}"),
                "Expected indentation of 0 tabs",
                (3, 3),
            ),
            reject_line(
                "a {\n\tbackground-position: top left,\n\t\ttop right\n!important;\n}",
                Some("a {\n\tbackground-position: top left,\n\t\ttop right\n\t\t!important;\n}"),
                "Expected indentation of 2 tabs",
                (4, 1),
            ),
            reject_line(
                "a {\n\tbackground-position: top left,\n\t\ttop right !\nimportant;\n}",
                Some("a {\n\tbackground-position: top left,\n\t\ttop right !\n\t\timportant;\n}"),
                "Expected indentation of 2 tabs",
                (4, 1),
            ),
            reject_line(
                "a {\n\tcolor: pink\n!important;\n}",
                Some("a {\n\tcolor: pink\n\t\t!important;\n}"),
                "Expected indentation of 2 tabs",
                (3, 1),
            ),
            reject_line(
                "a {\n\tcolor: pink !\nimportant;\n}",
                Some("a {\n\tcolor: pink !\n\t\timportant;\n}"),
                "Expected indentation of 2 tabs",
                (3, 1),
            ),
        ];
        let mut tester = Tester::new(NAME, json!(["tab"]), pass, fail);
        tester = tester.with_fix(true);
        tester.test();
    }

    // Upstream: lib/rules/indentation/rules.test.ts (group 2), config [2,{"except":["value"]}].
    #[test]
    fn rules_group_2() {
        let pass: &[&str] = &[
            "a {\n  background-position: top left, top right, bottom left;\n  color: pink;\n}",
            "a {\n  background-position: top left,\n  top right,\n  bottom left;\n  color: pink;\n}",
        ];
        let fail: Vec<FailCase> = vec![
            reject_line(
                "a {\n  background-position: top left,\n    top right,\n  bottom left;\n  color: pink;\n}",
                Some(
                    "a {\n  background-position: top left,\n  top right,\n  bottom left;\n  color: pink;\n}",
                ),
                "Expected indentation of 2 spaces",
                (3, 5),
            ),
            reject_line(
                "a {\n  background-position: top left,\n  top right,\n    bottom left;\n  color: pink;\n}",
                Some(
                    "a {\n  background-position: top left,\n  top right,\n  bottom left;\n  color: pink;\n}",
                ),
                "Expected indentation of 2 spaces",
                (4, 5),
            ),
            reject_line(
                "a {\n  b: (\n  1px\n  );\n}",
                Some("a {\n  b: (\n    1px\n  );\n}"),
                "Expected indentation of 4 spaces",
                (3, 3),
            ),
        ];
        let mut tester = Tester::new(NAME, json!([2, { "except": ["value"] }]), pass, fail);
        tester = tester.with_fix(true);
        tester.test();
    }

    // Upstream: lib/rules/indentation/rules.test.ts (group 3), config [2,{"ignore":["value"]}].
    #[test]
    fn rules_group_3() {
        let pass: &[&str] = &[
            "a {\n  background-position: top left, top right, bottom left;\n  color: pink;\n}",
            "a {\n  background-position: top left,\n  top right,\n  bottom left;\n  color: pink;\n}",
            "a {\n  background-position: top left,\n    top right,\n  bottom left;\n  color: pink;\n}",
            "a {\n  background-position: top left,\n  top right,\n    bottom left;\n  color: pink;\n}",
        ];
        let fail: Vec<FailCase> = vec![reject_line(
            "\ta {\n  color: pink;\n}",
            Some("a {\n  color: pink;\n}"),
            "Expected indentation of 0 spaces",
            (1, 2),
        )];
        let mut tester = Tester::new(NAME, json!([2, { "ignore": ["value"] }]), pass, fail);
        tester = tester.with_fix(true);
        tester.test();
    }

    // Upstream: lib/rules/indentation/rules.test.ts (group 4), config [2,{"indentClosingBrace":true}].
    #[test]
    fn rules_group_4() {
        let pass: &[&str] = &[
            "a {\n  color: pink;\n  }",
            "a {\n  color: pink;\n  & b {\n    top: 0;\n    }\n  }",
        ];
        let fail: Vec<FailCase> = vec![
            reject_line(
                "a {\n  color: pink;\n}",
                Some("a {\n  color: pink;\n  }"),
                "Expected indentation of 2 spaces",
                (3, 1),
            ),
            reject_line(
                "a {\n  color: pink;\n  & b {\n    top: 0;\n   }\n  }",
                Some("a {\n  color: pink;\n  & b {\n    top: 0;\n    }\n  }"),
                "Expected indentation of 4 spaces",
                (5, 4),
            ),
            reject_line(
                "a {\n  b {}\n;}",
                Some("a {\n  b {}\n  ;}"),
                "Expected indentation of 2 spaces",
                (3, 2),
            ),
        ];
        let mut tester = Tester::new(NAME, json!([2, { "indentClosingBrace": true }]), pass, fail);
        tester = tester.with_fix(true);
        tester.test();
    }

    // Upstream: lib/rules/indentation/rules.test.ts (group 5), config ["tab"].
    #[test]
    fn rules_group_5() {
        let pass: &[&str] = &[
            "a {\n\tcolor: pink\n\t;\n}",
            "a {\n\tcolor: pink\n\n\t;\n}",
            "a {\n\tcolor: pink\n\t\t\u{b};\n}",
        ];
        let fail: Vec<FailCase> = vec![
            reject_line(
                "a {\n\tcolor: pink\n\t\t\t;\n}",
                Some("a {\n\tcolor: pink\n\t;\n}"),
                "Expected indentation of 1 tab",
                (3, 4),
            ),
            reject_line(
                "a {\n\t--x: pink\n\t\t\t;\n}",
                Some("a {\n\t--x: pink\n\t;\n}"),
                "Expected indentation of 1 tab",
                (3, 4),
            ),
            reject_line(
                "a {\n\tcolor: pink !important\n;\n}",
                Some("a {\n\tcolor: pink !important\n\t;\n}"),
                "Expected indentation of 1 tab",
                (3, 1),
            ),
            reject_line(
                "a {\n\tcolor: pink\n;\n\ttop: 0;\n}",
                Some("a {\n\tcolor: pink\n\t;\n\ttop: 0;\n}"),
                "Expected indentation of 1 tab",
                (3, 1),
            ),
            reject_line(
                "a {\n\tb {\n\t\tcolor: pink\n\t;\n\t}\n}",
                Some("a {\n\tb {\n\t\tcolor: pink\n\t\t;\n\t}\n}"),
                "Expected indentation of 2 tabs",
                (4, 2),
            ),
            reject_line(
                "a {\n\tcolor: pink\n\t\t\t\n\t\t\t;\n}",
                Some("a {\n\tcolor: pink\n\t\t\t\n\t;\n}"),
                "Expected indentation of 1 tab",
                (4, 4),
            ),
            reject_line(
                "a {\n\tcolor:\n\t\tpink\n\t\t;\n}",
                Some("a {\n\tcolor:\n\t\tpink\n\t;\n}"),
                "Expected indentation of 1 tab",
                (4, 3),
            ),
            reject_line(
                "a {\r\n\tcolor: pink\r\n\t\t\t;\r\n}",
                Some("a {\r\n\tcolor: pink\r\n\t;\r\n}"),
                "Expected indentation of 1 tab",
                (3, 4),
            ),
            reject_line(
                "a {\n\tcolor: pink\n\r\t;\n}",
                Some("a {\n\tcolor: pink\n\t;\n}"),
                "Expected indentation of 1 tab",
                (3, 3),
            ),
            reject_line(
                "a {\n\tcolor: pink\n\u{c}\t;\n}",
                Some("a {\n\tcolor: pink\n\t;\n}"),
                "Expected indentation of 1 tab",
                (3, 3),
            ),
            reject_line(
                "--x: 1\n\t;\na {}",
                Some("--x: 1\n;\na {}"),
                "Expected indentation of 0 tabs",
                (2, 2),
            ),
        ];
        let mut tester = Tester::new(NAME, json!(["tab"]), pass, fail);
        tester = tester.with_fix(true);
        tester.test();
    }

    // Upstream: lib/rules/indentation/rules.test.ts (group 6), config [2].
    #[test]
    fn rules_group_6() {
        let pass: &[&str] = &[];
        let fail: Vec<FailCase> = vec![reject_line(
            "a {\n  color: pink\n\t;\n}",
            Some("a {\n  color: pink\n  ;\n}"),
            "Expected indentation of 2 spaces",
            (3, 2),
        )];
        let mut tester = Tester::new(NAME, json!([2]), pass, fail);
        tester = tester.with_fix(true);
        tester.test();
    }

    // Upstream: lib/rules/indentation/rules.test.ts (group 7), config [2,{"except":["value"]}].
    #[test]
    fn rules_group_7() {
        let pass: &[&str] = &[];
        let fail: Vec<FailCase> = vec![reject_line(
            "a {\n  color:\n  pink\n    ;\n}",
            Some("a {\n  color:\n  pink\n  ;\n}"),
            "Expected indentation of 2 spaces",
            (4, 5),
        )];
        let mut tester = Tester::new(NAME, json!([2, { "except": ["value"] }]), pass, fail);
        tester = tester.with_fix(true);
        tester.test();
    }

    // Upstream: lib/rules/indentation/rules.test.ts (group 8), config [2,{"ignore":["value"]}].
    #[test]
    fn rules_group_8() {
        let pass: &[&str] = &[];
        let fail: Vec<FailCase> = vec![reject_line(
            "a {\n  color:\n      pink\n    ;\n}",
            Some("a {\n  color:\n      pink\n  ;\n}"),
            "Expected indentation of 2 spaces",
            (4, 5),
        )];
        let mut tester = Tester::new(NAME, json!([2, { "ignore": ["value"] }]), pass, fail);
        tester = tester.with_fix(true);
        tester.test();
    }

    // Upstream: lib/rules/indentation/rules.test.ts (group 9), config ["tab"].
    #[test]
    fn rules_group_9() {
        let pass: &[&str] = &["a {\n\tcolor:\n\t\tpink;\n}"];
        let fail: Vec<FailCase> = vec![
            reject_line(
                "a {\n\tcolor:\n pink;\n}",
                Some("a {\n\tcolor:\n\t\tpink;\n}"),
                "Expected indentation of 2 tabs",
                (3, 2),
            ),
            reject_line(
                "a {\n\tcolor:\n\t\t\tpink;\n}",
                Some("a {\n\tcolor:\n\t\tpink;\n}"),
                "Expected indentation of 2 tabs",
                (3, 4),
            ),
            reject_line(
                "a {\n\tcolor: /* c */\npink;\n}",
                Some("a {\n\tcolor: /* c */\n\t\tpink;\n}"),
                "Expected indentation of 2 tabs",
                (3, 1),
            ),
            reject_line(
                "a {\n\tcolor\n: pink;\n}",
                Some("a {\n\tcolor\n\t\t: pink;\n}"),
                "Expected indentation of 2 tabs",
                (3, 1),
            ),
            reject_line(
                "a {\n\t--x:\npink;\n}",
                Some("a {\n\t--x:\n\t\tpink;\n}"),
                "Expected indentation of 2 tabs",
                (3, 1),
            ),
            reject_starts(
                "a {\n\tcolor:\n/* c */\npink\n\t\tpink;\n}",
                Some("a {\n\tcolor:\n\t\t/* c */\n\t\tpink\n\t\tpink;\n}"),
                vec![
                    ("Expected indentation of 2 tabs", (3, 1)),
                    ("Expected indentation of 2 tabs", (4, 1)),
                ],
            ),
            reject_line(
                "a {\r\n\tcolor:\r\npink;\r\n}",
                Some("a {\r\n\tcolor:\r\n\t\tpink;\r\n}"),
                "Expected indentation of 2 tabs",
                (3, 1),
            ),
        ];
        let mut tester = Tester::new(NAME, json!(["tab"]), pass, fail);
        tester = tester.with_fix(true);
        tester.test();
    }

    // Upstream: lib/rules/indentation/rules.test.ts (group 10), config ["tab",{"except":["value"]}].
    #[test]
    fn rules_group_10() {
        let pass: &[&str] = &[];
        let fail: Vec<FailCase> = vec![reject_line(
            "a {\n\tcolor:\n\t\tpink;\n}",
            Some("a {\n\tcolor:\n\tpink;\n}"),
            "Expected indentation of 1 tab",
            (3, 3),
        )];
        let mut tester = Tester::new(NAME, json!(["tab", { "except": ["value"] }]), pass, fail);
        tester = tester.with_fix(true);
        tester.test();
    }

    // Upstream: lib/rules/indentation/rules.test.ts (group 11), config ["tab",{"ignore":["value"]}].
    #[test]
    fn rules_group_11() {
        let pass: &[&str] = &["a {\n\tcolor:\npink;\n}"];
        let fail: Vec<FailCase> = Vec::new();
        let tester = Tester::new(NAME, json!(["tab", { "ignore": ["value"] }]), pass, fail);
        tester.test();
    }

    // Upstream: lib/rules/indentation/selectors.test.ts (group 0), config [2].
    #[test]
    fn selectors_group_0() {
        let pass: &[&str] = &[
            "a { color: pink; }",
            "a,\nb { color: pink; }",
            "a,\nb,\nc { color: pink; }",
            "@media print {\n  a,\n  b { color: pink;}\n}",
            "a {\n  @nest b & ,\n  &.foo {\n    color: pink;\n  }\n}",
            "a {\n  @at-root b & ,\n  &.foo {\n    color: pink;\n  }\n}",
            "a,\r\nb { color: pink; }",
            "a,\r\nb,\r\nc { color: pink; }",
            "@media print {\r\n  a,\r\n  b { color: pink;}\r\n}",
            "a {\r\n  @nest b & ,\r\n  &.foo {\r\n    color: pink;\r\n  }\r\n}",
            "a {\r\n  @at-root b & ,\r\n  &.foo {\r\n    color: pink;\r\n  }\r\n}",
        ];
        let fail: Vec<FailCase> = vec![
            reject_line(
                "a,\n  b { color: pink; }",
                Some("a,\nb { color: pink; }"),
                "Expected indentation of 0 spaces",
                (2, 3),
            ),
            reject_line(
                "a,\nb,\n c { color: pink; }",
                Some("a,\nb,\nc { color: pink; }"),
                "Expected indentation of 0 spaces",
                (3, 2),
            ),
            reject_line(
                "@media print {\n  a,\nb { color: pink;}\n}",
                Some("@media print {\n  a,\n  b { color: pink;}\n}"),
                "Expected indentation of 2 spaces",
                (3, 1),
            ),
            reject_line(
                "@media print {\n  a,\n   b { color: pink;}\n}",
                Some("@media print {\n  a,\n  b { color: pink;}\n}"),
                "Expected indentation of 2 spaces",
                (3, 4),
            ),
            reject_line(
                "@media print {\n   a,\n  b { color: pink;}\n}",
                Some("@media print {\n  a,\n  b { color: pink;}\n}"),
                "Expected indentation of 2 spaces",
                (2, 4),
            ),
            reject_line(
                "a {\n@nest b & ,\n  &.foo {\n    color: pink;\n  }\n}",
                Some("a {\n  @nest b & ,\n  &.foo {\n    color: pink;\n  }\n}"),
                "Expected indentation of 2 spaces",
                (2, 1),
            ),
            reject_line(
                "a {\n@at-root b & ,\n  &.foo {\n    color: pink;\n  }\n}",
                Some("a {\n  @at-root b & ,\n  &.foo {\n    color: pink;\n  }\n}"),
                "Expected indentation of 2 spaces",
                (2, 1),
            ),
            reject_line(
                "a,\r\n  b { color: pink; }",
                Some("a,\r\nb { color: pink; }"),
                "Expected indentation of 0 spaces",
                (2, 3),
            ),
            reject_line(
                "a,\r\nb,\r\n c { color: pink; }",
                Some("a,\r\nb,\r\nc { color: pink; }"),
                "Expected indentation of 0 spaces",
                (3, 2),
            ),
            reject_line(
                "@media print {\r\n  a,\r\nb { color: pink;}\r\n}",
                Some("@media print {\r\n  a,\r\n  b { color: pink;}\r\n}"),
                "Expected indentation of 2 spaces",
                (3, 1),
            ),
            reject_line(
                "@media print {\r\n  a,\r\n   b { color: pink;}\r\n}",
                Some("@media print {\r\n  a,\r\n  b { color: pink;}\r\n}"),
                "Expected indentation of 2 spaces",
                (3, 4),
            ),
            reject_line(
                "@media print {\r\n   a,\r\n  b { color: pink;}\r\n}",
                Some("@media print {\r\n  a,\r\n  b { color: pink;}\r\n}"),
                "Expected indentation of 2 spaces",
                (2, 4),
            ),
            reject_line(
                "a {\r\n@nest b & ,\r\n  &.foo {\r\n    color: pink;\r\n  }\r\n}",
                Some("a {\r\n  @nest b & ,\r\n  &.foo {\r\n    color: pink;\r\n  }\r\n}"),
                "Expected indentation of 2 spaces",
                (2, 1),
            ),
            reject_line(
                "a {\r\n@at-root b & ,\r\n  &.foo {\r\n    color: pink;\r\n  }\r\n}",
                Some("a {\r\n  @at-root b & ,\r\n  &.foo {\r\n    color: pink;\r\n  }\r\n}"),
                "Expected indentation of 2 spaces",
                (2, 1),
            ),
        ];
        let mut tester = Tester::new(NAME, json!([2]), pass, fail);
        tester = tester.with_fix(true);
        tester.test();
    }

    // ---- lib/syntaxes/less/rules/indentation/index.test.ts ----

    // Upstream: lib/syntaxes/less/rules/indentation/index.test.ts (group 0), config [1].
    #[test]
    fn less_group_0() {
        let pass: &[&str] = &[];
        let fail: Vec<FailCase> = vec![
            reject_line(
                "@foo: (\n\t\t'a'\n);",
                Some("@foo: (\n 'a'\n);"),
                "Expected indentation of 1 space",
                (2, 3),
            ),
            reject_starts(
                "@foo: (\n\t\t\t'a',\n\t\t\t'b'\n);",
                Some("@foo: (\n 'a',\n 'b'\n);"),
                vec![
                    ("Expected indentation of 1 space", (2, 4)),
                    ("Expected indentation of 1 space", (3, 4)),
                ],
            ),
        ];
        let mut tester = Tester::new(LESS_NAME, json!([1]), pass, fail);
        tester = tester.with_custom_syntax("postcss-less");
        tester = tester.with_fix(true);
        tester.test();
    }

    // Upstream: lib/syntaxes/less/rules/indentation/index.test.ts (group 1), config ["tab"].
    #[test]
    fn less_group_1() {
        let pass: &[&str] = &[];
        let fail: Vec<FailCase> = vec![
            reject_line(
                "@media (min-width: 100px\n\t) { a { color: pink; } }",
                Some("@media (min-width: 100px\n) { a { color: pink; } }"),
                "Expected indentation of 0 tabs",
                (2, 2),
            ),
            reject_line(
                "a {\n\t@extend .b\n\t\t/* c */\n}",
                Some("a {\n\t@extend .b\n\t/* c */\n}"),
                "Expected indentation of 1 tab",
                (3, 3),
            ),
            reject_line(
                "\r\ta{}",
                Some("a{}"),
                "Expected indentation of 0 tabs",
                (1, 3),
            ),
        ];
        let mut tester = Tester::new(LESS_NAME, json!(["tab"]), pass, fail);
        tester = tester.with_custom_syntax("postcss-less");
        tester = tester.with_fix(true);
        tester.test();
    }

    // Upstream: lib/syntaxes/less/rules/indentation/index.test.ts (group 2), config [2].
    #[test]
    fn less_group_2() {
        let pass: &[&str] = &[
            "a {\n  b: fn({// c\n    c: d\n  });\n}",
            ".foo {\n  .mixin(\n    @foo,\n    @bar,\n    @baz\n  );\n}",
            ".foo {\r\n  .mixin(\r\n    @foo,\r\n    @bar,\r\n    @baz\r\n  );\r\n}",
            ".foo {\r\n  .mixin(\r\n    {\r\n      @baz\r\n    }\r\n  );\r\n}",
            ".foo {\r\n  .mixin(@foo, {\r\n    @baz\r\n  });\r\n}",
            ".mixin({\r\n  @foo\r\n}, @bar);",
        ];
        let fail: Vec<FailCase> = Vec::new();
        let mut tester = Tester::new(LESS_NAME, json!([2]), pass, fail);
        tester = tester.with_custom_syntax("postcss-less");
        tester.test();
    }

    // Upstream: lib/syntaxes/less/rules/indentation/index.test.ts (group 3), config [2].
    #[test]
    fn less_group_3() {
        let pass: &[&str] = &["a {\n  b: translate(\n    1px,\n    2px\n  ) // c\n}"];
        let fail: Vec<FailCase> = vec![
            reject_line(
                "a {\n  b: 1px // c\n  2px;\n}",
                Some("a {\n  b: 1px // c\n    2px;\n}"),
                "Expected indentation of 4 spaces",
                (3, 3),
            ),
            reject_line(
                "a {\n  b: translate(1px, 2px // c\n    );\n}",
                Some("a {\n  b: translate(1px, 2px // c\n  );\n}"),
                "Expected indentation of 2 spaces",
                (3, 5),
            ),
            reject_line(
                "a {\n  b: translate( // c\n  1px);\n}",
                Some("a {\n  b: translate( // c\n    1px);\n}"),
                "Expected indentation of 4 spaces",
                (3, 3),
            ),
            reject_starts(
                "a {\n  b: 1px // c\n  2px // c\n  3px;\n}",
                Some("a {\n  b: 1px // c\n    2px // c\n    3px;\n}"),
                vec![
                    ("Expected indentation of 4 spaces", (3, 3)),
                    ("Expected indentation of 4 spaces", (4, 3)),
                ],
            ),
            reject_line(
                "x {\n  a,\n// c\n  b { d: e; }\n}",
                Some("x {\n  a,\n  // c\n  b { d: e; }\n}"),
                "Expected indentation of 2 spaces",
                (3, 1),
            ),
            reject_line(
                "@media screen // c\nand (min-width: 100px) {\n  a {\n    b: c;\n  }\n}",
                Some("@media screen // c\n  and (min-width: 100px) {\n  a {\n    b: c;\n  }\n}"),
                "Expected indentation of 2 spaces",
                (2, 1),
            ),
            reject_starts(
                "@media screen,\n// c\nprint {\n  a { b: c; }\n}",
                Some("@media screen,\n  // c\n  print {\n  a { b: c; }\n}"),
                vec![
                    ("Expected indentation of 2 spaces", (2, 1)),
                    ("Expected indentation of 2 spaces", (3, 1)),
                ],
            ),
        ];
        let mut tester = Tester::new(LESS_NAME, json!([2]), pass, fail);
        tester = tester.with_custom_syntax("postcss-less");
        tester = tester.with_fix(true);
        tester.test();
    }

    // Upstream: lib/syntaxes/less/rules/indentation/index.test.ts (group 4), config ["tab"].
    #[test]
    fn less_group_4() {
        let pass: &[&str] = &[];
        let fail: Vec<FailCase> = vec![reject_line(
            "a {\n\tb: 1px // c\n\t2px;\n}",
            Some("a {\n\tb: 1px // c\n\t\t2px;\n}"),
            "Expected indentation of 2 tabs",
            (3, 2),
        )];
        let mut tester = Tester::new(LESS_NAME, json!(["tab"]), pass, fail);
        tester = tester.with_custom_syntax("postcss-less");
        tester = tester.with_fix(true);
        tester.test();
    }

    // Upstream: lib/syntaxes/less/rules/indentation/index.test.ts (group 5), config ["tab",{"baseIndentLevel":1}].
    #[test]
    fn less_group_5() {
        let pass: &[&str] = &[
            "\n<style>\n\ta {\n\t\tdisplay:block;\n\t}\n</style>",
            "\n\t<style>\n\t\ta {\n\t\t\tdisplay:block;\n\t\t}\n\t</style>",
            "\n<style lang=\"less\" nonce=\"1\">\n\ta {\n\t\tdisplay:block;\n\t}\n</style>",
            "\n<style\n\tlang=\"less\"\n\tnonce=\"1\">\n\ta {\n\t\tdisplay:block;\n\t}\n</style>",
            "\n<style\n\t\tlang=\"less\"\n\t\tnonce=\"1\"\n>\n\ta {\n\t\tdisplay:block;\n\t}\n</style>",
            "\n\t<style\n\t\tlang=\"less\"\n\t\tnonce=\"1\"\n\t>\n\t\ta {\n\t\t\tdisplay:block;\n\t\t}\n</style>",
            "\n<style\n\tlang=\"less\"\n\t\tnonce=\"1\">\n\ta {\n\t\tdisplay:block;\n\t}\n</style>",
        ];
        let fail: Vec<FailCase> = vec![
            reject_starts(
                "\n<style>\na {\n\tdisplay:block;\n}\n</style>",
                Some("\n<style>\n\ta {\n\t\tdisplay:block;\n\t}\n</style>"),
                vec![
                    ("Expected indentation of 1 tab", (3, 1)),
                    ("Expected indentation of 1 tab", (5, 1)),
                    ("Expected indentation of 2 tabs", (4, 2)),
                ],
            ),
            reject_starts(
                "\n\t<style>\n\ta {\n\t\tdisplay:block;\n\t}\n\t</style>",
                Some("\n\t<style>\n\t\ta {\n\t\t\tdisplay:block;\n\t\t}\n\t</style>"),
                vec![
                    ("Expected indentation of 2 tabs", (3, 2)),
                    ("Expected indentation of 2 tabs", (5, 2)),
                    ("Expected indentation of 3 tabs", (4, 3)),
                ],
            ),
        ];
        let mut tester = Tester::new(
            LESS_NAME,
            json!(["tab", { "baseIndentLevel": 1 }]),
            pass,
            fail,
        );
        tester = tester.with_custom_syntax("postcss-html");
        tester = tester.with_fix(true);
        tester.test();
    }

    // Upstream: lib/syntaxes/less/rules/indentation/index.test.ts (group 6), config [2,{"baseIndentLevel":1}].
    #[test]
    fn less_group_6() {
        let pass: &[&str] = &[
            "\n<style>\n  a {\n    display:block;\n  }\n</style>",
            "\n  <style>\n    a {\n      display:block;\n    }\n  </style>",
            "\n<style lang=\"less\" nonce=\"1\">\n  a {\n    display:block;\n  }\n</style>",
            "\n<style\n  lang=\"less\"\n  nonce=\"1\">\n  a {\n    display:block;\n  }\n</style>",
            "\n<style\n    lang=\"less\"\n    nonce=\"1\"\n>\n  a {\n    display:block;\n  }\n</style>",
            "\n  <style\n    lang=\"less\"\n    nonce=\"1\"\n  >\n    a {\n      display:block;\n    }\n</style>",
            "\n<style\n  lang=\"less\"\n    nonce=\"1\">\n  a {\n    display:block;\n  }\n</style>",
        ];
        let fail: Vec<FailCase> = vec![
            reject_starts(
                "\n<style>\na {\n  display:block;\n}\n</style>",
                Some("\n<style>\n  a {\n    display:block;\n  }\n</style>"),
                vec![
                    ("Expected indentation of 2 spaces", (3, 1)),
                    ("Expected indentation of 2 spaces", (5, 1)),
                    ("Expected indentation of 4 spaces", (4, 3)),
                ],
            ),
            reject_starts(
                "\n  <style\n    lang=\"less\">\n      a {\n        display:block;\n      }\n  </style>",
                Some(
                    "\n  <style\n    lang=\"less\">\n    a {\n      display:block;\n    }\n  </style>",
                ),
                vec![
                    ("Expected indentation of 4 spaces", (4, 7)),
                    ("Expected indentation of 4 spaces", (6, 7)),
                    ("Expected indentation of 6 spaces", (5, 9)),
                ],
            ),
        ];
        let mut tester = Tester::new(LESS_NAME, json!([2, { "baseIndentLevel": 1 }]), pass, fail);
        tester = tester.with_custom_syntax("postcss-html");
        tester = tester.with_fix(true);
        tester.test();
    }

    // Upstream: lib/syntaxes/less/rules/indentation/index.test.ts (group 7), config ["tab"].
    #[test]
    fn less_group_7() {
        let pass: &[&str] = &[
            "a {\n\t.m()\n}",
            "a {\n\t.m()\n\t/* c */\n}",
            "a {\n\t.m()\n!important\n}",
            "a {\n\t.m()\n\t!important /* c */\n}",
        ];
        let fail: Vec<FailCase> = vec![
            reject_line(
                "a {\n\t.m()\n\t\t/* c */\n}",
                Some("a {\n\t.m()\n\t/* c */\n}"),
                "Expected indentation of 1 tab",
                (3, 3),
            ),
            reject_line(
                "a {\n\t.m()\n\t\t}",
                Some("a {\n\t.m()\n}"),
                "Expected indentation of 0 tabs",
                (3, 3),
            ),
            reject_line(
                "a {\n\t.m() !important\n\t\t}",
                Some("a {\n\t.m() !important\n}"),
                "Expected indentation of 0 tabs",
                (3, 3),
            ),
            reject_line(
                "a {\n\t.m() !important\n\t\t/* c */\n}",
                Some("a {\n\t.m() !important\n\t/* c */\n}"),
                "Expected indentation of 1 tab",
                (3, 3),
            ),
        ];
        let mut tester = Tester::new(LESS_NAME, json!(["tab"]), pass, fail);
        tester = tester.with_custom_syntax("postcss-less");
        tester = tester.with_fix(true);
        tester.test();
    }

    // Upstream: lib/syntaxes/less/rules/indentation/index.test.ts (group 8), config ["tab"].
    #[test]
    fn less_group_8() {
        let pass: &[&str] = &["a {\n\t.m()\n\t;\n}", "a {}\n.m()\n\t!important /* c */"];
        let fail: Vec<FailCase> = vec![
            reject_line(
                "a {\n\t.m()\n\t\t\t;\n}",
                Some("a {\n\t.m()\n\t;\n}"),
                "Expected indentation of 1 tab",
                (3, 4),
            ),
            reject_line(
                "a {\n\t@v: 1\n;\n}",
                Some("a {\n\t@v: 1\n\t;\n}"),
                "Expected indentation of 1 tab",
                (3, 1),
            ),
            reject_line(
                "a {\n\t@r()\n\t\t\t;\n}",
                Some("a {\n\t@r()\n\t;\n}"),
                "Expected indentation of 1 tab",
                (3, 4),
            ),
            reject_line(
                "a {\n\t.m() !important\n\t\t\t;\n}",
                Some("a {\n\t.m() !important\n\t;\n}"),
                "Expected indentation of 1 tab",
                (3, 4),
            ),
            reject_line(
                "a {}\n.m()\n\t/* c */",
                Some("a {}\n.m()\n/* c */"),
                "Expected indentation of 0 tabs",
                (3, 2),
            ),
            reject_line(
                "a {}\n.m() !important\n\t/* c */",
                Some("a {}\n.m() !important\n/* c */"),
                "Expected indentation of 0 tabs",
                (3, 2),
            ),
        ];
        let mut tester = Tester::new(LESS_NAME, json!(["tab"]), pass, fail);
        tester = tester.with_custom_syntax("postcss-less");
        tester = tester.with_fix(true);
        tester.test();
    }

    // Upstream: lib/syntaxes/less/rules/indentation/index.test.ts (group 9), config ["tab"].
    #[test]
    fn less_group_9() {
        let pass: &[&str] = &[];
        let fail: Vec<FailCase> = vec![reject_line(
            "a {\n\tb:\n1px;\n}",
            Some("a {\n\tb:\n\t\t1px;\n}"),
            "Expected indentation of 2 tabs",
            (3, 1),
        )];
        let mut tester = Tester::new(LESS_NAME, json!(["tab"]), pass, fail);
        tester = tester.with_custom_syntax("postcss-less");
        tester = tester.with_fix(true);
        tester.test();
    }

    // Upstream: lib/syntaxes/less/rules/indentation/index.test.ts (group 10), config ["tab"].
    #[test]
    fn less_group_10() {
        let pass: &[&str] = &[
            "a {\n\t.m()\n\t// c\n}",
            "a {\n\t.m()\n\t// c;\n}",
            "a {\n\t.m() // c\n\t// d\n}",
            "a {\n\t.m(\n\t\t1\n\t)\n\t// c\n}",
            "a {\n\t.m\n\t// c\n}",
            "@media (min-width: 1px)\n\t// c\n{\n\ta { color: pink; }\n}",
        ];
        let fail: Vec<FailCase> = vec![
            reject_line(
                "a {\n\t.m()\n\t\t// c\n}",
                Some("a {\n\t.m()\n\t// c\n}"),
                "Expected indentation of 1 tab",
                (3, 3),
            ),
            reject_starts(
                "a {\n\t.m()\n\t\t// c\n\t\t// d\n}",
                Some("a {\n\t.m()\n\t// c\n\t// d\n}"),
                vec![
                    ("Expected indentation of 1 tab", (3, 3)),
                    ("Expected indentation of 1 tab", (4, 3)),
                ],
            ),
            reject_line(
                "a {\r\n\t.m()\r\n\t\t// c\r\n}",
                Some("a {\r\n\t.m()\r\n\t// c\r\n}"),
                "Expected indentation of 1 tab",
                (3, 3),
            ),
            reject_starts(
                "a {\n\t.m(\n\t1\n\t)\n\t\t// c\n}",
                Some("a {\n\t.m(\n\t\t1\n\t)\n\t// c\n}"),
                vec![
                    ("Expected indentation of 1 tab", (5, 3)),
                    ("Expected indentation of 2 tabs", (3, 2)),
                ],
            ),
            reject_line(
                "a {\n\t.m\n\t\t// c\n}",
                Some("a {\n\t.m\n\t// c\n}"),
                "Expected indentation of 1 tab",
                (3, 3),
            ),
            reject_line(
                "a {\n\t@r()\n\t\t// c\n}",
                Some("a {\n\t@r()\n\t// c\n}"),
                "Expected indentation of 1 tab",
                (3, 3),
            ),
        ];
        let mut tester = Tester::new(LESS_NAME, json!(["tab"]), pass, fail);
        tester = tester.with_custom_syntax("postcss-less");
        tester = tester.with_fix(true);
        tester.test();
    }

    // Upstream: lib/syntaxes/less/rules/indentation/index.test.ts (group 11), config ["tab",{"ignore":["param"]}].
    #[test]
    fn less_group_11() {
        let pass: &[&str] = &[];
        let fail: Vec<FailCase> = vec![reject_line(
            "a {\n\t.m()\n\t\t// c\n}",
            Some("a {\n\t.m()\n\t// c\n}"),
            "Expected indentation of 1 tab",
            (3, 3),
        )];
        let mut tester = Tester::new(
            LESS_NAME,
            json!(["tab", { "ignore": ["param"] }]),
            pass,
            fail,
        );
        tester = tester.with_custom_syntax("postcss-less");
        tester = tester.with_fix(true);
        tester.test();
    }

    // Upstream: lib/syntaxes/less/rules/indentation/index.test.ts (group 12), config ["tab"].
    #[test]
    fn less_group_12() {
        let pass: &[&str] = &[
            ".m(@a; @b)\n\twhen (@a > 0) { c: d; }",
            ".m(@a: 1px;\n@b: 2px) { c: d; }",
        ];
        let fail: Vec<FailCase> = vec![
            reject_line(
                ".m(@a; @b)\nwhen (@a > 0) { c: d; }",
                Some(".m(@a; @b)\n\twhen (@a > 0) { c: d; }"),
                "Expected indentation of 1 tab",
                (2, 1),
            ),
            reject_line(
                ".m(@a: 1px;\n\t@b: 2px) { c: d; }",
                Some(".m(@a: 1px;\n@b: 2px) { c: d; }"),
                "Expected indentation of 0 tabs",
                (2, 2),
            ),
        ];
        let mut tester = Tester::new(LESS_NAME, json!(["tab"]), pass, fail);
        tester = tester.with_custom_syntax("postcss-less");
        tester = tester.with_fix(true);
        tester.test();
    }

    // Upstream: lib/syntaxes/less/rules/indentation/index.test.ts (group 13), config ["tab",{"except":["param"]}].
    #[test]
    fn less_group_13() {
        let pass: &[&str] = &[".m(@a; @b)\nwhen (@a > 0) { c: d; }"];
        let fail: Vec<FailCase> = Vec::new();
        let mut tester = Tester::new(
            LESS_NAME,
            json!(["tab", { "except": ["param"] }]),
            pass,
            fail,
        );
        tester = tester.with_custom_syntax("postcss-less");
        tester.test();
    }

    // Upstream: lib/syntaxes/less/rules/indentation/index.test.ts (group 14), config ["tab",{"ignore":["param"]}].
    #[test]
    fn less_group_14() {
        let pass: &[&str] = &[".m(@a;\n\t\t@b)\nwhen (@a > 0) { c: d; }"];
        let fail: Vec<FailCase> = Vec::new();
        let mut tester = Tester::new(
            LESS_NAME,
            json!(["tab", { "ignore": ["param"] }]),
            pass,
            fail,
        );
        tester = tester.with_custom_syntax("postcss-less");
        tester.test();
    }

    // ---- lib/syntaxes/scss/rules/indentation/index.test.ts ----

    // Upstream: lib/syntaxes/scss/rules/indentation/index.test.ts (group 0), config ["tab"].
    #[test]
    fn scss_group_0() {
        let pass: &[&str] = &["a {\n\tb: fn({// c\n\t\tc: d\n\t});\n}"];
        let fail: Vec<FailCase> = vec![
            reject_line(
                "a {\n\tfont: 12px {\n\t\tcolor: red;\n\t\t\t}\n}",
                Some("a {\n\tfont: 12px {\n\t\tcolor: red;\n\t}\n}"),
                "Expected indentation of 1 tab",
                (4, 4),
            ),
            reject_line(
                "a {\n\tfont: 12px {\n\t\t@include m\n\t\t\t}\n}",
                Some("a {\n\tfont: 12px {\n\t\t@include m\n\t}\n}"),
                "Expected indentation of 1 tab",
                (4, 4),
            ),
            reject_line(
                "@media (min-width: 100px\n\t) { a { color: pink; } }",
                Some("@media (min-width: 100px\n) { a { color: pink; } }"),
                "Expected indentation of 0 tabs",
                (2, 2),
            ),
            reject_line(
                "@include x\n\t// c",
                Some("@include x\n// c"),
                "Expected indentation of 0 tabs",
                (2, 2),
            ),
        ];
        let mut tester = Tester::new(SCSS_NAME, json!(["tab"]), pass, fail);
        tester = tester.with_custom_syntax("postcss-scss");
        tester = tester.with_fix(true);
        tester.test();
    }

    // Upstream: lib/syntaxes/scss/rules/indentation/index.test.ts (group 1), config [2].
    #[test]
    fn scss_group_1() {
        let pass: &[&str] = &[
            "a {\n  b: 1px // c\n    2px;\n}",
            "a {\n  b: translate(\n    1px,\n    2px\n  ) // c\n}",
            "@a {\n  b: map(\n    c: #{\n      d\n      /* x */}\n  );\n}",
        ];
        let fail: Vec<FailCase> = vec![
            reject_line(
                "@a {\n  b: map(\n    c: #{ /* x */\n    d}\n  );\n}",
                Some("@a {\n  b: map(\n    c: #{ /* x */\n      d}\n  );\n}"),
                "Expected indentation of 6 spaces",
                (4, 5),
            ),
            reject_line(
                "a {\n  b: 1px // c\n  2px;\n}",
                Some("a {\n  b: 1px // c\n    2px;\n}"),
                "Expected indentation of 4 spaces",
                (3, 3),
            ),
            reject_line(
                "a {\n  b: translate(1px, 2px // c\n    );\n}",
                Some("a {\n  b: translate(1px, 2px // c\n  );\n}"),
                "Expected indentation of 2 spaces",
                (3, 5),
            ),
            reject_line(
                "a {\n  b: translate( // c\n  1px);\n}",
                Some("a {\n  b: translate( // c\n    1px);\n}"),
                "Expected indentation of 4 spaces",
                (3, 3),
            ),
            reject_starts(
                "a {\n  b: 1px // c\n  2px // c\n  3px;\n}",
                Some("a {\n  b: 1px // c\n    2px // c\n    3px;\n}"),
                vec![
                    ("Expected indentation of 4 spaces", (3, 3)),
                    ("Expected indentation of 4 spaces", (4, 3)),
                ],
            ),
            reject_line(
                "x {\n  a,\n// c\n  b { d: e; }\n}",
                Some("x {\n  a,\n  // c\n  b { d: e; }\n}"),
                "Expected indentation of 2 spaces",
                (3, 1),
            ),
            reject_line(
                "@media screen // c\nand (min-width: 100px) {\n  a {\n    b: c;\n  }\n}",
                Some("@media screen // c\n  and (min-width: 100px) {\n  a {\n    b: c;\n  }\n}"),
                "Expected indentation of 2 spaces",
                (2, 1),
            ),
            reject_starts(
                "@media screen,\n// c\nprint {\n  a { b: c; }\n}",
                Some("@media screen,\n  // c\n  print {\n  a { b: c; }\n}"),
                vec![
                    ("Expected indentation of 2 spaces", (2, 1)),
                    ("Expected indentation of 2 spaces", (3, 1)),
                ],
            ),
            reject_line(
                "a {\n  b: 1px\n  // c\n    2px;\n}",
                Some("a {\n  b: 1px\n    // c\n    2px;\n}"),
                "Expected indentation of 4 spaces",
                (3, 3),
            ),
        ];
        let mut tester = Tester::new(SCSS_NAME, json!([2]), pass, fail);
        tester = tester.with_custom_syntax("postcss-scss");
        tester = tester.with_fix(true);
        tester.test();
    }

    // Upstream: lib/syntaxes/scss/rules/indentation/index.test.ts (group 2), config ["tab"].
    #[test]
    fn scss_group_2() {
        let pass: &[&str] = &["a {\n\t@extend .b\n\t// c\n}"];
        let fail: Vec<FailCase> = vec![
            reject_line(
                "a {\n\tb: 1px // c\n\t2px;\n}",
                Some("a {\n\tb: 1px // c\n\t\t2px;\n}"),
                "Expected indentation of 2 tabs",
                (3, 2),
            ),
            reject_line(
                "a {\n\t@extend .b\n\t\t// c\n}",
                Some("a {\n\t@extend .b\n\t// c\n}"),
                "Expected indentation of 1 tab",
                (3, 3),
            ),
            reject_line(
                "a {\n\r\t\tcolor: pink;\n}",
                Some("a {\n\tcolor: pink;\n}"),
                "Expected indentation of 1 tab",
                (2, 4),
            ),
        ];
        let mut tester = Tester::new(SCSS_NAME, json!(["tab"]), pass, fail);
        tester = tester.with_custom_syntax("postcss-scss");
        tester = tester.with_fix(true);
        tester.test();
    }

    // Upstream: lib/syntaxes/scss/rules/indentation/index.test.ts (group 3), config [2].
    #[test]
    fn scss_group_3() {
        let pass: &[&str] = &[
            "#{$foo},\n:where(\n  .bar\n) {\n  margin-top: 0;\n}",
            ".parent {\n  .foo,\n  :where(\n    .bar,\n    .baz\n  ) {\n    margin-top: 0;\n  }\n}",
        ];
        let fail: Vec<FailCase> = Vec::new();
        let mut tester = Tester::new(SCSS_NAME, json!([2]), pass, fail);
        tester = tester.with_custom_syntax("postcss-scss");
        tester.test();
    }

    // Upstream: lib/syntaxes/scss/rules/indentation/index.test.ts (group 4), config ["tab"].
    #[test]
    fn scss_group_4() {
        let pass: &[&str] = &[];
        let fail: Vec<FailCase> = vec![
            reject_starts(
                "@use './button' with (\n  $button-color: red,\n  $button-bg: yellow,\n  $button-border-width: 1px,\n);\n\n.something_else {\n  color: red;\n}",
                Some(
                    "@use './button' with (\n\t$button-color: red,\n\t$button-bg: yellow,\n\t$button-border-width: 1px,\n);\n\n.something_else {\n\tcolor: red;\n}",
                ),
                vec![
                    ("Expected indentation of 1 tab", (2, 3)),
                    ("Expected indentation of 1 tab", (3, 3)),
                    ("Expected indentation of 1 tab", (4, 3)),
                    ("Expected indentation of 1 tab", (8, 3)),
                ],
            ),
            reject_starts(
                "@use './button' with ( /* Some comment */\n  /* Another comment */\n  $button-color: blue /* Yet another */\n);",
                Some(
                    "@use './button' with ( /* Some comment */\n\t/* Another comment */\n\t$button-color: blue /* Yet another */\n);",
                ),
                vec![
                    ("Expected indentation of 1 tab", (2, 3)),
                    ("Expected indentation of 1 tab", (3, 3)),
                ],
            ),
            reject_starts(
                "$somevar: ( /* some comment */\n  /* another comment here */\n  'a_property': 0 /* Don't forget this one! */\n)",
                Some(
                    "$somevar: ( /* some comment */\n\t/* another comment here */\n\t'a_property': 0 /* Don't forget this one! */\n)",
                ),
                vec![
                    ("Expected indentation of 1 tab", (2, 3)),
                    ("Expected indentation of 1 tab", (3, 3)),
                ],
            ),
        ];
        let mut tester = Tester::new(SCSS_NAME, json!(["tab"]), pass, fail);
        tester = tester.with_custom_syntax("postcss-scss");
        tester = tester.with_fix(true);
        tester.test();
    }

    // Upstream: lib/syntaxes/scss/rules/indentation/index.test.ts (group 5), config [2].
    #[test]
    fn scss_group_5() {
        let pass: &[&str] = &["a {\n  b // c\n  .d {\n    e: f;\n  }\n}"];
        let fail: Vec<FailCase> = vec![
            reject_line(
                "a {\n  b // c\n.d {\n    e: f;\n  }\n}",
                Some("a {\n  b // c\n  .d {\n    e: f;\n  }\n}"),
                "Expected indentation of 2 spaces",
                (3, 1),
            ),
            reject_line(
                "a {\n  b /* c */\n.d {\n    e: f;\n  }\n}",
                Some("a {\n  b /* c */\n  .d {\n    e: f;\n  }\n}"),
                "Expected indentation of 2 spaces",
                (3, 1),
            ),
        ];
        let mut tester = Tester::new(SCSS_NAME, json!([2]), pass, fail);
        tester = tester.with_custom_syntax("postcss-scss");
        tester = tester.with_fix(true);
        tester.test();
    }

    // Upstream: lib/syntaxes/scss/rules/indentation/index.test.ts (group 6), config ["tab"].
    #[test]
    fn scss_group_6() {
        let pass: &[&str] = &[
            "@at-root (without: media\n) {\n\ta { color: pink; }\n}",
            "@at-root (\n\twithout: media\n) {\n\ta { color: pink; }\n}",
            "a {\n\tb: map($c: #{\n\t\t$d\n\t});\n}",
        ];
        let fail: Vec<FailCase> = vec![
            reject_line(
                "@at-root (without: media\n\t) {\n\ta { color: pink; }\n}",
                Some("@at-root (without: media\n) {\n\ta { color: pink; }\n}"),
                "Expected indentation of 0 tabs",
                (2, 2),
            ),
            reject_line(
                "@media (min-width: #{$a\n\t}) { c { color: pink; } }",
                Some("@media (min-width: #{$a\n}) { c { color: pink; } }"),
                "Expected indentation of 0 tabs",
                (2, 2),
            ),
            reject_line(
                "a {\n\tb: map($c: #{$d\n\t\t\t});\n}",
                Some("a {\n\tb: map($c: #{$d\n\t});\n}"),
                "Expected indentation of 1 tab",
                (3, 4),
            ),
        ];
        let mut tester = Tester::new(SCSS_NAME, json!(["tab"]), pass, fail);
        tester = tester.with_custom_syntax("postcss-scss");
        tester = tester.with_fix(true);
        tester.test();
    }

    // Upstream: lib/syntaxes/scss/rules/indentation/index.test.ts (group 7), config ["tab"].
    #[test]
    fn scss_group_7() {
        let pass: &[&str] = &["a {\n\t@include m\n}"];
        let fail: Vec<FailCase> = vec![
            reject_line(
                "a {\n\t@include m\n\t\t}",
                Some("a {\n\t@include m\n}"),
                "Expected indentation of 0 tabs",
                (3, 3),
            ),
            reject_line(
                "a {\n\t@include m\n\t// c\n\t\t}",
                Some("a {\n\t@include m\n\t// c\n}"),
                "Expected indentation of 0 tabs",
                (4, 3),
            ),
        ];
        let mut tester = Tester::new(SCSS_NAME, json!(["tab"]), pass, fail);
        tester = tester.with_custom_syntax("postcss-scss");
        tester = tester.with_fix(true);
        tester.test();
    }

    // Upstream: lib/syntaxes/scss/rules/indentation/index.test.ts (group 8), config ["tab"].
    #[test]
    fn scss_group_8() {
        let pass: &[&str] = &[];
        let fail: Vec<FailCase> = vec![
            reject_line(
                "a {\n\tcolor: pink // c\n\t\t\t;\n}",
                Some("a {\n\tcolor: pink // c\n\t;\n}"),
                "Expected indentation of 1 tab",
                (3, 4),
            ),
            reject_line(
                "a {\n\t$v: 1\n\t\t\t;\n}",
                Some("a {\n\t$v: 1\n\t;\n}"),
                "Expected indentation of 1 tab",
                (3, 4),
            ),
            reject_line(
                "a {\n\t@include m\n;\n}",
                Some("a {\n\t@include m\n\t;\n}"),
                "Expected indentation of 1 tab",
                (3, 1),
            ),
        ];
        let mut tester = Tester::new(SCSS_NAME, json!(["tab"]), pass, fail);
        tester = tester.with_custom_syntax("postcss-scss");
        tester = tester.with_fix(true);
        tester.test();
    }

    // Upstream: lib/syntaxes/scss/rules/indentation/index.test.ts (group 9), config ["tab"].
    #[test]
    fn scss_group_9() {
        let pass: &[&str] = &[];
        let fail: Vec<FailCase> = vec![reject_line(
            "a {\n\t$b: // c\n1px;\n}",
            Some("a {\n\t$b: // c\n\t\t1px;\n}"),
            "Expected indentation of 2 tabs",
            (3, 1),
        )];
        let mut tester = Tester::new(SCSS_NAME, json!(["tab"]), pass, fail);
        tester = tester.with_custom_syntax("postcss-scss");
        tester = tester.with_fix(true);
        tester.test();
    }

    // Upstream: lib/syntaxes/scss/rules/indentation/index.test.ts (group 10), config ["tab"].
    #[test]
    fn scss_group_10() {
        let pass: &[&str] = &[];
        let fail: Vec<FailCase> = vec![
            reject_line(
                "a {\n\tfont-#{\n$s}:\n\t\t1px;\n}",
                Some("a {\n\tfont-#{\n\t\t$s}:\n\t\t1px;\n}"),
                "Expected indentation of 2 tabs",
                (3, 1),
            ),
            reject_starts(
                "a {\n\tfont-#{\n$s}: 1px\n2px;\n}",
                Some("a {\n\tfont-#{\n\t\t$s}: 1px\n\t\t2px;\n}"),
                vec![
                    ("Expected indentation of 2 tabs", (3, 1)),
                    ("Expected indentation of 2 tabs", (4, 1)),
                ],
            ),
            reject_starts(
                "a {\n\t#{\n$s}-font: 1px\n2px;\n}",
                Some("a {\n\t#{\n\t\t$s}-font: 1px\n\t\t2px;\n}"),
                vec![
                    ("Expected indentation of 2 tabs", (3, 1)),
                    ("Expected indentation of 2 tabs", (4, 1)),
                ],
            ),
            reject_starts(
                "a {\n\tfont-#{\n$s\n}: 1px\n2px;\n}",
                Some("a {\n\tfont-#{\n\t\t$s\n\t\t}: 1px\n\t\t2px;\n}"),
                vec![
                    ("Expected indentation of 2 tabs", (3, 1)),
                    ("Expected indentation of 2 tabs", (4, 1)),
                    ("Expected indentation of 2 tabs", (5, 1)),
                ],
            ),
        ];
        let mut tester = Tester::new(SCSS_NAME, json!(["tab"]), pass, fail);
        tester = tester.with_custom_syntax("postcss-scss");
        tester = tester.with_fix(true);
        tester.test();
    }

    // Upstream: lib/syntaxes/scss/rules/indentation/index.test.ts (group 11), config ["tab"].
    #[test]
    fn scss_group_11() {
        let pass: &[&str] = &[];
        let fail: Vec<FailCase> = vec![
            reject_line(
                "a {\n\tfont-#{\n$s}: 1px;\n}",
                Some("a {\n\tfont-#{\n\t\t$s}: 1px;\n}"),
                "Expected indentation of 2 tabs",
                (3, 1),
            ),
            reject_line(
                "a {\n\tfont-#{$s\n}: 1px;\n}",
                Some("a {\n\tfont-#{$s\n\t\t}: 1px;\n}"),
                "Expected indentation of 2 tabs",
                (3, 1),
            ),
        ];
        let mut tester = Tester::new(SCSS_NAME, json!(["tab"]), pass, fail);
        tester = tester.with_custom_syntax("postcss-scss");
        tester = tester.with_fix(true);
        tester.test();
    }
}
