//! Requires a single space or disallows whitespace inside function parentheses
//! (`@stylistic/function-parentheses-space-inside`).
//!
//! The module also exports the shared parenthesis-run helpers used by
//! `function-parentheses-newline-inside`. It parses declaration values with the same
//! `postcss-value-parser` port as the comma rules, masks unmatched quotes/URL
//! parentheses, splits non-token whitespace characters, and collects all candidate
//! fixes before applying `editsRereadAnAddress` to the whole run. A fix is refused when
//! emptying or writing a run would move code into an inline comment, open a parser
//! group, or switch how the tokenizer reads `url(` parentheses.

use serde_json::Value;

use super::common::{point, report_charset_warning, span, tree};
use super::function_comma_space_after::{
    ValueKind, ValueNode, apply_relative_edits, edits_open_no_comment, edits_reread_an_address,
    find_comment_span_at, find_comment_span_holding, hide_parentheses_in_url_strings,
    hide_quotes_in_comments, is_standard_syntax_function, moves_end_into_inline_comment,
    opens_an_address, parse_value, quotes_its_address, reading_of, split_space_nodes_at_words,
    stringify_node, walk_value,
};
use super::max_line_length::{CommentReading, CommentSpan, comment_spans};
use crate::{
    context::LintContext,
    diagnostic::{Edit, Fix},
    rules::{CssRule, scss::common::NodeKind},
    utils::is_custom_property,
};

type FixCandidate = (Option<Vec<(usize, usize, String)>>, bool);
type FixDecision = (bool, Option<Vec<(usize, usize, String)>>);

// ============================================================================
// Shared function-parentheses helpers
// ============================================================================

/// Rejects preprocessor constructs, unclosed calls, and calls whose closing `)` is
/// inside a comment the value parser cannot see; fixing those would write into text
/// that is not really the call's closing parenthesis.
pub(super) fn is_function_parsed_as_written<'a>(
    node: &ValueNode<'a>,
    index: usize,
    siblings: &'a [ValueNode<'a>],
    comments: &[CommentSpan],
) -> bool {
    if !is_standard_syntax_function(node, Some(index), Some(siblings)) {
        return false;
    }
    if node.is_unclosed() {
        return false;
    }
    let closing_index = node.source_end_index.saturating_sub(1);
    find_comment_span_at(closing_index, comments).is_none()
}

/// Single-line options ask nothing of a call whose value contains an inline comment
/// closed by a break: PostCSS counts that line break even though the raw string does not.
pub(super) fn closes_an_inline_comment(node: &ValueNode<'_>, comments: &[CommentSpan]) -> bool {
    comments.iter().any(|span| {
        span.is_inline
            && span.start > node.source_index
            && span.end < node.source_end_index.saturating_sub(1)
    })
}

pub(super) fn get_after_span(node: &ValueNode<'_>) -> (usize, usize) {
    let end = node.source_end_index.saturating_sub(1);
    let start = end.saturating_sub(node.after.len());
    (start, end)
}

/// Whitespace runs after an opening parenthesis: the combined text for checking and
/// every measured source span the fixed run must cover.
pub(super) struct OpeningRuns {
    pub before: String,
    pub first_index: usize,
    pub measured: Vec<(usize, usize)>,
}

/// Reproduces `readOpeningRuns` from stylelint-stylistic. The value parser attaches
/// whitespace before a delimiter or comment-bearing node to that node, so this walk
/// rebuilds the actual whitespace run, keeping comment overruns and the first
/// significant character index needed for the inline-comment fix guard.
pub(super) fn read_opening_runs(
    value_node: &ValueNode<'_>,
    opening_index: usize,
    decl_value: &str,
    comments: &[CommentSpan],
) -> OpeningRuns {
    let mut before = value_node.before.to_owned();
    let mut measured: Vec<(usize, usize)> =
        vec![(opening_index, opening_index + value_node.before.len())];
    let mut first_index = value_node.source_end_index.saturating_sub(1);
    let Some((_, children, _)) = value_node.function_parts() else {
        return OpeningRuns {
            before,
            first_index,
            measured,
        };
    };
    for node in children {
        if matches!(node.kind, ValueKind::Comment { .. }) {
            continue;
        }
        if let Some(span) = find_comment_span_holding(node, comments) {
            if node.source_end_index > span.end {
                let overrun = decl_value
                    .get(
                        span.end.min(decl_value.len())..node.source_end_index.min(decl_value.len()),
                    )
                    .unwrap_or("");
                let ws_len = leading_css_whitespace_len(overrun);
                before.push_str(&overrun[..ws_len]);
                measured.push((span.end, span.end + ws_len));
                if ws_len != overrun.len() {
                    first_index = span.end + ws_len;
                    break;
                }
            }
            continue;
        }
        if node.is_space() {
            if let ValueKind::Space { value } = node.kind {
                before.push_str(value);
            }
            measured.push((node.source_index, node.source_end_index));
            continue;
        }
        if node.is_div() {
            let text_index = node.source_index + node.before.len();
            if find_comment_span_at(text_index, comments).is_some() {
                let ws_len = leading_css_whitespace_len(node.before);
                before.push_str(&node.before[..ws_len]);
                measured.push((node.source_index, node.source_index + ws_len));
                if ws_len != node.before.len() {
                    first_index = node.source_index + ws_len;
                    break;
                }
                continue;
            }
        }
        first_index = node.source_index;
        break;
    }
    OpeningRuns {
        before,
        first_index,
        measured,
    }
}

/// Whitespace runs before a closing parenthesis: the combined text and measured spans.
pub(super) struct ClosingRuns {
    pub after: String,
    pub measured: Vec<(usize, usize)>,
}

/// Mirrors `readClosingRuns`: walks backward over whitespace nodes and comment-overrun
/// whitespace, stopping at the first significant node and treating inline comments as
/// the closing break that cannot be emptied by a `never` fix.
pub(super) fn read_closing_runs(
    value_node: &ValueNode<'_>,
    decl_value: &str,
    comments: &[CommentSpan],
) -> ClosingRuns {
    let mut after = value_node.after.to_owned();
    let (start, end) = get_after_span(value_node);
    let mut measured: Vec<(usize, usize)> = vec![(start, end)];
    let Some((_, children, _)) = value_node.function_parts() else {
        return ClosingRuns { after, measured };
    };
    for node in children.iter().rev() {
        if matches!(node.kind, ValueKind::Comment { .. }) {
            continue;
        }
        if let Some(span) = find_comment_span_holding(node, comments) {
            if span.is_inline {
                break;
            }
            if node.source_end_index > span.end {
                let overrun = decl_value
                    .get(
                        span.end.min(decl_value.len())..node.source_end_index.min(decl_value.len()),
                    )
                    .unwrap_or("");
                let ws_len = trailing_css_whitespace_len(overrun);
                let ws = &overrun[overrun.len() - ws_len..];
                after = format!("{ws}{after}");
                measured.insert(
                    0,
                    (
                        node.source_end_index.saturating_sub(ws_len),
                        node.source_end_index,
                    ),
                );
                if ws_len != overrun.len() {
                    break;
                }
            }
            continue;
        }
        if node.is_space() {
            if let ValueKind::Space { value } = node.kind {
                after = format!("{value}{after}");
            }
            measured.insert(0, (node.source_index, node.source_end_index));
            continue;
        }
        break;
    }
    ClosingRuns { after, measured }
}

pub(super) fn leading_css_whitespace_len(text: &str) -> usize {
    text.bytes()
        .take_while(|b| matches!(*b, b' ' | b'\t' | b'\n' | b'\r' | 0x0c))
        .count()
}

pub(super) fn trailing_css_whitespace_len(text: &str) -> usize {
    text.bytes()
        .rev()
        .take_while(|b| matches!(*b, b' ' | b'\t' | b'\n' | b'\r' | 0x0c))
        .count()
}

pub(super) fn is_single_line_text(text: &str) -> bool {
    !text.contains('\n')
}

pub(super) fn contains_line_break(text: &str) -> bool {
    text.contains('\n')
}

pub(super) fn find_first_character_index(decl_value: &str, first_index: usize) -> usize {
    let slice = decl_value
        .get(first_index.min(decl_value.len())..)
        .unwrap_or("");
    first_index + leading_css_whitespace_len(slice)
}

pub(super) fn without_ranges(text: &str, ranges: &[(usize, usize)]) -> String {
    let mut kept = String::new();
    let mut index = 0usize;
    for &(start, end) in ranges {
        let start = start.min(text.len());
        let end = end.min(text.len());
        if start < index {
            continue;
        }
        kept.push_str(&text[index..start]);
        index = end;
    }
    kept.push_str(&text[index.min(text.len())..]);
    kept
}

/// Checks whether emptying the given runs would make `character_index` part of an
/// inline comment in the edited text (closing the gap can bring `//` together).
pub(super) fn moves_into_comment(
    decl_value: &str,
    character_index: usize,
    emptied: &[(usize, usize)],
    reading: CommentReading,
) -> bool {
    let end = (character_index + 1).min(decl_value.len());
    let standing_text = decl_value.get(..end).unwrap_or("");
    let fixed_text = without_ranges(standing_text, emptied);
    moves_end_into_inline_comment(standing_text, &fixed_text, reading)
}

pub(super) fn stretches_closing_inline_comment(
    stretch: &(usize, usize),
    comments: &[CommentSpan],
) -> bool {
    comments
        .iter()
        .any(|span| span.is_inline && span.end == stretch.0)
}

pub(super) fn reaches_every_stretch(
    measured: &[(usize, usize)],
    emptied: &[(usize, usize)],
) -> bool {
    measured
        .iter()
        .all(|&(start, end)| emptied.iter().any(|&(from, to)| from <= start && to >= end))
}

/// Checks whether rewriting the run before `)` moves the closing parenthesis into an
/// inline comment; such a warning stays unfixed.
pub(super) fn moves_closing_into_comment(
    decl_value: &str,
    value_node: &ValueNode<'_>,
    reading: CommentReading,
) -> bool {
    let closing_index = value_node.source_end_index.saturating_sub(1);
    let standing_end = closing_index.min(decl_value.len());
    let standing = format!("{})", decl_value.get(..standing_end).unwrap_or(""));
    let fixed_end = closing_index
        .saturating_sub(value_node.after.len())
        .min(decl_value.len());
    let fixed = format!("{})", decl_value.get(..fixed_end).unwrap_or(""));
    moves_end_into_inline_comment(&standing, &fixed, reading)
}

pub(super) fn opening_edit(value_node: &ValueNode<'_>, text: &str) -> (usize, usize, String) {
    let start = value_node.source_index + value_node.function_name().map_or(0, str::len) + 1;
    (start, start + value_node.before.len(), text.to_owned())
}

pub(super) fn closing_parenthesis_index(value_node: &ValueNode<'_>) -> usize {
    value_node.source_end_index.saturating_sub(1)
}

pub(super) fn closing_edit(value_node: &ValueNode<'_>, text: &str) -> (usize, usize, String) {
    let end = closing_parenthesis_index(value_node);
    let start = end.saturating_sub(value_node.after.len());
    (start, end, text.to_owned())
}

/// Port of `writesGiven`/`writesKeepingAddresses`. Each candidate fix is tested
/// against the edits already accepted; the loop repeats until no more fixes can be
/// accepted, because two writes together can switch a `url(` reading that neither does
/// alone. Returns each fix's eligibility alongside its original edits.
pub(super) fn writes_keeping_addresses(
    decl_value: &str,
    candidates: &[FixCandidate],
    reading: CommentReading,
    decl_prop: &str,
) -> Vec<FixDecision> {
    let is_custom = is_custom_property(decl_prop);
    let mut given = vec![false; candidates.len()];
    let mut written: Vec<(usize, usize, String)> = Vec::new();
    let mut is_growing = true;
    while is_growing {
        is_growing = false;
        for (index, (edits, applied)) in candidates.iter().enumerate() {
            if !*applied || given[index] {
                continue;
            }
            let Some(edits) = edits else {
                continue;
            };
            let mut asked = written.clone();
            for edit in edits {
                if let Some(standing) = asked
                    .iter_mut()
                    .find(|standing| standing.0 == edit.0 && standing.1 == edit.1)
                {
                    standing.2.push_str(&edit.2);
                } else {
                    asked.push(edit.clone());
                }
            }
            if edits_reread_an_address(decl_value, &asked, reading, is_custom) {
                continue;
            }
            written = asked;
            given[index] = true;
            is_growing = true;
        }
    }
    given
        .into_iter()
        .zip(candidates.iter().map(|(edits, _)| edits.clone()))
        .collect()
}

pub(super) fn apply_edits_to_decl(
    decl_value: &str,
    problems: &[Problem],
    given: &[bool],
) -> String {
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    for (problem, &is_given) in problems.iter().zip(given.iter()) {
        if !is_given {
            continue;
        }
        let Some(write) = &problem.edits else {
            continue;
        };
        for edit in write {
            if let Some(standing) = edits
                .iter_mut()
                .find(|(start, end, _)| *start == edit.0 && *end == edit.1)
            {
                standing.2.push_str(&edit.2);
            } else {
                edits.push(edit.clone());
            }
        }
    }
    apply_relative_edits(decl_value, &edits)
}

pub(super) struct Problem {
    pub message: &'static str,
    pub index: usize,
    pub edits: Option<Vec<(usize, usize, String)>>,
}

// ============================================================================
// Rule
// ============================================================================

crate::define_oxstyle_rule! {
    /// Require a single space or disallow whitespace inside function parentheses.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/function-parentheses-space-inside/README.md>
    ///
    /// ### What it does
    ///
    /// Enforces `"always"`, `"never"`, `"always-single-line"` or `"never-single-line"`
    /// inside the parentheses of function calls. Bare `url(...)` addresses are skipped
    /// because their parentheses belong to the address; quoted `url("...")` addresses
    /// are checked as calls. Arguments-less calls are ignored.
    ///
    /// ### Why is this bad?
    ///
    /// Uneven spacing inside parentheses makes calls harder to scan. The autofix writes
    /// the requested run, except when it would move code into an inline comment, split
    /// an address token, or leave a parser group open; those warnings remain unfixed.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for `"always"`:
    /// ```css
    /// a { transform: translate(1, 1); }
    /// ```
    ///
    /// Examples of **correct** code for `"always"`:
    /// ```css
    /// a { transform: translate( 1, 1 ); }
    /// ```
    "@stylistic/function-parentheses-space-inside", style, fix = fix;
    #[derive(Debug, Clone, Copy)]
    pub struct StylisticFunctionParenthesesSpaceInside {
        /// Primary spacing option for both sides of the parentheses.
        primary: PrimaryOption,
    }
}

/// Primary option of [`StylisticFunctionParenthesesSpaceInside`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PrimaryOption {
    Always,
    Never,
    AlwaysSingleLine,
    NeverSingleLine,
}

impl PrimaryOption {
    fn parse(value: &str) -> Option<Self> {
        match value {
            "always" => Some(Self::Always),
            "never" => Some(Self::Never),
            "always-single-line" => Some(Self::AlwaysSingleLine),
            "never-single-line" => Some(Self::NeverSingleLine),
            _ => None,
        }
    }

    fn asked(self) -> &'static str {
        match self {
            Self::Always | Self::AlwaysSingleLine => " ",
            Self::Never | Self::NeverSingleLine => "",
        }
    }

    fn messages(self) -> (&'static str, &'static str) {
        match self {
            Self::Always => (
                "Expected single space after \"(\"",
                "Expected single space before \")\"",
            ),
            Self::Never => (
                "Unexpected whitespace after \"(\"",
                "Unexpected whitespace before \")\"",
            ),
            Self::AlwaysSingleLine => (
                "Expected single space after \"(\" in a single-line function",
                "Expected single space before \")\" in a single-line function",
            ),
            Self::NeverSingleLine => (
                "Unexpected whitespace after \"(\" in a single-line function",
                "Unexpected whitespace before \")\" in a single-line function",
            ),
        }
    }
}

impl CssRule for StylisticFunctionParenthesesSpaceInside {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        Some(Self {
            primary: PrimaryOption::parse(primary?.as_str()?)?,
        })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        report_charset_warning(ctx, Self::NAME);
        let tree = tree(ctx);
        let source = tree.source;
        let syntax = ctx.syntax;
        let reading = reading_of(syntax);
        let (opening_message, closing_message) = self.primary.messages();
        let asked = self.primary.asked();
        let primary = self.primary;
        let is_single_line_variant = matches!(
            primary,
            PrimaryOption::AlwaysSingleLine | PrimaryOption::NeverSingleLine
        );

        for node in tree.nodes.iter().skip(1) {
            let NodeKind::Declaration {
                value,
                value_span,
                prop,
                ..
            } = node.kind
            else {
                continue;
            };
            if !value.contains('(') {
                continue;
            }
            let value_abs = value_span.start as usize;
            let decl_value = &source[value_span.start as usize..value_span.end as usize];
            let comments = comment_spans(decl_value, reading);
            let quoted_hidden = hide_quotes_in_comments(decl_value, &comments);
            let parsed_input = hide_parentheses_in_url_strings(&quoted_hidden, &comments, reading);
            let mut parsed = parse_value(&parsed_input);
            split_space_nodes_at_words(&mut parsed);
            let mut problems: Vec<Problem> = Vec::new();
            let mut candidates: Vec<FixCandidate> = Vec::new();

            walk_value(&parsed, &mut |value_node, at, siblings| {
                if !value_node.is_function() {
                    return true;
                }
                // A bare url's parentheses belong to the address; skip the node whole.
                if opens_an_address(value_node, at, siblings)
                    && !quotes_its_address(value_node, None)
                {
                    return false;
                }
                // A call opened inside a comment is text, but nested calls may still be
                // walked because the parser's node can extend past the comment.
                if find_comment_span_holding(value_node, &comments).is_some() {
                    return true;
                }
                if !is_function_parsed_as_written(value_node, at, siblings, &comments) {
                    return true;
                }
                let Some((_, fn_nodes, _)) = value_node.function_parts() else {
                    return true;
                };
                // Stylelint ignores functions without parameters.
                if fn_nodes.is_empty() {
                    return true;
                }
                let function_string = stringify_node(value_node);
                let asked = if is_single_line_variant
                    && (!is_single_line_text(&function_string)
                        || closes_an_inline_comment(value_node, &comments))
                {
                    None
                } else {
                    Some(asked)
                };
                let opening_index =
                    value_node.source_index + value_node.function_name().map_or(0, str::len) + 1;

                let mut complain =
                    |message: &'static str,
                     offset: usize,
                     write: Option<(usize, usize, String)>| {
                        let edits = write.map(|w| vec![w]);
                        problems.push(Problem {
                            message,
                            index: value_abs + offset,
                            edits: edits.clone(),
                        });
                        candidates.push((edits, true));
                    };

                if let Some(asked) = asked {
                    if value_node.before != asked {
                        let write = opening_edit(value_node, asked);
                        // Under a tokenizing syntax, emptying a run can open a comment
                        // where the parser saw none; leave that warning unfixed.
                        let fixable = !reading.tokenizes
                            || edits_open_no_comment(
                                decl_value,
                                std::slice::from_ref(&write),
                                reading,
                            );
                        complain(
                            opening_message,
                            opening_index,
                            if fixable { Some(write) } else { None },
                        );
                    }
                    let closing_index = closing_parenthesis_index(value_node).saturating_sub(1);
                    if value_node.after != asked {
                        let write = closing_edit(value_node, asked);
                        let fixable = !moves_closing_into_comment(decl_value, value_node, reading);
                        complain(
                            closing_message,
                            closing_index,
                            if fixable { Some(write) } else { None },
                        );
                    }
                }
                true
            });

            // Ask the combined address guard which candidate fixes may be applied.
            let given = writes_keeping_addresses(decl_value, &candidates, reading, prop);
            let given_flags: Vec<bool> = given.iter().map(|(g, _)| *g).collect();
            let _ = apply_edits_to_decl(decl_value, &problems, &given_flags);
            for (problem, &is_given) in problems.iter().zip(given_flags.iter()) {
                let fix = if is_given {
                    problem.edits.as_ref().map(|edits| {
                        Fix::from_edits(
                            edits
                                .iter()
                                .map(|(start, end, text)| {
                                    Edit::new(
                                        span(value_abs + start, value_abs + end),
                                        text.clone(),
                                    )
                                })
                                .collect(),
                        )
                    })
                } else {
                    None
                };
                ctx.report_with_fix(Self::NAME, point(problem.index), problem.message, fix);
            }
        }
    }
}

crate::impl_rule_runner!(StylisticFunctionParenthesesSpaceInside, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::tester::{FailCase, Tester, reject_messages, reject_start};

    const CSS_RULE_NAME: &str = "@stylistic/function-parentheses-space-inside";
    const SCSS_RULE_NAME: &str = "@stylistic/scss/function-parentheses-space-inside";
    const LESS_RULE_NAME: &str = "@stylistic/less/function-parentheses-space-inside";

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
    fn stylelint_always() {
        let pass: &[&str] = &[
            "a { b: url(a\"b); }",
            "a { filter: grayscale(); }",
            "a { filter: grayscale( ); }",
            "a::before { content: \"(a) ( a )\"; }",
            "a::before { background: url( 'asdf(Vcxvsd)ASD' ); }",
            "a { transform: translate( 1, 1 ); }",
            "a { color: color( rgb( 0, 0, 0 ) lightness( 50% ) ); }",
            "$map: (key: value, key2: value2)",
            "$list: (value, value2)",
            "a { b: f( \u{b} ); }",
            "a { b: 1!url(a /* c */ ) 1px; }",
        ];
        let fail: &[FailCase] = &[
            reject_start(
                "a { b: fn( url(a(b)) x ); }",
                "a { b: fn( url(a(b) ) x ); }",
                "Expected single space before \")\"",
                (1, 19),
            ),
            reject_warnings_start(
                "a { b: fn(a/url(a(b)) x); }",
                "a { b: fn( a/url(a(b)) x ); }",
                vec![
                    ("Expected single space after \"(\"".to_owned(), 1, 11),
                    ("Expected single space before \")\"".to_owned(), 1, 23),
                ],
            ),
            reject_warnings_start(
                "a { b: f(url( $a /* ) */)); }",
                "a { b: f( url( $a /* ) */) ); }",
                vec![
                    ("Expected single space after \"(\"".to_owned(), 1, 10),
                    ("Expected single space before \")\"".to_owned(), 1, 25),
                ],
            ),
            reject_warnings_start(
                "a { b: \\\nurl(c.png) f(1px); }",
                "a { b: \\\nurl(c.png) f( 1px ); }",
                vec![
                    ("Expected single space after \"(\"".to_owned(), 2, 14),
                    ("Expected single space before \")\"".to_owned(), 2, 16),
                ],
            ),
            reject_warnings_start(
                "a { b: a\\\nurl(c.png) f(1px); }",
                "a { b: a\\\nurl(c.png) f( 1px ); }",
                vec![
                    ("Expected single space after \"(\"".to_owned(), 2, 14),
                    ("Expected single space before \")\"".to_owned(), 2, 16),
                ],
            ),
            reject_warnings_start(
                "a { b: a\\\n\\75 rl(c(d).png) f(1px); }",
                "a { b: a\\\n\\75 rl(c(d).png) f( 1px ); }",
                vec![
                    ("Expected single space after \"(\"".to_owned(), 2, 20),
                    ("Expected single space before \")\"".to_owned(), 2, 22),
                ],
            ),
            reject_warnings_start(
                "a { b: URL(a) f(1); }",
                "a { b: URL(a) f( 1 ); }",
                vec![
                    ("Expected single space after \"(\"".to_owned(), 1, 17),
                    ("Expected single space before \")\"".to_owned(), 1, 17),
                ],
            ),
            reject_warnings_start(
                "a { b: \\61 url(1px); }",
                "a { b: \\61 url( 1px ); }",
                vec![
                    ("Expected single space after \"(\"".to_owned(), 1, 16),
                    ("Expected single space before \")\"".to_owned(), 1, 18),
                ],
            ),
            reject_warnings_start(
                "a { b: \\61 url(a\"b.png); }",
                "a { b: \\61 url(a\"b.png ); }",
                vec![
                    ("Expected single space after \"(\"".to_owned(), 1, 16),
                    ("Expected single space before \")\"".to_owned(), 1, 22),
                ],
            ),
            reject_warnings_start(
                "a { b: \\61 url(a(b.png); }",
                "a { b: \\61 url(a(b.png ); }",
                vec![
                    ("Expected single space after \"(\"".to_owned(), 1, 16),
                    ("Expected single space before \")\"".to_owned(), 1, 22),
                ],
            ),
            reject_warnings_start(
                "a { b: \\61 url(a[b]c.png); }",
                "a { b: \\61 url( a[b]c.png ); }",
                vec![
                    ("Expected single space after \"(\"".to_owned(), 1, 16),
                    ("Expected single space before \")\"".to_owned(), 1, 24),
                ],
            ),
            reject_warnings_start(
                "a { b: f( \\61 url(c[d.png) ); }",
                "a { b: f( \\61 url(c[d.png ) ); }",
                vec![
                    ("Expected single space after \"(\"".to_owned(), 1, 19),
                    ("Expected single space before \")\"".to_owned(), 1, 25),
                ],
            ),
            reject_start(
                "a { transform: translate(1, 1 ); }",
                "a { transform: translate( 1, 1 ); }",
                "Expected single space after \"(\"",
                (1, 26),
            ),
            reject_start(
                "a { transform: translate( 1, 1); }",
                "a { transform: translate( 1, 1 ); }",
                "Expected single space before \")\"",
                (1, 30),
            ),
            reject_start(
                "a { transform: translate(  1, 1 ); }",
                "a { transform: translate( 1, 1 ); }",
                "Expected single space after \"(\"",
                (1, 26),
            ),
            reject_start(
                "a { transform: translate( 1, 1  ); }",
                "a { transform: translate( 1, 1 ); }",
                "Expected single space before \")\"",
                (1, 32),
            ),
            reject_start(
                "a { color: color(rgb( 0, 0, 0 ) lightness( 50% ) ); }",
                "a { color: color( rgb( 0, 0, 0 ) lightness( 50% ) ); }",
                "Expected single space after \"(\"",
                (1, 18),
            ),
            reject_start(
                "a { color: color( rgb(0, 0, 0 ) lightness( 50% ) ); }",
                "a { color: color( rgb( 0, 0, 0 ) lightness( 50% ) ); }",
                "Expected single space after \"(\"",
                (1, 23),
            ),
            reject_start(
                "a { color: color( rgb( 0, 0, 0) lightness( 50% ) ); }",
                "a { color: color( rgb( 0, 0, 0 ) lightness( 50% ) ); }",
                "Expected single space before \")\"",
                (1, 30),
            ),
            reject_start(
                "a { color: color( rgb( 0, 0, 0 ) lightness(50% ) ); }",
                "a { color: color( rgb( 0, 0, 0 ) lightness( 50% ) ); }",
                "Expected single space after \"(\"",
                (1, 44),
            ),
            reject_start(
                "a { color: color( rgb( 0, 0, 0 ) lightness( 50%) ); }",
                "a { color: color( rgb( 0, 0, 0 ) lightness( 50% ) ); }",
                "Expected single space before \")\"",
                (1, 47),
            ),
            reject_start(
                "a { color: color( rgb( 0, 0, 0 ) lightness( 50% )); }",
                "a { color: color( rgb( 0, 0, 0 ) lightness( 50% ) ); }",
                "Expected single space before \")\"",
                (1, 49),
            ),
            reject_start(
                "a::before { content: attr(data-foo ); }",
                "a::before { content: attr( data-foo ); }",
                "Expected single space after \"(\"",
                (1, 27),
            ),
            reject_start(
                "a::before { content: attr( data-foo); }",
                "a::before { content: attr( data-foo ); }",
                "Expected single space before \")\"",
                (1, 35),
            ),
            reject_start(
                "a { transform: translate(\n  1,\n  1 ); }",
                "a { transform: translate( 1,\n  1 ); }",
                "Expected single space after \"(\"",
                (1, 26),
            ),
            reject_start(
                "a { transform: translate( 1,\n  1\n\t); }",
                "a { transform: translate( 1,\n  1 ); }",
                "Expected single space before \")\"",
                (3, 1),
            ),
            reject_start(
                "a { transform: translate(1,\r\n1 ); }",
                "a { transform: translate( 1,\r\n1 ); }",
                "Expected single space after \"(\"",
                (1, 26),
            ),
            reject_warnings_start(
                "a { transform: translate(/*comment*/1, 1/*comment*/); }",
                "a { transform: translate( /*comment*/1, 1/*comment*/ ); }",
                vec![
                    ("Expected single space after \"(\"".to_owned(), 1, 26),
                    ("Expected single space before \")\"".to_owned(), 1, 51),
                ],
            ),
            reject_warnings_start(
                "a { b: g(1 /*/ \"(\" */ 2); }",
                "a { b: g( 1 /*/ \"(\" */ 2 ); }",
                vec![
                    ("Expected single space after \"(\"".to_owned(), 1, 10),
                    ("Expected single space before \")\"".to_owned(), 1, 23),
                ],
            ),
            reject_warnings_start(
                "a { b: g(1 /*/ \" */ \"1\"); }",
                "a { b: g( 1 /*/ \" */ \"1\" ); }",
                vec![
                    ("Expected single space after \"(\"".to_owned(), 1, 10),
                    ("Expected single space before \")\"".to_owned(), 1, 23),
                ],
            ),
            reject_warnings_start(
                "a { b: f(\u{b}c\u{b}); }",
                "a { b: f( \u{b}c\u{b} ); }",
                vec![
                    ("Expected single space after \"(\"".to_owned(), 1, 10),
                    ("Expected single space before \")\"".to_owned(), 1, 12),
                ],
            ),
        ];
        Tester::new(CSS_RULE_NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_always_single_line() {
        let pass: &[&str] = &[
            "a { b: url(a); }",
            "a { filter: grayscale(); }",
            "a { filter: grayscale( ); }",
            "a::before { content: \"(a) ( a )\"; }",
            "a::before { background: url( 'asdf(Vcxvsd)ASD' ); }",
            "a { transform: translate( 1, 1 ); }",
            "a { color: color( rgb( 0, 0, 0 ) lightness( 50% ) ); }",
            "a { transform: translate(\n  1,\n  1\n); }",
            "a { transform: translate(  \n  1,\n  1\n\t); }",
            "a { transform: translate(1,\r\n1); }",
            "a { color: color(rgb(0,\n0,\n0 ) lightness( 50% )); }",
            "$map: (key: value, key2: value2)",
        ];
        let fail: &[FailCase] = &[
            reject_warnings_start(
                "a { b: \\61 url(a\"b.png); }",
                "a { b: \\61 url(a\"b.png ); }",
                vec![
                    (
                        "Expected single space after \"(\" in a single-line function".to_owned(),
                        1,
                        16,
                    ),
                    (
                        "Expected single space before \")\" in a single-line function".to_owned(),
                        1,
                        22,
                    ),
                ],
            ),
            reject_warnings_start(
                "a { b: fn(\u{c}1px\u{c}); }",
                "a { b: fn( 1px ); }",
                vec![
                    (
                        "Expected single space after \"(\" in a single-line function".to_owned(),
                        1,
                        11,
                    ),
                    (
                        "Expected single space before \")\" in a single-line function".to_owned(),
                        1,
                        15,
                    ),
                ],
            ),
            reject_start(
                "a { color: color(rgb(0,\n0,\n0 ) lightness(50% )); }",
                "a { color: color(rgb(0,\n0,\n0 ) lightness( 50% )); }",
                "Expected single space after \"(\" in a single-line function",
                (3, 15),
            ),
            reject_start(
                "a { transform: translate(1, 1 ); }",
                "a { transform: translate( 1, 1 ); }",
                "Expected single space after \"(\" in a single-line function",
                (1, 26),
            ),
            reject_start(
                "a { transform: translate( 1, 1); }",
                "a { transform: translate( 1, 1 ); }",
                "Expected single space before \")\" in a single-line function",
                (1, 30),
            ),
            reject_start(
                "a { transform: translate(  1, 1 ); }",
                "a { transform: translate( 1, 1 ); }",
                "Expected single space after \"(\" in a single-line function",
                (1, 26),
            ),
            reject_start(
                "a { transform: translate( 1, 1  ); }",
                "a { transform: translate( 1, 1 ); }",
                "Expected single space before \")\" in a single-line function",
                (1, 32),
            ),
            reject_start(
                "a { color: color(rgb( 0, 0, 0 ) lightness( 50% ) ); }",
                "a { color: color( rgb( 0, 0, 0 ) lightness( 50% ) ); }",
                "Expected single space after \"(\" in a single-line function",
                (1, 18),
            ),
            reject_start(
                "a { color: color( rgb(0, 0, 0 ) lightness( 50% ) ); }",
                "a { color: color( rgb( 0, 0, 0 ) lightness( 50% ) ); }",
                "Expected single space after \"(\" in a single-line function",
                (1, 23),
            ),
            reject_start(
                "a { color: color( rgb( 0, 0, 0) lightness( 50% ) ); }",
                "a { color: color( rgb( 0, 0, 0 ) lightness( 50% ) ); }",
                "Expected single space before \")\" in a single-line function",
                (1, 30),
            ),
            reject_start(
                "a { color: color( rgb( 0, 0, 0 ) lightness(50% ) ); }",
                "a { color: color( rgb( 0, 0, 0 ) lightness( 50% ) ); }",
                "Expected single space after \"(\" in a single-line function",
                (1, 44),
            ),
            reject_start(
                "a { color: color( rgb( 0, 0, 0 ) lightness( 50%) ); }",
                "a { color: color( rgb( 0, 0, 0 ) lightness( 50% ) ); }",
                "Expected single space before \")\" in a single-line function",
                (1, 47),
            ),
            reject_start(
                "a { color: color( rgb( 0, 0, 0 ) lightness( 50% )); }",
                "a { color: color( rgb( 0, 0, 0 ) lightness( 50% ) ); }",
                "Expected single space before \")\" in a single-line function",
                (1, 49),
            ),
            reject_start(
                "a::before { content: attr(data-foo ); }",
                "a::before { content: attr( data-foo ); }",
                "Expected single space after \"(\" in a single-line function",
                (1, 27),
            ),
            reject_start(
                "a::before { content: attr( data-foo); }",
                "a::before { content: attr( data-foo ); }",
                "Expected single space before \")\" in a single-line function",
                (1, 35),
            ),
        ];
        Tester::new(CSS_RULE_NAME, json!(["always-single-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_never() {
        let pass: &[&str] = &[
            "a { b: f(1 /*/ ) */ ); }",
            "a { filter: grayscale(); }",
            "a { filter: grayscale( ); }",
            "a::before { content: \"(a) ( a )\"; }",
            "a::before { background: url('asdf( Vcxvsd )ASD'); }",
            "a { transform: translate(1, 1); }",
            "a { color: color(rgb(0, 0, 0) lightness(50%)); }",
            "$map: ( key: value, key2: value2 )",
        ];
        let fail: &[FailCase] = &[
            reject_warnings_start(
                "a { b: url( \"a\", format(\"woff2\") ); }",
                "a { b: url(\"a\", format(\"woff2\")); }",
                vec![
                    ("Unexpected whitespace after \"(\"".to_owned(), 1, 12),
                    ("Unexpected whitespace before \")\"".to_owned(), 1, 33),
                ],
            ),
            reject_warnings_start(
                "a { b: url( \"a\", format( \"woff2\" ) ); }",
                "a { b: url(\"a\", format(\"woff2\")); }",
                vec![
                    ("Unexpected whitespace after \"(\"".to_owned(), 1, 12),
                    ("Unexpected whitespace before \")\"".to_owned(), 1, 35),
                    ("Unexpected whitespace after \"(\"".to_owned(), 1, 25),
                    ("Unexpected whitespace before \")\"".to_owned(), 1, 33),
                ],
            ),
            reject_warnings_start(
                "a { b: \\61 url( a /* ) */ ); }",
                "a { b: \\61 url( a /* ) */); }",
                vec![
                    ("Unexpected whitespace after \"(\"".to_owned(), 1, 16),
                    ("Unexpected whitespace before \")\"".to_owned(), 1, 26),
                ],
            ),
            reject_start(
                "a { b: f(1 \\61 url( a(b)c,d)); }",
                "a { b: f(1 \\61 url(a(b)c,d)); }",
                "Unexpected whitespace after \"(\"",
                (1, 20),
            ),
            reject_start(
                "a { --b: \\61 url( a(b)c:d); }",
                "a { --b: \\61 url(a(b)c:d); }",
                "Unexpected whitespace after \"(\"",
                (1, 18),
            ),
            reject_warnings_start(
                "@font-face { src: url( \"a.woff2\" ) format( \"woff2\" ); }",
                "@font-face { src: url(\"a.woff2\") format(\"woff2\"); }",
                vec![
                    ("Unexpected whitespace after \"(\"".to_owned(), 1, 23),
                    ("Unexpected whitespace before \")\"".to_owned(), 1, 33),
                    ("Unexpected whitespace after \"(\"".to_owned(), 1, 43),
                    ("Unexpected whitespace before \")\"".to_owned(), 1, 51),
                ],
            ),
            reject_warnings_start(
                "a { b: url( a ) f( 1 ); }",
                "a { b: url( a ) f(1); }",
                vec![
                    ("Unexpected whitespace after \"(\"".to_owned(), 1, 19),
                    ("Unexpected whitespace before \")\"".to_owned(), 1, 21),
                ],
            ),
            reject_start(
                "a { transform: translate( 1, 1); }",
                "a { transform: translate(1, 1); }",
                "Unexpected whitespace after \"(\"",
                (1, 26),
            ),
            reject_start(
                "a { transform: translate(  1, 1); }",
                "a { transform: translate(1, 1); }",
                "Unexpected whitespace after \"(\"",
                (1, 26),
            ),
            reject_start(
                "a { transform: translate(1, 1 ); }",
                "a { transform: translate(1, 1); }",
                "Unexpected whitespace before \")\"",
                (1, 30),
            ),
            reject_start(
                "a { transform: translate(1, 1  ); }",
                "a { transform: translate(1, 1); }",
                "Unexpected whitespace before \")\"",
                (1, 31),
            ),
            reject_start(
                "a { color: color( rgb(0, 0, 0) lightness(50%)); }",
                "a { color: color(rgb(0, 0, 0) lightness(50%)); }",
                "Unexpected whitespace after \"(\"",
                (1, 18),
            ),
            reject_start(
                "a { color: color(rgb( 0, 0, 0) lightness(50%)); }",
                "a { color: color(rgb(0, 0, 0) lightness(50%)); }",
                "Unexpected whitespace after \"(\"",
                (1, 22),
            ),
            reject_start(
                "a { color: color(rgb(0, 0, 0 ) lightness(50%)); }",
                "a { color: color(rgb(0, 0, 0) lightness(50%)); }",
                "Unexpected whitespace before \")\"",
                (1, 29),
            ),
            reject_start(
                "a { color: color(rgb(0, 0, 0) lightness( 50%)); }",
                "a { color: color(rgb(0, 0, 0) lightness(50%)); }",
                "Unexpected whitespace after \"(\"",
                (1, 41),
            ),
            reject_start(
                "a { color: color(rgb(0, 0, 0) lightness(50% )); }",
                "a { color: color(rgb(0, 0, 0) lightness(50%)); }",
                "Unexpected whitespace before \")\"",
                (1, 44),
            ),
            reject_start(
                "a { color: color(rgb(0, 0, 0) lightness(50%) ); }",
                "a { color: color(rgb(0, 0, 0) lightness(50%)); }",
                "Unexpected whitespace before \")\"",
                (1, 45),
            ),
            reject_start(
                "a::before { content: attr(data-foo ); }",
                "a::before { content: attr(data-foo); }",
                "Unexpected whitespace before \")\"",
                (1, 35),
            ),
            reject_start(
                "a::before { content: attr( data-foo); }",
                "a::before { content: attr(data-foo); }",
                "Unexpected whitespace after \"(\"",
                (1, 27),
            ),
            reject_start(
                "a { transform: translate( 1,\n1); }",
                "a { transform: translate(1,\n1); }",
                "Unexpected whitespace after \"(\"",
                (1, 26),
            ),
            reject_start(
                "a { transform: translate(1,\r\n  1\r\n); }",
                "a { transform: translate(1,\r\n  1); }",
                "Unexpected whitespace before \")\"",
                (2, 5),
            ),
            reject_start(
                "a { color: color(rgb(0,\n0,\n0 ) lightness(50%)); }",
                "a { color: color(rgb(0,\n0,\n0) lightness(50%)); }",
                "Unexpected whitespace before \")\"",
                (3, 2),
            ),
            reject_warnings_start(
                "a { transform: translate( /*comment*/ 1, 1 /*comment*/ ); }",
                "a { transform: translate(/*comment*/ 1, 1 /*comment*/); }",
                vec![
                    ("Unexpected whitespace after \"(\"".to_owned(), 1, 26),
                    ("Unexpected whitespace before \")\"".to_owned(), 1, 55),
                ],
            ),
            reject_start(
                "a {\n\tb: translate(1px//c\n\t);\n}",
                "a {\n\tb: translate(1px//c);\n}",
                "Unexpected whitespace before \")\"",
                (3, 1),
            ),
            reject_start(
                "a {\n\tt: foo(1px // c) calc(\n\t2px);\n}",
                "a {\n\tt: foo(1px // c) calc(2px);\n}",
                "Unexpected whitespace after \"(\"",
                (2, 24),
            ),
            reject_warnings_start(
                "a { b: x/*/*a*/f( 1 )c; }",
                "a { b: x/*/*a*/f(1)c; }",
                vec![
                    ("Unexpected whitespace after \"(\"".to_owned(), 1, 18),
                    ("Unexpected whitespace before \")\"".to_owned(), 1, 20),
                ],
            ),
            reject_warnings_start(
                "a { b: g( 1 ) /*/ f( 1 ) */ 3; }",
                "a { b: g(1) /*/ f( 1 ) */ 3; }",
                vec![
                    ("Unexpected whitespace after \"(\"".to_owned(), 1, 10),
                    ("Unexpected whitespace before \")\"".to_owned(), 1, 12),
                ],
            ),
            reject_warnings_start(
                "a { b: f( 1 ) /*/ \" */ \"f( 1 )\"; }",
                "a { b: f(1) /*/ \" */ \"f( 1 )\"; }",
                vec![
                    ("Unexpected whitespace after \"(\"".to_owned(), 1, 10),
                    ("Unexpected whitespace before \")\"".to_owned(), 1, 12),
                ],
            ),
            reject_start(
                "a { b: f(2 /*/ c */ ); }",
                "a { b: f(2 /*/ c */); }",
                "Unexpected whitespace before \")\"",
                (1, 20),
            ),
            reject_warnings_start(
                "a { b: f( \u{b}c\u{b} ); }",
                "a { b: f(\u{b}c\u{b}); }",
                vec![
                    ("Unexpected whitespace after \"(\"".to_owned(), 1, 10),
                    ("Unexpected whitespace before \")\"".to_owned(), 1, 14),
                ],
            ),
            reject_start(
                "a { b: url x(y\n)(a(b)c;d); }",
                None,
                "Unexpected whitespace before \")\"",
                (1, 15),
            ),
        ];
        Tester::new(CSS_RULE_NAME, json!(["never"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_never_single_line() {
        let pass: &[&str] = &[
            "a { b: url( a ); }",
            "a { filter: grayscale(); }",
            "a { filter: grayscale( ); }",
            "a::before { content: \"(a) ( a )\"; }",
            "a::before { background: url('asdf( Vcxvsd )ASD'); }",
            "a { transform: translate(1, 1); }",
            "a { color: color(rgb(0, 0, 0) lightness(50%)); }",
            "a { transform: translate( 1,\n1 ); }",
            "a { transform: translate(\r\n  1,\r\n  1\r\n); }",
            "a { color: color(rgb(0,\n0,\n0 ) lightness(50%)); }",
            "$map: ( key: value, key2: value2 )",
        ];
        let fail: &[FailCase] = &[
            reject_start(
                "a { color: color(rgb(0,\n0,\n0) lightness( 50%)); }",
                "a { color: color(rgb(0,\n0,\n0) lightness(50%)); }",
                "Unexpected whitespace after \"(\" in a single-line function",
                (3, 14),
            ),
            reject_start(
                "a { transform: translate( 1, 1); }",
                "a { transform: translate(1, 1); }",
                "Unexpected whitespace after \"(\" in a single-line function",
                (1, 26),
            ),
            reject_start(
                "a { transform: translate(  1, 1); }",
                "a { transform: translate(1, 1); }",
                "Unexpected whitespace after \"(\" in a single-line function",
                (1, 26),
            ),
            reject_start(
                "a { transform: translate(1, 1 ); }",
                "a { transform: translate(1, 1); }",
                "Unexpected whitespace before \")\" in a single-line function",
                (1, 30),
            ),
            reject_start(
                "a { transform: translate(1, 1  ); }",
                "a { transform: translate(1, 1); }",
                "Unexpected whitespace before \")\" in a single-line function",
                (1, 31),
            ),
            reject_start(
                "a { color: color( rgb(0, 0, 0) lightness(50%)); }",
                "a { color: color(rgb(0, 0, 0) lightness(50%)); }",
                "Unexpected whitespace after \"(\" in a single-line function",
                (1, 18),
            ),
            reject_start(
                "a { color: color(rgb( 0, 0, 0) lightness(50%)); }",
                "a { color: color(rgb(0, 0, 0) lightness(50%)); }",
                "Unexpected whitespace after \"(\" in a single-line function",
                (1, 22),
            ),
            reject_start(
                "a { color: color(rgb(0, 0, 0 ) lightness(50%)); }",
                "a { color: color(rgb(0, 0, 0) lightness(50%)); }",
                "Unexpected whitespace before \")\" in a single-line function",
                (1, 29),
            ),
            reject_start(
                "a { color: color(rgb(0, 0, 0) lightness( 50%)); }",
                "a { color: color(rgb(0, 0, 0) lightness(50%)); }",
                "Unexpected whitespace after \"(\" in a single-line function",
                (1, 41),
            ),
            reject_start(
                "a { color: color(rgb(0, 0, 0) lightness(50% )); }",
                "a { color: color(rgb(0, 0, 0) lightness(50%)); }",
                "Unexpected whitespace before \")\" in a single-line function",
                (1, 44),
            ),
            reject_start(
                "a { color: color(rgb(0, 0, 0) lightness(50%) ); }",
                "a { color: color(rgb(0, 0, 0) lightness(50%)); }",
                "Unexpected whitespace before \")\" in a single-line function",
                (1, 45),
            ),
            reject_start(
                "a::before { content: attr(data-foo ); }",
                "a::before { content: attr(data-foo); }",
                "Unexpected whitespace before \")\" in a single-line function",
                (1, 35),
            ),
            reject_start(
                "a::before { content: attr( data-foo); }",
                "a::before { content: attr(data-foo); }",
                "Unexpected whitespace after \"(\" in a single-line function",
                (1, 27),
            ),
        ];
        Tester::new(CSS_RULE_NAME, json!(["never-single-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_scss_never() {
        let pass: &[&str] = &[
            "a { b: fn(url(a(b)) x); }",
            "a {\n\tt: foo(1px // c) calc(\n\t2px);\n}",
            "a { b: f( 1px // c ) calc(\n2px ); }",
        ];
        let fail: &[FailCase] = &[
            reject_warnings_start(
                "a { b: fn( url(a(b)) x ); }",
                "a { b: fn(url(a(b)) x); }",
                vec![
                    ("Unexpected whitespace after \"(\"".to_owned(), 1, 11),
                    ("Unexpected whitespace before \")\"".to_owned(), 1, 23),
                ],
            ),
            reject_warnings_start(
                "a { b: f( 1 ) // g( 2\n\t3 ); }",
                "a { b: f(1) // g( 2\n\t3 ); }",
                vec![
                    ("Unexpected whitespace after \"(\"".to_owned(), 1, 10),
                    ("Unexpected whitespace before \")\"".to_owned(), 1, 12),
                ],
            ),
            reject_start(
                "a {\n\ttransform: translate(1px, 2px // keep me\n\t);\n}",
                None,
                "Unexpected whitespace before \")\"",
                (3, 1),
            ),
            reject_warnings_start(
                "a { b: \\61 url( 'a' \\// c ) 1px; }",
                "a { b: \\61 url( 'a' \\// c) 1px; }",
                vec![
                    ("Unexpected whitespace after \"(\"".to_owned(), 1, 16),
                    ("Unexpected whitespace before \")\"".to_owned(), 1, 26),
                ],
            ),
        ];
        Tester::new(SCSS_RULE_NAME, json!(["never"]), pass, fail)
            .with_fix(true)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn stylelint_scss_always() {
        let pass: &[&str] = &[
            "a { b: fn( url(a(b)) x ); }",
            "a {\n\ttransform: translate(1px, 2px // a /*\n\t);\n}",
            "a {\n\tt: foo( 1px // c ) calc(\n\t2px );\n}",
            "a { b: f(1px // c) h(2px\n2px); }",
            "a { b: #{$c}\\61 \\62 rl(a,b); }",
            "a { b: fn( url(a(#{$x})) y ); }",
        ];
        let fail: &[FailCase] = &[
            reject_warnings_start(
                "a { b: fn(url(a(b)) x); }",
                "a { b: fn( url(a(b)) x ); }",
                vec![
                    ("Expected single space after \"(\"".to_owned(), 1, 11),
                    ("Expected single space before \")\"".to_owned(), 1, 21),
                ],
            ),
            reject_warnings_start(
                "a { b: url(\"a\"); }",
                "a { b: url( \"a\" ); }",
                vec![
                    ("Expected single space after \"(\"".to_owned(), 1, 12),
                    ("Expected single space before \")\"".to_owned(), 1, 14),
                ],
            ),
            reject_warnings_start(
                "a { b: url(\"a(b.png\"); }",
                "a { b: url(\"a(b.png\" ); }",
                vec![
                    ("Expected single space after \"(\"".to_owned(), 1, 12),
                    ("Expected single space before \")\"".to_owned(), 1, 20),
                ],
            ),
            reject_warnings_start(
                "a {\n\tb: f(url( a // )\n\t));\n}",
                "a {\n\tb: f( url( a // )\n\t) );\n}",
                vec![
                    ("Expected single space after \"(\"".to_owned(), 2, 7),
                    ("Expected single space before \")\"".to_owned(), 3, 2),
                ],
            ),
            reject_warnings_start(
                "a {\n\ttransform: translate(1px, calc(1 + 2) // a /*\n\t);\n}",
                "a {\n\ttransform: translate(1px, calc( 1 + 2 ) // a /*\n\t);\n}",
                vec![
                    ("Expected single space after \"(\"".to_owned(), 2, 33),
                    ("Expected single space before \")\"".to_owned(), 2, 37),
                ],
            ),
            reject_start(
                "a {\n\ttransform: translate( 1px, 2px // keep me\n\t);\n}",
                None,
                "Expected single space before \")\"",
                (3, 1),
            ),
            reject_warnings_start(
                "a { b: fn(url(\"a(b)\") c); }",
                "a { b: fn( url( \"a(b)\" ) c ); }",
                vec![
                    ("Expected single space after \"(\"".to_owned(), 1, 11),
                    ("Expected single space before \")\"".to_owned(), 1, 23),
                    ("Expected single space after \"(\"".to_owned(), 1, 15),
                    ("Expected single space before \")\"".to_owned(), 1, 20),
                ],
            ),
            reject_warnings_start(
                "a { b: fn(url(a(b) /* ) */ c) x); }",
                "a { b: fn( url(a(b) /* ) */ c) x ); }",
                vec![
                    ("Expected single space after \"(\"".to_owned(), 1, 11),
                    ("Expected single space before \")\"".to_owned(), 1, 31),
                ],
            ),
            reject_warnings_start(
                "a { b: url(\"a\" // c\n); }",
                None,
                vec![
                    ("Expected single space after \"(\"".to_owned(), 1, 12),
                    ("Expected single space before \")\"".to_owned(), 1, 20),
                ],
            ),
        ];
        Tester::new(SCSS_RULE_NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn stylelint_scss_always_single_line() {
        let pass: &[&str] = &[
            "a { transform: translate( 1px, 2px// keep me\u{c} ); }",
            "a { transform: translate( 1px, 2px// keep me\r ); }",
        ];
        let fail: &[FailCase] = &[];
        Tester::new(SCSS_RULE_NAME, json!(["always-single-line"]), pass, fail)
            .with_fix(true)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn stylelint_scss_never_single_line() {
        let pass: &[&str] = &["a { transform: translate(1px, 2px// keep me\r); }"];
        let fail: &[FailCase] = &[];
        Tester::new(SCSS_RULE_NAME, json!(["never-single-line"]), pass, fail)
            .with_fix(true)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn stylelint_less_never() {
        let pass: &[&str] = &[
            "a {\n\tb: f(url( a/* ) */ // c\n\t));\n}",
            "a {\n\tt: foo(1px // c) calc(\n\t2px);\n}",
            "a { b: f( 1px // c ) calc(\n2px ); }",
        ];
        let fail: &[FailCase] = &[
            reject_warnings_start(
                "a { b: f(1px // c) calc(\n\tg( 2 )); }",
                "a { b: f(1px // c) calc(\n\tg(2)); }",
                vec![
                    ("Unexpected whitespace after \"(\"".to_owned(), 2, 4),
                    ("Unexpected whitespace before \")\"".to_owned(), 2, 6),
                ],
            ),
            reject_start(
                "a { transform: translate(1px /*/ d */ 2px // keep me\n); }",
                None,
                "Unexpected whitespace before \")\"",
                (1, 53),
            ),
            reject_start(
                "a { transform: translate(1px, 2px // keep me\u{2028}\n); }",
                None,
                "Unexpected whitespace before \")\"",
                (1, 46),
            ),
            reject_start(
                "a { transform: translate(1px,\n2px // keep me\n\u{2028} ); }",
                "a { transform: translate(1px,\n2px // keep me\n\u{2028}); }",
                "Unexpected whitespace before \")\"",
                (3, 2),
            ),
            reject_start(
                "a {\n\ttransform: translate(1px, 2px // keep me\n\t);\n}",
                None,
                "Unexpected whitespace before \")\"",
                (3, 1),
            ),
            reject_start(
                "a {\n\ttransform: translate(1px, 2px // keep me\n\t/* and me */\n\t);\n}",
                "a {\n\ttransform: translate(1px, 2px // keep me\n\t/* and me */);\n}",
                "Unexpected whitespace before \")\"",
                (4, 1),
            ),
            reject_start(
                "a {\n\ttransform: translate(1px, 2px // keep me /* and me */\n\t);\n}",
                None,
                "Unexpected whitespace before \")\"",
                (3, 1),
            ),
            reject_start(
                "a {\n\ttransform: translate(1px, 2px /* keep me */\n\t);\n}",
                "a {\n\ttransform: translate(1px, 2px /* keep me */);\n}",
                "Unexpected whitespace before \")\"",
                (3, 1),
            ),
            reject_start(
                "a {\n\ttransform: translate(1px, // keep me\n\t2px  );\n}",
                "a {\n\ttransform: translate(1px, // keep me\n\t2px);\n}",
                "Unexpected whitespace before \")\"",
                (3, 6),
            ),
        ];
        Tester::new(LESS_RULE_NAME, json!(["never"]), pass, fail)
            .with_fix(true)
            .with_custom_syntax("postcss-less")
            .test();
    }

    #[test]
    fn stylelint_less_always() {
        let pass: &[&str] = &[
            "a {\n\tt: foo( 1px // c ) calc(\n\t2px );\n}",
            "a { b: f(1px // c) calc(\n2px); }",
        ];
        let fail: &[FailCase] = &[reject_start(
            "a {\n\ttransform: translate( 1px, 2px // keep me\n\t);\n}",
            None,
            "Expected single space before \")\"",
            (3, 1),
        )];
        Tester::new(LESS_RULE_NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .with_custom_syntax("postcss-less")
            .test();
    }

    #[test]
    fn stylelint_less_never_single_line() {
        let pass: &[&str] = &[
            "a { t: translate(\n1px,\n2px\n); }",
            "a { transform: translate(1px, 2px// keep me\r); }",
        ];
        let fail: &[FailCase] = &[];
        Tester::new(LESS_RULE_NAME, json!(["never-single-line"]), pass, fail)
            .with_fix(true)
            .with_custom_syntax("postcss-less")
            .test();
    }

    #[test]
    fn stylelint_less_always_single_line() {
        let pass: &[&str] = &["a { t: translate( 1px, 2px ); }"];
        let fail: &[FailCase] = &[];
        Tester::new(LESS_RULE_NAME, json!(["always-single-line"]), pass, fail)
            .with_fix(true)
            .with_custom_syntax("postcss-less")
            .test();
    }
}
