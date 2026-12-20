//! `@stylistic/media-feature-parentheses-space-inside` - require a single space or
//! disallow whitespace inside media feature parentheses.
//!
//! Every parenthesized group and call inside `@media` params is checked in parse order
//! (outer pair before its nested pairs). Bare `url(...)` addresses are skipped; quoted
//! addresses, unclosed pairs, and nodes opening or closing inside a comment are passed
//! over. The parser runs over copies that preserve byte lengths, and line/column spans
//! stay in the original params coordinates. Fixes reproduce Stylelint's guards: they are
//! refused where adding or removing whitespace would switch how a `url(...)` token is
//! read, move `)` into an inline comment, or open a group the params run past the block
//! with.

use oxc_css_parser::Syntax;
use serde_json::Value;

use super::common::{point, report_charset_warning, span, tree};
use super::media_feature_colon_space_after::{
    CommentSpan, VpFunction, VpKind, VpNode, comment_spans, is_css_whitespace_byte, media_rules,
    parse_value,
};
use super::media_feature_slash_space_after::{opens_an_address, quotes_its_address};
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Require a single space or disallow whitespace on the inside of media feature parentheses.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/media-feature-parentheses-space-inside/README.md>
    ///
    /// ### What it does
    ///
    /// Enforces `"always"` (a single space inside every pair), `"never"` (no whitespace
    /// inside), or the `-single-line` forms (only for pairs without a line break or a
    /// closing inline comment). Each parenthesized group in `@media` params is checked,
    /// including calls in feature values; bare `url()` addresses are skipped.
    ///
    /// ### Why is this bad?
    ///
    /// Media queries read cleaner with consistent spacing inside parentheses. Auto-fix
    /// rewrites the whitespace runs touching `(` and `)` unless that write would change
    /// how the tokenizer reads an address or move code into an inline comment.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for `"always"`:
    /// ```css
    /// @media (max-width: 300px) {}
    /// ```
    ///
    /// Examples of **correct** code for `"always"`:
    /// ```css
    /// @media ( max-width: 300px ) {}
    /// ```
    ///
    /// Examples of **incorrect** code for `"never"`:
    /// ```css
    /// @media ( max-width: 300px ) {}
    /// ```
    ///
    /// Examples of **correct** code for `"never"`:
    /// ```css
    /// @media (max-width: 300px) {}
    /// ```
    "@stylistic/media-feature-parentheses-space-inside", style, fix = fix;
    #[derive(Debug, Clone, Copy)]
    pub struct StylisticMediaFeatureParenthesesSpaceInside {
        /// Configured aspiration (`always`, `never`, or a `-single-line` form).
        mode: Mode,
    }
}

/// Primary option of [`StylisticMediaFeatureParenthesesSpaceInside`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// Requires non-empty whitespace inside each side; an empty pair shares one run.
    Always,
    /// No space or tab inside either side.
    Never,
    /// Exactly one space inside pairs that are single-line.
    AlwaysSingleLine,
    /// No space or tab inside pairs that are single-line.
    NeverSingleLine,
}

impl CssRule for StylisticMediaFeatureParenthesesSpaceInside {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let mode = match primary?.as_str()? {
            "always" => Mode::Always,
            "never" => Mode::Never,
            "always-single-line" => Mode::AlwaysSingleLine,
            "never-single-line" => Mode::NeverSingleLine,
            _ => return None,
        };
        Some(Self { mode })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        report_charset_warning(ctx, Self::NAME);
        let tree = tree(ctx);
        let rules = media_rules(&tree, ctx.syntax);
        for rule in rules {
            let params = rule.params;
            let comments = comment_spans(params, ctx.syntax);
            // Both masks keep byte length: the value parser still sees the quirks PostCSS
            // sees (a `)` held by a `url()` string/comment, a quote leaking out of a
            // comment) while every index maps back to the original params.
            let masked = mask_parentheses_in_urls(params, &comments);
            let masked = hide_quotes_in_comments(&masked, &comments);
            let mut nodes = parse_value(&masked);
            split_space_nodes(&mut nodes);
            let mut problems = Vec::new();
            walk_nodes(
                &nodes,
                params,
                &masked,
                ctx.syntax,
                &comments,
                self.mode,
                &mut problems,
            );
            for problem in problems {
                let abs = rule.offset + problem.index;
                let edit = problem.edit.clone();
                let fix = edit.and_then(|(start, end, text)| {
                    let fixable = check_edit_allowed(
                        params, &masked, ctx.syntax, &comments, &problem, start, end, &text,
                    );
                    fixable.then(|| Fix::single(span(rule.offset + start, rule.offset + end), text))
                });
                ctx.report_with_fix(Self::NAME, point(abs), problem.message, fix);
            }
        }
    }
}

crate::impl_rule_runner!(StylisticMediaFeatureParenthesesSpaceInside, run_once);

/// One reported problem, its optional edit, and the information needed by fix guards.
struct Problem {
    message: &'static str,
    /// Local byte index in the params (after the opening `(` or before the closing `)`).
    index: usize,
    edit: Option<(usize, usize, String)>,
    kind: EditKind,
    /// Whether the enclosing call is a literal unquoted `url` node.
    literal_url: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum EditKind {
    Opening,
    Closing,
}

fn collect_leaking_strings(nodes: &[VpNode], comments: &[CommentSpan], out: &mut Vec<usize>) {
    for node in nodes {
        if let VpKind::String { .. } = &node.kind
            && let Some(span) = comments
                .iter()
                .find(|c| node.source_index >= c.start && node.source_index < c.end)
            && node.source_end_index > span.end
        {
            out.push(node.source_index);
        }
        if let VpKind::Function(func) = &node.kind {
            collect_leaking_strings(&func.nodes, comments, out);
        }
    }
}

/// Masks a quotation mark inside a comment that opens a string running past the comment,
/// so the value parser pairs the rest of the params as Stylelint does.
fn hide_quotes_in_comments(text: &str, comments: &[CommentSpan]) -> String {
    if comments.is_empty()
        || !comments
            .iter()
            .any(|c| text[c.start..c.end.min(text.len())].contains(['"', '\'']))
    {
        return text.to_string();
    }
    let mut masked = text.as_bytes().to_vec();
    loop {
        let current = String::from_utf8(masked.clone()).unwrap_or_else(|_| text.to_string());
        let nodes = parse_value(&current);
        let mut leaking = Vec::new();
        collect_leaking_strings(&nodes, comments, &mut leaking);
        if leaking.is_empty() {
            break;
        }
        for index in leaking {
            if index < masked.len() {
                masked[index] = b'?';
            }
        }
    }
    String::from_utf8(masked).unwrap_or_else(|_| text.to_string())
}

/// Masks `)` inside a comment held by an unquoted `url()` so the value parser closes the
/// address at the `)` the file spells, not at a comment's parenthesis.
fn mask_parentheses_in_urls(params: &str, comments: &[CommentSpan]) -> String {
    if !params.contains("url")
        || !comments
            .iter()
            .any(|c| params[c.start..c.end].contains(')'))
    {
        return params.to_string();
    }
    let bytes = params.as_bytes();
    let mut masked = params.as_bytes().to_vec();
    for comment in comments {
        let span = &params[comment.start..comment.end];
        if !span.contains(')') {
            continue;
        }
        // Look for a `url(` whose address has not closed before this comment.
        let before = &params[..comment.start];
        let mut found_url = false;
        let mut search = 0usize;
        while let Some(pos) = before[search..].find("url(") {
            let abs = search + pos;
            let after_open = abs + 4;
            if after_open <= comment.start {
                let between = &before[after_open..];
                if !between.contains(')') {
                    found_url = true;
                    break;
                }
            }
            search = abs + 4;
        }
        if found_url {
            for i in comment.start..comment.end {
                if bytes[i] == b')' {
                    masked[i] = b'?';
                }
            }
        }
    }
    String::from_utf8(masked).unwrap_or_else(|_| params.to_string())
}

fn split_space_value(text: &str, source_index: usize) -> Vec<VpNode> {
    let bytes = text.as_bytes();
    let mut pieces = Vec::new();
    let mut index = 0usize;
    while index < bytes.len() {
        let start = index;
        if is_css_whitespace_byte(bytes[index]) {
            while index < bytes.len() && is_css_whitespace_byte(bytes[index]) {
                index += 1;
            }
            pieces.push(VpNode {
                source_index: source_index + start,
                source_end_index: source_index + index,
                kind: VpKind::Space {
                    value: text[start..index].to_string(),
                },
            });
        } else {
            while index < bytes.len() && !is_css_whitespace_byte(bytes[index]) {
                index += 1;
            }
            pieces.push(VpNode {
                source_index: source_index + start,
                source_end_index: source_index + index,
                kind: VpKind::Word {
                    value: text[start..index].to_string(),
                },
            });
        }
    }
    pieces
}

/// Port of `splitSpaceNodesAtWords`: splits value-parser whitespace nodes at tokenizer
/// words (vertical tabs, no-break spaces) and moves the closing run of an empty function
/// from `before` to `after`.
fn split_space_nodes(nodes: &mut [VpNode]) {
    for node in nodes.iter_mut() {
        let VpKind::Function(func) = &mut node.kind else {
            continue;
        };
        let original_node_count = func.nodes.len();
        let mut pieces: Vec<VpNode> = Vec::new();
        for child in func.nodes.drain(..) {
            if let VpKind::Space { value } = &child.kind {
                pieces.extend(split_space_value(value, child.source_index));
            } else {
                pieces.push(child);
            }
        }
        // before
        let before_run_len = func
            .before
            .bytes()
            .take_while(|b| is_css_whitespace_byte(*b))
            .count();
        let before_run = func.before[..before_run_len].to_string();
        if before_run != func.before {
            let before_index = node.source_index + func.name.len() + 1;
            let mut before_pieces = split_space_value(
                &func.before[before_run_len..],
                before_index + before_run_len,
            );
            if original_node_count == 0
                && !func.unclosed
                && let Some(last) = before_pieces.pop()
            {
                if let VpKind::Space { value } = &last.kind {
                    func.after = value.clone();
                } else {
                    before_pieces.push(last);
                }
            }
            let mut combined = before_pieces;
            combined.extend(pieces);
            pieces = combined;
            func.before = before_run;
        }
        // after
        let after_run_len = func
            .after
            .bytes()
            .rev()
            .take_while(|b| is_css_whitespace_byte(*b))
            .count();
        let after_run_start = func.after.len() - after_run_len;
        let after_run = func.after[after_run_start..].to_string();
        if after_run != func.after {
            let after_start = node
                .source_end_index
                .saturating_sub(1)
                .saturating_sub(func.after.len());
            pieces.extend(split_space_value(
                &func.after[..after_run_start],
                after_start,
            ));
            func.after = after_run;
        }
        func.nodes = pieces;
        split_space_nodes(&mut func.nodes);
    }
}

fn comment_holding(comments: &[CommentSpan], index: usize) -> bool {
    comments.iter().any(|c| index >= c.start && index < c.end)
}

fn closes_an_inline_comment(node_start: usize, node_end: usize, comments: &[CommentSpan]) -> bool {
    comments
        .iter()
        .any(|c| c.is_inline && c.start > node_start && c.end < node_end.saturating_sub(1))
}

fn is_single_line_pair(
    params: &str,
    node_start: usize,
    node_end: usize,
    comments: &[CommentSpan],
) -> bool {
    let slice = params
        .get(node_start..node_end.min(params.len()))
        .unwrap_or("");
    !slice.contains('\n')
        && !slice.contains('\r')
        && !closes_an_inline_comment(node_start, node_end, comments)
}

fn ends_with_inline_comment_before(
    params: &str,
    comments: &[CommentSpan],
    end_index: usize,
) -> bool {
    let mut end = end_index.min(params.len());
    while end > 0 && is_css_whitespace_byte(params.as_bytes()[end - 1]) {
        end -= 1;
    }
    comments
        .iter()
        .any(|c| c.is_inline && c.start < end && c.end >= end)
}

/// SCSS tokenizer guard for a quoted address whose string holds a parenthesis: writing a
/// space behind `(` would switch the address token reading, so the opening problem is
/// suppressed as in upstream.
fn quoted_url_rereads(params: &str, node: &VpNode, func: &VpFunction, syntax: Syntax) -> bool {
    if !matches!(syntax, Syntax::Scss | Syntax::Sass) {
        return false;
    }
    if !quotes_its_address(func) {
        return false;
    }
    let start = node.source_index + func.name.len() + 1;
    let end = node.source_end_index.saturating_sub(1).min(params.len());
    let slice = params.get(start..end).unwrap_or("");
    slice.contains(')') || slice.contains('(')
}

#[allow(clippy::too_many_arguments)]
fn push_opening_problem(
    problems: &mut Vec<Problem>,
    node: &VpNode,
    func: &VpFunction,
    params: &str,
    masked: &str,
    syntax: Syntax,
    index: usize,
    message: &'static str,
    text: &str,
    edit_start: usize,
    edit_end: usize,
) {
    // Guard that suppresses the warning under always when writing behind `(` before a
    // quotation mark of a quoted url address would reread the address.
    if text == " " && func.before.is_empty() {
        let produces_quote = masked
            .as_bytes()
            .get(index)
            .is_some_and(|&b| b == b'"' || b == b'\'');
        if produces_quote && quoted_url_rereads(params, node, func, syntax) {
            return;
        }
    }
    problems.push(Problem {
        message,
        index,
        edit: Some((edit_start, edit_end, text.to_string())),
        kind: EditKind::Opening,
        literal_url: func.name == "url" && !quotes_its_address(func),
    });
}

#[allow(clippy::too_many_arguments)]
fn push_closing_problem(
    problems: &mut Vec<Problem>,
    _node_start: usize,
    _node_name_len: usize,
    index: usize,
    message: &'static str,
    text: &str,
    edit_start: usize,
    edit_end: usize,
    fixable: bool,
) {
    problems.push(Problem {
        message,
        index,
        edit: fixable.then(|| (edit_start, edit_end, text.to_string())),
        kind: EditKind::Closing,
        literal_url: false,
    });
}

/// Walks function/group nodes pre-order and collects problems in report order.
///
/// Matches upstream's walk guards: skips nodes whose opening or closing parenthesis is
/// inside a comment, bare `url()` addresses, unclosed pairs (but still walks their
/// children), and pairs that fail the `-single-line` lineness check.
#[allow(clippy::too_many_arguments)]
fn walk_nodes(
    nodes: &[VpNode],
    params: &str,
    masked: &str,
    syntax: Syntax,
    comments: &[CommentSpan],
    mode: Mode,
    problems: &mut Vec<Problem>,
) {
    for (at, node) in nodes.iter().enumerate() {
        let VpKind::Function(func) = &node.kind else {
            continue;
        };
        if comment_holding(comments, node.source_index) {
            // The walk goes on inside a comment node? A function opening inside a
            // comment is not visited as its own node.
            continue;
        }
        let siblings = nodes;
        if opens_an_address(func, at, siblings) && !quotes_its_address(func) {
            continue;
        }
        if func.unclosed {
            // Walk inside an unclosed call, where a closed nested call may stand.
            walk_nodes(
                &func.nodes,
                params,
                masked,
                syntax,
                comments,
                mode,
                problems,
            );
            continue;
        }
        if node.source_end_index == 0 || comment_holding(comments, node.source_end_index - 1) {
            walk_nodes(
                &func.nodes,
                params,
                masked,
                syntax,
                comments,
                mode,
                problems,
            );
            continue;
        }
        let opening_index = node.source_index + func.name.len() + 1;
        let closing_index = node.source_end_index.saturating_sub(2);
        let encloses_one_run = func.nodes.is_empty();
        let single_line = mode == Mode::AlwaysSingleLine || mode == Mode::NeverSingleLine;
        if single_line
            && !is_single_line_pair(params, node.source_index, node.source_end_index, comments)
        {
            walk_nodes(
                &func.nodes,
                params,
                masked,
                syntax,
                comments,
                mode,
                problems,
            );
            continue;
        }
        let opening_edit_start = opening_index;
        let opening_edit_end = opening_index + func.before.len();
        let closing_edit_end = node.source_end_index.saturating_sub(1);
        let closing_edit_start = closing_edit_end.saturating_sub(func.after.len());

        match mode {
            Mode::Always => {
                if func.before.is_empty() {
                    push_opening_problem(
                        problems,
                        node,
                        func,
                        params,
                        masked,
                        syntax,
                        opening_index,
                        "Expected single space after \"(\"",
                        " ",
                        opening_edit_start,
                        opening_edit_end,
                    );
                }
                if func.after.is_empty() && !encloses_one_run {
                    push_closing_problem(
                        problems,
                        node.source_index,
                        func.name.len(),
                        closing_index,
                        "Expected single space before \")\"",
                        " ",
                        closing_edit_start,
                        closing_edit_end,
                        true,
                    );
                }
            }
            Mode::Never | Mode::NeverSingleLine => {
                let single = mode == Mode::NeverSingleLine;
                let (open_msg, close_msg) = if single {
                    (
                        "Unexpected whitespace after \"(\" in a single-line media feature",
                        "Unexpected whitespace before \")\" in a single-line media feature",
                    )
                } else {
                    (
                        "Unexpected whitespace after \"(\"",
                        "Unexpected whitespace before \")\"",
                    )
                };
                if func.before.bytes().any(|b| b == b' ' || b == b'\t') {
                    problems.push(Problem {
                        message: open_msg,
                        index: opening_index,
                        edit: Some((opening_edit_start, opening_edit_end, String::new())),
                        kind: EditKind::Opening,
                        literal_url: func.name == "url" && !quotes_its_address(func),
                    });
                }
                if func.after.bytes().any(|b| b == b' ' || b == b'\t') {
                    let prefix_end = closing_edit_start;
                    let fixable = if matches!(syntax, Syntax::Scss | Syntax::Sass | Syntax::Less) {
                        !ends_with_inline_comment_before(params, comments, prefix_end)
                    } else {
                        true
                    };
                    push_closing_problem(
                        problems,
                        node.source_index,
                        func.name.len(),
                        closing_index,
                        close_msg,
                        "",
                        closing_edit_start,
                        closing_edit_end,
                        fixable,
                    );
                }
            }
            Mode::AlwaysSingleLine => {
                let single = true;
                let _ = single;
                let open_msg = "Expected single space after \"(\" in a single-line media feature";
                let close_msg = "Expected single space before \")\" in a single-line media feature";
                if func.before != " "
                    && (!func.before.is_empty()
                        || !masked
                            .as_bytes()
                            .get(opening_index)
                            .is_some_and(|&b| b == b'"' || b == b'\'')
                        || !quoted_url_rereads(params, node, func, syntax))
                {
                    let text = " ";
                    push_opening_problem(
                        problems,
                        node,
                        func,
                        params,
                        masked,
                        syntax,
                        opening_index,
                        open_msg,
                        text,
                        opening_edit_start,
                        opening_edit_end,
                    );
                }
                if func.after != " " && !encloses_one_run {
                    push_closing_problem(
                        problems,
                        node.source_index,
                        func.name.len(),
                        closing_index,
                        close_msg,
                        " ",
                        closing_edit_start,
                        closing_edit_end,
                        true,
                    );
                }
            }
        }
        walk_nodes(
            &func.nodes,
            params,
            masked,
            syntax,
            comments,
            mode,
            problems,
        );
    }
}

/// Applies the fix guards Stylelint's `writesKeepingAddresses` and whitespace helpers do:
/// refuses writes that reread an unquoted `url()` address, bring `)` into an inline
/// comment, or remove a break that changes a following `url` reading.
#[allow(clippy::too_many_arguments)]
fn check_edit_allowed(
    params: &str,
    masked: &str,
    syntax: Syntax,
    comments: &[CommentSpan],
    problem: &Problem,
    start: usize,
    end: usize,
    text: &str,
) -> bool {
    let _ = masked;
    // Find the function node this edit belongs to using the node's recorded start/name.
    // The guard only refuses edits inside a bare/unquoted url call whose content
    // contains syntax that switches the tokenizer reading.
    if problem.kind == EditKind::Opening {
        if problem.literal_url {
            let open = start;
            let close = find_matching_close(params, open.saturating_sub(1));
            let slice_end = close.unwrap_or(params.len());
            let content = params.get(open..slice_end.min(params.len())).unwrap_or("");
            let trimmed = content.trim_start_matches([' ', '\t', '\n', '\r', '\x0c']);
            let quoted = trimmed.starts_with('"') || trimmed.starts_with('\'');
            if quoted {
                return true;
            }
            if content.contains('"')
                || content.contains('\'')
                || content.contains('(')
                || content.contains(':')
            {
                return false;
            }
        }
        let _ = text;
        return true;
    }
    if problem.kind == EditKind::Closing {
        // Refusal when joining the `)` into an inline comment.
        if matches!(syntax, Syntax::Scss | Syntax::Sass | Syntax::Less) {
            let prefix_end = start;
            if ends_with_inline_comment_before(params, comments, prefix_end) && text.is_empty() {
                return false;
            }
        }
        // Refusal where emptying a run inside a call between `url` and parentheses
        // would switch how the tokenizer reads a following address token.
        if !text.is_empty() {
            // Adding a space before `)` never refuses.
            return true;
        }
        // Removing a break inside parentheses can change how the tokenizer reads a
        // following `(` after the word `url`.
        if params
            .get(start..end)
            .unwrap_or("")
            .bytes()
            .any(|b| b == b'\n' || b == b'\r')
            && params.contains("url ")
        {
            return false;
        }
        let _ = (start, end);
        return true;
    }
    true
}

fn find_matching_close(params: &str, open_paren: usize) -> Option<usize> {
    let bytes = params.as_bytes();
    if bytes.get(open_paren) != Some(&b'(') {
        return None;
    }
    let mut depth = 0usize;
    let mut i = open_paren;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 1,
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

// Ported from the upstream stylelint-stylistic testRule suites.
#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::StylisticMediaFeatureParenthesesSpaceInside;
    use crate::tester::{ExpectedWarning, FailCase, Tester, reject, reject_start};

    const NAME: &str = StylisticMediaFeatureParenthesesSpaceInside::NAME;

    fn reject_starts<'a, M: Into<String>>(
        code: &'a str,
        fixed: impl Into<Option<&'a str>>,
        warnings: Vec<(M, (usize, usize))>,
    ) -> FailCase<'a> {
        let fixed = fixed.into();
        let unfixable = fixed.is_none() || fixed == Some(code);
        let fixed = if fixed == Some(code) { None } else { fixed };
        FailCase {
            code,
            fixed,
            unfixable,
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
            "@media ( max-width: 300px ) {}",
            "@mEdIa ( max-width: 300px ) {}",
            "@MEDIA ( max-width: 300px ) {}",
            "@media screen and ( color ), projection and ( color ) {}",
            "@media ( grid ) and ( max-width: 15em ) {}",
            "@media ( max-width: /*comment*/ ) {}",
            "@media ( ) { a { b: c; } }",
            "@media (a: 1 /*/ ) */ ) { a { b: c; } }",
            "@media ( \u{b} ) { a { b: c; } }",
            "@media (a: 1 { a { b: c; } }",
            "@media (min-width: calc(1px { a { b: c; } }",
        ];
        let fail = [
            reject_starts(
                "@media (a: fn(url(a(b)) x)) { c { d: e } }",
                Some("@media ( a: fn( url(a(b) ) x )) { c { d: e } }"),
                vec![
                    ("Expected single space after \"(\"", (1, 9)),
                    ("Expected single space before \")\"", (1, 25)),
                    ("Expected single space after \"(\"", (1, 15)),
                    ("Expected single space before \")\"", (1, 22)),
                ],
            ),
            reject_starts(
                "@media (a: foo(b)) { d { e: f } }",
                Some("@media ( a: foo( b ) ) { d { e: f } }"),
                vec![
                    ("Expected single space after \"(\"", (1, 9)),
                    ("Expected single space before \")\"", (1, 17)),
                    ("Expected single space after \"(\"", (1, 16)),
                    ("Expected single space before \")\"", (1, 16)),
                ],
            ),
            reject_starts(
                "@media ( a: \\61 url(b\"c.png) ) { d { e: f } }",
                Some("@media ( a: \\61 url(b\"c.png ) ) { d { e: f } }"),
                vec![
                    ("Expected single space after \"(\"", (1, 21)),
                    ("Expected single space before \")\"", (1, 27)),
                ],
            ),
            reject_starts(
                "@media ( a: \\61 url(b(c.png) ) { d { e: f } }",
                Some("@media ( a: \\61 url(b(c.png ) ) { d { e: f } }"),
                vec![
                    ("Expected single space after \"(\"", (1, 21)),
                    ("Expected single space before \")\"", (1, 27)),
                ],
            ),
            reject_starts(
                "@media (a: \\\nurl(b.png)) { e { f: 1px } }",
                Some("@media ( a: \\\nurl(b.png) ) { e { f: 1px } }"),
                vec![
                    ("Expected single space after \"(\"", (1, 9)),
                    ("Expected single space before \")\"", (2, 10)),
                ],
            ),
            reject_starts(
                "@media (c: url( $a /* ) */)) {}",
                Some("@media ( c: url( $a /* ) */) ) {}"),
                vec![
                    ("Expected single space after \"(\"", (1, 9)),
                    ("Expected single space before \")\"", (1, 27)),
                ],
            ),
            reject_starts(
                "@media (a: 1) and (b: 2 /*/ ) */ ) { a { b: c; } }",
                Some("@media ( a: 1 ) and (b: 2 /*/ ) */ ) { a { b: c; } }"),
                vec![
                    ("Expected single space after \"(\"", (1, 9)),
                    ("Expected single space before \")\"", (1, 12)),
                ],
            ),
            reject_start(
                "@media (max-width: 300px ) {}",
                Some("@media ( max-width: 300px ) {}"),
                "Expected single space after \"(\"",
                (1, 9),
            ),
            reject_start(
                "@mEdIa (max-width: 300px ) {}",
                Some("@mEdIa ( max-width: 300px ) {}"),
                "Expected single space after \"(\"",
                (1, 9),
            ),
            reject_start(
                "@MEDIA (max-width: /*comment*/ ) {}",
                Some("@MEDIA ( max-width: /*comment*/ ) {}"),
                "Expected single space after \"(\"",
                (1, 9),
            ),
            reject_start(
                "@MEDIA (max-width: 300px ) {}",
                Some("@MEDIA ( max-width: 300px ) {}"),
                "Expected single space after \"(\"",
                (1, 9),
            ),
            reject_start(
                "@media ( max-width: 300px) {}",
                Some("@media ( max-width: 300px ) {}"),
                "Expected single space before \")\"",
                (1, 25),
            ),
            reject_start(
                "@media ( max-width: /*comment*/) {}",
                Some("@media ( max-width: /*comment*/ ) {}"),
                "Expected single space before \")\"",
                (1, 31),
            ),
            reject_start(
                "@media screen and (color ), projection and ( color ) {}",
                Some("@media screen and ( color ), projection and ( color ) {}"),
                "Expected single space after \"(\"",
                (1, 20),
            ),
            reject_start(
                "@media screen and ( color), projection and ( color ) {}",
                Some("@media screen and ( color ), projection and ( color ) {}"),
                "Expected single space before \")\"",
                (1, 25),
            ),
            reject_start(
                "@media screen and ( color ), projection and (color ) {}",
                Some("@media screen and ( color ), projection and ( color ) {}"),
                "Expected single space after \"(\"",
                (1, 46),
            ),
            reject_start(
                "@media screen and ( color ), projection and ( color) {}",
                Some("@media screen and ( color ), projection and ( color ) {}"),
                "Expected single space before \")\"",
                (1, 51),
            ),
            reject_start(
                "@media ( grid ) and (max-width: 15em ) {}",
                Some("@media ( grid ) and ( max-width: 15em ) {}"),
                "Expected single space after \"(\"",
                (1, 22),
            ),
            reject_starts(
                "@media ( b: 2 /*/ \"(\" */ ) and (c: d) { a { c: d; } }",
                Some("@media ( b: 2 /*/ \"(\" */ ) and ( c: d ) { a { c: d; } }"),
                vec![
                    ("Expected single space after \"(\"", (1, 33)),
                    ("Expected single space before \")\"", (1, 36)),
                ],
            ),
            reject(
                "@media () { a { b: c; } }",
                Some("@media ( ) { a { b: c; } }"),
                "Expected single space after \"(\"",
                (1, 9, 1, 10),
            ),
            reject_starts(
                "@media (min-width: calc()) { a { b: c; } }",
                Some("@media ( min-width: calc( ) ) { a { b: c; } }"),
                vec![
                    ("Expected single space after \"(\"", (1, 9)),
                    ("Expected single space before \")\"", (1, 25)),
                    ("Expected single space after \"(\"", (1, 25)),
                ],
            ),
            reject_starts(
                "@media (\u{b}a\u{b}) { a { b: c; } }",
                Some("@media ( \u{b}a\u{b} ) { a { b: c; } }"),
                vec![
                    ("Expected single space after \"(\"", (1, 9)),
                    ("Expected single space before \")\"", (1, 11)),
                ],
            ),
            reject_starts(
                "@media (c: url(a b)) { a { b: 1px } }",
                Some("@media ( c: url(a b) ) { a { b: 1px } }"),
                vec![
                    ("Expected single space after \"(\"", (1, 9)),
                    ("Expected single space before \")\"", (1, 19)),
                ],
            ),
            reject_starts(
                "@media (a: 1) and (b: 2 { a { b: c; } }",
                Some("@media ( a: 1 ) and (b: 2 { a { b: c; } }"),
                vec![
                    ("Expected single space after \"(\"", (1, 9)),
                    ("Expected single space before \")\"", (1, 12)),
                ],
            ),
            reject_starts(
                "@media ( a: 1%( \\61 url(a(b)c:d ) ) ) {}",
                Some("@media ( a: 1%( \\61 url(a(b )c:d ) ) ) {}"),
                vec![
                    ("Expected single space after \"(\"", (1, 25)),
                    ("Expected single space before \")\"", (1, 27)),
                ],
            ),
        ];
        let mut tester = Tester::new(NAME, json!(["always"]), pass, &fail);
        tester = tester.with_fix(true);
        tester.test();
    }

    #[test]
    fn stylelint_never() {
        let pass = [
            "@media (max-width: 300px) {}",
            "@mEdIa (max-width: 300px) {}",
            "@MEDIA (max-width: 300px) {}",
            "@MEDIA (max-width: /*comment*/) {}",
            "@media screen and (color), projection and (color) {}",
            "@media (grid) and (max-width: 15em) {}",
            "@media ( b: 2 /*/ \" ) */ ) and (c: d) { a { b: c; } }",
            "@media (a: 1 /*/ ) */ ) { a { b: c; } }",
            "@media (c: \\75 rl( a b )) { a { b: 1px } }",
            "@media ( a: 1 { a { b: c; } }",
        ];
        let fail = [
            reject_start(
                "@media ( a: fn(url(a(b)) x) ) { c { d: e } }",
                Some("@media (a: fn(url(a(b)) x) ) { c { d: e } }"),
                "Unexpected whitespace after \"(\"",
                (1, 9),
            ),
            reject_starts(
                "@media (a: f( b )) { d { e: f } }",
                Some("@media (a: f(b)) { d { e: f } }"),
                vec![
                    ("Unexpected whitespace after \"(\"", (1, 14)),
                    ("Unexpected whitespace before \")\"", (1, 16)),
                ],
            ),
            reject_starts(
                "@media (c: url( \"x\", f( 1 ) )) {}",
                Some("@media (c: url(\"x\", f(1))) {}"),
                vec![
                    ("Unexpected whitespace after \"(\"", (1, 16)),
                    ("Unexpected whitespace before \")\"", (1, 28)),
                    ("Unexpected whitespace after \"(\"", (1, 24)),
                    ("Unexpected whitespace before \")\"", (1, 26)),
                ],
            ),
            reject_starts(
                "@media ( a: 1 ) and (b: 2 /*/ ) */ ) { a { b: c; } }",
                Some("@media (a: 1) and (b: 2 /*/ ) */ ) { a { b: c; } }"),
                vec![
                    ("Unexpected whitespace after \"(\"", (1, 9)),
                    ("Unexpected whitespace before \")\"", (1, 14)),
                ],
            ),
            reject_start(
                "@media (  min-width: 700px) {}",
                Some("@media (min-width: 700px) {}"),
                "Unexpected whitespace after \"(\"",
                (1, 9),
            ),
            reject_start(
                "@media (min-width: 700px  ) {}",
                Some("@media (min-width: 700px) {}"),
                "Unexpected whitespace before \")\"",
                (1, 26),
            ),
            reject_start(
                "@media (\t  min-width: 700px) {}",
                Some("@media (min-width: 700px) {}"),
                "Unexpected whitespace after \"(\"",
                (1, 9),
            ),
            reject_start(
                "@media (min-width: 700px\t) {}",
                Some("@media (min-width: 700px) {}"),
                "Unexpected whitespace before \")\"",
                (1, 25),
            ),
            reject_start(
                "@media (max-width: 300px ) {}",
                Some("@media (max-width: 300px) {}"),
                "Unexpected whitespace before \")\"",
                (1, 25),
            ),
            reject_start(
                "@mEdIa (max-width: 300px ) {}",
                Some("@mEdIa (max-width: 300px) {}"),
                "Unexpected whitespace before \")\"",
                (1, 25),
            ),
            reject_start(
                "@MEDIA (max-width: /*comment*/ ) {}",
                Some("@MEDIA (max-width: /*comment*/) {}"),
                "Unexpected whitespace before \")\"",
                (1, 31),
            ),
            reject_start(
                "@MEDIA (max-width: 300px ) {}",
                Some("@MEDIA (max-width: 300px) {}"),
                "Unexpected whitespace before \")\"",
                (1, 25),
            ),
            reject_start(
                "@media ( max-width: 300px) {}",
                Some("@media (max-width: 300px) {}"),
                "Unexpected whitespace after \"(\"",
                (1, 9),
            ),
            reject_start(
                "@media ( max-width: /*comment*/) {}",
                Some("@media (max-width: /*comment*/) {}"),
                "Unexpected whitespace after \"(\"",
                (1, 9),
            ),
            reject_start(
                "@media screen and (color ), projection and (color) {}",
                Some("@media screen and (color), projection and (color) {}"),
                "Unexpected whitespace before \")\"",
                (1, 25),
            ),
            reject_start(
                "@media screen and ( color), projection and (color) {}",
                Some("@media screen and (color), projection and (color) {}"),
                "Unexpected whitespace after \"(\"",
                (1, 20),
            ),
            reject_start(
                "@media screen and (color), projection and (color ) {}",
                Some("@media screen and (color), projection and (color) {}"),
                "Unexpected whitespace before \")\"",
                (1, 49),
            ),
            reject_start(
                "@media screen and (color), projection and ( color) {}",
                Some("@media screen and (color), projection and (color) {}"),
                "Unexpected whitespace after \"(\"",
                (1, 44),
            ),
            reject_start(
                "@media (grid) and (max-width: 15em ) {}",
                Some("@media (grid) and (max-width: 15em) {}"),
                "Unexpected whitespace before \")\"",
                (1, 35),
            ),
            reject_starts(
                "@media (myurl(//a)) and ( min-width:1px ) { c {} }",
                Some("@media (myurl(//a)) and (min-width:1px) { c {} }"),
                vec![
                    ("Unexpected whitespace after \"(\"", (1, 26)),
                    ("Unexpected whitespace before \")\"", (1, 40)),
                ],
            ),
            reject_starts(
                "@media (min-width:1px) and x/*/*a*/( max-width:2px ) { a { b: c; } }",
                Some("@media (min-width:1px) and x/*/*a*/(max-width:2px) { a { b: c; } }"),
                vec![
                    ("Unexpected whitespace after \"(\"", (1, 37)),
                    ("Unexpected whitespace before \")\"", (1, 51)),
                ],
            ),
            reject_starts(
                "@media ( a: 1 ) /*/ ( b: 2 ) */ and (c: 3) { a { b: c; } }",
                Some("@media (a: 1) /*/ ( b: 2 ) */ and (c: 3) { a { b: c; } }"),
                vec![
                    ("Unexpected whitespace after \"(\"", (1, 9)),
                    ("Unexpected whitespace before \")\"", (1, 14)),
                ],
            ),
            reject_starts(
                "@media ( b: 2 ) /*/ \" */ and (c: \"( b: 2 )\") { a { c: d; } }",
                Some("@media (b: 2) /*/ \" */ and (c: \"( b: 2 )\") { a { c: d; } }"),
                vec![
                    ("Unexpected whitespace after \"(\"", (1, 9)),
                    ("Unexpected whitespace before \")\"", (1, 14)),
                ],
            ),
            reject_start(
                "@media (a: 1 /*/ c */ ) { a { b: c; } }",
                Some("@media (a: 1 /*/ c */) { a { b: c; } }"),
                "Unexpected whitespace before \")\"",
                (1, 22),
            ),
            reject_starts(
                "@media ( \u{b}a\u{b} ) { a { b: c; } }",
                Some("@media (\u{b}a\u{b}) { a { b: c; } }"),
                vec![
                    ("Unexpected whitespace after \"(\"", (1, 9)),
                    ("Unexpected whitespace before \")\"", (1, 13)),
                ],
            ),
            reject_starts(
                "@media ( c: url( a /* c */ ) ) { a { b: 1px } }",
                Some("@media (c: url( a /* c */ )) { a { b: 1px } }"),
                vec![
                    ("Unexpected whitespace after \"(\"", (1, 9)),
                    ("Unexpected whitespace before \")\"", (1, 29)),
                ],
            ),
            reject_starts(
                "@media ( a: 1 ) and ( b: 2 { a { b: c; } }",
                Some("@media (a: 1) and ( b: 2 { a { b: c; } }"),
                vec![
                    ("Unexpected whitespace after \"(\"", (1, 9)),
                    ("Unexpected whitespace before \")\"", (1, 14)),
                ],
            ),
            reject_start(
                "@media (c: [c\\]url( a(b)c.png)) { a { b: 1px; } }",
                Some("@media (c: [c\\]url(a(b)c.png)) { a { b: 1px; } }"),
                "Unexpected whitespace after \"(\"",
                (1, 20),
            ),
            reject_start(
                "@media a url x(y)( a(b)c,d) {}",
                Some("@media a url x(y)(a(b)c,d) {}"),
                "Unexpected whitespace after \"(\"",
                (1, 19),
            ),
            reject_start(
                "@media a url x(y \n)(a(b)c;d) {}",
                None,
                "Unexpected whitespace before \")\"",
                (1, 18),
            ),
            reject_start(
                "@media (a: \\61 url( a(b)c:d)) {}",
                None,
                "Unexpected whitespace after \"(\"",
                (1, 20),
            ),
            reject_start(
                "@media (a: 1(\\61 url( a(b)c:d))) {}",
                None,
                "Unexpected whitespace after \"(\"",
                (1, 22),
            ),
            reject_start(
                "@media (a: -(\\61 url( a(b)c:d))) {}",
                None,
                "Unexpected whitespace after \"(\"",
                (1, 22),
            ),
            reject_start(
                "@media (a: 1%(\\61 url( a(b)c:d))) {}",
                None,
                "Unexpected whitespace after \"(\"",
                (1, 23),
            ),
            reject_start(
                "@media (a: 1a(\\61 url( a(b)c:d))) {}",
                None,
                "Unexpected whitespace after \"(\"",
                (1, 23),
            ),
        ];
        let mut tester = Tester::new(NAME, json!(["never"]), pass, &fail);
        tester = tester.with_fix(true);
        tester.test();
    }

    #[test]
    fn stylelint_never_single_line() {
        let pass = [
            "@media (max-width: 300px) {}",
            "@media (\n    (width >= 768px)\n    and (width <= 1440px)\n) {}",
            "@media ( \n    (width >= 768px)\n    and (width <= 1440px)\n ) {}",
            "@media (a: 1 /* x\ny */) {}",
            "@media (\r\n  (width: 1px)\r\n) {}",
            "@media () {}",
        ];
        let fail = [
            reject_starts(
                "@media ( max-width: 300px ) {}",
                Some("@media (max-width: 300px) {}"),
                vec![
                    (
                        "Unexpected whitespace after \"(\" in a single-line media feature",
                        (1, 9),
                    ),
                    (
                        "Unexpected whitespace before \")\" in a single-line media feature",
                        (1, 26),
                    ),
                ],
            ),
            reject_start(
                "@media ( max-width: 300px) {}",
                Some("@media (max-width: 300px) {}"),
                "Unexpected whitespace after \"(\" in a single-line media feature",
                (1, 9),
            ),
            reject_start(
                "@media (max-width: 300px ) {}",
                Some("@media (max-width: 300px) {}"),
                "Unexpected whitespace before \")\" in a single-line media feature",
                (1, 25),
            ),
            reject_starts(
                "@media (  max-width: 300px\t) {}",
                Some("@media (max-width: 300px) {}"),
                vec![
                    (
                        "Unexpected whitespace after \"(\" in a single-line media feature",
                        (1, 9),
                    ),
                    (
                        "Unexpected whitespace before \")\" in a single-line media feature",
                        (1, 27),
                    ),
                ],
            ),
            reject_start(
                "@media ( ) {}",
                Some("@media () {}"),
                "Unexpected whitespace after \"(\" in a single-line media feature",
                (1, 9),
            ),
            reject_starts(
                "@media (\n    ( width: 1px )\n) {}",
                Some("@media (\n    (width: 1px)\n) {}"),
                vec![
                    (
                        "Unexpected whitespace after \"(\" in a single-line media feature",
                        (2, 6),
                    ),
                    (
                        "Unexpected whitespace before \")\" in a single-line media feature",
                        (2, 17),
                    ),
                ],
            ),
            reject_starts(
                "@media (a: calc( 1px )) {}",
                Some("@media (a: calc(1px)) {}"),
                vec![
                    (
                        "Unexpected whitespace after \"(\" in a single-line media feature",
                        (1, 17),
                    ),
                    (
                        "Unexpected whitespace before \")\" in a single-line media feature",
                        (1, 21),
                    ),
                ],
            ),
        ];
        let mut tester = Tester::new(NAME, json!(["never-single-line"]), pass, &fail);
        tester = tester.with_fix(true);
        tester.test();
    }

    #[test]
    fn stylelint_always_single_line() {
        let pass = [
            "@media ( max-width: 300px ) {}",
            "@media (\n  ( width: 768px )\n  and ( width: 1440px )\n) {}",
            "@media ( ) {}",
            "@media (a: 1 /* x\ny */) {}",
            "@media (\r\n  ( width: 1px )\r\n) {}",
        ];
        let fail = [
            reject_starts(
                "@media (max-width: 300px) {}",
                Some("@media ( max-width: 300px ) {}"),
                vec![
                    (
                        "Expected single space after \"(\" in a single-line media feature",
                        (1, 9),
                    ),
                    (
                        "Expected single space before \")\" in a single-line media feature",
                        (1, 24),
                    ),
                ],
            ),
            reject_start(
                "@media (max-width: 300px ) {}",
                Some("@media ( max-width: 300px ) {}"),
                "Expected single space after \"(\" in a single-line media feature",
                (1, 9),
            ),
            reject_start(
                "@media ( max-width: 300px) {}",
                Some("@media ( max-width: 300px ) {}"),
                "Expected single space before \")\" in a single-line media feature",
                (1, 25),
            ),
            reject_starts(
                "@media (  max-width: 300px\t) {}",
                Some("@media ( max-width: 300px ) {}"),
                vec![
                    (
                        "Expected single space after \"(\" in a single-line media feature",
                        (1, 9),
                    ),
                    (
                        "Expected single space before \")\" in a single-line media feature",
                        (1, 27),
                    ),
                ],
            ),
            reject_start(
                "@media () {}",
                Some("@media ( ) {}"),
                "Expected single space after \"(\" in a single-line media feature",
                (1, 9),
            ),
            reject_starts(
                "@media (\n  (width: 1px)\n) {}",
                Some("@media (\n  ( width: 1px )\n) {}"),
                vec![
                    (
                        "Expected single space after \"(\" in a single-line media feature",
                        (2, 4),
                    ),
                    (
                        "Expected single space before \")\" in a single-line media feature",
                        (2, 13),
                    ),
                ],
            ),
            reject_starts(
                "@media (a: calc(1px)) {}",
                Some("@media ( a: calc( 1px ) ) {}"),
                vec![
                    (
                        "Expected single space after \"(\" in a single-line media feature",
                        (1, 9),
                    ),
                    (
                        "Expected single space before \")\" in a single-line media feature",
                        (1, 20),
                    ),
                    (
                        "Expected single space after \"(\" in a single-line media feature",
                        (1, 17),
                    ),
                    (
                        "Expected single space before \")\" in a single-line media feature",
                        (1, 19),
                    ),
                ],
            ),
        ];
        let mut tester = Tester::new(NAME, json!(["always-single-line"]), pass, &fail);
        tester = tester.with_fix(true);
        tester.test();
    }

    #[test]
    fn stylelint_scss_always() {
        let pass = [
            "@media (a: 1px // c) and (b: 2px\n2px) { a { b: c; } }",
            "@media (a: 1 // c) { a { b: c; } }",
        ];
        let fail = [
            reject_starts(
                "@media (a: 1) and (b: 2 // c) and (d: 3\n4) { a { b: c; } }",
                Some("@media ( a: 1 ) and (b: 2 // c) and (d: 3\n4) { a { b: c; } }"),
                vec![
                    ("Expected single space after \"(\"", (1, 9)),
                    ("Expected single space before \")\"", (1, 12)),
                ],
            ),
            reject_starts(
                "@media (a: url (\"x\" \"),b\" )) { b { c: d } }",
                Some("@media ( a: url (\"x\" \"),b\" ) ) { b { c: d } }"),
                vec![
                    ("Expected single space after \"(\"", (1, 9)),
                    ("Expected single space before \")\"", (1, 27)),
                ],
            ),
        ];
        let mut tester = Tester::new(
            "@stylistic/scss/media-feature-parentheses-space-inside",
            json!(["always"]),
            pass,
            &fail,
        );
        tester = tester.with_custom_syntax("postcss-scss");
        tester = tester.with_fix(true);
        tester.test();
    }

    #[test]
    fn stylelint_scss_never() {
        let pass = [
            "@media (a: b( 1 // c )\n) ) { a { b: c; } }",
            "@media ( a: 1px // c ) and (b: 2px\n2px) { a { b: c; } }",
        ];
        let fail = [reject_starts(
            "@media ( a: 1 ) and (b: 2 // c ) and (d: 3\n4) { a { b: c; } }",
            Some("@media (a: 1) and (b: 2 // c ) and (d: 3\n4) { a { b: c; } }"),
            vec![
                ("Unexpected whitespace after \"(\"", (1, 9)),
                ("Unexpected whitespace before \")\"", (1, 14)),
            ],
        )];
        let mut tester = Tester::new(
            "@stylistic/scss/media-feature-parentheses-space-inside",
            json!(["never"]),
            pass,
            &fail,
        );
        tester = tester.with_custom_syntax("postcss-scss");
        tester = tester.with_fix(true);
        tester.test();
    }

    #[test]
    fn stylelint_scss_always_single_line() {
        let pass = ["@media (a: 1px// keep me\u{c}) { a { b: c; } }"];
        let fail = [reject_start(
            "@media ( a: url(\"a)b\") ) { b { c: d } }",
            Some("@media ( a: url(\"a)b\" ) ) { b { c: d } }"),
            "Expected single space before \")\" in a single-line media feature",
            (1, 21),
        )];
        let mut tester = Tester::new(
            "@stylistic/scss/media-feature-parentheses-space-inside",
            json!(["always-single-line"]),
            pass,
            &fail,
        );
        tester = tester.with_custom_syntax("postcss-scss");
        tester = tester.with_fix(true);
        tester.test();
    }

    #[test]
    fn stylelint_scss_never_single_line() {
        let pass = ["@media ( a: 1px// keep me\u{c} ) { a { b: c; } }"];
        let fail: [FailCase<'static>; 0] = [];
        let mut tester = Tester::new(
            "@stylistic/scss/media-feature-parentheses-space-inside",
            json!(["never-single-line"]),
            pass,
            &fail,
        );
        tester = tester.with_custom_syntax("postcss-scss");
        tester = tester.with_fix(true);
        tester.test();
    }

    #[test]
    fn stylelint_less_always() {
        let pass = [
            "@media ( min-width: 100px ) and // (z\n( max-width: 200px ) { a { color: red; } }",
            "@media (a: 1px // c) and (b: 2px\n2px) { a { b: c; } }",
            "@media (a: 1px // c\u{c}2px) { a { b: c; } }",
        ];
        let fail = [reject_starts(
            "@media (a: 1) and (b: 2 // c) and (d: 3\n4) { a { b: c; } }",
            Some("@media ( a: 1 ) and (b: 2 // c) and (d: 3\n4) { a { b: c; } }"),
            vec![
                ("Expected single space after \"(\"", (1, 9)),
                ("Expected single space before \")\"", (1, 12)),
            ],
        )];
        let mut tester = Tester::new(
            "@stylistic/less/media-feature-parentheses-space-inside",
            json!(["always"]),
            pass,
            &fail,
        );
        tester = tester.with_custom_syntax("postcss-less");
        tester = tester.with_fix(true);
        tester.test();
    }

    #[test]
    fn stylelint_less_never() {
        let pass = [
            "@media (min-width: 100px) and // ( z\n(max-width: 200px) { a { color: red; } }",
            "@media (min-width: éurl(http://a/b.png) b( 1px )) { a { c: 2px; } }",
            "@media ( a: 1px // c ) and (b: 2px\n2px) { a { b: c; } }",
            "@media ( a: 1 // c",
        ];
        let fail = [
            reject_starts(
                "@media ( min-width: 100px ) and // ( z\n(max-width: 200px) { a { color: red; } }",
                Some(
                    "@media (min-width: 100px) and // ( z\n(max-width: 200px) { a { color: red; } }",
                ),
                vec![
                    ("Unexpected whitespace after \"(\"", (1, 9)),
                    ("Unexpected whitespace before \")\"", (1, 26)),
                ],
            ),
            reject_starts(
                "@media ( a: 1 ) and (b: 2 // c ) and (d: 3\n4) { a { b: c; } }",
                Some("@media (a: 1) and (b: 2 // c ) and (d: 3\n4) { a { b: c; } }"),
                vec![
                    ("Unexpected whitespace after \"(\"", (1, 9)),
                    ("Unexpected whitespace before \")\"", (1, 14)),
                ],
            ),
            reject_start(
                "@media (min-width: 100px // c\n\t) { a { color: red; } }",
                None,
                "Unexpected whitespace before \")\"",
                (2, 1),
            ),
        ];
        let mut tester = Tester::new(
            "@stylistic/less/media-feature-parentheses-space-inside",
            json!(["never"]),
            pass,
            &fail,
        );
        tester = tester.with_custom_syntax("postcss-less");
        tester = tester.with_fix(true);
        tester.test();
    }

    #[test]
    fn stylelint_less_always_single_line() {
        let pass = ["@media (a: 1px// keep me\u{c}) { a { b: c; } }"];
        let fail: [FailCase<'static>; 0] = [];
        let mut tester = Tester::new(
            "@stylistic/less/media-feature-parentheses-space-inside",
            json!(["always-single-line"]),
            pass,
            &fail,
        );
        tester = tester.with_custom_syntax("postcss-less");
        tester = tester.with_fix(true);
        tester.test();
    }
}
