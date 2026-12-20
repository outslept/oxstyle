//! Requires or disallows whitespace before declaration colons (`@stylistic/declaration-colon-space-before`).
//!
//! # Checked Constructs
//!
//! 1. Standard declarations; Sass variables, Sass nested properties whose parent
//!    selector ends with `:` (except custom properties) and Less variables/map
//!    declarations are skipped.
//! 2. `always` requires one space before the colon, `never` forbids whitespace.
//!    The check reads escapes masked, so an escaped space is a property character.
//! 3. The warning is placed at PostCSS's `decl.prop.length + 1`, computed from the
//!    tokenizer's property token rather than the tree's raw property slice.
//! 4. Fixes refuse writes that would put the colon inside an inline `//` comment
//!    after removing a closing line break, or change the character escaped by a
//!    trailing backslash.

use serde_json::Value;

use super::common::{
    Expectation, NodeKind, Whitespace, point, report_charset_warning, span, tree,
    whitespace_before_violates,
};
use crate::{
    context::LintContext,
    diagnostic::Fix,
    rules::CssRule,
    utils::{is_scss_variable, is_whitespace},
};

crate::define_oxstyle_rule! {
    /// Requires or disallows whitespace before the colon of declarations.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/declaration-colon-space-before/README.md>
    ///
    /// ### What it does
    ///
    /// Enforces a single space (`always`) or no whitespace (`never`) before a
    /// declaration's colon.
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to keep spacing before declaration colons consistent.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a { color: pink; }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a { color : pink; }
    /// ```
    "@stylistic/declaration-colon-space-before", style, fix = fix;
    #[derive(Debug, Clone, Copy)]
    pub struct StylisticDeclarationColonSpaceBefore {
        /// `always` or `never`.
        expectation: Expectation,
    }
}

impl CssRule for StylisticDeclarationColonSpaceBefore {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let expectation = match primary?.as_str()? {
            "always" => Expectation::Always,
            "never" => Expectation::Never,
            _ => return None,
        };
        Some(Self { expectation })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        report_charset_warning(ctx, Self::NAME);
        let tree = tree(ctx);
        let source = tree.source;
        let mut reports = Vec::new();
        for id in 1..tree.nodes.len() {
            let node = &tree.nodes[id];
            let NodeKind::Declaration {
                prop,
                prop_span,
                value_span,
                ..
            } = node.kind
            else {
                continue;
            };
            if !is_standard_declaration(&tree, ctx.syntax, id, prop) {
                continue;
            }
            let between = source
                .get(prop_span.end as usize..value_span.start as usize)
                .unwrap_or("");
            let Some(colon_in_between) = between.find(':') else {
                continue;
            };
            if between.is_empty() {
                continue;
            }
            let colon = prop_span.end as usize + colon_in_between;
            let decl_start = node.start as usize;
            // Escape spans are masked to `x` over the same byte length so an
            // escaped space or newline reads as a character, not whitespace.
            let masked = mask_prefix_escapes(&source[decl_start..=colon]);
            let colon_rel = colon - decl_start;
            let before = &masked[..colon_rel];
            let violation = whitespace_before_violates(
                Whitespace::Space,
                self.expectation,
                before,
                before.len(),
                None,
                false,
                false,
                None,
            );
            if !violation {
                continue;
            }
            let message = if self.expectation.is_always() {
                "Expected single space before \":\""
            } else {
                "Unexpected whitespace before \":\""
            };
            let prop_len = postcss_prop_len(source, decl_start, colon);
            let report_span = point(decl_start + prop_len + 1);
            let run_len = trailing_css_whitespace_len(before);
            let edit_start = colon - run_len;
            let replacement = if self.expectation.is_always() {
                " "
            } else {
                ""
            };
            // Check the prefix as it would stand after the edit: removing the
            // closing line break of an inline comment would swallow the colon.
            let fixable = !ends_with_inline_comment(
                &fixed_prefix(source, decl_start, edit_start, colon, replacement),
                ctx.syntax,
            ) && edit_keeps_escaped_character(source, edit_start, colon, replacement);
            let fix = fixable.then(|| Fix::single(span(edit_start, colon), replacement));
            reports.push((report_span, message.to_string(), fix));
        }
        for (report_span, message, fix) in reports {
            ctx.report_with_fix(Self::NAME, report_span, message, fix);
        }
    }
}

crate::impl_rule_runner!(StylisticDeclarationColonSpaceBefore, run_once);

/// Builds the declaration prefix through the colon as a proposed fix leaves it.
fn fixed_prefix(
    source: &str,
    decl_start: usize,
    edit_start: usize,
    colon: usize,
    replacement: &str,
) -> String {
    let mut out = String::with_capacity(colon + replacement.len());
    out.push_str(&source[decl_start..edit_start]);
    out.push_str(replacement);
    out.push_str(&source[colon..]);
    out
}

/// The syntax-aware `isStandardDeclaration` guard shared by the colon and bang
/// stylistic rules.
///
/// Sass variables and nested property declarations (parent rule selector ending
/// with `:` unless it starts with `--`) are skipped, as are Less variables,
/// map-parent declarations and `&` extend pseudo-properties.
pub(super) fn is_standard_declaration(
    tree: &crate::rules::scss::common::Tree<'_>,
    syntax: oxc_css_parser::Syntax,
    id: usize,
    prop: &str,
) -> bool {
    if is_scss_variable(prop) {
        return false;
    }
    match syntax {
        oxc_css_parser::Syntax::Scss => {
            if let Some(parent) = tree.parent(id)
                && let NodeKind::Rule { selector, .. } = tree.nodes[parent].kind
                && selector.ends_with(':')
                && !selector.starts_with("--")
            {
                return false;
            }
            true
        }
        oxc_css_parser::Syntax::Less => {
            let trimmed = prop.trim_end();
            let trimmed_start = trimmed.trim_start();
            if trimmed_start.starts_with('@') && !trimmed_start.starts_with("@{") {
                return false;
            }
            if trimmed_start == "&" {
                return false;
            }
            if let Some(parent) = tree.parent(id) {
                let parent_node = &tree.nodes[parent];
                if let Some(at_rule) = parent_node.at_rule()
                    && at_rule.after_name == ":"
                {
                    return false;
                }
                if let NodeKind::Rule { selector, .. } = parent_node.kind
                    && selector.starts_with('#')
                    && selector.ends_with("()")
                {
                    return false;
                }
            }
            true
        }
        _ => true,
    }
}

/// Length of the PostCSS `decl.prop` token: text before whitespace, a block
/// comment, or the colon (with escapes kept in the token).
pub(super) fn postcss_prop_len(source: &str, decl_start: usize, colon: usize) -> usize {
    let bytes = source.as_bytes();
    let end = colon.min(bytes.len());
    let mut i = decl_start.min(end);
    while i < end {
        let b = bytes[i];
        if b == b'\\' {
            // The tokenizer's BACKSLASH branch: a backslash followed by a
            // solidus or whitespace is a one-character word token of its own,
            // and the property stops before whitespace or a colon.
            let mut j = i;
            while j + 1 < end && bytes[j + 1] == b'\\' {
                j += 1;
            }
            let after_run = j + 1;
            let escaped = (j - i).is_multiple_of(2);
            if escaped && after_run < end {
                let c = bytes[after_run];
                if !matches!(c, b'/' | b' ' | b'\t' | b'\n' | b'\r' | 0x0c) {
                    j = after_run;
                    if c.is_ascii_hexdigit() {
                        let mut digits = 0;
                        let mut k = j;
                        while k < end && digits < 6 && bytes[k].is_ascii_hexdigit() {
                            k += 1;
                            digits += 1;
                        }
                        if k < end && bytes[k] == b' ' {
                            k += 1;
                        }
                        j = k - 1;
                    }
                }
            }
            i = j + 1;
            if i < end && matches!(bytes[i], b' ' | b'\t' | b'\n' | b'\r' | 0x0c) {
                break;
            }
            continue;
        }
        if is_whitespace(char::from(b)) || b == b':' {
            break;
        }
        if b == b'/' && i + 1 < end && bytes[i + 1] == b'*' {
            break;
        }
        i += 1;
    }
    i.saturating_sub(decl_start.min(end))
}

/// Length of the trailing CSS tokenizer whitespace (`[ \t\n\r\f]`).
pub(super) fn trailing_css_whitespace_len(text: &str) -> usize {
    text.as_bytes()
        .iter()
        .rev()
        .take_while(|&&b| matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0c))
        .count()
}

/// Masks CSS escapes to `x` while preserving byte length, so runs beside them
/// do not treat escaped whitespace as whitespace.
///
/// A backslash before a line break or before a comment delimiter is not an
/// escape span: the tokenizer reads it as a delimiter/comment opener. Hex
/// escapes consume up to six digits and a single space terminator.
pub(super) fn mask_prefix_escapes(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = bytes.to_vec();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() {
            let next = bytes[i + 1];
            if matches!(next, b'\n' | b'\r' | 0x0c) {
                i += 1;
                continue;
            }
            if next == b'/' && i + 2 < bytes.len() && matches!(bytes[i + 2], b'/' | b'*') {
                i += 1;
                continue;
            }
            let start = i;
            i += 1;
            if next.is_ascii_hexdigit() {
                let mut digits = 0;
                while i < bytes.len() && digits < 6 && bytes[i].is_ascii_hexdigit() {
                    i += 1;
                    digits += 1;
                }
                if i < bytes.len()
                    && matches!(bytes[i], b' ' | b'\t' | b'\n' | b'\r' | 0x0c)
                    && bytes[i] == b' '
                {
                    i += 1;
                }
            } else {
                i += 1;
            }
            for slot in &mut out[start..i] {
                *slot = b'x';
            }
            continue;
        }
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| text.to_owned())
}

/// `editKeepsEscapedCharacter`: when an odd backslash run ends immediately
/// before `start`, the edit must not change the character that backslash covers.
pub(super) fn edit_keeps_escaped_character(
    source: &str,
    start: usize,
    end: usize,
    written: &str,
) -> bool {
    let code = &source[..start];
    let backslashes = code
        .as_bytes()
        .iter()
        .rev()
        .take_while(|&&b| b == b'\\')
        .count();
    if backslashes % 2 == 0 {
        return true;
    }
    let old = source[start..].chars().next();
    let new = format!("{written}{}", &source[end..]).chars().next();
    old == new
}

/// Whether `text` ends inside a `//` inline comment under `syntax`.
///
/// The scan skips strings, block comments and escapes. Trailing tokenizer
/// whitespace is where a fixer writes, so it is trimmed first and closes
/// nothing. A backslash in front of a comment delimiter opens no escape:
/// the tokenizer reads `\//` as an inline comment.
pub(super) fn ends_with_inline_comment(text: &str, syntax: oxc_css_parser::Syntax) -> bool {
    if syntax == oxc_css_parser::Syntax::Css {
        return false;
    }
    let trimmed = text.trim_end_matches(|c: char| is_whitespace(c));
    let bytes = trimmed.as_bytes();
    let mut state = State::Code;
    let mut quote = 0u8;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        match state {
            State::Code => {
                if b == b'\\' {
                    if i + 1 < bytes.len() {
                        let next = bytes[i + 1];
                        if !matches!(next, b'\n' | b'\r' | 0x0c) {
                            if next == b'/'
                                && i + 2 < bytes.len()
                                && matches!(bytes[i + 2], b'/' | b'*')
                            {
                                i += 1;
                                continue;
                            }
                            i += 2;
                            continue;
                        }
                    }
                } else if b == b'"' || b == b'\'' {
                    state = State::String;
                    quote = b;
                } else if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
                    state = State::BlockComment;
                    i += 2;
                    continue;
                } else if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
                    state = State::InlineComment;
                    i += 2;
                    continue;
                }
            }
            State::String => {
                if b == b'\\' && i + 1 < bytes.len() {
                    i += 2;
                    continue;
                }
                if b == quote {
                    state = State::Code;
                }
            }
            State::BlockComment => {
                if b == b'*' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
                    state = State::Code;
                    i += 2;
                    continue;
                }
            }
            State::InlineComment => {
                if matches!(b, b'\n' | b'\r')
                    || (b == 0x0c && syntax == oxc_css_parser::Syntax::Scss)
                {
                    state = State::Code;
                }
            }
        }
        i += 1;
    }
    matches!(state, State::InlineComment)
}

/// Scanner state for `ends_with_inline_comment`.
enum State {
    Code,
    String,
    BlockComment,
    InlineComment,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::StylisticDeclarationColonSpaceBefore;
    use crate::rules::CssRule;
    use crate::tester::{Tester, reject, reject_start};

    const NAME: &str = StylisticDeclarationColonSpaceBefore::NAME;

    fn expected_before() -> String {
        "Expected single space before \":\"".to_owned()
    }

    fn rejected_before() -> String {
        "Unexpected whitespace before \":\"".to_owned()
    }

    #[test]
    fn from_configuration_accepts_valid_options_and_rejects_invalid_ones() {
        assert!(
            StylisticDeclarationColonSpaceBefore::from_configuration(Some(&json!("always")), None)
                .is_some()
        );
        assert!(
            StylisticDeclarationColonSpaceBefore::from_configuration(Some(&json!("never")), None)
                .is_some()
        );
        assert!(
            StylisticDeclarationColonSpaceBefore::from_configuration(Some(&json!("unknown")), None)
                .is_none()
        );
        assert!(StylisticDeclarationColonSpaceBefore::from_configuration(None, None).is_none());
    }

    #[test]
    fn stylelint_always() {
        let pass = &[
            "a { color :pink }",
            "a { color : pink }",
            "a { color :\npink }",
            "a { color :\r\npink }",
            "$map:(key:value)",
            "$list:('value1', 'value2')",
            "a { background : url(data:application/font-woff;...); }",
            "a { color/* https://foo.bar/ */ :pink; }",
            "a { --a : /*comment*/ !important; }",
        ];
        let fail = &[
            reject_start("a { b\\\n: c }", None, expected_before(), (2, 1)),
            reject_start(
                "a { b\\ :c; }",
                Some("a { b\\  :c; }"),
                expected_before(),
                (1, 8),
            ),
            reject_start(
                "a { --b//c:\nx:y; }",
                Some("a { --b//c :\nx:y; }"),
                expected_before(),
                (1, 12),
            ),
            reject_start(
                "a { b\\:c: pink; }",
                Some("a { b\\:c : pink; }"),
                expected_before(),
                (1, 10),
            ),
            reject_start(
                "a { --a: /*comment*/ !important; }",
                Some("a { --a : /*comment*/ !important; }"),
                expected_before(),
                (1, 9),
            ),
            reject_start(
                "a { color: pink; }",
                Some("a { color : pink; }"),
                expected_before(),
                (1, 11),
            ),
            reject_start(
                "a { color  : pink; }",
                Some("a { color : pink; }"),
                expected_before(),
                (1, 11),
            ),
            reject_start(
                "a { color\t: pink; }",
                Some("a { color : pink; }"),
                expected_before(),
                (1, 11),
            ),
            reject_start(
                "a { color\n: pink; }",
                Some("a { color : pink; }"),
                expected_before(),
                (2, 1),
            ),
            reject_start(
                "a { color\r\n: pink; }",
                Some("a { color : pink; }"),
                expected_before(),
                (1, 11),
            ),
            reject_start(
                "a { color/*comment*/:/*comment*/pink; }",
                Some("a { color/*comment*/ :/*comment*/pink; }"),
                expected_before(),
                (1, 11),
            ),
            reject_start(
                "a { color/* keep // me */:/*comment*/pink; }",
                Some("a { color/* keep // me */ :/*comment*/pink; }"),
                expected_before(),
                (1, 11),
            ),
            reject_start(
                "a { color/* https://foo.bar/ */:pink; }",
                Some("a { color/* https://foo.bar/ */ :pink; }"),
                expected_before(),
                (1, 11),
            ),
            reject_start(
                "a { b/*x\\*/:pink; }",
                Some("a { b/*x\\*/ :pink; }"),
                expected_before(),
                (1, 7),
            ),
            reject_start(
                "a { color/* a:b */:pink; }",
                Some("a { color/* a:b */ :pink; }"),
                expected_before(),
                (1, 11),
            ),
        ];
        Tester::new(NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_never() {
        let pass = &[
            "a { b\\ :c; }",
            "a { color:pink }",
            "a { color: pink }",
            "a { color:\npink }",
            "a { color:\r\npink }",
            "$map :(key :value)",
            "a { color/* https://foo.bar/ */:pink; }",
            "a { --a: /*comment*/ !important; }",
        ];
        let fail = &[
            reject_start("a { b\\\n: c }", None, rejected_before(), (2, 1)),
            reject_start(
                "a { b\\  :c; }",
                Some("a { b\\ :c; }"),
                rejected_before(),
                (1, 8),
            ),
            reject_start(
                "a { --a : /*comment*/ !important; }",
                Some("a { --a: /*comment*/ !important; }"),
                rejected_before(),
                (1, 9),
            ),
            reject_start(
                "a { color : pink; }",
                Some("a { color: pink; }"),
                rejected_before(),
                (1, 11),
            ),
            reject_start(
                "a { color  : pink; }",
                Some("a { color: pink; }"),
                rejected_before(),
                (1, 11),
            ),
            reject_start(
                "a { color\t: pink; }",
                Some("a { color: pink; }"),
                rejected_before(),
                (1, 11),
            ),
            reject_start(
                "a { color\n: pink; }",
                Some("a { color: pink; }"),
                rejected_before(),
                (2, 1),
            ),
            reject_start(
                "a { color\r\n: pink; }",
                Some("a { color: pink; }"),
                rejected_before(),
                (1, 11),
            ),
            reject_start(
                "a { color/*comment*/ :/*comment*/pink; }",
                Some("a { color/*comment*/:/*comment*/pink; }"),
                rejected_before(),
                (1, 11),
            ),
            reject_start(
                "a { color/* keep // me */ :/*comment*/pink; }",
                Some("a { color/* keep // me */:/*comment*/pink; }"),
                rejected_before(),
                (1, 11),
            ),
            reject_start(
                "a { color/* https://foo.bar/ */ :pink; }",
                Some("a { color/* https://foo.bar/ */:pink; }"),
                rejected_before(),
                (1, 11),
            ),
            reject_start(
                "a { color/* a:b */ :pink; }",
                Some("a { color/* a:b */:pink; }"),
                rejected_before(),
                (1, 11),
            ),
        ];
        Tester::new(NAME, json!(["never"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_always_vertical_tab() {
        let pass: &[&str] = &[];
        let fail = &[reject(
            "a { b \u{b}: c; }",
            Some("a { b \u{b} : c; }"),
            expected_before(),
            (1, 7, 1, 8),
        )];
        Tester::new(NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_never_vertical_tab() {
        let pass: &[&str] = &[];
        let fail = &[reject(
            "a { b \u{b} : c; }",
            Some("a { b \u{b}: c; }"),
            rejected_before(),
            (1, 7, 1, 8),
        )];
        Tester::new(NAME, json!(["never"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_always_scss() {
        let pass: &[&str] = &[];
        let fail = &[
            reject_start(
                "a {\n\tcolor // keep me\n\t: pink;\n}",
                None,
                expected_before(),
                (2, 8),
            ),
            reject_start(
                "a { color // keep me\r\n: pink; }",
                None,
                expected_before(),
                (1, 11),
            ),
            reject_start("a { b \\//x:y\n: pink; }", None, expected_before(), (1, 7)),
        ];
        Tester::new(
            "@stylistic/scss/declaration-colon-space-before",
            json!(["always"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }

    #[test]
    fn stylelint_never_scss() {
        let pass: &[&str] = &[];
        let fail = &[
            reject_start(
                "a {\n\tcolor // keep me\n\t: pink;\n}",
                None,
                rejected_before(),
                (2, 8),
            ),
            reject_start(
                "a { color // keep me\r\n: pink; }",
                None,
                rejected_before(),
                (1, 11),
            ),
            reject_start("a { b \\//x:y\n: pink; }", None, rejected_before(), (1, 7)),
        ];
        Tester::new(
            "@stylistic/scss/declaration-colon-space-before",
            json!(["never"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }
}
