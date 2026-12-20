//! Requires a newline or disallows whitespace inside function parentheses
//! (`@stylistic/function-parentheses-newline-inside`).
//!
//! Shares value parsing, parenthesis run measurement, and the combined
//! `editsRereadAnAddress` fix guard with `function-parentheses-space-inside`. Under
//! `"never-multi-line"`, a fix is only written when it empties every measured stretch,
//! moves no character into an inline comment, and does not open a comment under a
//! tokenizing syntax; all options also refuse fixes where a break would make a token
//! held as one parenthesis token become code with an unclosed bracket/brace group.

use serde_json::Value;

use super::common::{line_break, point, report_charset_warning, span, tree};
use super::function_comma_space_after::{
    ValueNode, break_rereads_parentheses, edits_open_no_comment, find_comment_span_holding,
    hide_parentheses_in_url_strings, hide_quotes_in_comments, opens_an_address, parse_value,
    quotes_its_address, reading_of, split_space_nodes_at_words, stringify_node, walk_value,
};
use super::function_parentheses_space_inside::{
    Problem, closing_parenthesis_index, contains_line_break, find_first_character_index,
    get_after_span, is_function_parsed_as_written, is_single_line_text, moves_into_comment,
    reaches_every_stretch, read_closing_runs, read_opening_runs, stretches_closing_inline_comment,
    writes_keeping_addresses,
};
use super::max_line_length::{CommentReading, CommentSpan, comment_spans};
use crate::{
    context::LintContext,
    diagnostic::{Edit, Fix},
    rules::{CssRule, scss::common::NodeKind},
    utils::is_custom_property,
};

type FixCandidate = (Option<Vec<(usize, usize, String)>>, bool);

crate::define_oxstyle_rule! {
    /// Require a newline or disallow whitespace inside the parentheses of functions.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/function-parentheses-newline-inside/README.md>
    ///
    /// ### What it does
    ///
    /// Enforces `"always"`, `"always-multi-line"` or `"never-multi-line"` inside
    /// function parentheses. Bare `url(...)` addresses are skipped; quoted addresses
    /// are treated as calls. Arguments-less calls are reported once for their single
    /// whitespace run. Autofixes are refused where removing or writing whitespace would
    /// move code into an inline comment, alter address tokenization, or make the parser
    /// see an unclosed group.
    ///
    /// ### Why is this bad?
    ///
    /// Inconsistent breaks inside parentheses make multi-line calls uneven. The rule
    /// normalizes them while preserving comment lines and parser-safe output.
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
    /// a {
    ///   transform: translate(
    ///     1, 1
    ///   );
    /// }
    /// ```
    "@stylistic/function-parentheses-newline-inside", style, fix = fix;
    #[derive(Debug, Clone, Copy)]
    pub struct StylisticFunctionParenthesesNewlineInside {
        /// Primary newline/whitespace option for both sides of the parentheses.
        primary: PrimaryOption,
    }
}

/// Primary option of [`StylisticFunctionParenthesesNewlineInside`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PrimaryOption {
    Always,
    AlwaysMultiLine,
    NeverMultiLine,
}

impl PrimaryOption {
    fn parse(value: &str) -> Option<Self> {
        match value {
            "always" => Some(Self::Always),
            "always-multi-line" => Some(Self::AlwaysMultiLine),
            "never-multi-line" => Some(Self::NeverMultiLine),
            _ => None,
        }
    }
}

/// Writes the newline into the last measured stretch behind `(`, keeping any
/// whitespace or comment reach there so comments between the parenthesis and the first
/// argument stay on their own line.
fn fix_before_for_always(
    measured: &[(usize, usize)],
    decl_value: &str,
    newline: &str,
) -> Vec<(usize, usize, String)> {
    let Some(&(start, end)) = measured.last() else {
        return vec![];
    };
    let kept = decl_value
        .get(start.min(decl_value.len())..end.min(decl_value.len()))
        .unwrap_or("");
    vec![(start, end, format!("{newline}{kept}"))]
}

fn fix_before_for_never(measured: &[(usize, usize)]) -> Vec<(usize, usize, String)> {
    measured
        .iter()
        .map(|&(start, end)| (start, end, String::new()))
        .collect()
}

fn fix_after_for_always(value_node: &ValueNode<'_>, newline: &str) -> Vec<(usize, usize, String)> {
    let (start, end) = get_after_span(value_node);
    vec![(start, end, format!("{newline}{}", value_node.after))]
}

fn fix_after_for_never(measured: &[(usize, usize)]) -> Vec<(usize, usize, String)> {
    measured
        .iter()
        .map(|&(start, end)| (start, end, String::new()))
        .collect()
}

/// Which `"never-multi-line"` fixes survive the comment and grouping guards.
struct NeverFixability {
    is_opening_fixable: bool,
    is_closing_fixable: bool,
}

/// Reproduces `getNeverFixability`: each `never` fix empties only stretches whose
/// closing break does not belong to an inline comment, must reach every measured
/// stretch, must not move code into a comment, and under tokenizing syntaxes must not
/// open a comment where the parser saw none.
fn get_never_fixability(
    decl_value: &str,
    value_node: &ValueNode<'_>,
    check_before: &str,
    check_after: &str,
    first_index: usize,
    measured_before: &[(usize, usize)],
    measured_after: &[(usize, usize)],
    comments: &[CommentSpan],
    reading: CommentReading,
) -> NeverFixability {
    let first_character_index = find_first_character_index(decl_value, first_index);
    let closing_parenthesis_index = get_after_span(value_node).1;
    let emptied_before: Vec<(usize, usize)> = if check_before.is_empty() {
        vec![]
    } else {
        measured_before
            .iter()
            .copied()
            .filter(|stretch| !stretches_closing_inline_comment(stretch, comments))
            .collect()
    };
    let emptied_after: Vec<(usize, usize)> = if check_after.is_empty() {
        vec![]
    } else {
        measured_after
            .iter()
            .copied()
            .filter(|stretch| !stretches_closing_inline_comment(stretch, comments))
            .collect()
    };
    let is_opening_fixable = !check_before.is_empty()
        && reaches_every_stretch(measured_before, &emptied_before)
        && !moves_into_comment(decl_value, first_character_index, &emptied_before, reading)
        && (!reading.tokenizes
            || edits_open_no_comment(decl_value, &fix_before_for_never(&emptied_before), reading));
    let is_closing_fixable = !check_after.is_empty()
        && reaches_every_stretch(measured_after, &emptied_after)
        && !moves_into_comment(
            decl_value,
            closing_parenthesis_index,
            &emptied_after,
            reading,
        );
    NeverFixability {
        is_opening_fixable,
        is_closing_fixable,
    }
}

impl CssRule for StylisticFunctionParenthesesNewlineInside {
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
        let newline_text = line_break(ctx, source);
        let primary = self.primary;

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
            let is_custom = is_custom_property(prop);

            walk_value(&parsed, &mut |value_node, at, siblings| {
                if !value_node.is_function() {
                    return true;
                }
                // Bare url parentheses belong to the address; nested calls are not walked.
                if opens_an_address(value_node, at, siblings)
                    && !quotes_its_address(value_node, None)
                {
                    return false;
                }
                if find_comment_span_holding(value_node, &comments).is_some() {
                    return true;
                }
                if !is_function_parsed_as_written(value_node, at, siblings, &comments) {
                    return true;
                }
                let function_string = stringify_node(value_node);
                let is_multi_line = !is_single_line_text(&function_string);
                let opening_index =
                    value_node.source_index + value_node.function_name().map_or(0, str::len) + 1;
                let opening_runs =
                    read_opening_runs(value_node, opening_index, decl_value, &comments);
                let closing_index = closing_parenthesis_index(value_node).saturating_sub(1);
                let closing_runs = read_closing_runs(value_node, decl_value, &comments);
                let never = if is_multi_line && primary == PrimaryOption::NeverMultiLine {
                    get_never_fixability(
                        decl_value,
                        value_node,
                        &opening_runs.before,
                        &closing_runs.after,
                        opening_runs.first_index,
                        &opening_runs.measured,
                        &closing_runs.measured,
                        &comments,
                        reading,
                    )
                } else {
                    NeverFixability {
                        is_opening_fixable: false,
                        is_closing_fixable: false,
                    }
                };
                // Writing a break into parentheses PostCSS holds as one token can expose
                // an unclosed `[` (or `{` in a custom property) and stop the parser.
                let breaks_at_token = break_rereads_parentheses(
                    decl_value,
                    opening_index.saturating_sub(1),
                    is_custom,
                );
                let opening_write = if matches!(
                    primary,
                    PrimaryOption::Always | PrimaryOption::AlwaysMultiLine
                ) {
                    fix_before_for_always(&opening_runs.measured, decl_value, newline_text)
                } else {
                    vec![]
                };

                let mut complain =
                    |message: &'static str,
                     index: usize,
                     write: Option<Vec<(usize, usize, String)>>| {
                        let edits = write;
                        problems.push(Problem {
                            message,
                            index,
                            edits: edits.clone(),
                        });
                        candidates.push((edits, true));
                    };

                let check_before = opening_runs.before.as_str();
                let check_after = closing_runs.after.as_str();
                if primary == PrimaryOption::Always && !contains_line_break(check_before) {
                    complain(
                        "Expected newline after \"(\"",
                        value_abs + opening_index,
                        if breaks_at_token {
                            None
                        } else {
                            Some(opening_write.clone())
                        },
                    );
                }
                if is_multi_line
                    && primary == PrimaryOption::AlwaysMultiLine
                    && !contains_line_break(check_before)
                {
                    complain(
                        "Expected newline after \"(\" in a multi-line function",
                        value_abs + opening_index,
                        Some(opening_write.clone()),
                    );
                }
                if is_multi_line
                    && primary == PrimaryOption::NeverMultiLine
                    && !check_before.is_empty()
                {
                    complain(
                        "Unexpected whitespace after \"(\" in a multi-line function",
                        value_abs + opening_index,
                        if never.is_opening_fixable {
                            Some(fix_before_for_never(&opening_runs.measured))
                        } else {
                            None
                        },
                    );
                }

                let Some((_, fn_nodes, _)) = value_node.function_parts() else {
                    return true;
                };
                // An argumentless call has one whitespace run stored as `before`; the
                // opening check already covers it, so do not report a second closing warning.
                if fn_nodes.is_empty() {
                    return true;
                }

                if primary == PrimaryOption::Always && !contains_line_break(check_after) {
                    complain(
                        "Expected newline before \")\"",
                        value_abs + closing_index,
                        if breaks_at_token {
                            None
                        } else {
                            Some(fix_after_for_always(value_node, newline_text))
                        },
                    );
                }
                if is_multi_line
                    && primary == PrimaryOption::AlwaysMultiLine
                    && !contains_line_break(check_after)
                {
                    complain(
                        "Expected newline before \")\" in a multi-line function",
                        value_abs + closing_index,
                        Some(fix_after_for_always(value_node, newline_text)),
                    );
                }
                if is_multi_line
                    && primary == PrimaryOption::NeverMultiLine
                    && !check_after.is_empty()
                {
                    complain(
                        "Unexpected whitespace before \")\" in a multi-line function",
                        value_abs + closing_index,
                        if never.is_closing_fixable {
                            Some(fix_after_for_never(&closing_runs.measured))
                        } else {
                            None
                        },
                    );
                }
                true
            });

            // Ask the combined address guard which fixes may be applied together.
            let given = writes_keeping_addresses(decl_value, &candidates, reading, prop);
            let given_flags: Vec<bool> = given.iter().map(|(g, _)| *g).collect();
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

crate::impl_rule_runner!(StylisticFunctionParenthesesNewlineInside, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::tester::{FailCase, Tester, reject, reject_messages, reject_start, reject_warnings};

    const CSS_RULE_NAME: &str = "@stylistic/function-parentheses-newline-inside";
    const SCSS_RULE_NAME: &str = "@stylistic/scss/function-parentheses-newline-inside";
    const LESS_RULE_NAME: &str = "@stylistic/less/function-parentheses-newline-inside";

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
            "a { b: url(a); }",
            "a { b: f(1 /*/ ) */\n); }",
            "a::before { content: \"(a) ( a)\"; }",
            "a::before { background: url(\n'asdf( Vcxvsd)ASD'\n); }",
            "a { transform: translate(\n1, 1\n); }",
            "a { transform: translate(\n\n1, 1\n\n); }",
            "a { transform: translate(\r\n1, 1\r\n); }",
            "a { transform: translate(\r\n\r\n1, 1\r\n\r\n); }",
            "a { color: color(\nrgb(\n0, 0, 0\n) lightness(\n50%\n)\n); }",
            "$map: (key: value,key2: value2)",
            "$list: (value, value2)",
            "a { transform: translate( /*comment*/\n1,\n  1\n); }",
            "a { b: f(\n); }",
        ];
        let fail: &[FailCase] = &[
            reject_warnings_start(
                "a { b: url(\"x\", f(1)); }",
                "a { b: url(\n\"x\", f(\n1\n)\n); }",
                vec![
                    ("Expected newline after \"(\"".to_owned(), 1, 12),
                    ("Expected newline before \")\"".to_owned(), 1, 20),
                    ("Expected newline after \"(\"".to_owned(), 1, 19),
                    ("Expected newline before \")\"".to_owned(), 1, 19),
                ],
            ),
            reject_warnings_start(
                "a { b: fn(a/url(a(b)) x); }",
                "a { b: fn(\na/url(a(b)) x\n); }",
                vec![
                    ("Expected newline after \"(\"".to_owned(), 1, 11),
                    ("Expected newline before \")\"".to_owned(), 1, 23),
                ],
            ),
            reject_warnings_start(
                "a { b: f(url( $a /* ) */)); }",
                "a { b: f(\nurl( $a /* ) */)\n); }",
                vec![
                    ("Expected newline after \"(\"".to_owned(), 1, 10),
                    ("Expected newline before \")\"".to_owned(), 1, 25),
                ],
            ),
            reject_warnings_start(
                "a { b: url(a) f(1); }",
                "a { b: url(a) f(\n1\n); }",
                vec![
                    ("Expected newline after \"(\"".to_owned(), 1, 17),
                    ("Expected newline before \")\"".to_owned(), 1, 17),
                ],
            ),
            reject_start(
                "a { transform: translate(1, 1\n); }",
                "a { transform: translate(\n1, 1\n); }",
                "Expected newline after \"(\"",
                (1, 26),
            ),
            reject_start(
                "a { transform: translate(\n1, 1); }",
                "a { transform: translate(\n1, 1\n); }",
                "Expected newline before \")\"",
                (2, 4),
            ),
            reject_start(
                "a { transform: translate(  1, 1\n); }",
                "a { transform: translate(\n  1, 1\n); }",
                "Expected newline after \"(\"",
                (1, 26),
            ),
            reject_start(
                "a { transform: translate(\n1,\n1\t); }",
                "a { transform: translate(\n1,\n1\n\t); }",
                "Expected newline before \")\"",
                (3, 2),
            ),
            reject_start(
                "a { color: color(rgb(\n0, 0, 0\n) lightness(\n50%\n)\n); }",
                "a { color: color(\nrgb(\n0, 0, 0\n) lightness(\n50%\n)\n); }",
                "Expected newline after \"(\"",
                (1, 18),
            ),
            reject_start(
                "a { color: color(\nrgb(\n0, 0, 0\n) lightness(50%\n)\n); }",
                "a { color: color(\nrgb(\n0, 0, 0\n) lightness(\n50%\n)\n); }",
                "Expected newline after \"(\"",
                (4, 13),
            ),
            reject_start(
                "a::before { content: attr(data-foo\n); }",
                "a::before { content: attr(\ndata-foo\n); }",
                "Expected newline after \"(\"",
                (1, 27),
            ),
            reject_start(
                "a::before { content: attr(\n\tdata-foo); }",
                "a::before { content: attr(\n\tdata-foo\n); }",
                "Expected newline before \")\"",
                (2, 9),
            ),
            reject_start(
                "a { transform: translate(  1,\n  1\n); }",
                "a { transform: translate(\n  1,\n  1\n); }",
                "Expected newline after \"(\"",
                (1, 26),
            ),
            reject_start(
                "a { transform: translate(1,\r\n1\n); }",
                "a { transform: translate(\r\n1,\r\n1\n); }",
                "Expected newline after \"(\"",
                (1, 26),
            ),
            reject_start(
                "a { transform: translate( /*comment*/ 1,\n  1\n); }",
                "a { transform: translate( /*comment*/\n 1,\n  1\n); }",
                "Expected newline after \"(\"",
                (1, 26),
            ),
            reject_warnings_start(
                "a { transform: translate( /*c1*/ /*c2*/ 1,1 /*c3*/ /*c4*/ ); }",
                "a { transform: translate( /*c1*/ /*c2*/\n 1,1 /*c3*/ /*c4*/\n ); }",
                vec![
                    ("Expected newline after \"(\"".to_owned(), 1, 26),
                    ("Expected newline before \")\"".to_owned(), 1, 58),
                ],
            ),
            reject_warnings_start(
                "a { b: f( /*c*/ /*d*/ ); }",
                "a { b: f( /*c*/\n /*d*/\n ); }",
                vec![
                    ("Expected newline after \"(\"".to_owned(), 1, 10),
                    ("Expected newline before \")\"".to_owned(), 1, 22),
                ],
            ),
            reject_warnings_start(
                "a { b: x/*/*a*/f(1,\n2)c; }",
                "a { b: x/*/*a*/f(\n1,\n2\n)c; }",
                vec![
                    ("Expected newline after \"(\"".to_owned(), 1, 18),
                    ("Expected newline before \")\"".to_owned(), 2, 1),
                ],
            ),
            reject_warnings_start(
                "a { b: g(1,\n2) /*/ f(1,\n2) */ 3; }",
                "a { b: g(\n1,\n2\n) /*/ f(1,\n2) */ 3; }",
                vec![
                    ("Expected newline after \"(\"".to_owned(), 1, 10),
                    ("Expected newline before \")\"".to_owned(), 2, 1),
                ],
            ),
            reject_warnings_start(
                "a { b: f(/*/ c */ 2); }",
                "a { b: f(/*/ c */\n 2\n); }",
                vec![
                    ("Expected newline after \"(\"".to_owned(), 1, 10),
                    ("Expected newline before \")\"".to_owned(), 1, 19),
                ],
            ),
            reject_start(
                "a { b: f(\n2 /*/ c */); }",
                "a { b: f(\n2 /*/ c */\n); }",
                "Expected newline before \")\"",
                (2, 10),
            ),
            reject(
                "a { b: f(); }",
                "a { b: f(\n); }",
                "Expected newline after \"(\"",
                (1, 10, 1, 11),
            ),
            reject(
                "a { b: f( ); }",
                "a { b: f(\n ); }",
                "Expected newline after \"(\"",
                (1, 10, 1, 11),
            ),
            reject_warnings_start(
                "a { b: 1 f(a[b) 2px; }",
                None,
                vec![
                    ("Expected newline after \"(\"".to_owned(), 1, 12),
                    ("Expected newline before \")\"".to_owned(), 1, 14),
                ],
            ),
            reject_warnings_start(
                "a { b: \\61 url(a\"b.png); }",
                "a { b: \\61 url(a\"b.png\n); }",
                vec![
                    ("Expected newline after \"(\"".to_owned(), 1, 16),
                    ("Expected newline before \")\"".to_owned(), 1, 22),
                ],
            ),
            reject_warnings_start(
                "a { b: x(url) x(y)(a(b)c;d); }",
                "a { b: x(\nurl\n) x(\ny\n)(a(\nb\n)c;d); }",
                vec![
                    ("Expected newline after \"(\"".to_owned(), 1, 10),
                    ("Expected newline before \")\"".to_owned(), 1, 12),
                    ("Expected newline after \"(\"".to_owned(), 1, 17),
                    ("Expected newline before \")\"".to_owned(), 1, 17),
                    ("Expected newline after \"(\"".to_owned(), 1, 22),
                    ("Expected newline before \")\"".to_owned(), 1, 22),
                ],
            ),
            reject_warnings_start(
                "a { b: \\61 url(a[b]c.png); }",
                "a { b: \\61 url(\na[b]c.png\n); }",
                vec![
                    ("Expected newline after \"(\"".to_owned(), 1, 16),
                    ("Expected newline before \")\"".to_owned(), 1, 24),
                ],
            ),
            reject_warnings_start(
                "a { --b: f(a{b); }",
                None,
                vec![
                    ("Expected newline after \"(\"".to_owned(), 1, 12),
                    ("Expected newline before \")\"".to_owned(), 1, 14),
                ],
            ),
            reject_warnings_start(
                "a { b: f(a[b]); }",
                "a { b: f(\na[b]\n); }",
                vec![
                    ("Expected newline after \"(\"".to_owned(), 1, 10),
                    ("Expected newline before \")\"".to_owned(), 1, 13),
                ],
            ),
            reject_warnings_start(
                "a { b: f(a{b); }",
                "a { b: f(\na{b\n); }",
                vec![
                    ("Expected newline after \"(\"".to_owned(), 1, 10),
                    ("Expected newline before \")\"".to_owned(), 1, 12),
                ],
            ),
        ];
        Tester::new(CSS_RULE_NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_always_multi_line_a_call_name_hexadecimal_escape_welds_word() {
        let pass: &[&str] = &[
            "a { b: url(a\nb); }",
            "a::before { content: \"(a) ( a)\"; }",
            "a::before { background: url(\n'asdf( Vcxvsd)ASD'\n); }",
            "a { transform: translate(\n1, 1\n); }",
            "a { transform: translate(\r\n1, 1\r\n); }",
            "a { b: fn(1,\u{c}2); }",
            "a { color: color(\nrgb(\n0, 0, 0\n) lightness(\n50%\n)\n); }",
            "a { transform: translate(1, 1); }",
            "a { transform: translate(  1, 1\t); }",
            "$map: (key: value,\nkey2: value2)",
            "a { transform: translate(\n/*comment*/ 1,1\n); }",
            "a { transform: translate( /*comment*/\n1,1\n); }",
            "a { transform: translate(\n1,1\n/*comment*/ ); }",
            "a { transform: translate(\n1,1 /*comment*/\n); }",
            "a { b: f(\n); }",
        ];
        let fail: &[FailCase] = &[
            reject_start(
                "a { b: \\61 url(a\"b.png\n); }",
                None,
                "Expected newline after \"(\" in a multi-line function",
                (1, 16),
            ),
            reject_start(
                "a { transform: translate(1, 1\n); }",
                "a { transform: translate(\n1, 1\n); }",
                "Expected newline after \"(\" in a multi-line function",
                (1, 26),
            ),
            reject_start(
                "a { transform: translate(\n1, 1); }",
                "a { transform: translate(\n1, 1\n); }",
                "Expected newline before \")\" in a multi-line function",
                (2, 4),
            ),
            reject_start(
                "a { transform: translate(  1, 1\n); }",
                "a { transform: translate(\n  1, 1\n); }",
                "Expected newline after \"(\" in a multi-line function",
                (1, 26),
            ),
            reject_start(
                "a { transform: translate(\n1,\n1\t); }",
                "a { transform: translate(\n1,\n1\n\t); }",
                "Expected newline before \")\" in a multi-line function",
                (3, 2),
            ),
            reject_start(
                "a { color: color(rgb(\n0, 0, 0\n) lightness(\n50%\n)\n); }",
                "a { color: color(\nrgb(\n0, 0, 0\n) lightness(\n50%\n)\n); }",
                "Expected newline after \"(\" in a multi-line function",
                (1, 18),
            ),
            reject_start(
                "a { color: color(\nrgb(\n0, 0, 0\n) lightness(50%\n)\n); }",
                "a { color: color(\nrgb(\n0, 0, 0\n) lightness(\n50%\n)\n); }",
                "Expected newline after \"(\" in a multi-line function",
                (4, 13),
            ),
            reject_start(
                "a::before { content: attr(data-foo\n); }",
                "a::before { content: attr(\ndata-foo\n); }",
                "Expected newline after \"(\" in a multi-line function",
                (1, 27),
            ),
            reject_start(
                "a::before { content: attr(\n\tdata-foo); }",
                "a::before { content: attr(\n\tdata-foo\n); }",
                "Expected newline before \")\" in a multi-line function",
                (2, 9),
            ),
            reject_start(
                "a { transform: translate(  1,\n  1\n); }",
                "a { transform: translate(\n  1,\n  1\n); }",
                "Expected newline after \"(\" in a multi-line function",
                (1, 26),
            ),
            reject_start(
                "a { transform: translate(1,\r\n1\n); }",
                "a { transform: translate(\r\n1,\r\n1\n); }",
                "Expected newline after \"(\" in a multi-line function",
                (1, 26),
            ),
            reject_warnings_start(
                "a { b: f(1,\n2) /*/ \" */ \"f(1,\n2)\"; }",
                "a { b: f(\n1,\n2\n) /*/ \" */ \"f(1,\n2)\"; }",
                vec![
                    (
                        "Expected newline after \"(\" in a multi-line function".to_owned(),
                        1,
                        10,
                    ),
                    (
                        "Expected newline before \")\" in a multi-line function".to_owned(),
                        2,
                        1,
                    ),
                ],
            ),
        ];
        Tester::new(CSS_RULE_NAME, json!(["always-multi-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_never_multi_line_the_same_call_holding_group_then_comma() {
        let pass: &[&str] = &[
            "a::before { content: \"(a) ( a)\"; }",
            "a::before { background: url('asdf(Vcxv\nsd\n)ASD'); }",
            "a { transform: translate(1, 1); }",
            "a { transform: translate(1,\r\n1); }",
            "a { color: color(rgb(0, 0, 0) lightness(50%)); }",
            "a { transform: translate(1,\n  1); }",
            "a { transform: translate(1,\n\t\t1); }",
            "$map: (\nkey: value,\nkey2: value2\n)",
            "a { transform: translate(/*comment*/1,\n1); }",
            "a { transform: translate(1,\n1/*comment*/); }",
        ];
        let fail: &[FailCase] = &[
            reject_start(
                "a { b: f(\\61 url(\na(b)c,d)); }",
                "a { b: f(\\61 url(a(b)c,d)); }",
                "Unexpected whitespace after \"(\" in a multi-line function",
                (1, 18),
            ),
            reject_start(
                "a { b: url x(y\n)(a(b)c;d); }",
                None,
                "Unexpected whitespace before \")\" in a multi-line function",
                (1, 15),
            ),
            reject_warnings_start(
                "a { b: url(\na\n) f(\n1\n); }",
                "a { b: url(\na\n) f(1); }",
                vec![
                    (
                        "Unexpected whitespace after \"(\" in a multi-line function".to_owned(),
                        3,
                        5,
                    ),
                    (
                        "Unexpected whitespace before \")\" in a multi-line function".to_owned(),
                        4,
                        2,
                    ),
                ],
            ),
            reject(
                "a { b: f(\n); }",
                "a { b: f(); }",
                "Unexpected whitespace after \"(\" in a multi-line function",
                (1, 10, 1, 11),
            ),
            reject_start(
                "a { transform: translate(\n  1,\n  1); }",
                "a { transform: translate(1,\n  1); }",
                "Unexpected whitespace after \"(\" in a multi-line function",
                (1, 26),
            ),
            reject_start(
                "a { transform: translate(  \n  1,\n  1); }",
                "a { transform: translate(1,\n  1); }",
                "Unexpected whitespace after \"(\" in a multi-line function",
                (1, 26),
            ),
            reject_start(
                "a { transform: translate(1,\n  1\n); }",
                "a { transform: translate(1,\n  1); }",
                "Unexpected whitespace before \")\" in a multi-line function",
                (2, 4),
            ),
            reject_start(
                "a { transform: translate(1,\r\n1\t); }",
                "a { transform: translate(1,\r\n1); }",
                "Unexpected whitespace before \")\" in a multi-line function",
                (2, 2),
            ),
            reject_start(
                "a { color: color(rgb(0,\r\n  0,\r\n  0\r\n) lightness(50%)); }",
                "a { color: color(rgb(0,\r\n  0,\r\n  0) lightness(50%)); }",
                "Unexpected whitespace before \")\" in a multi-line function",
                (3, 5),
            ),
            reject_start(
                "a { color: color(rgb(0, 0, 0) lightness(\n50%)); }",
                "a { color: color(rgb(0, 0, 0) lightness(50%)); }",
                "Unexpected whitespace after \"(\" in a multi-line function",
                (1, 41),
            ),
            reject_warnings_start(
                "a { transform: translate( /*c1*/ /*c2*/ 1,\n1 /*c3*/ /*c4*/ ); }",
                "a { transform: translate(/*c1*//*c2*/1,\n1/*c3*//*c4*/); }",
                vec![
                    (
                        "Unexpected whitespace after \"(\" in a multi-line function".to_owned(),
                        1,
                        26,
                    ),
                    (
                        "Unexpected whitespace before \")\" in a multi-line function".to_owned(),
                        2,
                        16,
                    ),
                ],
            ),
            reject_warnings_start(
                "a { transform: translate( /*c1*//*c2*/1,\n1/*c3*//*c4*/ ); }",
                "a { transform: translate(/*c1*//*c2*/1,\n1/*c3*//*c4*/); }",
                vec![
                    (
                        "Unexpected whitespace after \"(\" in a multi-line function".to_owned(),
                        1,
                        26,
                    ),
                    (
                        "Unexpected whitespace before \")\" in a multi-line function".to_owned(),
                        2,
                        14,
                    ),
                ],
            ),
            reject_warnings_start(
                "a { transform: translate(/*c1*//*c2*/ 1,\n1 /*c3*//*c4*/); }",
                "a { transform: translate(/*c1*//*c2*/1,\n1/*c3*//*c4*/); }",
                vec![
                    (
                        "Unexpected whitespace after \"(\" in a multi-line function".to_owned(),
                        1,
                        26,
                    ),
                    (
                        "Unexpected whitespace before \")\" in a multi-line function".to_owned(),
                        2,
                        14,
                    ),
                ],
            ),
            reject_warnings_start(
                "a { transform: translate(/*c1*/ /*c2*/1,\n1/*c3*/ /*c4*/); }",
                "a { transform: translate(/*c1*//*c2*/1,\n1/*c3*//*c4*/); }",
                vec![
                    (
                        "Unexpected whitespace after \"(\" in a multi-line function".to_owned(),
                        1,
                        26,
                    ),
                    (
                        "Unexpected whitespace before \")\" in a multi-line function".to_owned(),
                        2,
                        14,
                    ),
                ],
            ),
            reject_warnings_start(
                "a {\n\tb: translate(\n\t\t1px//c\n\t);\n}",
                "a {\n\tb: translate(1px//c);\n}",
                vec![
                    (
                        "Unexpected whitespace after \"(\" in a multi-line function".to_owned(),
                        2,
                        15,
                    ),
                    (
                        "Unexpected whitespace before \")\" in a multi-line function".to_owned(),
                        4,
                        1,
                    ),
                ],
            ),
            reject_warnings_start(
                "a { b: f(\n/*c*/\n/*d*/\n); }",
                "a { b: f(/*c*//*d*/); }",
                vec![
                    (
                        "Unexpected whitespace after \"(\" in a multi-line function".to_owned(),
                        1,
                        10,
                    ),
                    (
                        "Unexpected whitespace before \")\" in a multi-line function".to_owned(),
                        3,
                        6,
                    ),
                ],
            ),
            reject_warnings_start(
                "a { b: f(\n/*/ c */ 2\n); }",
                "a { b: f(/*/ c */2); }",
                vec![
                    (
                        "Unexpected whitespace after \"(\" in a multi-line function".to_owned(),
                        1,
                        10,
                    ),
                    (
                        "Unexpected whitespace before \")\" in a multi-line function".to_owned(),
                        2,
                        11,
                    ),
                ],
            ),
            reject_start(
                "a { b: f(f(1,\n2) /*/ c */); }",
                "a { b: f(f(1,\n2)/*/ c */); }",
                "Unexpected whitespace before \")\" in a multi-line function",
                (2, 11),
            ),
        ];
        Tester::new(CSS_RULE_NAME, json!(["never-multi-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_never_multi_line_a_vertical_tab_run_behind_opening_parenthesis() {
        let pass: &[&str] = &[];
        let fail: &[FailCase] = &[
            reject(
                "a { b: f( \u{b}x,\ny); }",
                "a { b: f(\u{b}x,\ny); }",
                "Unexpected whitespace after \"(\" in a multi-line function",
                (1, 10, 1, 11),
            ),
            reject(
                "a { b: f(x,\ny\u{b} ); }",
                "a { b: f(x,\ny\u{b}); }",
                "Unexpected whitespace before \")\" in a multi-line function",
                (2, 3, 2, 4),
            ),
        ];
        Tester::new(CSS_RULE_NAME, json!(["never-multi-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_always_multi_line_a_break_standing_behind_vertical_tab_word() {
        let pass: &[&str] = &[];
        let fail: &[FailCase] = &[reject_warnings(
            "a { b: f(\u{b}\nx,\ny); }",
            "a { b: f(\n\u{b}\nx,\ny\n); }",
            vec![
                (
                    "Expected newline after \"(\" in a multi-line function".to_owned(),
                    (1, 10, 1, 11),
                ),
                (
                    "Expected newline before \")\" in a multi-line function".to_owned(),
                    (3, 1, 3, 2),
                ),
            ],
        )];
        Tester::new(CSS_RULE_NAME, json!(["always-multi-line"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_scss_never_multi_line() {
        let pass: &[&str] = &["a {\n\ttransform: translate(1px, 2px // a /*\n\t);\n}"];
        let fail: &[FailCase] = &[
            reject_warnings_start(
                "a { b: fn(\nurl(a(b))\nx\n); }",
                "a { b: fn(url(a(b))\nx); }",
                vec![
                    (
                        "Unexpected whitespace after \"(\" in a multi-line function".to_owned(),
                        1,
                        11,
                    ),
                    (
                        "Unexpected whitespace before \")\" in a multi-line function".to_owned(),
                        3,
                        2,
                    ),
                ],
            ),
            reject_start(
                "a {\n\ttransform: translate(1px, 2px // keep me\n\t);\n}",
                None,
                "Unexpected whitespace before \")\" in a multi-line function",
                (3, 1),
            ),
            reject_start(
                "a {\n\tt: foo(// c(\n\t\t1px));\n}",
                None,
                "Unexpected whitespace after \"(\" in a multi-line function",
                (2, 9),
            ),
            reject_start(
                "a { b: f(/** c */ /** e */ // d\n 2); }",
                None,
                "Unexpected whitespace after \"(\" in a multi-line function",
                (1, 10),
            ),
            reject_warnings_start(
                "a { b: f(/*b*/ \u{b} //c\n ); }",
                "a { b: f(/*b*/\u{b} //c\n ); }",
                vec![
                    (
                        "Unexpected whitespace after \"(\" in a multi-line function".to_owned(),
                        1,
                        10,
                    ),
                    (
                        "Unexpected whitespace before \")\" in a multi-line function".to_owned(),
                        2,
                        1,
                    ),
                ],
            ),
            reject_warnings_start(
                "a { b: f(/*b*/ //c\n ); }",
                "a { b: f(/*b*///c\n ); }",
                vec![
                    (
                        "Unexpected whitespace after \"(\" in a multi-line function".to_owned(),
                        1,
                        10,
                    ),
                    (
                        "Unexpected whitespace before \")\" in a multi-line function".to_owned(),
                        2,
                        1,
                    ),
                ],
            ),
            reject_warnings_start(
                "a { b: \\61 url(\n'a' \\// c\n) 1px; }",
                "a { b: \\61 url(\n'a' \\// c) 1px; }",
                vec![
                    (
                        "Unexpected whitespace after \"(\" in a multi-line function".to_owned(),
                        1,
                        16,
                    ),
                    (
                        "Unexpected whitespace before \")\" in a multi-line function".to_owned(),
                        2,
                        10,
                    ),
                ],
            ),
        ];
        Tester::new(SCSS_RULE_NAME, json!(["never-multi-line"]), pass, fail)
            .with_fix(true)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn stylelint_scss_always() {
        let pass: &[&str] = &[
            "a { b: fn(\nurl(a(b))\nx\n); }",
            "a {\n\ttransform: translate(1px, 2px // a /*\n\t);\n}",
            "a { t: foo(1px // c) calc(/*b*/\n ,2px\n); }",
            "a { b: f(1px // c) h(2px\n2px); }",
            "a { b: f(/** c */ // d\n 2\n); }",
            "a { b: f(// a\n // b\n 2\n); }",
            "a { b: f(//c \n //d\n 2\n); }",
            "a { b: #{$c}\\61 \\62 rl(a,b); }",
        ];
        let fail: &[FailCase] = &[
            reject_warnings_start(
                "a { b: fn(url(a(b)) x); }",
                "a { b: fn(\nurl(a(b)) x\n); }",
                vec![
                    ("Expected newline after \"(\"".to_owned(), 1, 11),
                    ("Expected newline before \")\"".to_owned(), 1, 21),
                ],
            ),
            reject_messages(
                "a { b: fn(a/url(a(b)) x); }",
                "a { b: fn(\na/url(a(b)) x\n); }",
                vec![
                    "Expected newline after \"(\"".to_owned(),
                    "Expected newline before \")\"".to_owned(),
                ],
            ),
            reject_warnings_start(
                "a {\n\ttransform: translate(1px, calc(1 + 2) // a /*\n\t);\n}",
                "a {\n\ttransform: translate(1px, calc(\n1 + 2\n) // a /*\n\t);\n}",
                vec![
                    ("Expected newline after \"(\"".to_owned(), 2, 33),
                    ("Expected newline before \")\"".to_owned(), 2, 37),
                ],
            ),
            reject_start(
                "a { b: f(/*b*/ //c\n); }",
                "a { b: f(/*b*/\n //c\n); }",
                "Expected newline after \"(\"",
                (1, 10),
            ),
            reject_start(
                "a { b: f(/*b*/ \u{b} //c\n 2\n); }",
                "a { b: f(/*b*/\n \u{b} //c\n 2\n); }",
                "Expected newline after \"(\"",
                (1, 10),
            ),
            reject_start(
                "a { b: f(//c \n /); }",
                "a { b: f(//c \n /\n); }",
                "Expected newline before \")\"",
                (2, 2),
            ),
            reject_warnings_start(
                "a { b: f( url(a(#{$x})) y ); }",
                "a { b: f(\n url(a(#{$x})) y\n ); }",
                vec![
                    ("Expected newline after \"(\"".to_owned(), 1, 10),
                    ("Expected newline before \")\"".to_owned(), 1, 26),
                ],
            ),
            reject_warnings_start(
                "a { b: fn(url(\"a(b)\") c); }",
                "a { b: fn(\nurl(\n\"a(b)\"\n) c\n); }",
                vec![
                    ("Expected newline after \"(\"".to_owned(), 1, 11),
                    ("Expected newline before \")\"".to_owned(), 1, 23),
                    ("Expected newline after \"(\"".to_owned(), 1, 15),
                    ("Expected newline before \")\"".to_owned(), 1, 20),
                ],
            ),
            reject_warnings_start(
                "a { b: fn(url(a(b) /* ) */ c) x); }",
                "a { b: fn(\nurl(a(b) /* ) */ c) x\n); }",
                vec![
                    ("Expected newline after \"(\"".to_owned(), 1, 11),
                    ("Expected newline before \")\"".to_owned(), 1, 31),
                ],
            ),
        ];
        Tester::new(SCSS_RULE_NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn stylelint_scss_always_multi_line() {
        let pass: &[&str] = &[
            "a {\n\ttransform: translate(1px, 2px // a /*\n\t);\n}",
            "a { t: foo(\n1px // c) calc(/*b*/\n ,2px\n); }",
            "a { b: f(/** c */ // d\n 2\n); }",
        ];
        let fail: &[FailCase] = &[];
        Tester::new(SCSS_RULE_NAME, json!(["always-multi-line"]), pass, fail)
            .with_fix(true)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn stylelint_less_never_multi_line_inline_comment_before_closing_parenthesis_parenthesis_cannot()
     {
        let pass: &[&str] = &["a { b: f( 1px // c ) calc(\n2px ); }"];
        let fail: &[FailCase] = &[
            reject_start(
                "a {\n\ttransform: translate(1px, 2px // keep me\n\t);\n}",
                None,
                "Unexpected whitespace before \")\" in a multi-line function",
                (3, 1),
            ),
            reject_start(
                "a {\n\ttransform: translate(1px, 2px // keep me\n\t/* and me */\n\t);\n}",
                None,
                "Unexpected whitespace before \")\" in a multi-line function",
                (4, 1),
            ),
            reject_start(
                "a {\n\ttransform: translate(1px, 2px // keep me /* and me */\n\t);\n}",
                None,
                "Unexpected whitespace before \")\" in a multi-line function",
                (3, 1),
            ),
            reject_start(
                "a {\n\twidth: calc(100%\n\t/ /* cols */);\n}",
                None,
                "Unexpected whitespace before \")\" in a multi-line function",
                (3, 13),
            ),
            reject_start(
                "a {\n\twidth: calc(100%\n\t/ /* cols */\n\t);\n}",
                None,
                "Unexpected whitespace before \")\" in a multi-line function",
                (4, 1),
            ),
            reject_start(
                "a {\n\ttransform: translate(1px, // keep me,\n\t/* and me */\n\t);\n}",
                "a {\n\ttransform: translate(1px, // keep me,\n\t/* and me */);\n}",
                "Unexpected whitespace before \")\" in a multi-line function",
                (4, 1),
            ),
            reject_start(
                "a {\n\ttransform: translate(1px // keep me\n\t/*/ /* and me */);\n}",
                None,
                "Unexpected whitespace before \")\" in a multi-line function",
                (3, 17),
            ),
            reject_start(
                "a {\n\ttransform: translate(1px, 2px\n\t/* keep me */\n\t);\n}",
                "a {\n\ttransform: translate(1px, 2px/* keep me */);\n}",
                "Unexpected whitespace before \")\" in a multi-line function",
                (4, 1),
            ),
            reject_start(
                "a {\n\ttransform: translate(1px, 2px /* keep me */\n\t);\n}",
                "a {\n\ttransform: translate(1px, 2px/* keep me */);\n}",
                "Unexpected whitespace before \")\" in a multi-line function",
                (3, 1),
            ),
            reject_start(
                "a {\n\ttransform: translate(1px, // keep me\n\t2px  );\n}",
                "a {\n\ttransform: translate(1px, // keep me\n\t2px);\n}",
                "Unexpected whitespace before \")\" in a multi-line function",
                (3, 6),
            ),
        ];
        Tester::new(LESS_RULE_NAME, json!(["never-multi-line"]), pass, fail)
            .with_fix(true)
            .with_custom_syntax("postcss-less")
            .test();
    }

    #[test]
    fn stylelint_less_always_an_inline_comment_stands_between_opening_parenthesis() {
        let pass: &[&str] = &[
            "a { t: translate( // c\n  1px, 2px\n); }",
            "a { t: foo(1px // c) calc(/*b*/\n ,2px\n); }",
            "a { t: foo(1px // c) calc(\n2px); }",
            "a { b: f(/** c */ // d\n 2\n); }",
        ];
        let fail: &[FailCase] = &[];
        Tester::new(LESS_RULE_NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .with_custom_syntax("postcss-less")
            .test();
    }

    #[test]
    fn stylelint_less_always_multi_line() {
        let pass: &[&str] = &[
            "a { t: translate( // c\n  1px, 2px\n); }",
            "a {\n\tt: foo(// c(\n\t\t1px)\n\t);\n}",
            "a { t: foo(\n1px // c) calc(/*b*/\n ,2px\n); }",
        ];
        let fail: &[FailCase] = &[];
        Tester::new(LESS_RULE_NAME, json!(["always-multi-line"]), pass, fail)
            .with_fix(true)
            .with_custom_syntax("postcss-less")
            .test();
    }

    #[test]
    fn stylelint_less_always_a_bare_address_name_glued_preceding_word() {
        let pass: &[&str] = &[
            "a { t: translate( // see MDN:\n  1px, 2px\n); }",
            "a {\n\tt: foo(// c(\n\t\t1px)\n\t);\n}",
        ];
        let fail: &[FailCase] = &[reject_messages(
            "a { b: fn(a/url(a(b)) x); }",
            "a { b: fn(\na/url(a(b)) x\n); }",
            vec![
                "Expected newline after \"(\"".to_owned(),
                "Expected newline before \")\"".to_owned(),
            ],
        )];
        Tester::new(LESS_RULE_NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .with_custom_syntax("postcss-less")
            .test();
    }

    #[test]
    fn stylelint_less_never_multi_line_an_address_parentheses_open_double_slash_text() {
        let pass: &[&str] = &[
            "a { t: foo(1px // c) calc(\n2px); }",
            "a { t: foo(1px // c) calc( 2px\n ); }",
        ];
        let fail: &[FailCase] = &[
            reject_warnings_start(
                "a {\n\tt: f( 1px\n\t\t) url(// c(\n\t\t2px);\n}",
                "a {\n\tt: f(1px) url(// c(\n\t\t2px);\n}",
                vec![
                    (
                        "Unexpected whitespace after \"(\" in a multi-line function".to_owned(),
                        2,
                        7,
                    ),
                    (
                        "Unexpected whitespace before \")\" in a multi-line function".to_owned(),
                        3,
                        2,
                    ),
                ],
            ),
            reject_start(
                "a { b: f(1px // c) calc(\n\tg(\n\t2px)); }",
                "a { b: f(1px // c) calc(\n\tg(2px)); }",
                "Unexpected whitespace after \"(\" in a multi-line function",
                (2, 4),
            ),
            reject_start(
                "a { t: translate(// c\n  1px, 2px); }",
                None,
                "Unexpected whitespace after \"(\" in a multi-line function",
                (1, 18),
            ),
            reject_start(
                "a { t: translate( // c\n /*x*/\n , 1px); }",
                None,
                "Unexpected whitespace after \"(\" in a multi-line function",
                (1, 18),
            ),
            reject_start(
                "a {\n\tt: foo(// c(\n\t\t1px));\n}",
                None,
                "Unexpected whitespace after \"(\" in a multi-line function",
                (2, 9),
            ),
            reject_start(
                "a { b: f(/** c */ /** e */ // d\n 2); }",
                None,
                "Unexpected whitespace after \"(\" in a multi-line function",
                (1, 10),
            ),
        ];
        Tester::new(LESS_RULE_NAME, json!(["never-multi-line"]), pass, fail)
            .with_fix(true)
            .with_custom_syntax("postcss-less")
            .test();
    }
}
