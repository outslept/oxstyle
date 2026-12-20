//! Specifies the notation for the value of `aspect-ratio` (`@stylistic/aspect-ratio-notation`).
//!
//! Reads `aspect-ratio` declarations and the `<ratio>` of `aspect-ratio` media
//! features under the same options; fixes the numbers and the solidus while
//! preserving surrounding whitespace, comments and `!important`.

use serde_json::Value;

use super::{
    common::{NodeKind, apply_edits_from_end, report_charset_warning, span, tree},
    max_line_length::{blank_comments, comment_spans, reading_for_syntax},
};
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule, utils::tokenize_value};

crate::define_oxstyle_rule! {
    /// Specify the notation for the value of `aspect-ratio`.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/aspect-ratio-notation/README.md>
    ///
    /// ### What it does
    ///
    /// Enforces `"ratio"` (both numbers written), `"number-where-possible"` (drops a
    /// second number of one) or `"as-written"` (leaves the notation to the author) for
    /// the value of `aspect-ratio` and the `<ratio>` of a media feature. The
    /// `smallestIntegers` option reduces the numbers to the smallest whole pair;
    /// `ignore: ["at-rules"]` leaves media features alone. Auto-fix edits the numbers
    /// and the solidus.
    ///
    /// ### Why is this bad?
    ///
    /// One ratio has several spellings; choose one for consistency.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for `"ratio"`:
    /// ```css
    /// a { aspect-ratio: 2; }
    /// ```
    ///
    /// Examples of **correct** code for `"ratio"`:
    /// ```css
    /// a { aspect-ratio: 2 / 1; }
    /// ```
    "@stylistic/aspect-ratio-notation", style, fix = fix;
    #[derive(Debug, Clone)]
    pub struct StylisticAspectRatioNotation {
        /// How many numbers a ratio writes.
        primary: Primary,
        /// Whether the pair is reduced to the smallest whole numbers.
        smallest_integers: bool,
        /// Whether `ignore: ["at-rules"]` leaves media feature ratios alone.
        ignore_at_rules: bool,
    }
}

/// Primary option of [`StylisticAspectRatioNotation`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Primary {
    /// Both numbers are always written.
    Ratio,
    /// The second number is omitted where it is one.
    NumberWherePossible,
    /// The author chooses between one and two numbers.
    AsWritten,
}

impl CssRule for StylisticAspectRatioNotation {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        let primary = match primary?.as_str()? {
            "ratio" => Primary::Ratio,
            "number-where-possible" => Primary::NumberWherePossible,
            "as-written" => Primary::AsWritten,
            _ => return None,
        };
        let mut smallest_integers = false;
        let mut ignore_at_rules = false;
        // Same option shapes as Stylelint's `validateOptions`: only the listed keys,
        // `smallestIntegers` is a boolean, and `ignore` is `"at-rules"` or an array of it.
        if let Some(secondary) = secondary
            && !secondary.is_null()
        {
            let obj = secondary.as_object()?;
            for (key, value) in obj {
                match key.as_str() {
                    "smallestIntegers" => {
                        smallest_integers = value.as_bool()?;
                    }
                    "ignore" => match value {
                        Value::String(s) => {
                            if s != "at-rules" {
                                return None;
                            }
                            ignore_at_rules = true;
                        }
                        Value::Array(items) => {
                            for item in items {
                                if item.as_str()? != "at-rules" {
                                    return None;
                                }
                                ignore_at_rules = true;
                            }
                        }
                        _ => return None,
                    },
                    _ => return None,
                }
            }
        }
        Some(Self {
            primary,
            smallest_integers,
            ignore_at_rules,
        })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        // stylelint-stylistic asks for the core charset rule before any rule check,
        // even when the configured primary is a no-op.
        report_charset_warning(ctx, Self::NAME);
        // `"as-written"` alone asks for neither number count nor reduction.
        if self.primary == Primary::AsWritten && !self.smallest_integers {
            return;
        }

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
            if !prop.eq_ignore_ascii_case("aspect-ratio") {
                continue;
            }
            // Read the value as the file spells it, starting after leading whitespace and
            // comments, so ratio offsets and fix edits match Stylelint's printed text.
            let Some((value_start, value_end)) =
                declaration_value_region(source, prop_span.end, between, ctx.syntax)
            else {
                continue;
            };
            if value_start >= value_end {
                continue;
            }
            let text = &source[value_start..value_end];
            let Some(analysis) = analyze(text, self.primary, self.smallest_integers, reading)
            else {
                continue;
            };
            let report_span = span(
                value_start + analysis.report_start,
                value_start + analysis.report_end,
            );
            let message = analysis.message;
            match analysis.fixed_text {
                Some(fixed) => {
                    ctx.report_with_fix(
                        Self::NAME,
                        report_span,
                        message,
                        Fix::single(span(value_start, value_end), fixed),
                    );
                }
                None => ctx.report(Self::NAME, report_span, message),
            }
        }

        if self.ignore_at_rules {
            return;
        }

        for node in tree.nodes.iter().skip(1) {
            let Some(at_rule) = node.at_rule() else {
                continue;
            };
            // Only standard `@media` at-rules carry media feature ratios; preprocessor
            // constructs that reuse the at-rule shape are `isStandardAtRule` false.
            if !at_rule.name.eq_ignore_ascii_case("media")
                || at_rule.is_variable
                || at_rule.is_mixin
                || at_rule.is_function
            {
                continue;
            }
            let params_start = at_rule.params_span.start as usize;
            let params_end = (at_rule.params_span.end as usize).min(source.len());
            if params_start >= params_end {
                continue;
            }
            let params = &source[params_start..params_end];
            let mut values = find_media_feature_values(params, RATIO_MEDIA_FEATURES);
            values.sort_by_key(|&(start, _)| start);
            // Stylelint checks a range's two values from the last forward so earlier
            // offsets stay valid in its re-read params; warnings are reported in that order.
            for (start, end) in values.into_iter().rev() {
                let text = &params[start..end];
                let Some(analysis) = analyze(text, self.primary, self.smallest_integers, reading)
                else {
                    continue;
                };
                let report_span = span(
                    params_start + start + analysis.report_start,
                    params_start + start + analysis.report_end,
                );
                let message = analysis.message;
                match analysis.fixed_text {
                    Some(fixed_text) => {
                        let mut fixed_params =
                            String::with_capacity(params.len() + fixed_text.len());
                        fixed_params.push_str(&params[..start]);
                        fixed_params.push_str(&fixed_text);
                        fixed_params.push_str(&params[end..]);
                        ctx.report_with_fix(
                            Self::NAME,
                            report_span,
                            message,
                            Fix::single(span(params_start, params_end), fixed_params),
                        );
                    }
                    None => ctx.report(Self::NAME, report_span, message),
                }
            }
        }
    }
}

/// Result of checking one ratio text: the reported subrange, message and optional fix
/// text for the whole `text`.
struct Analysis {
    report_start: usize,
    report_end: usize,
    message: String,
    fixed_text: Option<String>,
}

/// Checks one `aspect-ratio` value or media feature value text against the options.
///
/// `text` is in source coordinates; comments are blanked to spaces before parsing so
/// ratio node offsets stay indices into `text`.
fn analyze(
    text: &str,
    primary: Primary,
    smallest_integers: bool,
    reading: super::max_line_length::CommentReading,
) -> Option<Analysis> {
    let comments = comment_spans(text, reading);
    let blanked = blank_comments(text, &comments);
    let ratio = find_ratio(&blanked)?;
    let width = ratio.width;
    let height = ratio.height;
    let (expected_width, expected_height, expected_height_is_one) = expected_numbers(
        &width.value,
        height.as_ref().map(|h| h.value.as_str()),
        smallest_integers,
    );
    let writes_height = spells_height(primary, height.is_some(), expected_height_is_one);
    let mut edits: Vec<(usize, usize, String)> = Vec::new();

    if width.value != expected_width {
        edits.push((width.start, width.end, expected_width.clone()));
    }
    if writes_height
        && let Some(height) = &height
        && height.value != expected_height
    {
        edits.push((height.start, height.end, expected_height.clone()));
    }
    if writes_height && height.is_none() {
        edits.push((width.end, width.end, format!(" / {expected_height}")));
    }
    if !writes_height && let Some(height) = &height {
        edits.push((width.end, height.end, String::new()));
    }
    if edits.is_empty() {
        return None;
    }

    let start = width.start;
    let end = height.as_ref().map_or(width.end, |h| h.end);
    let actual = &text[start..end];
    let relative_edits: Vec<(usize, usize, String)> = edits
        .iter()
        .map(|(s, e, t)| (s - start, e - start, t.clone()))
        .collect();
    let expected = apply_edits_from_end(actual, relative_edits);
    // Stylelint omits the fix when an edit overlaps a comment: removing the second
    // number and the solidus would carry a comment between them away with it.
    let overlaps_comment = edits.iter().any(|&(edit_start, edit_end, _)| {
        comments
            .iter()
            .any(|comment| comment.start < edit_end && comment.end > edit_start)
    });
    let fixed_text = (!overlaps_comment).then(|| apply_edits_from_end(text, edits.clone()));
    Some(Analysis {
        report_start: start,
        report_end: end,
        message: format!("Expected \"{actual}\" to be \"{expected}\""),
        fixed_text,
    })
}

/// A number word of the parsed value, with byte offsets into the checked text.
#[derive(Debug, Clone)]
struct NumberNode {
    start: usize,
    end: usize,
    value: String,
}

/// The first number of a ratio and, when written, the second.
struct Ratio {
    width: NumberNode,
    height: Option<NumberNode>,
}

/// Finds the numbers of a value that is `auto || <ratio>` and nothing else.
///
/// Mirrors the `postcss-value-parser` node walk: space nodes are skipped, `auto` is
/// only accepted as a word, `/` only as a top-level divider between two numbers,
/// and any call, string or unsupported word makes the value unreadable.
fn find_ratio(text: &str) -> Option<Ratio> {
    let bytes = text.as_bytes();
    let mut pos = 0usize;
    let mut numbers: Vec<NumberNode> = Vec::new();
    let mut has_auto = false;
    let mut has_auto_behind_number = false;
    let mut has_solidus = false;

    while pos < bytes.len() {
        let b = bytes[pos];
        if b <= 32 {
            pos += 1;
            continue;
        }
        match b {
            b'"' | b'\'' => return None,
            b'/' => {
                if has_solidus || has_auto_behind_number || numbers.len() != 1 {
                    return None;
                }
                has_solidus = true;
                pos += 1;
            }
            b',' | b':' | b'(' => return None,
            _ => {
                let start = pos;
                pos = scan_word_end(bytes, pos);
                let word = &text[start..pos];
                if word.eq_ignore_ascii_case("auto") {
                    if has_auto {
                        return None;
                    }
                    has_auto = true;
                    has_auto_behind_number = !numbers.is_empty();
                } else if is_plain_number(word) {
                    if has_auto_behind_number
                        || numbers.len() == 2
                        || (numbers.len() == 1 && !has_solidus)
                    {
                        return None;
                    }
                    numbers.push(NumberNode {
                        start,
                        end: pos,
                        value: word.to_owned(),
                    });
                } else {
                    return None;
                }
            }
        }
    }

    if has_solidus && numbers.len() != 2 {
        return None;
    }
    let mut iter = numbers.into_iter();
    let width = iter.next()?;
    let height = iter.next();
    Some(Ratio { width, height })
}

/// Finds the end of a value-parser word token, skipping backslash escapes.
fn scan_word_end(bytes: &[u8], mut pos: usize) -> usize {
    while pos < bytes.len() {
        let b = bytes[pos];
        if b == b'\\' {
            pos += 1;
            if pos < bytes.len() {
                pos += utf8_width(bytes[pos]);
            }
            continue;
        }
        if b <= 32 || matches!(b, b'"' | b'\'' | b',' | b':' | b'/' | b'(') {
            break;
        }
        pos += utf8_width(b);
    }
    pos
}

/// UTF-8 byte length of a character from its leading byte.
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

/// Matches upstream `NUMBER_WITHOUT_SIGN_OR_EXPONENT`: digits with an optional
/// fraction, or a fraction opening on its point; signs and exponents are left alone.
fn is_plain_number(word: &str) -> bool {
    let bytes = word.as_bytes();
    if bytes.is_empty() {
        return false;
    }
    let mut i = 0usize;
    if bytes[i] == b'.' {
        i += 1;
        let digits_start = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        return i > digits_start && i == bytes.len();
    }
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i == 0 {
        return false;
    }
    if i < bytes.len() && bytes[i] == b'.' {
        i += 1;
        let frac_start = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        if i == frac_start {
            return false;
        }
    }
    i == bytes.len()
}

/// Whether the second number is written under `primary`.
///
/// A reduced height other than one is always written, since one number cannot spell
/// that ratio; `"as-written"` otherwise preserves whether the author wrote it.
fn spells_height(primary: Primary, is_written: bool, is_height_one: bool) -> bool {
    match primary {
        Primary::Ratio => true,
        Primary::NumberWherePossible => !is_height_one,
        Primary::AsWritten => is_written || !is_height_one,
    }
}

/// Returns the expected `(width, height, height_is_one)` strings.
///
/// Without `smallestIntegers` the numbers stay as written; with it both are scaled to
/// whole numbers by decimal digits and divided by their GCD. A zero operand is
/// degenerate and stays as written, while its written height still counts for the
/// primary option. A missing height is treated as `1`.
fn expected_numbers(
    width: &str,
    height: Option<&str>,
    smallest_integers: bool,
) -> (String, String, bool) {
    let written_height = height.unwrap_or("1");
    if smallest_integers
        && let Some((numerator, denominator)) = to_common_scale(width, written_height)
    {
        let divisor = greatest_common_divisor(numerator, denominator);
        let reduced_denominator = denominator / divisor;
        return (
            (numerator / divisor).to_string(),
            reduced_denominator.to_string(),
            reduced_denominator == 1,
        );
    }
    (
        width.to_owned(),
        written_height.to_owned(),
        is_one(written_height),
    )
}

/// Splits a number into its digits and the count of decimal places behind the point.
fn decimal_digits(number: &str) -> (String, usize) {
    match number.find('.') {
        Some(point) => {
            let mut digits = String::with_capacity(number.len() - 1);
            digits.push_str(&number[..point]);
            digits.push_str(&number[point + 1..]);
            (digits, number.len() - point - 1)
        }
        None => (number.to_owned(), 0),
    }
}

/// Parses a run of ASCII digits, returning `None` on overflow or a non-digit.
fn parse_digits(digits: &str) -> Option<u128> {
    if digits.is_empty() {
        return Some(0);
    }
    let mut value: u128 = 0;
    for b in digits.bytes() {
        if !b.is_ascii_digit() {
            return None;
        }
        value = value.checked_mul(10)?.checked_add(u128::from(b - b'0'))?;
    }
    Some(value)
}

/// Ten raised to `exp`, or `None` on overflow.
fn pow10(exp: usize) -> Option<u128> {
    let mut value: u128 = 1;
    for _ in 0..exp {
        value = value.checked_mul(10)?;
    }
    Some(value)
}

/// Scales both numbers to a common decimal scale as exact whole numbers; either
/// operand being zero makes the ratio degenerate and returns `None`.
fn to_common_scale(width: &str, height: &str) -> Option<(u128, u128)> {
    let (width_digits, width_scale) = decimal_digits(width);
    let (height_digits, height_scale) = decimal_digits(height);
    let scale = width_scale.max(height_scale);
    let width_base = parse_digits(&width_digits)?;
    let height_base = parse_digits(&height_digits)?;
    let numerator = width_base.checked_mul(pow10(scale - width_scale)?)?;
    let denominator = height_base.checked_mul(pow10(scale - height_scale)?)?;
    if numerator == 0 || denominator == 0 {
        return None;
    }
    Some((numerator, denominator))
}

/// Checks whether a written number is one in any decimal spelling, such as `1`,
/// `1.0`, `01` or `1.00`.
fn is_one(number: &str) -> bool {
    let (digits, scale) = decimal_digits(number);
    let trimmed = digits.trim_start_matches('0');
    let Some(rest) = trimmed.strip_prefix('1') else {
        return false;
    };
    rest.len() == scale && rest.bytes().all(|b| b == b'0')
}

/// Euclidean greatest common divisor of two non-zero whole numbers.
fn greatest_common_divisor(mut one: u128, mut other: u128) -> u128 {
    while other != 0 {
        let rest = one % other;
        one = other;
        other = rest;
    }
    one
}

/// The `<ratio>` media features, including the `min-`/`max-` and deprecated device
/// spellings, in lower case as upstream `RATIO_MEDIA_FEATURES`.
const RATIO_MEDIA_FEATURES: &[&str] = &[
    "aspect-ratio",
    "min-aspect-ratio",
    "max-aspect-ratio",
    "device-aspect-ratio",
    "min-device-aspect-ratio",
    "max-device-aspect-ratio",
];

/// Finds the value spans of the named media features in `params`, in source order.
fn find_media_feature_values(params: &str, names: &[&str]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    scan_media_groups(params, 0, names, &mut out);
    out
}

/// Scans parenthesized media groups outside function calls and strings.
///
/// A group that parses as one of the named features yields its value spans; any other
/// group is descended into so grouped conditions `((feature) and ...)` are found.
fn scan_media_groups(params: &str, base: usize, names: &[&str], out: &mut Vec<(usize, usize)>) {
    let bytes = params.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'"' || bytes[i] == b'\'' {
            i = skip_string_bytes(params, i);
            continue;
        }
        if bytes[i] == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            i = skip_block_comment(params, i);
            continue;
        }
        if bytes[i] == b'\\' {
            i = skip_escape_bytes(params, i);
            continue;
        }
        if bytes[i] == b'('
            && (i == 0 || !is_ident_byte(bytes[i - 1]))
            && let Some(close) = find_matching_paren(params, i)
        {
            let inner = &params[i + 1..close];
            if !parse_media_feature(inner, base + i + 1, names, out) {
                scan_media_groups(inner, base + i + 1, names, out);
            }
            i = close + 1;
            continue;
        }
        i += 1;
    }
}

/// Whether a byte continues a CSS identifier for the media prelude scan.
fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-') || b >= 0x80
}

/// Skips a CSS string from its opening quote, honoring backslash escapes.
fn skip_string_bytes(text: &str, open: usize) -> usize {
    let bytes = text.as_bytes();
    let quote = bytes[open];
    let mut i = open + 1;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            i += 2;
            continue;
        }
        if bytes[i] == quote {
            return i + 1;
        }
        i += 1;
    }
    bytes.len()
}

/// Skips a block comment from its opening `/*`, running to the text end if unclosed.
fn skip_block_comment(text: &str, open: usize) -> usize {
    text[open + 2..]
        .find("*/")
        .map_or(text.len(), |rel| open + 2 + rel + 2)
}

/// Skips one CSS escape, including up to six hex digits and one closing whitespace.
fn skip_escape_bytes(text: &str, backslash: usize) -> usize {
    let bytes = text.as_bytes();
    let mut i = backslash + 1;
    if i >= bytes.len() {
        return bytes.len();
    }
    if bytes[i].is_ascii_hexdigit() {
        let mut count = 0;
        while i < bytes.len() && count < 6 && bytes[i].is_ascii_hexdigit() {
            i += 1;
            count += 1;
        }
        if i < bytes.len() && matches!(bytes[i], b' ' | b'\t' | b'\n' | b'\r' | 0x0c) {
            i += 1;
        }
    } else if bytes[i] == b'\r' && i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
        i += 2;
    } else {
        i += 1;
    }
    i
}

/// Finds the `)` matching the `(` at `open`, skipping strings, comments and escapes.
fn find_matching_paren(text: &str, open: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut depth = 0usize;
    let mut i = open;
    while i < bytes.len() {
        match bytes[i] {
            b'"' | b'\'' => {
                i = skip_string_bytes(text, i);
                continue;
            }
            b'/' if i + 1 < bytes.len() && bytes[i + 1] == b'*' => {
                i = skip_block_comment(text, i);
                continue;
            }
            b'\\' => {
                i = skip_escape_bytes(text, i);
                continue;
            }
            b'(' => {
                depth += 1;
                i += 1;
            }
            b')' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(i);
                }
                i += 1;
            }
            _ => i += 1,
        }
    }
    None
}

/// A top-level token or whole parenthesized group, as indices into the token list.
#[derive(Debug, Clone, Copy)]
struct TokenItem {
    start: usize,
    end: usize,
}

/// Structural role of a top-level token in a media feature.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ItemKind {
    Ident,
    Colon,
    Operator,
    Value,
}

/// A structural item with its raw text and token range.
struct ParsedItem<'a> {
    start: usize,
    end: usize,
    kind: ItemKind,
    raw: &'a str,
}

/// Parses one parenthesized media group as a plain, boolean or one-/two-sided range
/// feature, appending value spans for the named features.
///
/// Returns whether the group is recognized as one of the named features; keeping
/// nested parenthesized values out of the structural scan matches the media parser.
fn parse_media_feature(
    inner: &str,
    base: usize,
    names: &[&str],
    out: &mut Vec<(usize, usize)>,
) -> bool {
    let tokens = tokenize_value(
        inner,
        oxc_css_parser::Span {
            start: 0,
            end: inner.len() as u32,
        },
    );
    let items = build_top_items(&tokens);
    if items.is_empty() {
        return false;
    }

    let mut parsed: Vec<ParsedItem<'_>> = Vec::new();
    let mut index = 0usize;
    while index < items.len() {
        let item = items[index];
        let first = &tokens[item.start];
        if item.start == item.end
            && first.kind == crate::utils::ValueTokenKind::Other
            && matches!(first.raw, "<" | ">" | "=")
        {
            if matches!(first.raw, "<" | ">")
                && index + 1 < items.len()
                && items[index + 1].start == items[index + 1].end
            {
                let next_tok = &tokens[items[index + 1].start];
                if next_tok.kind == crate::utils::ValueTokenKind::Other
                    && next_tok.raw == "="
                    && first.span.end == next_tok.span.start
                {
                    parsed.push(ParsedItem {
                        start: item.start,
                        end: items[index + 1].end,
                        kind: ItemKind::Operator,
                        raw: "<=",
                    });
                    index += 2;
                    continue;
                }
            }
            parsed.push(ParsedItem {
                start: item.start,
                end: item.end,
                kind: ItemKind::Operator,
                raw: first.raw,
            });
            index += 1;
            continue;
        }
        let (start_tok, end_tok) = (&tokens[item.start], &tokens[item.end]);
        let kind = if item.start == item.end && first.kind == crate::utils::ValueTokenKind::Ident {
            ItemKind::Ident
        } else if item.start == item.end && first.kind == crate::utils::ValueTokenKind::Colon {
            ItemKind::Colon
        } else {
            ItemKind::Value
        };
        let _ = (start_tok, end_tok);
        parsed.push(ParsedItem {
            start: item.start,
            end: item.end,
            kind,
            raw: first.raw,
        });
        index += 1;
    }

    let name_matches = |item: &ParsedItem<'_>| {
        item.kind == ItemKind::Ident && names.iter().any(|name| item.raw.eq_ignore_ascii_case(name))
    };

    // Plain form: name : value
    if parsed.len() >= 2 && name_matches(&parsed[0]) && parsed[1].kind == ItemKind::Colon {
        if parsed[2..]
            .iter()
            .any(|item| matches!(item.kind, ItemKind::Colon | ItemKind::Operator))
        {
            return false;
        }
        if parsed.len() > 2 {
            let first = &parsed[2];
            let last = &parsed[parsed.len() - 1];
            let start = tokens[first.start].span.start as usize;
            let end = tokens[last.end].span.end as usize;
            out.push((base + start, base + end));
        }
        return true;
    }

    let operator_indices: Vec<usize> = parsed
        .iter()
        .enumerate()
        .filter_map(|(idx, item)| (item.kind == ItemKind::Operator).then_some(idx))
        .collect();
    if operator_indices.is_empty() {
        if parsed.len() == 1 && name_matches(&parsed[0]) {
            return true;
        }
        return false;
    }
    if operator_indices.len() == 1 {
        let op = operator_indices[0];
        let value_range = if op > 0 && name_matches(&parsed[op - 1]) {
            Some((op + 1, parsed.len()))
        } else if op + 1 < parsed.len() && name_matches(&parsed[op + 1]) {
            Some((0, op))
        } else {
            None
        };
        let Some((from, to)) = value_range else {
            return false;
        };
        if from >= to {
            return false;
        }
        if parsed[from..to]
            .iter()
            .any(|item| matches!(item.kind, ItemKind::Colon | ItemKind::Operator))
        {
            return false;
        }
        push_value_span(&parsed[from..to], &tokens, base, out);
        return true;
    }
    if operator_indices.len() == 2 {
        let op1 = operator_indices[0];
        let op2 = operator_indices[1];
        if op2 != op1 + 2 || !name_matches(&parsed[op1 + 1]) || op1 == 0 || op2 + 1 >= parsed.len()
        {
            return false;
        }
        if parsed[..op1]
            .iter()
            .any(|item| matches!(item.kind, ItemKind::Colon | ItemKind::Operator))
            || parsed[op2 + 1..]
                .iter()
                .any(|item| matches!(item.kind, ItemKind::Colon | ItemKind::Operator))
        {
            return false;
        }
        push_value_span(&parsed[..op1], &tokens, base, out);
        push_value_span(&parsed[op2 + 1..], &tokens, base, out);
        return true;
    }
    false
}

/// Appends the source span from the first through last token of a value item slice.
fn push_value_span(
    items: &[ParsedItem<'_>],
    tokens: &[crate::utils::ValueToken<'_>],
    base: usize,
    out: &mut Vec<(usize, usize)>,
) {
    if items.is_empty() {
        return;
    }
    let start = tokens[items[0].start].span.start as usize;
    let end = tokens[items[items.len() - 1].end].span.end as usize;
    out.push((base + start, base + end));
}

/// Groups token lists so function calls and parenthesized values count as one top-level
/// item whose span covers the closing parenthesis.
fn build_top_items(tokens: &[crate::utils::ValueToken<'_>]) -> Vec<TokenItem> {
    use crate::utils::ValueTokenKind;
    let mut items = Vec::new();
    let mut i = 0usize;
    while i < tokens.len() {
        let tok = &tokens[i];
        let opens_group = tok.kind == ValueTokenKind::Function
            || (tok.kind == ValueTokenKind::Other && tok.raw == "(");
        if opens_group {
            let start = i;
            let mut depth = 1usize;
            i += 1;
            while i < tokens.len() {
                match tokens[i].kind {
                    ValueTokenKind::Function => depth += 1,
                    ValueTokenKind::Other if tokens[i].raw == "(" => depth += 1,
                    ValueTokenKind::CloseParen => {
                        depth = depth.saturating_sub(1);
                        if depth == 0 {
                            i += 1;
                            break;
                        }
                    }
                    _ => {}
                }
                i += 1;
            }
            let end = if i > start { i - 1 } else { start };
            items.push(TokenItem { start, end });
        } else {
            items.push(TokenItem { start: i, end: i });
            i += 1;
        }
    }
    items
}

/// CSS tokenizer whitespace; a vertical tab and a no-break space are not whitespace.
fn is_css_ws_byte(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0c)
}

fn trim_css_ws_end_len(text: &str) -> usize {
    let bytes = text.as_bytes();
    let mut end = bytes.len();
    while end > 0 && is_css_ws_byte(bytes[end - 1]) {
        end -= 1;
    }
    end
}

/// Returns the source range of a declaration value as the syntax prints it for rules.
///
/// Leading whitespace and comments belong to PostCSS's `raws.between` rather than the
/// value; trailing whitespace before a semicolon is kept, while whitespace before a
/// block closing brace is not. `!important` and the whitespace before it are excluded.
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

/// Finds the end of a declaration value from its byte after the colon.
///
/// Runs an independent CSS tokenizer scan instead of trusting parser declaration
/// spans: oxc can stop early at strings holding line breaks or quotes in a bare
/// `url()`. Strings, comments, escapes and bare url addresses are skipped as units,
/// and only a `;` or `}` outside parentheses/brackets/braces ends the value.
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

crate::impl_rule_runner!(StylisticAspectRatioNotation, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::StylisticAspectRatioNotation;
    use crate::tester::{FailCase, Tester, reject, reject_warnings};

    const NAME: &str = StylisticAspectRatioNotation::NAME;

    fn expected(actual: &str, expected_value: &str) -> String {
        format!("Expected \"{actual}\" to be \"{expected_value}\"")
    }

    #[test]
    fn ratio_notation_writes_both_numbers() {
        let pass: &[&str] = &[
            "a { aspect-ratio: 16 / 9; }",
            "a { aspect-ratio: 16 / 8; }",
            "a { aspect-ratio: 1.5 / 1; }",
            "a { aspect-ratio: auto; }",
            "a { aspect-ratio: 16 / 9 auto; }",
            "a { aspect-ratio: 2 auto / 1; }",
            "a { aspect-ratio: 2 / auto 1; }",
            "a { aspect-ratio: 2 / 1; }",
            "a { aspect-ratio: 3 / 2; }",
            "a { aspect-ratio: 1 / 0; }",
            "a { aspect-ratio: +2 / 1; }",
            "a { aspect-ratio: 2e1; }",
            "a { --ratio: 2; }",
            "a { aspect-ratio: calc(16 / 9); }",
            "a { aspect-ratio: var(--ratio); }",
            "a { aspect-ratio: inherit; }",
        ];
        let fail: &[FailCase<'_>] = &[
            reject(
                "a { aspect-ratio: 2; }",
                Some("a { aspect-ratio: 2 / 1; }"),
                expected("2", "2 / 1"),
                (1, 19, 1, 20),
            ),
            reject(
                "a { aspect-ratio: 1.5; }",
                Some("a { aspect-ratio: 1.5 / 1; }"),
                expected("1.5", "1.5 / 1"),
                (1, 19, 1, 22),
            ),
            reject(
                "a { aspect-ratio: auto 2; }",
                Some("a { aspect-ratio: auto 2 / 1; }"),
                expected("2", "2 / 1"),
                (1, 24, 1, 25),
            ),
            reject(
                "a { ASPECT-RATIO: 2; }",
                Some("a { ASPECT-RATIO: 2 / 1; }"),
                expected("2", "2 / 1"),
                (1, 19, 1, 20),
            ),
        ];
        Tester::new(NAME, json!(["ratio"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn number_where_possible_removes_second_number_of_one() {
        let pass: &[&str] = &[
            "a { aspect-ratio: 3 / 2; }",
            "a { aspect-ratio: 16 / 8; }",
            "a { aspect-ratio: 2; }",
            "a { aspect-ratio: 1 / 0; }",
            "a { aspect-ratio: 2 auto / 1; }",
            "a { aspect-ratio: 2 / auto 1; }",
        ];
        let fail: &[FailCase<'_>] = &[
            reject(
                "a { aspect-ratio: 2 / 1; }",
                Some("a { aspect-ratio: 2; }"),
                expected("2 / 1", "2"),
                (1, 19, 1, 24),
            ),
            reject(
                "a { aspect-ratio: 2 / 1.0; }",
                Some("a { aspect-ratio: 2; }"),
                expected("2 / 1.0", "2"),
                (1, 19, 1, 26),
            ),
            reject(
                "a { aspect-ratio: 2 / 01; }",
                Some("a { aspect-ratio: 2; }"),
                expected("2 / 01", "2"),
                (1, 19, 1, 25),
            ),
            reject(
                "a { aspect-ratio: 2   /   1; }",
                Some("a { aspect-ratio: 2; }"),
                expected("2   /   1", "2"),
                (1, 19, 1, 28),
            ),
            reject(
                "a { aspect-ratio: 2 / 1 auto; }",
                Some("a { aspect-ratio: 2 auto; }"),
                expected("2 / 1", "2"),
                (1, 19, 1, 24),
            ),
            reject(
                "a { aspect-ratio: 2 /* w */ / 1; }",
                None,
                expected("2 /* w */ / 1", "2"),
                (1, 19, 1, 32),
            ),
        ];
        Tester::new(NAME, json!(["number-where-possible"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn as_written_reports_nothing_on_its_own() {
        let pass: &[&str] = &[
            "a { aspect-ratio: 2; }",
            "a { aspect-ratio: 2 / 1; }",
            "a { aspect-ratio: 16 / 8; }",
        ];
        let fail: &[FailCase<'_>] = &[];
        Tester::new(NAME, json!(["as-written"]), pass, fail).test();
    }

    #[test]
    fn as_written_with_smallest_integers_reduces_numbers() {
        let pass: &[&str] = &[
            "a { aspect-ratio: 16 / 9; }",
            "a { aspect-ratio: 2; }",
            "a { aspect-ratio: 2 / 1; }",
            "a { aspect-ratio: 1 / 0; }",
        ];
        let fail: &[FailCase<'_>] = &[
            reject(
                "a { aspect-ratio: 16 / 8; }",
                Some("a { aspect-ratio: 2 / 1; }"),
                expected("16 / 8", "2 / 1"),
                (1, 19, 1, 25),
            ),
            reject(
                "a { aspect-ratio: 1.5; }",
                Some("a { aspect-ratio: 3 / 2; }"),
                expected("1.5", "3 / 2"),
                (1, 19, 1, 22),
            ),
            reject(
                "a { aspect-ratio: 0.5; }",
                Some("a { aspect-ratio: 1 / 2; }"),
                expected("0.5", "1 / 2"),
                (1, 19, 1, 22),
            ),
            reject(
                "a { aspect-ratio: 0.5 / 0.25; }",
                Some("a { aspect-ratio: 2 / 1; }"),
                expected("0.5 / 0.25", "2 / 1"),
                (1, 19, 1, 29),
            ),
            reject(
                "a { aspect-ratio: 2.0; }",
                Some("a { aspect-ratio: 2; }"),
                expected("2.0", "2"),
                (1, 19, 1, 22),
            ),
            reject(
                "a { aspect-ratio: 1.777; }",
                Some("a { aspect-ratio: 1777 / 1000; }"),
                expected("1.777", "1777 / 1000"),
                (1, 19, 1, 24),
            ),
            reject(
                "a { aspect-ratio: 16   /   8; }",
                Some("a { aspect-ratio: 2   /   1; }"),
                expected("16   /   8", "2   /   1"),
                (1, 19, 1, 29),
            ),
            reject(
                "a { aspect-ratio: 2 /* w */ / 2; }",
                Some("a { aspect-ratio: 1 /* w */ / 1; }"),
                expected("2 /* w */ / 2", "1 /* w */ / 1"),
                (1, 19, 1, 32),
            ),
        ];
        Tester::new(
            NAME,
            json!(["as-written",{"smallestIntegers":true}]),
            pass,
            fail,
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn ratio_with_smallest_integers_writes_reduced_pair() {
        let pass: &[&str] = &["a { aspect-ratio: 16 / 9; }"];
        let fail: &[FailCase<'_>] = &[
            reject(
                "a { aspect-ratio: 2.0; }",
                Some("a { aspect-ratio: 2 / 1; }"),
                expected("2.0", "2 / 1"),
                (1, 19, 1, 22),
            ),
            reject(
                "a { aspect-ratio: 16 / 8; }",
                Some("a { aspect-ratio: 2 / 1; }"),
                expected("16 / 8", "2 / 1"),
                (1, 19, 1, 25),
            ),
            reject(
                "a { aspect-ratio: 0; }",
                Some("a { aspect-ratio: 0 / 1; }"),
                expected("0", "0 / 1"),
                (1, 19, 1, 20),
            ),
        ];
        Tester::new(NAME, json!(["ratio",{"smallestIntegers":true}]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn number_where_possible_with_smallest_integers_can_drop_reduced_one() {
        let pass: &[&str] = &["a { aspect-ratio: 3 / 2; }"];
        let fail: &[FailCase<'_>] = &[
            reject(
                "a { aspect-ratio: 16 / 8; }",
                Some("a { aspect-ratio: 2; }"),
                expected("16 / 8", "2"),
                (1, 19, 1, 25),
            ),
            reject(
                "a { aspect-ratio: 2 / 2; }",
                Some("a { aspect-ratio: 1; }"),
                expected("2 / 2", "1"),
                (1, 19, 1, 24),
            ),
            reject(
                "a { aspect-ratio: 0.5 / 0.25; }",
                Some("a { aspect-ratio: 2; }"),
                expected("0.5 / 0.25", "2"),
                (1, 19, 1, 29),
            ),
        ];
        Tester::new(
            NAME,
            json!(["number-where-possible",{"smallestIntegers":true}]),
            pass,
            fail,
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn media_feature_ratios_use_same_notation() {
        let pass: &[&str] = &[
            "@media (aspect-ratio: 16 / 9) {}",
            "@media (16 / 9 <= aspect-ratio) {}",
            "@media (aspect-ratio >= 2 / 1) {}",
            "@media (width: 2) {}",
            "@media (aspect-ratio) {}",
            "@media (aspect-ratio: $a) {}",
            "@media (aspect-ratio: calc(2)) {}",
            "@supports (aspect-ratio: 2) {}",
        ];
        let fail: &[FailCase<'_>] = &[
            reject(
                "@media (aspect-ratio: 2) {}",
                Some("@media (aspect-ratio: 2 / 1) {}"),
                expected("2", "2 / 1"),
                (1, 23, 1, 24),
            ),
            reject(
                "@MEDIA (ASPECT-RATIO: 2) {}",
                Some("@MEDIA (ASPECT-RATIO: 2 / 1) {}"),
                expected("2", "2 / 1"),
                (1, 23, 1, 24),
            ),
            reject(
                "@media (2 <= aspect-ratio) {}",
                Some("@media (2 / 1 <= aspect-ratio) {}"),
                expected("2", "2 / 1"),
                (1, 9, 1, 10),
            ),
            reject(
                "@media (aspect-ratio >= 2) {}",
                Some("@media (aspect-ratio >= 2 / 1) {}"),
                expected("2", "2 / 1"),
                (1, 25, 1, 26),
            ),
            reject_warnings(
                "@media (2 <= aspect-ratio <= 3) {}",
                Some("@media (2 / 1 <= aspect-ratio <= 3 / 1) {}"),
                vec![
                    (expected("3", "3 / 1"), (1, 30, 1, 31)),
                    (expected("2", "2 / 1"), (1, 9, 1, 10)),
                ],
            ),
            reject_warnings(
                "@media (min-aspect-ratio: 2) and (max-device-aspect-ratio: 3) {}",
                Some("@media (min-aspect-ratio: 2 / 1) and (max-device-aspect-ratio: 3 / 1) {}"),
                vec![
                    (expected("3", "3 / 1"), (1, 60, 1, 61)),
                    (expected("2", "2 / 1"), (1, 27, 1, 28)),
                ],
            ),
            reject_warnings(
                "@media (aspect-ratio: 2) { a { aspect-ratio: 2; } }",
                Some("@media (aspect-ratio: 2 / 1) { a { aspect-ratio: 2 / 1; } }"),
                vec![
                    (expected("2", "2 / 1"), (1, 46, 1, 47)),
                    (expected("2", "2 / 1"), (1, 23, 1, 24)),
                ],
            ),
            reject(
                "@media (aspect-ratio: /*c*/ 2) {}",
                Some("@media (aspect-ratio: /*c*/ 2 / 1) {}"),
                expected("2", "2 / 1"),
                (1, 29, 1, 30),
            ),
            reject(
                "@media (aspect-ratio: 2 /*c*/) {}",
                Some("@media (aspect-ratio: 2 / 1 /*c*/) {}"),
                expected("2", "2 / 1"),
                (1, 23, 1, 24),
            ),
            reject_warnings(
                "@media screen and (aspect-ratio: 2), print and (aspect-ratio: 3) {}",
                Some("@media screen and (aspect-ratio: 2 / 1), print and (aspect-ratio: 3 / 1) {}"),
                vec![
                    (expected("3", "3 / 1"), (1, 63, 1, 64)),
                    (expected("2", "2 / 1"), (1, 34, 1, 35)),
                ],
            ),
        ];
        Tester::new(NAME, json!(["ratio"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn media_feature_number_where_possible_removes_one() {
        let pass: &[&str] = &[];
        let fail: &[FailCase<'_>] = &[reject(
            "@media (aspect-ratio: 2 / 1) {}",
            Some("@media (aspect-ratio: 2) {}"),
            expected("2 / 1", "2"),
            (1, 23, 1, 28),
        )];
        Tester::new(NAME, json!(["number-where-possible"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn media_feature_as_written_smallest_integers_reduces() {
        let pass: &[&str] = &[];
        let fail: &[FailCase<'_>] = &[
            reject(
                "@media (aspect-ratio: 16 / 8) {}",
                Some("@media (aspect-ratio: 2 / 1) {}"),
                expected("16 / 8", "2 / 1"),
                (1, 23, 1, 29),
            ),
            reject(
                "@media (1.5 <= aspect-ratio) {}",
                Some("@media (3 / 2 <= aspect-ratio) {}"),
                expected("1.5", "3 / 2"),
                (1, 9, 1, 12),
            ),
        ];
        Tester::new(
            NAME,
            json!(["as-written",{"smallestIntegers":true}]),
            pass,
            fail,
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn ignore_at_rules_leaves_media_features_alone() {
        let pass: &[&str] = &[
            "@media (aspect-ratio: 2) {}",
            "@media (2 <= aspect-ratio) {}",
        ];
        let fail: &[FailCase<'_>] = &[reject(
            "@media (aspect-ratio: 2) { a { aspect-ratio: 2; } }",
            Some("@media (aspect-ratio: 2) { a { aspect-ratio: 2 / 1; } }"),
            expected("2", "2 / 1"),
            (1, 46, 1, 47),
        )];
        Tester::new(NAME, json!(["ratio",{"ignore":["at-rules"]}]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn as_written_smallest_integers_handles_variables_and_inline_comments() {
        let pass: &[&str] = &[
            "a { aspect-ratio: $ratio; }",
            "a { aspect-ratio: #{$width} / 1; }",
            "a { aspect-ratio: 16 / 9; // 16 / 8\n}",
        ];
        let fail: &[FailCase<'_>] = &[reject(
            "a { aspect-ratio: 16 / 8 // 4 / 2\n; }",
            Some("a { aspect-ratio: 2 / 1 // 4 / 2\n; }"),
            expected("16 / 8", "2 / 1"),
            (1, 19, 1, 25),
        )];
        Tester::new(
            "@stylistic/scss/aspect-ratio-notation",
            json!(["as-written",{"smallestIntegers":true}]),
            pass,
            fail,
        )
        .with_fix(true)
        .with_custom_syntax("postcss-scss")
        .test();
    }

    #[test]
    fn ratio_reads_media_features_with_variables() {
        let pass: &[&str] = &[
            "@media (aspect-ratio: $ratio) {}",
            "@media (aspect-ratio: #{$width} / 1) {}",
        ];
        let fail: &[FailCase<'_>] = &[reject(
            "@media (aspect-ratio: 2) {}",
            Some("@media (aspect-ratio: 2 / 1) {}"),
            expected("2", "2 / 1"),
            (1, 23, 1, 24),
        )];
        Tester::new(
            "@stylistic/scss/aspect-ratio-notation",
            json!(["ratio"]),
            pass,
            fail,
        )
        .with_fix(true)
        .with_custom_syntax("postcss-scss")
        .test();
    }

    #[test]
    fn as_written_smallest_integers_handles_at_variables_and_inline_comments() {
        let pass: &[&str] = &["a { aspect-ratio: @ratio; }"];
        let fail: &[FailCase<'_>] = &[reject(
            "a { aspect-ratio: 16 / 8 // 4 / 2\n; }",
            Some("a { aspect-ratio: 2 / 1 // 4 / 2\n; }"),
            expected("16 / 8", "2 / 1"),
            (1, 19, 1, 25),
        )];
        Tester::new(
            "@stylistic/less/aspect-ratio-notation",
            json!(["as-written",{"smallestIntegers":true}]),
            pass,
            fail,
        )
        .with_fix(true)
        .with_custom_syntax("postcss-less")
        .test();
    }

    #[test]
    fn ratio_reads_media_features_with_at_variables() {
        let pass: &[&str] = &["@media (aspect-ratio: @ratio) {}"];
        let fail: &[FailCase<'_>] = &[reject(
            "@media (aspect-ratio: 2) {}",
            Some("@media (aspect-ratio: 2 / 1) {}"),
            expected("2", "2 / 1"),
            (1, 23, 1, 24),
        )];
        Tester::new(
            "@stylistic/less/aspect-ratio-notation",
            json!(["ratio"]),
            pass,
            fail,
        )
        .with_fix(true)
        .with_custom_syntax("postcss-less")
        .test();
    }
}
