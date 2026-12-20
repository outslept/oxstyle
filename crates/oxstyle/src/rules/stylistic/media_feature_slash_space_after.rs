//! `@stylistic/media-feature-slash-space-after` - require a single space after the
//! solidus of a media-feature ratio.
//!
//! Checks separator solidi in `@media` params, skipping math functions, bare `url()`
//! addresses, strings, comments and (under Sass) solidi read as division between
//! variables/calls. Warnings start at the solidus. This module also hosts the shared
//! slash checker used by `media-feature-slash-space-before`.

use cow_utils::CowUtils;

use oxc_css_parser::Syntax;
use serde_json::Value;

use super::common::{
    Expectation, Whitespace, point, report_charset_warning, tree, whitespace_after_violates,
    whitespace_before_violates,
};
use super::media_feature_colon_space_after::{
    VpFunction, VpKind, VpNode, comment_spans, edit_keeps_escaped_character, media_rules,
    parse_value, read_ident_char, run_copy, url_rereads_guard, whitespace_run_end,
    whitespace_run_start,
};
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Require a single space or disallow whitespace after the solidus of a ratio in media features.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/media-feature-slash-space-after/README.md>
    ///
    /// ### What it does
    ///
    /// Enforces `"always"` (a single space after `/`) or `"never"` (no whitespace after it)
    /// for separator solidi in `@media` params, in colon form `(aspect-ratio: 16 / 9)` and
    /// range form `(16 / 9 <= aspect-ratio)`. A solidus inside a math function, a `url()`
    /// address, a string or a comment is not read, and Sass divisions between variables or
    /// calls are skipped.
    ///
    /// ### Why is this bad?
    ///
    /// Consistent spacing around a ratio solidus keeps media queries readable. Auto-fix
    /// rewrites the leading CSS whitespace run after the solidus, leaving the warning
    /// unfixed where joining code would move it into a `//` comment or change how a bare
    /// `url(...)` is tokenized.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for `"always"`:
    /// ```css
    /// @media (aspect-ratio: 16/9) {}
    /// ```
    ///
    /// Examples of **correct** code for `"always"`:
    /// ```css
    /// @media (aspect-ratio: 16/ 9) {}
    /// ```
    ///
    /// Examples of **incorrect** code for `"never"`:
    /// ```css
    /// @media (aspect-ratio: 16/ 9) {}
    /// ```
    ///
    /// Examples of **correct** code for `"never"`:
    /// ```css
    /// @media (aspect-ratio: 16/9) {}
    /// ```
    "@stylistic/media-feature-slash-space-after", style, fix = fix;
    #[derive(Debug, Clone)]
    pub struct StylisticMediaFeatureSlashSpaceAfter {
        /// `true` for `"always"`, `false` for `"never"`.
        always: bool,
    }
}

impl CssRule for StylisticMediaFeatureSlashSpaceAfter {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let always = match primary?.as_str()? {
            "always" => true,
            "never" => false,
            // Other primaries are invalid options for this rule.
            _ => return None,
        };
        Some(Self { always })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        check_media_feature_slashes(ctx, Self::NAME, false, self.always);
    }
}

crate::impl_rule_runner!(StylisticMediaFeatureSlashSpaceAfter, run_once);

/// Mirror of `isStandardSyntaxValue`: skips interpolation and `$var`/leading-operator values.
fn is_standard_media_value(value: &str) -> bool {
    let mut normalized = value;
    if normalized.starts_with(['-', '+', '*', '/']) {
        normalized = &normalized[1..];
    }
    if normalized.starts_with('$') {
        return false;
    }
    !crate::utils::has_interpolation(normalized) && !normalized.contains("__MSG_")
}

/// Math functions whose `/` is division, not a ratio separator (vendor prefix stripped).
fn is_math_function(name: &str) -> bool {
    let lower = name.cow_to_ascii_lowercase();
    let stripped = if let Some(rest) = lower.strip_prefix('-') {
        rest.find('-')
            .map_or_else(|| lower.as_ref(), |p| &lower[p + 2..])
    } else {
        lower.as_ref()
    };
    matches!(
        stripped,
        "abs"
            | "acos"
            | "asin"
            | "atan"
            | "atan2"
            | "calc"
            | "clamp"
            | "cos"
            | "exp"
            | "hypot"
            | "log"
            | "max"
            | "min"
            | "mod"
            | "pow"
            | "rem"
            | "round"
            | "sign"
            | "sin"
            | "sqrt"
            | "tan"
    )
}

fn ends_in_open_hex_escape(word: &str) -> bool {
    let bytes = word.as_bytes();
    let mut i = bytes.len();
    let mut count = 0;
    while i > 0 && bytes[i - 1].is_ascii_hexdigit() && count < 6 {
        i -= 1;
        count += 1;
    }
    if count == 0 || i == 0 || bytes[i - 1] != b'\\' {
        return false;
    }
    // An escape closed on whitespace inside the word is not open at its end.
    true
}

/// Reads a call name, welding a preceding hex escape word split by the value parser
/// (for example `\75 rl(` -> `\75 rl`) so address names are recognized.
pub(super) fn read_call_name(node: &VpFunction, index: usize, siblings: &[VpNode]) -> String {
    let mut name = node.name.clone();
    let mut at = index;
    while at >= 2 {
        let space = &siblings[at - 1];
        let word = &siblings[at - 2];
        let (VpKind::Space { value: space_value }, VpKind::Word { value: word_value }) =
            (&space.kind, &word.kind)
        else {
            break;
        };
        let terminator = matches!(
            space_value.as_str(),
            " " | "\t" | "\n" | "\r" | "\x0c" | "\r\n"
        );
        if !terminator || !ends_in_open_hex_escape(word_value) {
            break;
        }
        name = format!("{word_value}{space_value}{name}");
        at -= 2;
    }
    name
}

/// Returns the suffix of a value-parser word after the last character that ends a name,
/// so glued prefixes like `1%url` still expose the `url` call to address detection.
fn read_name_in_word(name: &str) -> String {
    let mut interpolations = 0usize;
    let mut ended = false;
    let mut previous: Option<char> = None;
    let mut opening = 0usize;
    let mut index = 0usize;
    while index < name.len() {
        let Some(ch) = name[index..].chars().next() else {
            break;
        };
        if ch == '\\' {
            let (_, end) = read_ident_char(name, index);
            index = end.max(index + 1);
            previous = None;
            continue;
        }
        if ch == '}' && interpolations > 0 && !ended {
            interpolations -= 1;
        } else {
            if ch == '{' && previous.is_some_and(|p| p == '#' || p == '@') {
                interpolations += 1;
            }
            if ch == '}' {
                ended = true;
            }
            let identifier =
                ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' || (ch as u32) >= 0x80;
            if !identifier && ch != '#' && ch != '@' {
                opening = index + ch.len_utf8();
            }
        }
        previous = Some(ch);
        index += ch.len_utf8();
    }
    name[opening.min(name.len())..].to_string()
}

fn names_an_address(name: &str) -> bool {
    let mut index = 0usize;
    for letter in "url".chars() {
        let (ch, end) = read_ident_char(name, index);
        if ch.is_none_or(|c| c.to_ascii_lowercase() != letter) {
            return false;
        }
        index = end;
    }
    index == name.len()
}

/// Whether a function call's name resolves to `url` in any CSS spelling.
pub(super) fn opens_an_address(node: &VpFunction, index: usize, siblings: &[VpNode]) -> bool {
    let name = read_call_name(node, index, siblings);
    names_an_address(&read_name_in_word(&name))
}

/// Whether a `url()` call opens with a quoted string after only CSS whitespace.
pub(super) fn quotes_its_address(node: &VpFunction) -> bool {
    matches!(node.nodes.first().map(|n| &n.kind), Some(VpKind::String))
        && node
            .before
            .chars()
            .all(|c| matches!(c, ' ' | '\n' | '\t' | '\r' | '\x0c'))
}

fn is_standard_function(node: &VpFunction, index: usize, siblings: &[VpNode]) -> bool {
    if node.name.is_empty() {
        return false;
    }
    if node.name.starts_with("#{") || node.name.starts_with("${") || node.name.starts_with('`') {
        return false;
    }
    let name = read_call_name(node, index, siblings);
    !(name.starts_with("#{") || name.starts_with("${") || name.starts_with('`'))
}

fn bare_address_end(text: &str, open_index: usize) -> usize {
    let bytes = text.as_bytes();
    let mut depth = 1usize;
    let mut index = open_index;
    while index < bytes.len() && depth > 0 {
        match bytes[index] {
            b'\\' => index += 1,
            b'(' => depth += 1,
            b')' => depth -= 1,
            _ => {}
        }
        index += 1;
    }
    index
}

fn is_scss_variable(value: &str) -> bool {
    value.starts_with('$') || value.contains(".$")
}

/// Sass reads `/` as division when either adjacent operand is a variable or a non-plain
/// call (`var()`/`env()` stay separators); CSS and Less always treat it as a separator.
fn reads_slash_as_operator(syntax: Syntax, left: Option<&VpNode>, right: Option<&VpNode>) -> bool {
    if syntax != Syntax::Scss && syntax != Syntax::Sass {
        return false;
    }
    let operand = |node: Option<&VpNode>| -> bool {
        let Some(node) = node else {
            return false;
        };
        match &node.kind {
            VpKind::Function(func) => {
                !matches!(func.name.cow_to_ascii_lowercase().as_ref(), "env" | "var")
            }
            VpKind::Word { value } => {
                let stripped = value.strip_prefix(['-', '+', '*', '/']).unwrap_or(value);
                is_scss_variable(stripped)
            }
            _ => false,
        }
    };
    operand(left) || operand(right)
}

/// Walks value-parser nodes and records separator solidi, descending into nameless
/// groups and calls while skipping bare addresses, math functions and non-standard calls.
fn walk_for_slashes(nodes: &[VpNode], blanked: &str, syntax: Syntax, out: &mut Vec<usize>) {
    let mut address_end = 0usize;
    for (at, node) in nodes.iter().enumerate() {
        if node.source_index < address_end {
            continue;
        }
        match &node.kind {
            VpKind::Div { value, before, .. } => {
                let index = node.source_index + before.len();
                let bytes = blanked.as_bytes();
                let pairs = (index > 0 && bytes.get(index - 1) == Some(&b'/'))
                    || bytes.get(index + 1) == Some(&b'/');
                if *value == '/'
                    && !pairs
                    && !reads_slash_as_operator(
                        syntax,
                        nodes.get(at.wrapping_sub(1)),
                        nodes.get(at + 1),
                    )
                {
                    out.push(index);
                }
            }
            VpKind::Function(func) => {
                if func.name.is_empty() {
                    walk_for_slashes(&func.nodes, blanked, syntax, out);
                    continue;
                }
                if opens_an_address(func, at, nodes) && !quotes_its_address(func) {
                    let open = node.source_index + func.name.len() + 1;
                    address_end = bare_address_end(blanked, open);
                    continue;
                }
                if !is_standard_function(func, at, nodes) || is_math_function(&func.name) {
                    continue;
                }
                walk_for_slashes(&func.nodes, blanked, syntax, out);
            }
            _ => {}
        }
    }
}

/// Shared implementation of both media-feature slash space rules.
///
/// Comments are blanked and the value parser finds separator solidi in source order.
/// Each violation is reported at the solidus itself (unlike the after-side range/colon
/// rules). Fixes measure whitespace on the escape-masked copy and are refused when the
/// edit would change the character behind a trailing backslash or switch how a following
/// bare `url(...)` address is tokenized. A solidus at the head of the params carries its
/// leading run in the raw between the at-rule name and params; `never` leaves that run in
/// place so the at-rule name and params stay separated.
pub(super) fn check_media_feature_slashes(
    ctx: &mut LintContext<'_>,
    rule_name: &'static str,
    before: bool,
    always: bool,
) {
    report_charset_warning(ctx, rule_name);
    let tree = tree(ctx);
    let rules = media_rules(&tree, ctx.syntax);
    for rule in rules {
        if !is_standard_media_value(rule.params) {
            continue;
        }
        let params = rule.params;
        let comments = comment_spans(params, ctx.syntax);
        let mut blanked_bytes = params.as_bytes().to_vec();
        for c in &comments {
            for b in &mut blanked_bytes[c.start..c.end] {
                *b = b' ';
            }
        }
        let blanked = String::from_utf8(blanked_bytes).unwrap_or_default();
        let nodes = parse_value(&blanked);
        let mut slashes = Vec::new();
        walk_for_slashes(&nodes, &blanked, ctx.syntax, &mut slashes);
        if slashes.is_empty() {
            continue;
        }
        let run_text = run_copy(params, ctx.syntax);
        let expectation = if always {
            Expectation::Always
        } else {
            Expectation::Never
        };
        let written = if always { " " } else { "" };
        let prefix = &ctx.source[rule.name_end.min(rule.offset)..rule.offset];
        let mut has_head = false;
        for slash in slashes.iter().copied() {
            if before && slash == 0 {
                has_head = true;
                continue;
            }
            let violates = if before {
                whitespace_before_violates(
                    Whitespace::Space,
                    expectation,
                    &run_text,
                    slash,
                    None,
                    false,
                    false,
                    None,
                )
            } else {
                whitespace_after_violates(
                    Whitespace::Space,
                    expectation,
                    &run_text,
                    slash,
                    None,
                    false,
                )
            };
            if !violates {
                continue;
            }
            let message = match (before, always) {
                (false, true) => "Expected single space after \"/\"",
                (false, false) => "Unexpected whitespace after \"/\"",
                (true, true) => "Expected single space before \"/\"",
                (true, false) => "Unexpected whitespace before \"/\"",
            };
            let (span_start, span_end, edit_end) = if before {
                let start = whitespace_run_start(&run_text, slash);
                (start, slash, slash)
            } else {
                let end = whitespace_run_end(&run_text, slash + 1);
                (slash + 1, end, end)
            };
            let fixable = edit_keeps_escaped_character(params, span_start, span_end, written)
                && !url_rereads_guard(params, edit_end);
            let fix = if fixable {
                Some(Fix::single(
                    super::common::span(rule.offset + span_start, rule.offset + span_end),
                    written,
                ))
            } else {
                None
            };
            ctx.report_with_fix(rule_name, point(rule.offset + slash), message, fix);
        }
        if has_head {
            let head_violates = whitespace_before_violates(
                Whitespace::Space,
                expectation,
                &run_text,
                0,
                None,
                false,
                false,
                Some(prefix),
            );
            if head_violates {
                let message = if always {
                    "Expected single space before \"/\""
                } else {
                    "Unexpected whitespace before \"/\""
                };
                let fix = if always {
                    let run_start = whitespace_run_start(prefix, prefix.len());
                    Some(Fix::single(
                        super::common::span(rule.name_end + run_start, rule.offset),
                        " ",
                    ))
                } else {
                    None
                };
                ctx.report_with_fix(rule_name, point(rule.offset), message, fix);
            }
        }
    }
}

// Ported from the upstream stylelint-stylistic testRule suites.
#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::StylisticMediaFeatureSlashSpaceAfter;
    use crate::tester::{ExpectedWarning, FailCase, Tester, reject, reject_start};

    const NAME: &str = StylisticMediaFeatureSlashSpaceAfter::NAME;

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
            "@media (aspect-ratio: 16 / 9) {}",
            "@mEdIa (aspect-ratio: 16 / 9) {}",
            "@MEDIA (aspect-ratio: 16 / 9) {}",
            "@media (aspect-ratio: 16/ 9) {}",
            "@media (16 / 9 <= aspect-ratio) {}",
            "@media (16 / 9 <= aspect-ratio <= 2 / 1) {}",
            "@media (min-aspect-ratio: 1 / 1) and (max-aspect-ratio: 2 / 1) {}",
            "@media ((aspect-ratio: 16 / 9) and (width > 1px)) {}",
            "@media /*(aspect-ratio: 16/9) and*/ (width <= 3em) {}",
            "@media (aspect-ratio: 16 / /*c*/9) {}",
            "@media (min-width: calc(100px/2)) {}",
            "@media (width >= url(a/b)) {}",
            "@media (width >= 1px) { a { grid-area: 1/2; } }",
        ];
        let fail = [
            reject_start(
                "@media (c: url(\"x\", 1/2)) {}",
                Some("@media (c: url(\"x\", 1/ 2)) {}"),
                "Expected single space after \"/\"",
                (1, 22),
            ),
            reject_start(
                "@media (aspect-ratio: 16/9) {}",
                Some("@media (aspect-ratio: 16/ 9) {}"),
                "Expected single space after \"/\"",
                (1, 25),
            ),
            reject_start(
                "@mEdIa (aspect-ratio: 16/9) {}",
                Some("@mEdIa (aspect-ratio: 16/ 9) {}"),
                "Expected single space after \"/\"",
                (1, 25),
            ),
            reject_start(
                "@MEDIA (aspect-ratio: 16/9) {}",
                Some("@MEDIA (aspect-ratio: 16/ 9) {}"),
                "Expected single space after \"/\"",
                (1, 25),
            ),
            reject_start(
                "@media (aspect-ratio: 16/\t9) {}",
                Some("@media (aspect-ratio: 16/ 9) {}"),
                "Expected single space after \"/\"",
                (1, 25),
            ),
            reject_start(
                "@media (aspect-ratio: 16/  9) {}",
                Some("@media (aspect-ratio: 16/ 9) {}"),
                "Expected single space after \"/\"",
                (1, 25),
            ),
            reject_start(
                "@media (aspect-ratio: 16/\n9) {}",
                Some("@media (aspect-ratio: 16/ 9) {}"),
                "Expected single space after \"/\"",
                (1, 25),
            ),
            reject_start(
                "@media (aspect-ratio: 16/\r\n9) {}",
                Some("@media (aspect-ratio: 16/ 9) {}"),
                "Expected single space after \"/\"",
                (1, 25),
            ),
            reject_start(
                "@media (16/9 <= aspect-ratio) {}",
                Some("@media (16/ 9 <= aspect-ratio) {}"),
                "Expected single space after \"/\"",
                (1, 11),
            ),
            reject_starts(
                "@media (min-aspect-ratio: 1/1) and (max-aspect-ratio: 2/1) {}",
                Some("@media (min-aspect-ratio: 1/ 1) and (max-aspect-ratio: 2/ 1) {}"),
                vec![
                    ("Expected single space after \"/\"", (1, 28)),
                    ("Expected single space after \"/\"", (1, 56)),
                ],
            ),
            reject_start(
                "@media ((aspect-ratio: 16/9) and (width > 1px)) {}",
                Some("@media ((aspect-ratio: 16/ 9) and (width > 1px)) {}"),
                "Expected single space after \"/\"",
                (1, 26),
            ),
            reject_start(
                "@media (aspect-ratio: 16 //*c*/ 9) {}",
                Some("@media (aspect-ratio: 16 / /*c*/ 9) {}"),
                "Expected single space after \"/\"",
                (1, 26),
            ),
            reject(
                "@media (aspect-ratio: 16 /\u{b}9) {}",
                Some("@media (aspect-ratio: 16 / \u{b}9) {}"),
                "Expected single space after \"/\"",
                (1, 26, 1, 27),
            ),
        ];
        let mut tester = Tester::new(NAME, json!(["always"]), pass, &fail);
        tester = tester.with_fix(true);
        tester.test();
    }

    #[test]
    fn stylelint_never() {
        let pass = [
            "@media (aspect-ratio: 16 /9) {}",
            "@mEdIa (aspect-ratio: 16 /9) {}",
            "@MEDIA (aspect-ratio: 16 /9) {}",
            "@media (aspect-ratio: 16/9) {}",
            "@media (16/9 <= aspect-ratio) {}",
            "@media (min-aspect-ratio: 1/1) and (max-aspect-ratio: 2/1) {}",
            "@media (aspect-ratio: 16/9) /*and (aspect-ratio: 16 / 9)*/ {}",
            "@media (aspect-ratio: 16 //*c*/ 9) {}",
            "@media (min-width: calc(100px / 2)) {}",
        ];
        let fail = [
            reject_start(
                "@media (aspect-ratio: 16/ 9) {}",
                Some("@media (aspect-ratio: 16/9) {}"),
                "Unexpected whitespace after \"/\"",
                (1, 25),
            ),
            reject_start(
                "@mEdIa (aspect-ratio: 16/ 9) {}",
                Some("@mEdIa (aspect-ratio: 16/9) {}"),
                "Unexpected whitespace after \"/\"",
                (1, 25),
            ),
            reject_start(
                "@MEDIA (aspect-ratio: 16/ 9) {}",
                Some("@MEDIA (aspect-ratio: 16/9) {}"),
                "Unexpected whitespace after \"/\"",
                (1, 25),
            ),
            reject_start(
                "@media (aspect-ratio: 16/  9) {}",
                Some("@media (aspect-ratio: 16/9) {}"),
                "Unexpected whitespace after \"/\"",
                (1, 25),
            ),
            reject_start(
                "@media (aspect-ratio: 16/\t9) {}",
                Some("@media (aspect-ratio: 16/9) {}"),
                "Unexpected whitespace after \"/\"",
                (1, 25),
            ),
            reject_start(
                "@media (aspect-ratio: 16/\n9) {}",
                Some("@media (aspect-ratio: 16/9) {}"),
                "Unexpected whitespace after \"/\"",
                (1, 25),
            ),
            reject_start(
                "@media (aspect-ratio: 16/\r\n9) {}",
                Some("@media (aspect-ratio: 16/9) {}"),
                "Unexpected whitespace after \"/\"",
                (1, 25),
            ),
            reject_starts(
                "@media (min-aspect-ratio: 1/ 1) and (max-aspect-ratio: 2/ 1) {}",
                Some("@media (min-aspect-ratio: 1/1) and (max-aspect-ratio: 2/1) {}"),
                vec![
                    ("Unexpected whitespace after \"/\"", (1, 28)),
                    ("Unexpected whitespace after \"/\"", (1, 57)),
                ],
            ),
            reject_start(
                "@media (aspect-ratio: 16 / /*c*/9) {}",
                Some("@media (aspect-ratio: 16 //*c*/9) {}"),
                "Unexpected whitespace after \"/\"",
                (1, 26),
            ),
            reject(
                "@media (aspect-ratio: 16/ \u{b}9) {}",
                Some("@media (aspect-ratio: 16/\u{b}9) {}"),
                "Unexpected whitespace after \"/\"",
                (1, 25, 1, 26),
            ),
            reject_start(
                "@media (a: 1/ url(b\"c)) { d { e: 1px } }",
                None,
                "Unexpected whitespace after \"/\"",
                (1, 13),
            ),
        ];
        let mut tester = Tester::new(NAME, json!(["never"]), pass, &fail);
        tester = tester.with_fix(true);
        tester.test();
    }

    #[test]
    fn stylelint_scss_always() {
        let pass = ["@media (aspect-ratio: 16/#{$a}) {}"];
        let fail = [reject_start(
            "@media (a: 1/url ( b \")\" c)) { d { e: 1px } }",
            None,
            "Expected single space after \"/\"",
            (1, 13),
        )];
        let mut tester = Tester::new(
            "@stylistic/scss/media-feature-slash-space-after",
            json!(["always"]),
            pass,
            &fail,
        );
        tester = tester.with_custom_syntax("postcss-scss");
        tester = tester.with_fix(true);
        tester.test();
    }
}
