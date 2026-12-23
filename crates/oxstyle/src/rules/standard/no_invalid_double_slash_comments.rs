//! Disallows invalid double-slash comments (`no-invalid-double-slash-comments`).
//!
//! # Checked Constructs
//!
//! 1. **Double-Slash Declarations and Selectors**: Reports `//...` comments in
//!    standard CSS where `//` is interpreted by CSS parsers as part of a
//!    selector or property name rather than a comment.
//! 2. **Ignored Constructs**: Skips strings, `/* ... */` block comments,
//!    `url(...)` functions, and valid single-line `//` comments in preprocessor
//!    syntaxes such as SCSS and Less.

use crate::{context::LintContext, lint::semantic::AstKind, utils::skip_escape};
use oxc_css_parser::{Span, Syntax, ast::Stylesheet, token::CommentKind};

crate::define_oxstyle_rule! {
    /// Report double-slash comments where CSS does not support them.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/no-invalid-double-slash-comments>
    ///
    /// ### What it does
    ///
    /// Enable with `true`; there are no rule-specific options. The source scan
    /// looks for `//` at the start of input or after whitespace, `{`, `}`, `;`,
    /// `,`, or `*/`. It skips strings, `url(...)` functions, block comments,
    /// and parser-recognized line comments such as those in SCSS or Less.
    ///
    /// ```css
    /// // Use a block comment instead.
    /// a { color: red; }
    /// ```
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to avoid declarations that browsers ignore. CSS doesn't support `//`
    /// comments, so a comment
    /// [becomes part of the next declaration or selector](https://stackoverflow.com/a/20192639/130652)
    /// and invalidates it.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a {
    ///   //color: pink;
    /// }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a {
    ///   /* color: pink; */
    /// }
    /// ```
    "no-invalid-double-slash-comments", correctness,
    recommended = true,
    short_description = "Disallow invalid double-slash comments.";
    /// Rule implementation for `no-invalid-double-slash-comments`.
        #[derive(Debug, Clone)]
    pub struct NoInvalidDoubleSlashComments;
}

/// Returns the diagnostic message for an invalid double-slash CSS comment.
#[inline]
#[must_use]
pub const fn rejected_message() -> &'static str {
    "Invalid double-slash CSS comment"
}

/// Returns `true` if `b` can be part of a CSS identifier before `url(`.
#[inline]
#[must_use]
const fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b >= 0x80
}

/// Scans `source` for invalid `//` comments outside strings, `/* ... */` block comments,
/// `url(...)` functions, and parser-recognized `line_comments`.
fn double_slash_spans(source: &str, line_comments: &[Span]) -> Vec<Span> {
    let bytes = source.as_bytes();
    if memchr::memmem::find(bytes, b"//").is_none() {
        return Vec::new();
    }
    let len = bytes.len();
    let mut spans = Vec::new();
    let mut i = 0;

    while i < len {
        if bytes.get(i..i + 2) == Some(b"/*") {
            i += 2;
            while i + 1 < len && bytes.get(i..i + 2) != Some(b"*/") {
                i += 1;
            }
            i = (i + 2).min(len);
            continue;
        }

        if bytes[i] == b'\'' || bytes[i] == b'"' {
            let quote = bytes[i];
            i += 1;
            while i < len {
                if bytes[i] == b'\\' {
                    i = skip_escape(source, i);
                } else if bytes[i] == quote {
                    i += 1;
                    break;
                } else {
                    i += 1;
                }
            }
            continue;
        }

        if i + 4 <= len
            && source
                .get(i..i + 4)
                .is_some_and(|s| s.eq_ignore_ascii_case("url("))
            && (i == 0 || !is_ident_byte(bytes[i - 1]))
        {
            i += 4;
            let mut depth = 1u32;
            while i < len && depth > 0 {
                match bytes[i] {
                    b'\\' => {
                        i = skip_escape(source, i);
                    }
                    b'\'' | b'"' => {
                        let quote = bytes[i];
                        i += 1;
                        while i < len {
                            if bytes[i] == b'\\' {
                                i = skip_escape(source, i);
                            } else if bytes[i] == quote {
                                i += 1;
                                break;
                            } else {
                                i += 1;
                            }
                        }
                    }
                    b'(' => {
                        depth += 1;
                        i += 1;
                    }
                    b')' => {
                        depth -= 1;
                        i += 1;
                    }
                    _ => {
                        i += 1;
                    }
                }
            }
            continue;
        }

        if bytes.get(i..i + 2) == Some(b"//") {
            if line_comments.iter().any(|span| span.start as usize == i) {
                while i < len && bytes[i] != b'\n' {
                    i += 1;
                }
                continue;
            }

            let preceded_by_boundary = i == 0
                || bytes[i - 1].is_ascii_whitespace()
                || matches!(bytes[i - 1], b'{' | b'}' | b';' | b',')
                || (i >= 2 && &bytes[i - 2..i] == b"*/");

            if preceded_by_boundary {
                let start = i;
                while i < len && bytes[i] != b'\n' && bytes[i] != b'\r' {
                    i += 1;
                }
                let Ok(start) = u32::try_from(start) else {
                    break;
                };
                let Ok(end) = u32::try_from(i) else {
                    break;
                };
                spans.push(Span { start, end });
                continue;
            }
        }

        i += 1;
    }

    spans
}

/// Checks whether the line immediately preceding `offset` contains an
/// `/* oxstyle-disable-next-line ... */` or compatible
/// `/* stylelint-disable-next-line ... */` comment that suppresses this rule
/// (used as a fallback when `oxc_css_parser` stops lexing comments after the first `//`).
fn is_suppressed_on_previous_line(source: &str, offset: usize) -> bool {
    let before = &source[..offset];
    let line_start = before.rfind('\n').map_or(0, |idx| idx + 1);
    if line_start == 0 {
        return false;
    }
    let prev_line_end = line_start - 1;
    let prev_line_start = source[..prev_line_end].rfind('\n').map_or(0, |idx| idx + 1);
    let prev_line = source[prev_line_start..prev_line_end].trim();
    let Some(inner) = prev_line
        .strip_prefix("/*")
        .and_then(|s| s.strip_suffix("*/"))
        .map(str::trim)
    else {
        return false;
    };
    let Some(rest) = ["oxstyle-disable-next-line", "stylelint-disable-next-line"]
        .into_iter()
        .find_map(|prefix| inner.strip_prefix(prefix))
    else {
        return false;
    };
    let rules = rest.split("--").next().unwrap_or("").trim();
    rules.is_empty()
        || rules
            .split([',', ' ', '\t'])
            .any(|r| r.trim() == NoInvalidDoubleSlashComments::NAME)
}

impl crate::rules::CssRule for NoInvalidDoubleSlashComments {
    fn from_configuration(
        _primary: Option<&serde_json::Value>,
        _secondary: Option<&serde_json::Value>,
    ) -> Option<Self> {
        Some(NoInvalidDoubleSlashComments)
    }
    fn run_once<'a>(&self, ctx: &mut crate::lint::context::LintContext<'a>) {
        let stylesheet = ctx.stylesheet;
        self.check_stylesheet(stylesheet, ctx);
    }
}

crate::impl_rule_runner!(NoInvalidDoubleSlashComments, run_once);

impl NoInvalidDoubleSlashComments {
    fn check_stylesheet<'a>(&self, _ast: &'a Stylesheet<'a>, ctx: &mut LintContext<'a>) {
        if ctx.syntax == Syntax::Less {
            self.check_less_selector_comments(ctx);
            return;
        }
        if ctx.syntax != Syntax::Css {
            return;
        }
        let line_comments: Vec<_> = ctx
            .comments
            .iter()
            .filter(|comment| comment.kind == CommentKind::Line)
            .map(|comment| comment.span)
            .collect();
        for span in double_slash_spans(ctx.source, &line_comments) {
            if is_suppressed_on_previous_line(ctx.source, span.start as usize) {
                continue;
            }
            ctx.report(Self::NAME, span, rejected_message());
        }
    }

    /// Stylelint walks Less rules and flags any comma-separated raw selector
    /// segment that begins with `//`. PostCSS-Less keeps those comments in the
    /// raw selector while stripping them from the semantic selector.
    fn check_less_selector_comments<'a>(&self, ctx: &mut LintContext<'a>) {
        let mut spans = Vec::new();
        for node in ctx.nodes() {
            let AstKind::SelectorList(list) = node.kind() else {
                continue;
            };
            if !matches!(
                ctx.nodes().parent_kind(node.id()),
                Some(AstKind::QualifiedRule(_) | AstKind::SimpleBlock(_) | AstKind::Stylesheet(_))
            ) {
                continue;
            }
            let raw = ctx.slice(list.span);
            collect_less_selector_comment_spans(ctx.source, raw, list.span.start, &mut spans);
        }
        for span in spans {
            if is_suppressed_on_previous_line(ctx.source, span.start as usize) {
                continue;
            }
            ctx.report(Self::NAME, span, rejected_message());
        }
    }
}

fn collect_less_selector_comment_spans(
    source: &str,
    raw_selector: &str,
    base: u32,
    spans: &mut Vec<Span>,
) {
    let bytes = raw_selector.as_bytes();
    let source_len = source.len();
    let mut segment_start = 0usize;
    for index in 0..=bytes.len() {
        if index != bytes.len() && bytes[index] != b',' {
            continue;
        }
        let segment = &raw_selector[segment_start..index];
        let trimmed = segment.trim_start();
        if trimmed.starts_with("//") {
            let start = segment_start + (segment.len() - trimmed.len());
            let mut end = base as usize + start;
            while end < source_len && !matches!(source.as_bytes()[end], b'\n' | b'\r') {
                end += 1;
            }
            spans.push(Span {
                start: base + start as u32,
                end: end as u32,
            });
        }
        segment_start = index + 1;
    }
}

#[cfg(test)]
mod tests {
    use super::{double_slash_spans, rejected_message};
    use crate::tester::{Tester, reject, reject_warnings};
    use oxc_css_parser::Span;
    use serde_json::json;

    const REJECTED: &str = rejected_message();

    #[test]
    fn stylelint_official_suite() {
        let accept = [
            "a { /* color: pink; */ }",
            "/* a { color: pink; } */",
            "a { background: url(//foo.com/bar.png) }",
            "/* stylelint-disable-next-line no-invalid-double-slash-comments */\n.a, // Comment 1\n/* stylelint-disable-next-line no-invalid-double-slash-comments */\n.b, // Comment 2\n.c {\n\tcolor: red;\n}",
            "/* oxstyle-disable-next-line no-invalid-double-slash-comments */\n.a, // Comment 1\n/* oxstyle-disable-next-line no-invalid-double-slash-comments */\n.b, // Comment 2\n.c {\n\tcolor: red;\n}",
        ];

        let fail = [
            reject("// Invalid comment {}\na {}", None, REJECTED, (1, 1, 1, 22)),
            reject("a {\n//color: pink;\n}", None, REJECTED, (2, 1, 2, 15)),
            reject("//a { color: pink; }", None, REJECTED, (1, 1, 1, 21)),
            reject("a, //div { color: pink; }", None, REJECTED, (1, 4, 1, 26)),
            reject("a, //div {\ncolor: pink; }", None, REJECTED, (1, 4, 1, 11)),
            reject("//@media { }", None, REJECTED, (1, 1, 1, 13)),
            reject_warnings(
                ".a, // Comment 1\n/* foo */\n.b, // Comment 2\n.c {\n\tcolor: red;\n}",
                None,
                vec![
                    (REJECTED.to_string(), (1, 5, 1, 17)),
                    (REJECTED.to_string(), (3, 5, 3, 17)),
                ],
            ),
        ];

        Tester::new(
            "no-invalid-double-slash-comments",
            json!(true),
            accept,
            &fail,
        )
        .test();
    }

    #[test]
    fn stylelint_official_scss_and_less_suites() {
        for syntax in ["postcss-scss", "postcss-less"] {
            Tester::new(
                "no-invalid-double-slash-comments",
                json!(true),
                ["// a { color: pink }", "a { \n// color: pink;\n }"],
                [],
            )
            .with_custom_syntax(syntax)
            .test();
        }
    }

    #[test]
    fn less_selector_comments_are_reported() {
        let fail = [
            reject(".a, // comment\n.b {}", None, REJECTED, (1, 5, 1, 15)),
            reject(".c,\n// another\n.d {}", None, REJECTED, (2, 1, 2, 11)),
        ];
        Tester::new("no-invalid-double-slash-comments", json!(true), [], fail)
            .with_custom_syntax("postcss-less")
            .test();
    }

    #[test]
    fn comment_placement_and_false_positives() {
        assert_eq!(
            double_slash_spans("// invalid selector", &[]),
            [Span { start: 0, end: 19 }]
        );
        assert_eq!(
            double_slash_spans("@media // invalid prelude", &[]),
            [Span { start: 7, end: 25 }]
        );
        assert!(double_slash_spans("a { background: url(//cdn.example/x); }", &[]).is_empty());
        assert!(double_slash_spans("a { background: url( //cdn.example/x ); }", &[]).is_empty());
        assert!(double_slash_spans("// valid scss", &[Span { start: 0, end: 13 }]).is_empty());

        let fail = [
            reject("a,//div { color: pink; }", None, REJECTED, (1, 3, 1, 25)),
            reject(
                "/* foo *///div { color: pink; }",
                None,
                REJECTED,
                (1, 10, 1, 32),
            ),
        ];
        Tester::new(
            "no-invalid-double-slash-comments",
            json!(true),
            ["a { content: \"// not a comment\"; }"],
            &fail,
        )
        .test();
    }
}
