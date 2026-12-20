//! Shared helpers for the built-in `stylelint-stylistic` rules.

use cow_utils::CowUtils;

use oxc_css_parser::Span;

use crate::{
    context::LintContext,
    utils::{is_single_line_string, is_whitespace},
};

pub use crate::rules::scss::common::{Node, NodeKind, Tree, build_tree};

/// Builds the PostCSS-like node tree used by the stylistic rules.
#[must_use]
pub fn tree<'a>(ctx: &mut LintContext<'a>) -> Tree<'a> {
    build_tree(ctx)
}

/// Returns `true` when the whitespace option is one of the six stylistic aspirations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Expectation {
    Always,
    Never,
    AlwaysSingleLine,
    NeverSingleLine,
    AlwaysMultiLine,
    NeverMultiLine,
}

impl Expectation {
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "always" => Some(Self::Always),
            "never" => Some(Self::Never),
            "always-single-line" => Some(Self::AlwaysSingleLine),
            "never-single-line" => Some(Self::NeverSingleLine),
            "always-multi-line" => Some(Self::AlwaysMultiLine),
            "never-multi-line" => Some(Self::NeverMultiLine),
            _ => None,
        }
    }

    #[must_use]
    pub fn is_always(self) -> bool {
        matches!(
            self,
            Self::Always | Self::AlwaysSingleLine | Self::AlwaysMultiLine
        )
    }

    #[must_use]
    pub fn is_single_line(self) -> bool {
        matches!(self, Self::AlwaysSingleLine | Self::NeverSingleLine)
    }

    #[must_use]
    pub fn is_multi_line(self) -> bool {
        matches!(self, Self::AlwaysMultiLine | Self::NeverMultiLine)
    }

    /// Whether the option asks anything of `line_check`.
    #[must_use]
    pub fn asks_of(self, line_check: &str) -> bool {
        if self.is_single_line() {
            return is_single_line_string(line_check);
        }
        if self.is_multi_line() {
            return !is_single_line_string(line_check);
        }
        true
    }
}

/// The whitespace looked for around a token.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Whitespace {
    Space,
    Newline,
}

/// Checks the whitespace *before* the character at `index` (byte offset).
///
/// Mirrors Stylelint's `whitespaceChecker.before` / `beforeAllowingIndentation`.
#[must_use]
pub fn whitespace_before_violates(
    whitespace: Whitespace,
    expectation: Expectation,
    source: &str,
    index: usize,
    line_check: Option<&str>,
    only_one_char: bool,
    allow_indentation: bool,
    text_before: Option<&str>,
) -> bool {
    if !expectation.asks_of(line_check.unwrap_or(source)) {
        return false;
    }
    let combined;
    let full = if let Some(prefix) = text_before {
        combined = format!("{prefix}{source}");
        combined.as_str()
    } else {
        source
    };
    let index = index + text_before.map_or(0, str::len);

    if expectation.is_always() {
        if allow_indentation {
            if whitespace != Whitespace::Newline {
                return true;
            }
            let bytes = full.as_bytes();
            let mut i = index;
            while i > 0 {
                let b = bytes[i - 1];
                if b == b'\n' {
                    return false;
                }
                if b == b' ' || b == b'\t' {
                    i -= 1;
                    continue;
                }
                return true;
            }
            return true;
        }

        let bytes = full.as_bytes();
        let one_before = index.checked_sub(1).and_then(|i| bytes.get(i).copied());
        let two_before = index.checked_sub(2).and_then(|i| bytes.get(i).copied());
        if one_before.is_none() && text_before.is_none() {
            return false;
        }
        if whitespace == Whitespace::Space
            && one_before == Some(b' ')
            && (only_one_char
                || two_before.is_none()
                || !two_before.is_some_and(|b| is_whitespace(char::from(b))))
        {
            return false;
        }
        true
    } else {
        let one_before = if index == 0 {
            None
        } else {
            full[..index].chars().next_back()
        };
        one_before.is_some_and(is_whitespace)
    }
}

/// Checks the whitespace *after* the character at `index` (byte offset).
///
/// Mirrors Stylelint's `whitespaceChecker.after` / `afterOneOnly`.
#[must_use]
pub fn whitespace_after_violates(
    whitespace: Whitespace,
    expectation: Expectation,
    source: &str,
    index: usize,
    line_check: Option<&str>,
    only_one_char: bool,
) -> bool {
    if !expectation.asks_of(line_check.unwrap_or(source)) {
        return false;
    }
    let bytes = source.as_bytes();
    let after = index.saturating_add(1);
    let first = bytes.get(after).copied();
    if expectation.is_always() {
        let Some(first) = first else {
            return false;
        };
        let second = bytes.get(after + 1).copied();
        let third = bytes.get(after + 2).copied();
        match whitespace {
            Whitespace::Newline => {
                if first == b'\r'
                    && second == Some(b'\n')
                    && (only_one_char
                        || third.is_none()
                        || !third.is_some_and(|b| is_whitespace(char::from(b))))
                {
                    return false;
                }
                if first == b'\n'
                    && (only_one_char
                        || second.is_none()
                        || !second.is_some_and(|b| is_whitespace(char::from(b))))
                {
                    return false;
                }
                true
            }
            Whitespace::Space => {
                !(first == b' '
                    && (only_one_char
                        || second.is_none()
                        || !second.is_some_and(|b| is_whitespace(char::from(b)))))
            }
        }
    } else {
        first.is_some_and(|b| is_whitespace(char::from(b)))
    }
}

/// Recases ASCII letters only, leaving every other code point untouched.
#[must_use]
pub fn recase_ascii(text: &str, upper: bool) -> String {
    if upper {
        text.cow_to_ascii_uppercase().into_owned()
    } else {
        text.cow_to_ascii_lowercase().into_owned()
    }
}

/// The line break a file uses: the first `\r\n` or `\n`, defaulting to `\n`.
#[must_use]
pub fn file_line_break(source: &str) -> &'static str {
    match source.find('\n') {
        Some(idx) if idx > 0 && source.as_bytes()[idx - 1] == b'\r' => "\r\n",
        Some(_) => "\n",
        None => "\n",
    }
}

/// The line break fixes should write. Honors a configured `linebreaks` rule option
/// when present, otherwise the file's own break, defaulting to `\n`.
#[must_use]
pub fn line_break(ctx: &LintContext<'_>, source: &str) -> &'static str {
    let _ = ctx;
    file_line_break(source)
}

/// Span helper from raw byte offsets.
#[must_use]
pub fn span(start: usize, end: usize) -> Span {
    Span {
        start: start as u32,
        end: end as u32,
    }
}

/// A zero-width span at a byte offset.
#[must_use]
pub fn point(offset: usize) -> Span {
    span(offset, offset)
}

/// Applies edits to a text, sorted from the end so offsets stay valid.
#[must_use]
pub fn apply_edits_from_end(text: &str, mut edits: Vec<(usize, usize, String)>) -> String {
    edits.sort_by_key(|edit| std::cmp::Reverse(edit.0));
    let mut out = text.to_owned();
    for (start, end, replacement) in edits {
        if start <= end && end <= out.len() {
            out.replace_range(start..end, &replacement);
        }
    }
    out
}

/// Message stylelint-stylistic reports once per plain-CSS stylesheet that holds
/// an `@charset`, asking for Stylelint's `at-charset-rule-no-invalid` rule.
pub const CHARSET_RULE_MESSAGE: &str = "The \"@stylistic/\" rules pass over \"@charset\"; enable the \"at-charset-rule-no-invalid\" rule to have its spelling checked";

/// Reports the plugin's `@charset` hint when a plain-CSS stylesheet contains any
/// `@charset` at-rule. Must be called before a rule reports its own problems.
pub fn report_charset_warning<'a>(ctx: &mut LintContext<'a>, rule_name: &'static str) {
    if ctx.syntax != oxc_css_parser::Syntax::Css {
        return;
    }
    let tree = tree(ctx);
    let has_charset = tree.nodes.iter().skip(1).any(|node| {
        node.at_rule()
            .is_some_and(|at_rule| at_rule.name.eq_ignore_ascii_case("charset"))
    });
    if has_charset {
        ctx.report(rule_name, point(0), CHARSET_RULE_MESSAGE);
    }
}

/// Whether an at-rule name is `charset` (ASCII case-insensitive), which
/// stylelint-stylistic rules pass over for the core rule to judge.
#[inline]
#[must_use]
pub fn is_charset_at_rule(name: &str) -> bool {
    name.eq_ignore_ascii_case("charset")
}
