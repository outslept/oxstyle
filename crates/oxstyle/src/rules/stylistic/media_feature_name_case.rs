//! `@stylistic/media-feature-name-case` — require lower or upper case for media
//! feature names.
//!
//! Handles plain `(name: value)`, boolean `(name)` and range `(value < name)` features
//! inside `@media` params, including grouped conditions. Only ASCII letters are recased
//! because CSS identifiers are ASCII case-insensitive; escaped names are decoded for the
//! message and re-serialized with CSS identifier escaping in the fix. Custom media
//! queries (`--name`), interpolation, SCSS/Less variables, strings and function calls are
//! skipped.

use serde_json::Value;

use super::common::{recase_ascii, report_charset_warning, span, tree};
use super::media_feature_colon_space_after::{
    CommentSpan, comment_spans, media_rules, read_ident_char, read_ident_token,
};
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Specify lowercase or uppercase for media feature names.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/media-feature-name-case/README.md>
    ///
    /// ### What it does
    ///
    /// Enforces `"lower"` or `"upper"` for media feature names in `@media` plain, boolean
    /// and range queries. Only ASCII letters change case; escaped names keep their decoded
    /// spelling in the warning and are re-serialized with CSS escaping in the fix. Custom
    /// media queries (`--name`) and preprocessor variables/interpolation are skipped.
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to keep media feature names consistent. CSS compares feature names
    /// ASCII case-insensitively, so the case carries no meaning.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for `"lower"`:
    /// ```css
    /// @media (MIN-WIDTH: 700px) {}
    /// @media not all and (MONOCHROME) {}
    /// ```
    ///
    /// Examples of **correct** code for `"lower"`:
    /// ```css
    /// @media (min-width: 700px) {}
    /// @media not all and (monochrome) {}
    /// ```
    ///
    /// Examples of **incorrect** code for `"upper"`:
    /// ```css
    /// @media (min-width: 700px) {}
    /// ```
    ///
    /// Examples of **correct** code for `"upper"`:
    /// ```css
    /// @media (MIN-WIDTH: 700px) {}
    /// ```
    "@stylistic/media-feature-name-case", style, fix = fix;
    #[derive(Debug, Clone)]
    pub struct StylisticMediaFeatureNameCase {
        /// `true` for `"upper"`, `false` for `"lower"`.
        upper: bool,
    }
}

impl CssRule for StylisticMediaFeatureNameCase {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let upper = match primary?.as_str()? {
            "lower" => false,
            "upper" => true,
            // Other primaries are invalid options for this rule.
            _ => return None,
        };
        Some(Self { upper })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        report_charset_warning(ctx, Self::NAME);
        let tree = tree(ctx);
        let rules = media_rules(&tree, ctx.syntax);
        for rule in rules {
            let comments = comment_spans(rule.params, ctx.syntax);
            let mut features = Vec::new();
            scan_level(
                rule.params,
                0,
                rule.params.len(),
                &comments,
                true,
                &mut features,
            );
            // Upstream swaps only ASCII case so non-ASCII code points keep their spelling
            // and the reported name is the decoded identifier.
            for feature in features {
                if feature.decoded.starts_with("--") {
                    continue;
                }
                let expected = recase_ascii(&feature.decoded, self.upper);
                if expected == feature.decoded {
                    continue;
                }
                // Upstream rewrites the token with @csstools/css-tokenizer's `mutateIdent`,
                // which serializes the expected identifier and escapes characters that
                // cannot stand unescaped there (e.g. an escaped `@` becomes `\40 `).
                let fix_text = serialize_ident(&expected);
                ctx.report_with_fix(
                    Self::NAME,
                    span(
                        rule.offset + feature.raw_start,
                        rule.offset + feature.raw_end,
                    ),
                    format!("Expected \"{}\" to be \"{}\"", feature.decoded, expected),
                    Fix::single(
                        span(
                            rule.offset + feature.raw_start,
                            rule.offset + feature.raw_end,
                        ),
                        fix_text,
                    ),
                );
            }
        }
    }
}

crate::impl_rule_runner!(StylisticMediaFeatureNameCase, run_once);

/// A decoded media feature name token and its raw byte span in the params.
#[derive(Clone)]
struct FeatureName {
    raw_start: usize,
    raw_end: usize,
    decoded: String,
}

#[derive(Clone)]
enum Tok {
    Ident(FeatureName),
    Colon,
    Delim(char),
    Other,
}

fn is_ident_start_char(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_' || (c as u32) >= 0x80
}

fn comment_starts_at(comments: &[CommentSpan], idx: usize) -> Option<usize> {
    comments.iter().find(|c| c.start == idx).map(|c| c.end)
}

fn skip_string(text: &str, idx: usize) -> usize {
    let bytes = text.as_bytes();
    let quote = bytes[idx];
    let mut i = idx + 1;
    while i < bytes.len() {
        if bytes[i] == quote {
            return i + 1;
        }
        if bytes[i] == b'\\' {
            i = (i + 2).min(bytes.len());
        } else {
            i += 1;
        }
    }
    bytes.len()
}

fn starts_ident(text: &str, idx: usize, end: usize) -> bool {
    if idx >= end {
        return false;
    }
    let bytes = text.as_bytes();
    let b = bytes[idx];
    if b == b'\\' {
        let next = bytes.get(idx + 1).copied();
        return next.is_some_and(|n| !matches!(n, b'\n' | b'\r' | 0x0c));
    }
    let ch = text[idx..end].chars().next().unwrap_or('\0');
    if ch == '-' {
        let next_idx = idx + 1;
        if next_idx >= end {
            return false;
        }
        let next = text[next_idx..end].chars().next().unwrap_or('\0');
        if next == '-' {
            return true;
        }
        if next == '\\' {
            let after = bytes.get(next_idx + 1).copied();
            return after.is_some_and(|n| !matches!(n, b'\n' | b'\r' | 0x0c));
        }
        return is_ident_start_char(next);
    }
    is_ident_start_char(ch)
}

fn consume_number(text: &str, start: usize, end: usize) -> usize {
    let bytes = text.as_bytes();
    let mut i = start;
    if i < end && matches!(bytes[i], b'+' | b'-') {
        i += 1;
    }
    while i < end && bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i + 1 < end && bytes[i] == b'.' && bytes[i + 1].is_ascii_digit() {
        i += 1;
        while i < end && bytes[i].is_ascii_digit() {
            i += 1;
        }
    }
    if i < end && matches!(bytes[i], b'e' | b'E') {
        let mut j = i + 1;
        if j < end && matches!(bytes[j], b'+' | b'-') {
            j += 1;
        }
        if j < end && bytes[j].is_ascii_digit() {
            i = j;
            while i < end && bytes[i].is_ascii_digit() {
                i += 1;
            }
        }
    }
    // Unit ident.
    if i < end && (starts_ident(text, i, end) || bytes[i] == b'%') {
        if bytes[i] == b'%' {
            i += 1;
        } else {
            let tok = read_ident_token(text, i, end);
            i = tok.raw_end;
        }
    }
    i.max(start + 1)
}

fn skip_balanced_parens(
    text: &str,
    open_idx: usize,
    end: usize,
    comments: &[CommentSpan],
) -> usize {
    let bytes = text.as_bytes();
    let mut depth = 0usize;
    let mut i = open_idx;
    while i < end {
        if let Some(cend) = comment_starts_at(comments, i) {
            i = cend;
            continue;
        }
        let b = bytes[i];
        if b == b'\\' {
            let (_, next) = read_ident_char(text, i);
            i = next.max(i + 1);
            continue;
        }
        if b == b'"' || b == b'\'' {
            i = skip_string(text, i);
            continue;
        }
        if b == b'(' {
            depth += 1;
        } else if b == b')' {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                return i + 1;
            }
        }
        i += text[i..end].chars().next().map_or(1, char::len_utf8);
    }
    end
}

fn skip_interpolation(text: &str, idx: usize, end: usize) -> usize {
    let bytes = text.as_bytes();
    let open = if idx + 1 < end && matches!(bytes[idx + 1], b'{' | b'(') {
        idx + 1
    } else {
        return idx + 1;
    };
    let close = if bytes[open] == b'{' { b'}' } else { b')' };
    let mut depth = 0usize;
    let mut i = open;
    while i < end {
        let b = bytes[i];
        if b == b'"' || b == b'\'' {
            i = skip_string(text, i);
            continue;
        }
        if b == b'\\' {
            i = (i + 2).min(end);
            continue;
        }
        if b == bytes[open] {
            depth += 1;
        } else if b == close {
            depth -= 1;
            if depth == 0 {
                return i + 1;
            }
        }
        i += 1;
    }
    end
}

/// Recognizes the feature name in one parenthesized group.
///
/// Mirrors the media-query parser's plain (`name: value`), boolean (`name`) and
/// range (`value < name` / `name <= value` / `value < name <= value`) forms, including
/// names inside invalid/general-enclosed groups when an identifier touches `<`, `>`
/// or `=` at top level.
fn evaluate_group(tokens: &[Tok], closed: bool, out: &mut Vec<FeatureName>) {
    if tokens.is_empty() {
        return;
    }
    let is_ident = |t: &Tok| matches!(t, Tok::Ident(_));
    let is_range = |t: &Tok| matches!(t, Tok::Delim(c) if matches!(c, '<' | '>' | '='));
    if is_ident(&tokens[0]) && matches!(tokens.get(1), Some(Tok::Colon)) {
        if let Tok::Ident(f) = &tokens[0] {
            out.push(FeatureName {
                raw_start: f.raw_start,
                raw_end: f.raw_end,
                decoded: f.decoded.clone(),
            });
        }
        return;
    }
    if closed && tokens.len() == 1 && is_ident(&tokens[0]) {
        if let Tok::Ident(f) = &tokens[0] {
            out.push(FeatureName {
                raw_start: f.raw_start,
                raw_end: f.raw_end,
                decoded: f.decoded.clone(),
            });
        }
        return;
    }
    for (idx, tok) in tokens.iter().enumerate() {
        if let Tok::Ident(f) = tok {
            let prev_range = idx > 0 && is_range(&tokens[idx - 1]);
            let next_range = tokens.get(idx + 1).is_some_and(is_range);
            if prev_range || next_range {
                out.push(FeatureName {
                    raw_start: f.raw_start,
                    raw_end: f.raw_end,
                    decoded: f.decoded.clone(),
                });
            }
        }
    }
}

/// Tokenizes one nesting level, treating nested groups and function calls as opaque
/// tokens while recursively evaluating inner parenthesized groups.
fn scan_level(
    text: &str,
    start: usize,
    end: usize,
    comments: &[CommentSpan],
    top_level: bool,
    out: &mut Vec<FeatureName>,
) -> (Vec<Tok>, bool, usize) {
    let bytes = text.as_bytes();
    let mut tokens = Vec::new();
    let mut i = start;
    while i < end {
        if let Some(cend) = comment_starts_at(comments, i) {
            i = cend;
            continue;
        }
        let b = bytes[i];
        if matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0c) {
            i += 1;
            continue;
        }
        if b == b')' {
            return (tokens, true, i + 1);
        }
        if b == b'"' || b == b'\'' {
            i = skip_string(text, i);
            tokens.push(Tok::Other);
            continue;
        }
        if (b == b'#' || b == b'@' || b == b'$')
            && i + 1 < end
            && matches!(bytes[i + 1], b'{' | b'(')
        {
            i = skip_interpolation(text, i, end);
            tokens.push(Tok::Other);
            continue;
        }
        if starts_ident(text, i, end) {
            let tok = read_ident_token(text, i, end);
            let after = tok.raw_end;
            if after < end && bytes[after] == b'(' {
                let next = skip_balanced_parens(text, after, end, comments);
                tokens.push(Tok::Other);
                i = next;
                continue;
            }
            i = after;
            tokens.push(Tok::Ident(FeatureName {
                raw_start: tok.raw_start,
                raw_end: tok.raw_end,
                decoded: tok.decoded,
            }));
            continue;
        }
        if b.is_ascii_digit()
            || (b == b'.' && bytes.get(i + 1).is_some_and(u8::is_ascii_digit))
            || (matches!(b, b'+' | b'-')
                && bytes.get(i + 1).is_some_and(|c| {
                    c.is_ascii_digit()
                        || (*c == b'.' && bytes.get(i + 2).is_some_and(u8::is_ascii_digit))
                }))
        {
            i = consume_number(text, i, end);
            tokens.push(Tok::Other);
            continue;
        }
        if b == b'(' {
            let (inner_tokens, closed, next) = scan_level(text, i + 1, end, comments, false, out);
            evaluate_group(&inner_tokens, closed, out);
            tokens.push(Tok::Other);
            i = next;
            continue;
        }
        if b == b':' {
            tokens.push(Tok::Colon);
        } else if matches!(b, b'<' | b'>' | b'=') {
            tokens.push(Tok::Delim(b as char));
        } else {
            tokens.push(Tok::Other);
        }
        i += text[i..end].chars().next().map_or(1, char::len_utf8);
    }
    let _ = top_level;
    (tokens, false, end)
}

fn is_ident_start_cp(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_' || (c as u32) >= 0x80
}

fn is_ident_code_cp(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '-' || c == '_' || (c as u32) >= 0x80
}

/// Serializes an identifier the way `@csstools/css-tokenizer`'s `mutateIdent` does,
/// emitting CSS hex escapes for characters that cannot stand unescaped in an ident.
fn serialize_ident(value: &str) -> String {
    let mut cps: Vec<char> = value.chars().collect();
    if cps.is_empty() {
        return String::new();
    }
    let mut n;
    if cps[0] == '\0' {
        cps[0] = '\u{FFFD}';
        n = 1usize;
    } else if cps[0] == '-' && cps.get(1) == Some(&'-') {
        n = 2;
    } else if cps[0] == '-' && cps.len() > 1 {
        n = 2;
        if !is_ident_start_cp(cps[1]) {
            let escaped: Vec<char> = format!("\\{:x} ", cps[1] as u32).chars().collect();
            cps.splice(1..2, escaped.iter().copied());
            n += escaped.len();
        }
    } else if cps[0] == '-' && cps.len() == 1 {
        return "\\-".to_string();
    } else if is_ident_start_cp(cps[0]) {
        n = 1;
    } else {
        let escaped: Vec<char> = format!("\\{:x} ", cps[0] as u32).chars().collect();
        cps.splice(0..1, escaped.iter().copied());
        n = escaped.len();
    }
    let mut t = n;
    while t < cps.len() {
        if cps[t] == '\0' {
            cps[t] = '\u{FFFD}';
            t += 1;
        } else if !is_ident_code_cp(cps[t]) {
            let escaped: Vec<char> = format!("\\{}", cps[t]).chars().collect();
            cps.splice(t..t + 1, escaped.iter().copied());
            t += escaped.len();
        } else {
            t += 1;
        }
    }
    cps.into_iter().collect()
}

// Ported from the upstream stylelint-stylistic testRule suites.
#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::StylisticMediaFeatureNameCase;
    use crate::tester::{Tester, reject, reject_start};

    const NAME: &str = StylisticMediaFeatureNameCase::NAME;

    #[test]
    fn stylelint_lower() {
        let pass = [
            "@media not all and (monochrome) { }",
            "@media (min-width: 700px) { }",
            "@media (min-width: 700PX) { }",
            "@media (width < 100px) { }",
            "@media (width = 100px) { }",
            "@media (width <= 100px) { }",
            "@media (10px <= width <= 100px) { }",
            "@media (min-width: 700px) and (orientation: landscape) { }",
            "@media (min-width: 700px) /* comments */ and (orientation: landscape) {}",
            "@media /* comments */ (min-width: 700px) and (orientation: landscape) {}",
            "@media (min-width: 700px), print and (orientation: landscape) { }",
            "@media (min-width: 700px), PRINT and (orientation: landscape) { }",
            "@media (-webkit-min-device-pixel-ratio: 2) { }",
            "@not-media (MIN-WIDTH: 700px) { }",
            "@media (--viewport-medium) { }",
            "@media (--VIEWPORT-MEDIUM) { }",
            "@media (a( {}",
            "@media ((a {}",
            "@media (fİ: 1px) { }",
        ];
        let fail = [
            reject(
                "@media not all and (MONOCHROME) { }",
                Some("@media not all and (monochrome) { }"),
                "Expected \"MONOCHROME\" to be \"monochrome\"",
                (1, 21, 1, 31),
            ),
            reject(
                "@media not all and (mOnOcHrOmE) { }",
                Some("@media not all and (monochrome) { }"),
                "Expected \"mOnOcHrOmE\" to be \"monochrome\"",
                (1, 21, 1, 31),
            ),
            reject(
                "@media (MIN-WIDTH: 700px) { }",
                Some("@media (min-width: 700px) { }"),
                "Expected \"MIN-WIDTH\" to be \"min-width\"",
                (1, 9, 1, 18),
            ),
            reject(
                "@media (mIn-WiDtH: 700px) { }",
                Some("@media (min-width: 700px) { }"),
                "Expected \"mIn-WiDtH\" to be \"min-width\"",
                (1, 9, 1, 18),
            ),
            reject(
                "@media (MIN-WIDTH: 700px) and (orientation: landscape) { }",
                Some("@media (min-width: 700px) and (orientation: landscape) { }"),
                "Expected \"MIN-WIDTH\" to be \"min-width\"",
                (1, 9, 1, 18),
            ),
            reject(
                "@media (min-width: 700px) and (ORIENTATION: landscape) { }",
                Some("@media (min-width: 700px) and (orientation: landscape) { }"),
                "Expected \"ORIENTATION\" to be \"orientation\"",
                (1, 32, 1, 43),
            ),
            reject(
                "@media (min-width: 700px) /* comments */ and (ORIENTATION: landscape) {}",
                Some("@media (min-width: 700px) /* comments */ and (orientation: landscape) {}"),
                "Expected \"ORIENTATION\" to be \"orientation\"",
                (1, 47, 1, 58),
            ),
            reject(
                "@media /* comments */ (MIN-WIDTH: 700px) and (orientation: landscape) {}",
                Some("@media /* comments */ (min-width: 700px) and (orientation: landscape) {}"),
                "Expected \"MIN-WIDTH\" to be \"min-width\"",
                (1, 24, 1, 33),
            ),
            reject(
                "@media (-WEBKIT-MIN-DEVICE-PIXEL-RATION: 2) { }",
                Some("@media (-webkit-min-device-pixel-ration: 2) { }"),
                "Expected \"-WEBKIT-MIN-DEVICE-PIXEL-RATION\" to be \"-webkit-min-device-pixel-ration\"",
                (1, 9, 1, 40),
            ),
            reject(
                "@media (height: 50em) and (orientation: landscape) and (WIDTH: 25em) {}",
                Some("@media (height: 50em) and (orientation: landscape) and (width: 25em) {}"),
                "Expected \"WIDTH\" to be \"width\"",
                (1, 57, 1, 62),
            ),
            reject(
                "@media (WIDTH > 50em) {}",
                Some("@media (width > 50em) {}"),
                "Expected \"WIDTH\" to be \"width\"",
                (1, 9, 1, 14),
            ),
            reject(
                "@media (10em < WIDTH <= 50em) {}",
                Some("@media (10em < width <= 50em) {}"),
                "Expected \"WIDTH\" to be \"width\"",
                (1, 16, 1, 21),
            ),
            reject(
                "@media (width > 10em) and (WIDTH < 50em) {}",
                Some("@media (width > 10em) and (width < 50em) {}"),
                "Expected \"WIDTH\" to be \"width\"",
                (1, 28, 1, 33),
            ),
            reject(
                "@media (10em < WIDTH) {}",
                Some("@media (10em < width) {}"),
                "Expected \"WIDTH\" to be \"width\"",
                (1, 16, 1, 21),
            ),
            reject(
                "@media not all and (\\MONOCHROME) {}",
                Some("@media not all and (monochrome) {}"),
                "Expected \"MONOCHROME\" to be \"monochrome\"",
                (1, 21, 1, 32),
            ),
            reject(
                "@media not all and (\\@MONOCHROME) {}",
                Some("@media not all and (\\40 monochrome) {}"),
                "Expected \"@MONOCHROME\" to be \"@monochrome\"",
                (1, 21, 1, 33),
            ),
            reject(
                "@media not all and (\\40MONOCHROME) {}",
                Some("@media not all and (\\40 monochrome) {}"),
                "Expected \"@MONOCHROME\" to be \"@monochrome\"",
                (1, 21, 1, 34),
            ),
            reject(
                "@media (A: 1px) and (b( {}",
                Some("@media (a: 1px) and (b( {}"),
                "Expected \"A\" to be \"a\"",
                (1, 9, 1, 10),
            ),
            reject(
                "@media (Fİ: 1px) { }",
                Some("@media (fİ: 1px) { }"),
                "Expected \"Fİ\" to be \"fİ\"",
                (1, 9, 1, 11),
            ),
        ];
        let mut tester = Tester::new(NAME, json!(["lower"]), pass, &fail);
        tester = tester.with_fix(true);
        tester.test();
    }

    #[test]
    fn stylelint_upper() {
        let pass = [
            "@media not all and (MONOCHROME) { }",
            "@media (MIN-WIDTH: 700px) { }",
            "@media (MIN-WIDTH: 700PX) { }",
            "@media (MIN-WIDTH: 700px) and (ORIENTATION: landscape) { }",
            "@media (MIN-WIDTH: 700px), print and (ORIENTATION: landscape) { }",
            "@media (MIN-WIDTH: 700px), PRINT and (ORIENTATION: landscape) { }",
            "@media (MIN-WIDTH: 700px), PRINT and /* comments */ (ORIENTATION: landscape) { }",
            "@media (MIN-WIDTH: 700px), /* comments */ PRINT and (ORIENTATION: landscape) { }",
            "@media (-WEBKIT-MIN-DEVICE-PIXEL-RATION: 2) { }",
            "@not-media (min-width: 700px) { }",
            "@media (--viewport-medium) { }",
            "@media (--VIEWPORT-MEDIUM) { }",
            "@media (Fß: 1px) { }",
        ];
        let fail = [
            reject_start(
                "@media not all and (monochrome) { }",
                Some("@media not all and (MONOCHROME) { }"),
                "Expected \"monochrome\" to be \"MONOCHROME\"",
                (1, 21),
            ),
            reject_start(
                "@media not all and (mOnOcHrOmE) { }",
                Some("@media not all and (MONOCHROME) { }"),
                "Expected \"mOnOcHrOmE\" to be \"MONOCHROME\"",
                (1, 21),
            ),
            reject_start(
                "@media (min-width: 700px) { }",
                Some("@media (MIN-WIDTH: 700px) { }"),
                "Expected \"min-width\" to be \"MIN-WIDTH\"",
                (1, 9),
            ),
            reject_start(
                "@media (mIn-WiDtH: 700px) { }",
                Some("@media (MIN-WIDTH: 700px) { }"),
                "Expected \"mIn-WiDtH\" to be \"MIN-WIDTH\"",
                (1, 9),
            ),
            reject_start(
                "@media (min-width: 700px) and (ORIENTATION: landscape) { }",
                Some("@media (MIN-WIDTH: 700px) and (ORIENTATION: landscape) { }"),
                "Expected \"min-width\" to be \"MIN-WIDTH\"",
                (1, 9),
            ),
            reject_start(
                "@media (min-width: 700px), PRINT and /* comments */ (ORIENTATION: landscape) { }",
                Some(
                    "@media (MIN-WIDTH: 700px), PRINT and /* comments */ (ORIENTATION: landscape) { }",
                ),
                "Expected \"min-width\" to be \"MIN-WIDTH\"",
                (1, 9),
            ),
            reject_start(
                "@media (MIN-WIDTH: 700px), /* comments */ PRINT and (orientation: landscape) { }",
                Some(
                    "@media (MIN-WIDTH: 700px), /* comments */ PRINT and (ORIENTATION: landscape) { }",
                ),
                "Expected \"orientation\" to be \"ORIENTATION\"",
                (1, 54),
            ),
            reject_start(
                "@media (MIN-WIDTH: 700px) and (orientation: landscape) { }",
                Some("@media (MIN-WIDTH: 700px) and (ORIENTATION: landscape) { }"),
                "Expected \"orientation\" to be \"ORIENTATION\"",
                (1, 32),
            ),
            reject_start(
                "@media (-webkit-min-device-pixel-ration: 2) { }",
                Some("@media (-WEBKIT-MIN-DEVICE-PIXEL-RATION: 2) { }"),
                "Expected \"-webkit-min-device-pixel-ration\" to be \"-WEBKIT-MIN-DEVICE-PIXEL-RATION\"",
                (1, 9),
            ),
            reject(
                "@media (fß: 1px) { }",
                Some("@media (Fß: 1px) { }"),
                "Expected \"fß\" to be \"Fß\"",
                (1, 9, 1, 11),
            ),
        ];
        let mut tester = Tester::new(NAME, json!(["upper"]), pass, &fail);
        tester = tester.with_fix(true);
        tester.test();
    }

    #[test]
    fn stylelint_scss_lower() {
        let pass = [
            "@media not all and ($monochrome) { }",
            "@media not all and ($MONOCHROME) { }",
            "@media not all and (#{$monochrome}) { }",
            "@media not all and (#{$MONOCHROME}) { }",
            "@media not all /* comments */ and (#{$MONOCHROME}) { }",
            "@media (min-width: $var) { }",
            "@media (min-width: $var + 10px) { }",
            "@media (min-width: ($var + 10px)) { }",
            "@media ($feature-name: $value) { }",
            "@media ($FEATURE-NAME: $value) { }",
            "@media (#{$feature-name}: $value) { }",
            "@media (#{$FEATURE-NAME}: $value) { }",
            "@media ('min-' + $width: $value) { }",
            "@media ('MIN-' + $WIDTH: $value) { }",
            "@media ($value + 'width': $value) { }",
            "@media ($VALUE + 'WIDTH': $value) { }",
            "@media (#{$width}: $value) { }",
            "@media (#{$WIDTH}: $value) { }",
            "@media #{$feature-name} { }",
            "@media (min-width: aurl(http://a/b.png)) { a { b: 1px; } }",
        ];
        let fail = [
            reject_start(
                "@media (MIN-WIDTH: $var) { }",
                Some("@media (min-width: $var) { }"),
                "Expected \"MIN-WIDTH\" to be \"min-width\"",
                (1, 9),
            ),
            reject_start(
                "@media (MIN-WIDTH: $var + 10px) { }",
                Some("@media (min-width: $var + 10px) { }"),
                "Expected \"MIN-WIDTH\" to be \"min-width\"",
                (1, 9),
            ),
            reject_start(
                "@media (MIN-WIDTH: ($var + 10px)) { }",
                Some("@media (min-width: ($var + 10px)) { }"),
                "Expected \"MIN-WIDTH\" to be \"min-width\"",
                (1, 9),
            ),
            reject_start(
                "@media (MIN-WIDTH: ($var + 10px)) and /* comments */ (#{$MONOCHROME}) { }",
                Some("@media (min-width: ($var + 10px)) and /* comments */ (#{$MONOCHROME}) { }"),
                "Expected \"MIN-WIDTH\" to be \"min-width\"",
                (1, 9),
            ),
            reject(
                "@media (min-WIDTH: aurl(http://a/b.png)) { a { b: 1px; } }",
                Some("@media (min-width: aurl(http://a/b.png)) { a { b: 1px; } }"),
                "Expected \"min-WIDTH\" to be \"min-width\"",
                (1, 9, 1, 18),
            ),
        ];
        let mut tester = Tester::new(
            "@stylistic/scss/media-feature-name-case",
            json!(["lower"]),
            pass,
            &fail,
        );
        tester = tester.with_custom_syntax("postcss-scss");
        tester = tester.with_fix(true);
        tester.test();
    }

    #[test]
    fn stylelint_scss_upper() {
        let pass = [
            "@media not all and ($monochrome) { }",
            "@media not all and ($MONOCHROME) { }",
            "@media not all and (#{$monochrome}) { }",
            "@media not all and (#{$MONOCHROME}) { }",
            "@media not all and /* comments */ (#{$MONOCHROME}) { }",
            "@media (MIN-WIDTH: $var) { }",
            "@media (MIN-WIDTH: $var + 10px) { }",
            "@media (MIN-WIDTH: ($var + 10px)) { }",
            "@media ($feature-name: $value) { }",
            "@media ($FEATURE-NAME: $value) { }",
            "@media (#{$feature-name}: $value) { }",
            "@media (#{$FEATURE-NAME}: $value) { }",
            "@media ('min-' + $width: $value) { }",
            "@media ('MIN-' + $WIDTH: $value) { }",
            "@media ($value + 'width': $value) { }",
            "@media ($VALUE + 'WIDTH': $value) { }",
            "@media (#{$width}: $value) { }",
            "@media (#{$WIDTH}: $value) { }",
            "@media #{$feature-name} { }",
        ];
        let fail = [
            reject_start(
                "@media (min-width: $var) { }",
                Some("@media (MIN-WIDTH: $var) { }"),
                "Expected \"min-width\" to be \"MIN-WIDTH\"",
                (1, 9),
            ),
            reject_start(
                "@media (min-width: $var + 10px) { }",
                Some("@media (MIN-WIDTH: $var + 10px) { }"),
                "Expected \"min-width\" to be \"MIN-WIDTH\"",
                (1, 9),
            ),
            reject_start(
                "@media (min-width: ($var + 10px)) { }",
                Some("@media (MIN-WIDTH: ($var + 10px)) { }"),
                "Expected \"min-width\" to be \"MIN-WIDTH\"",
                (1, 9),
            ),
            reject_start(
                "@media (MIN-WIDTH: ($var + 10px)) and /* comments */ (orientation: landscape){ }",
                Some(
                    "@media (MIN-WIDTH: ($var + 10px)) and /* comments */ (ORIENTATION: landscape){ }",
                ),
                "Expected \"orientation\" to be \"ORIENTATION\"",
                (1, 55),
            ),
        ];
        let mut tester = Tester::new(
            "@stylistic/scss/media-feature-name-case",
            json!(["upper"]),
            pass,
            &fail,
        );
        tester = tester.with_custom_syntax("postcss-scss");
        tester = tester.with_fix(true);
        tester.test();
    }

    #[test]
    fn stylelint_less_lower() {
        let pass = [
            "@media (min-width: @tablet) { }",
            "@media (min-width: (@value + 10px)) { }",
            "@media @smartphones and (orientation: landscape) { }",
            "@media @smartphones { }",
            "@media @smartphones /* comments */ and (orientation: landscape) {}",
        ];
        let fail = [
            reject_start(
                "@media (MIN-WIDTH: @tablet) { }",
                Some("@media (min-width: @tablet) { }"),
                "Expected \"MIN-WIDTH\" to be \"min-width\"",
                (1, 9),
            ),
            reject_start(
                "@media (MIN-WIDTH: (@value + 10px)) { }",
                Some("@media (min-width: (@value + 10px)) { }"),
                "Expected \"MIN-WIDTH\" to be \"min-width\"",
                (1, 9),
            ),
            reject_start(
                "@media @smartphones and (ORIENTATION: landscape) { }",
                Some("@media @smartphones and (orientation: landscape) { }"),
                "Expected \"ORIENTATION\" to be \"orientation\"",
                (1, 26),
            ),
            reject_start(
                "@media @smartphones /* comments */ and (ORIENTATION: landscape) {}",
                Some("@media @smartphones /* comments */ and (orientation: landscape) {}"),
                "Expected \"ORIENTATION\" to be \"orientation\"",
                (1, 41),
            ),
        ];
        let mut tester = Tester::new(
            "@stylistic/less/media-feature-name-case",
            json!(["lower"]),
            pass,
            &fail,
        );
        tester = tester.with_custom_syntax("postcss-less");
        tester = tester.with_fix(true);
        tester.test();
    }

    #[test]
    fn stylelint_less_upper() {
        let pass = [
            "@media (MIN-WIDTH: @tablet) { }",
            "@media (MIN-WIDTH: (@value + 10px)) { }",
            "@media @smartphones and (ORIENTATION: landscape) { }",
            "@media @smartphones /* comments */ and (ORIENTATION: landscape) { }",
            "@media @smartphones { }",
        ];
        let fail = [
            reject_start(
                "@media (min-width: @tablet) { }",
                Some("@media (MIN-WIDTH: @tablet) { }"),
                "Expected \"min-width\" to be \"MIN-WIDTH\"",
                (1, 9),
            ),
            reject_start(
                "@media (min-width: (@value + 10px)) { }",
                Some("@media (MIN-WIDTH: (@value + 10px)) { }"),
                "Expected \"min-width\" to be \"MIN-WIDTH\"",
                (1, 9),
            ),
            reject_start(
                "@media @smartphones and (orientation: landscape) { }",
                Some("@media @smartphones and (ORIENTATION: landscape) { }"),
                "Expected \"orientation\" to be \"ORIENTATION\"",
                (1, 26),
            ),
            reject_start(
                "@media @smartphones /* comments */ and (orientation: landscape) { }",
                Some("@media @smartphones /* comments */ and (ORIENTATION: landscape) { }"),
                "Expected \"orientation\" to be \"ORIENTATION\"",
                (1, 41),
            ),
            reject(
                "@media @@smartphones /* comments */ and (orientation: landscape) { }",
                Some("@media @@smartphones /* comments */ and (ORIENTATION: landscape) { }"),
                "Expected \"orientation\" to be \"ORIENTATION\"",
                (1, 42, 1, 53),
            ),
        ];
        let mut tester = Tester::new(
            "@stylistic/less/media-feature-name-case",
            json!(["upper"]),
            pass,
            &fail,
        );
        tester = tester.with_custom_syntax("postcss-less");
        tester = tester.with_fix(true);
        tester.test();
    }
}
