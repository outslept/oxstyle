//! Finds Sass operators (`+ - * / % < > <= >= == !=`) in a declaration value, at-rule
//! params or interpolation so the three operator rules share one classifier.
//!
//! Classification labels are `"op"` for arithmetic/list operators, `"sign"` for
//! unary signs, and `"char"` for literal characters that only resemble operators.

use std::sync::LazyLock;

use regex::Regex;

/// Half-open byte range of one operator in the source string.
#[derive(Debug, Clone, Copy)]
pub(super) struct SassOperator {
    pub start: usize,
    pub end: usize,
}

/// Lexical region tracked while scanning: normal code, quoted string, or `#{...}` interpolation.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ModeKind {
    Normal,
    String,
    Interpolation,
}

/// One nested lexical mode; `calculation` gates whether operators are recognized.
#[derive(Clone, Copy)]
struct Mode {
    kind: ModeKind,
    calculation: bool,
    character: Option<char>,
}

/// Context result for one operator side: whether the construct matches, and whether
/// another operator token sits between the operator and that construct.
#[derive(Clone, Copy, Default)]
struct OpInfo {
    is: bool,
    ops_between: bool,
}

/// Scans `string` for Sass operators in source order.
///
/// Tracks a stack of string and interpolation modes: quoted text never produces
/// operators, while interpolation re-enables them until its closing brace.
pub(super) fn find_operators(string: &str, is_after_colon: bool) -> Vec<SassOperator> {
    let bytes = string.as_bytes();
    let mut modes: Vec<Mode> = vec![Mode {
        kind: ModeKind::Normal,
        calculation: true,
        character: None,
    }];
    let mut result = Vec::new();
    for (i, character) in string.char_indices() {
        let last_mode = *modes.last().expect("base mode");
        let after_char = i + character.len_utf8();
        let next_byte = bytes.get(after_char).copied();

        if character == '"' || character == '\'' {
            if last_mode.calculation {
                modes.push(Mode {
                    kind: ModeKind::String,
                    calculation: false,
                    character: Some(character),
                });
            } else if last_mode.kind == ModeKind::String
                && last_mode.character == Some(character)
                && i.checked_sub(1).and_then(|prev| bytes.get(prev)) != Some(&b'\\')
            {
                modes.pop();
            }
        }

        if character == '#' && next_byte == Some(b'{') && bytes.len() > after_char + 1 {
            modes.push(Mode {
                kind: ModeKind::Interpolation,
                calculation: true,
                character: None,
            });
        } else if character == '}' && modes.len() > 1 {
            modes.pop();
        }

        if !modes.last().expect("base mode").calculation {
            continue;
        }

        let is_math = matches!(character, '+' | '/' | '-' | '*' | '%')
            && math_operator_char_type_for(string, i, character, is_after_colon) == "op";
        let is_angle = matches!(character, '<' | '>')
            && next_byte != Some(b'=')
            && !is_inside_type_function_call(string, i);
        if is_math || is_angle {
            result.push(SassOperator {
                start: i,
                end: after_char,
            });
        }

        if matches!(
            (bytes[i], next_byte),
            (b'>', Some(b'=')) | (b'<', Some(b'=')) | (b'!', Some(b'=')) | (b'=', Some(b'='))
        ) {
            result.push(SassOperator {
                start: i,
                end: i + 2,
            });
        }
    }
    result
}

fn math_operator_char_type(string: &str, index: usize, is_after_colon: bool) -> &'static str {
    let Some(character) = string[index..].chars().next() else {
        return "char";
    };
    math_operator_char_type_for(string, index, character, is_after_colon)
}

fn math_operator_char_type_for(
    string: &str,
    index: usize,
    character: char,
    is_after_colon: bool,
) -> &'static str {
    if !matches!(character, '+' | '/' | '-' | '*' | '%') {
        return "char";
    }
    if index > 0 && string.as_bytes()[index - 1] == b'\\' {
        return "char";
    }
    match character {
        '+' => check_plus(string, index, is_after_colon),
        '-' => check_minus(string, index),
        '*' => check_multiplication(string, index),
        '%' => check_percent(string, index),
        '/' => check_slash(string, index, is_after_colon),
        _ => "char",
    }
}

// A star in a call whose argument is exactly `*` is a selector/wildcard token,
// not multiplication; a colon-prefixed occurrence is literal too.
fn check_multiplication(string: &str, index: usize) -> &'static str {
    let after = &string[index + 1..];
    let inside_fn = is_inside_function_call(string, index);
    if after.starts_with(':') {
        return "char";
    }
    if inside_fn.is
        && let Some(fn_name) = inside_fn.fn_name
        && has_star_call(string, fn_name)
    {
        return "char";
    }
    "op"
}

/// Whether the leftmost `name(...)` call captures exactly `*`.
///
/// Matches the old per-call `name\(([^)]+)\)` search without compiling a regex
/// for every multiplication operator.
fn has_star_call(string: &str, fn_name: &str) -> bool {
    if fn_name.is_empty() {
        return false;
    }
    let bytes = string.as_bytes();
    let mut from = 0;
    while let Some(relative) = string[from..].find(fn_name) {
        let start = from + relative;
        let after_name = start + fn_name.len();
        if bytes.get(after_name) == Some(&b'(') {
            let open = after_name + 1;
            let Some(close_relative) = bytes[open..].iter().position(|&byte| byte == b')') else {
                return false;
            };
            let close = open + close_relative;
            if close > open {
                return &bytes[open..close] == b"*";
            }
        }
        let advance = string[start..].chars().next().map_or(1, char::len_utf8);
        from = start + advance;
    }
    false
}

// Distinguishes arithmetic `+` from unary signs using whitespace, neighboring
// operands, units, strings, colors and surrounding calls/parens.
fn check_plus(string: &str, index: usize, is_after_colon: bool) -> &'static str {
    let before = &string[..index];
    let after = &string[index + 1..];
    let at_start = is_at_start(string, index);
    let at_end = is_at_end(string, index);
    let ws_before = before.chars().last().is_some_and(char::is_whitespace);
    let ws_after = after.chars().next().is_some_and(char::is_whitespace);
    let value_unit_after = is_value_with_unit_after(after);
    let number_after = is_number_after(after);
    let interpolation_after = is_interpolation_after(after);
    let preceding_op = is_preceding_operator(string, index);

    if at_start {
        return "sign";
    }
    if !ws_before && !at_end && !ws_after {
        return if preceding_op { "sign" } else { "op" };
    }
    if !at_end && !ws_after {
        if is_no_operand_before(string, index) {
            return "sign";
        }
        if (value_unit_after.is && !value_unit_after.ops_between)
            || (number_after.is && !number_after.ops_between)
        {
            if is_after_colon {
                return "op";
            }
            if is_inside_parens(string, index) || is_inside_function_call(string, index).is {
                return "op";
            }
            if is_inside_interpolation(string, index) {
                return "op";
            }
            return "sign";
        }
        if is_string_after(after)
            || is_hex_color_after(after)
            || after.starts_with('$')
            || (interpolation_after.is && !interpolation_after.ops_between)
        {
            return if preceding_op { "sign" } else { "op" };
        }
        return "op";
    }
    if !at_start && !ws_before {
        return "op";
    }
    "op"
}

// Distinguishes binary minus from unary signs and minus signs inside
// identifiers, interpolation and function calls.
fn check_minus(string: &str, index: usize) -> &'static str {
    let before = &string[..index];
    let after = &string[index + 1..];
    let at_start = is_at_start(string, index);
    let ws_before = before.chars().last().is_some_and(char::is_whitespace);

    if is_comparison_operator_before(before) {
        return "sign";
    }
    if at_start {
        return "sign";
    }
    let at_end = is_at_end(string, index);
    let ws_after = after.chars().next().is_some_and(char::is_whitespace);
    if !at_end && ws_before && ws_after {
        return "op";
    }
    if !at_end && ws_before && !ws_after {
        let parens_after = is_parens_after(after);
        if parens_after.is && !parens_after.ops_between {
            return "op";
        }
        let number_after = is_number_after(after);
        if is_inside_interpolation(string, index) {
            let inside_fn = is_inside_function_call(string, index);
            if inside_fn.is && inside_fn.fn_name == Some("url") {
                return "op";
            }
            if inside_fn.is {
                return "sign";
            }
            if number_after.is && is_preceding_operator(string, index) {
                return "sign";
            }
            return "op";
        }
        let value_unit_after = is_value_with_unit_after(after);
        if (value_unit_after.is && !value_unit_after.ops_between)
            || (number_after.is && !number_after.ops_between)
        {
            return "sign";
        }
        if (value_unit_after.is && value_unit_after.ops_between)
            || (number_after.is && number_after.ops_between)
        {
            return "op";
        }
        if is_string_after(after) || {
            let interpolation_after = is_interpolation_after(after);
            interpolation_after.is && !interpolation_after.ops_between
        } {
            return "char";
        }
        if is_hex_color_after(after) && is_hex_color_before(before.trim()) {
            return "op";
        }
        if after.starts_with('$') {
            if is_preceding_operator(string, index) {
                return "sign";
            }
            return "op";
        }
        return "sign";
    }
    if !at_end && !ws_before && ws_after {
        if is_parens_before(before) {
            return "op";
        }
        if is_inside_interpolation(string, index) {
            return "op";
        }
        if is_number_before(before) || is_hex_color_before(before) {
            return "op";
        }
        return "char";
    }
    if !at_end && !ws_before && !ws_after {
        let value_unit_after = is_value_with_unit_after(after);
        let number_after = is_number_after(after);
        let after_numeric = (value_unit_after.is && !value_unit_after.ops_between)
            || (number_after.is && !number_after.ops_between);
        let dollar_after = after.starts_with('$');
        if after_numeric || dollar_after {
            let number_before = is_number_before(before);
            if after_numeric && (is_value_with_unit_before(before) || number_before) {
                return "op";
            }
            if number_before && dollar_after {
                return "op";
            }
            if after_numeric && is_function_before(before) {
                return "op";
            }
        }
    }
    "char"
}

// Slashes are division or argument separators depending on context; `url()`
// contents and interpolation boundaries stay literal.
fn check_slash(string: &str, index: usize, is_after_colon: bool) -> &'static str {
    let before = string[..index].trim();
    let after = string[index + 1..].trim();
    let value_unit_after = is_value_with_unit_after(after);
    let value_unit_before = is_value_with_unit_before(before);
    let number_after = is_number_after(after);
    let number_before = is_number_before(before);
    let parens_after = is_parens_after(after);
    let parens_before = is_parens_before(before);

    if is_interpolation_before(before).is || is_interpolation_after(after).is {
        return "char";
    }
    if before.ends_with('.') {
        return "char";
    }
    let inside_fn = is_inside_function_call(string, index);
    if inside_fn.is && inside_fn.fn_name == Some("url") {
        if is_inside_interpolation(string, index) {
            return "op";
        }
        return "char";
    }
    if is_string_before(before).is || is_string_after(after) {
        return "char";
    }
    if is_variable_before(before) || is_variable_after(after).is {
        return "op";
    }
    if is_function_before(before) || is_function_after(after).is {
        return "op";
    }
    if parens_before || parens_after.is {
        return "op";
    }
    if is_after_colon
        && (value_unit_after.is || number_after.is)
        && (value_unit_before || number_before)
    {
        return "op";
    }
    let pats = slash_patterns();
    if pats[0].is_match(before)
        || pats[1].is_match(before)
        || pats[2].is_match(after)
        || pats[3].is_match(after)
        || pats[4].is_match(after)
        || pats[5].is_match(after)
        || pats[6].is_match(after)
        || pats[7].is_match(after)
    {
        return "op";
    }
    if is_inside_parens(string, index) || (inside_fn.is && inside_fn.fn_name != Some("url")) {
        return "op";
    }
    "char"
}

// Context patterns checked before the paren/function heuristics for `/`.
fn slash_patterns() -> &'static [Regex; 8] {
    static PATTERNS: LazyLock<[Regex; 8]> = LazyLock::new(|| {
        [
            Regex::new(r"[^{,(}\s]\s*[+*%][^(){},]+$").expect("regex"),
            Regex::new(r"[^{,(}\s]\s+-\s[^(){},]+$").expect("regex"),
            Regex::new(r"^[^(){},]+[*%]").expect("regex"),
            Regex::new(r"^[^(){},\s]+\+").expect("regex"),
            Regex::new(r"^[^(){},\s]+\s+\+\D").expect("regex"),
            Regex::new(r"^[^(){},\s]+\s+-(?:\$|\s)").expect("regex"),
            Regex::new(r"^[^(){},\s]+-\.?\d").expect("regex"),
            Regex::new(r"(?i)^(?:\d*\.)?\d+-\s*[^#a-z_\s]").expect("regex"),
        ]
    });
    &PATTERNS
}

// `%` only acts as an operator in a few spacing/operand contexts (Sass
// placeholder selectors use `%name`).
fn check_percent(string: &str, index: usize) -> &'static str {
    let before = &string[..index];
    let after = &string[index + 1..];
    let at_start = is_at_start(string, index);
    let at_end = is_at_end(string, index);
    let ws_before = before.chars().last().is_some_and(char::is_whitespace);
    let ws_after = after.chars().next().is_some_and(char::is_whitespace);
    let parens_before = is_parens_before(before);

    if is_interpolation_before(before.trim()).is || is_interpolation_after(after.trim()).is {
        return "char";
    }
    if at_start || at_end {
        return "char";
    }
    if ws_before && !ws_after {
        return "op";
    }
    if is_variable_before(before) || parens_before {
        return "op";
    }
    if !ws_before && ws_after {
        return "char";
    }
    "char"
}

fn is_at_start(string: &str, index: usize) -> bool {
    let before = string[..index].trim();
    before.is_empty() || matches!(before.as_bytes().last(), Some(b'(' | b'{' | b','))
}

fn is_at_end(string: &str, index: usize) -> bool {
    let after = string[index + 1..].trim();
    after.is_empty() || matches!(after.as_bytes().first(), Some(b',' | b')' | b'}'))
}

fn is_inside_parens(string: &str, index: usize) -> bool {
    static BEFORE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?:^|[,{\s])\([^(){},]+$").expect("regex"));
    static AFTER: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^[^(){},\s]+\s*\)").expect("regex"));
    let before = string[..index].trim();
    let after = string[index + 1..].trim();
    BEFORE.is_match(before) && AFTER.is_match(after)
}

fn is_inside_interpolation(string: &str, index: usize) -> bool {
    let trimmed = string[..index].trim();
    let Some(hash) = trimmed.rfind("#{") else {
        return false;
    };
    !trimmed[hash + 2..].contains('}')
}

struct FunctionCallInfo<'a> {
    is: bool,
    fn_name: Option<&'a str>,
}

/// Whether `index` sits inside a `name(...)` call and, when parseable, its name.
fn is_inside_function_call<'a>(string: &'a str, index: usize) -> FunctionCallInfo<'a> {
    let before = string[..index].trim();
    let after = string[index + 1..].trim();
    let after_bytes = after.as_bytes();
    let limit = memchr::memchr(b'(', after_bytes).unwrap_or(after_bytes.len());
    if limit <= 1 || memchr::memchr(b')', after_bytes.get(1..limit).unwrap_or(&[])).is_none() {
        return FunctionCallInfo {
            is: false,
            fn_name: None,
        };
    }
    let fn_name = if before.is_ascii() {
        function_name_in_ascii_before(before)
    } else {
        static BEFORE: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"(?i)(?:[a-z_-][A-Za-z0-9_-]*\()?(:?[a-z_-][A-Za-z0-9_-]*)\(")
                .expect("regex")
        });
        BEFORE
            .captures(before)
            .and_then(|caps| caps.get(1).map(|m| m.as_str()))
    };
    FunctionCallInfo {
        is: fn_name.is_some(),
        fn_name,
    }
}

/// Matches the `BEFORE` regex of [`is_inside_function_call`] on ASCII input and returns
/// the captured optional-colon name without the regex engine.
fn function_name_in_ascii_before(before: &str) -> Option<&str> {
    let bytes = before.as_bytes();
    let is_start = |byte: u8| byte.is_ascii_alphabetic() || matches!(byte, b'_' | b'-');
    let ident_end = |start: usize| {
        let mut end = start + 1;
        while bytes
            .get(end)
            .is_some_and(|byte| byte.is_ascii_alphanumeric() || matches!(*byte, b'_' | b'-'))
        {
            end += 1;
        }
        end
    };
    let mut pos = 0;
    while pos < bytes.len() {
        let byte = bytes[pos];
        if byte == b':' {
            let start = pos + 1;
            if bytes.get(start).is_some_and(|byte| is_start(*byte)) {
                let end = ident_end(start);
                if bytes.get(end) == Some(&b'(') {
                    return Some(&before[pos..end]);
                }
            }
            pos += 1;
        } else if is_start(byte) {
            let end = ident_end(pos);
            if bytes.get(end) == Some(&b'(') {
                let after_open = end + 1;
                let (colon_start, name_start) = if bytes.get(after_open) == Some(&b':') {
                    (after_open, after_open + 1)
                } else {
                    (after_open, after_open)
                };
                if bytes.get(name_start).is_some_and(|byte| is_start(*byte)) {
                    let name_end = ident_end(name_start);
                    if bytes.get(name_end) == Some(&b'(') {
                        return Some(&before[colon_start..name_end]);
                    }
                }
                return Some(&before[pos..end]);
            }
            pos = end;
        } else {
            pos += 1;
        }
    }
    None
}

// Angle brackets in `type(...)` are type arguments, not comparison operators.
fn is_inside_type_function_call(string: &str, index: usize) -> bool {
    let before = &string[..index];
    let Some(open) = before.rfind('(') else {
        return false;
    };
    if open < 4 || !before[open - 4..open].eq_ignore_ascii_case("type") {
        return false;
    }
    if before.as_bytes()[open + 1..].contains(&b')') {
        return false;
    }
    let bytes = before.as_bytes();
    open == 4
        || !matches!(
            bytes[open - 5],
            b if b.is_ascii_alphanumeric() || b == b'_' || b == b'-'
        )
}

fn is_string_before(before: &str) -> OpInfo {
    static OPS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?:\s*[+/*%]|\s+-)+$").expect("regex"));
    static IDENT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)(?:^|[/(){},: ])(?:[a-z_][A-Za-z0-9_-]*|-+[a-z_][A-Za-z0-9_-]*)$")
            .expect("regex")
    });
    let clipped = OPS.replace(before, "");
    let ops_between = clipped.len() != before.len();
    let is = clipped.ends_with('"') || clipped.ends_with('\'') || IDENT.is_match(&clipped);
    OpInfo { is, ops_between }
}

fn is_string_after(after: &str) -> bool {
    let trimmed = after.trim();
    if trimmed.starts_with('"') || trimmed.starts_with('\'') {
        return true;
    }
    let bytes = trimmed.as_bytes();
    let mut i = 0;
    while bytes.get(i) == Some(&b'-') {
        i += 1;
    }
    if i == 0 {
        if !bytes
            .first()
            .is_some_and(|b| b.is_ascii_alphabetic() || *b == b'_')
        {
            return false;
        }
        i = 1;
    } else {
        if !bytes
            .get(i)
            .is_some_and(|b| b.is_ascii_alphabetic() || *b == b'_')
        {
            return false;
        }
        i += 1;
    }
    while bytes
        .get(i)
        .is_some_and(|b| b.is_ascii_alphanumeric() || matches!(*b, b'_' | b'-'))
    {
        i += 1;
    }
    matches!(bytes.get(i), None | Some(b')' | b'}' | b',' | b' '))
}

// Skip whitespace and leading math operators, reporting whether any operator
// was crossed before the remaining text.
fn scan_leading_operators(after: &str) -> (&str, bool) {
    let mut rest = after.trim_start();
    let mut ops_between = false;
    while let Some(ch) = rest.chars().next() {
        if !matches!(ch, '+' | '/' | '*' | '%' | '-') {
            break;
        }
        ops_between = true;
        rest = rest[ch.len_utf8()..].trim_start();
    }
    (rest, ops_between)
}

fn is_interpolation_after(after: &str) -> OpInfo {
    let (rest, ops_between) = scan_leading_operators(after);
    OpInfo {
        is: rest.as_bytes().starts_with(b"#{"),
        ops_between,
    }
}

fn is_parens_after(after: &str) -> OpInfo {
    let (rest, ops_between) = scan_leading_operators(after);
    OpInfo {
        is: rest.as_bytes().first() == Some(&b'('),
        ops_between,
    }
}

fn is_parens_before(before: &str) -> bool {
    before.trim_end().as_bytes().last() == Some(&b')')
}

fn is_interpolation_before(before: &str) -> OpInfo {
    static OPS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?:\s*[+/*%-])+$").expect("regex"));
    let clipped = OPS.replace(before, "");
    let ops_between = clipped.len() != before.len();
    OpInfo {
        is: clipped.ends_with('}'),
        ops_between,
    }
}

fn is_value_with_unit_before(before: &str) -> bool {
    let trimmed = before.trim();
    let bytes = trimmed.as_bytes();
    let mut start = bytes.len();
    while start > 0
        && matches!(
            bytes[start - 1],
            b if b.is_ascii_alphanumeric() || b == b'_' || b == b'-'
        )
    {
        start -= 1;
    }
    if bytes.len() - start < 2 || !bytes[start].is_ascii_digit() {
        return false;
    }
    start == 0 || matches!(bytes[start - 1], b'/' | b'(' | b',' | b' ' | b'.')
}

// Parses a leading int/decimal literal (including `.5`) after optional operators;
// returns its byte length and whether operators preceded it.
fn number_prefix(after: &str) -> Option<(usize, bool)> {
    let (rest, ops_between) = scan_leading_operators(after);
    let bytes = rest.as_bytes();
    let mut i = 0;
    let mut digits = 0;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
        digits += 1;
    }
    if digits == 0 && i < bytes.len() && bytes[i] == b'.' {
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
            digits += 1;
        }
        if digits == 0 {
            return None;
        }
    } else if digits > 0 && i < bytes.len() && bytes[i] == b'.' {
        let mut j = i + 1;
        while j < bytes.len() && bytes[j].is_ascii_digit() {
            j += 1;
        }
        if j > i + 1 {
            i = j;
        }
    }
    if digits == 0 {
        return None;
    }
    Some((i, ops_between))
}

fn is_value_with_unit_after(after: &str) -> OpInfo {
    let (rest, ops_between) = scan_leading_operators(after);
    let Some((num_end, _)) = number_prefix(rest) else {
        return OpInfo::default();
    };
    let tail = &rest[num_end..];
    let unit_len = tail
        .bytes()
        .take_while(|b| b.is_ascii_alphabetic() || *b == b'_' || *b == b'-')
        .count();
    if unit_len == 0 {
        return OpInfo::default();
    }
    let tail_bytes = tail.as_bytes();
    let boundary = &tail_bytes[unit_len..];
    let ok = matches!(boundary.first(), None | Some(b',' | b'}' | b')' | b' '));
    OpInfo {
        is: ok,
        ops_between,
    }
}

fn is_number_after(after: &str) -> OpInfo {
    let (rest, ops_between) = scan_leading_operators(after);
    let Some((num_end, _)) = number_prefix(rest) else {
        return OpInfo::default();
    };
    let boundary = &rest.as_bytes()[num_end..];
    let ok = matches!(boundary.first(), None | Some(b',' | b'}' | b')' | b' '));
    OpInfo {
        is: ok,
        ops_between,
    }
}

fn is_number_before(before: &str) -> bool {
    let trimmed = before.trim();
    let bytes = trimmed.as_bytes();
    if bytes.is_empty() {
        return false;
    }
    let mut end = bytes.len();
    while end > 0 && bytes[end - 1].is_ascii_digit() {
        end -= 1;
    }
    if end == bytes.len() {
        return false;
    }
    let mut start = end;
    if start > 0 && bytes[start - 1] == b'.' {
        let dot = start - 1;
        let mut int_start = dot;
        while int_start > 0 && bytes[int_start - 1].is_ascii_digit() {
            int_start -= 1;
        }
        start = if int_start == dot { dot } else { int_start };
    }
    if start == 0 {
        return true;
    }
    let previous = bytes[start - 1];
    matches!(previous, b'/' | b'(' | b')' | b'{' | b'}' | b',')
        || previous.is_ascii_whitespace()
        || (!previous.is_ascii()
            && trimmed[..start]
                .chars()
                .next_back()
                .is_some_and(char::is_whitespace))
}

fn is_variable_before(before: &str) -> bool {
    let trimmed = before.trim();
    let bytes = trimmed.as_bytes();
    let mut start = bytes.len();
    while start > 0
        && matches!(
            bytes[start - 1],
            b if b.is_ascii_alphanumeric() || b == b'_' || b == b'-'
        )
    {
        start -= 1;
    }
    start < bytes.len() && start > 0 && bytes[start - 1] == b'$'
}

fn is_variable_after(after: &str) -> OpInfo {
    let (rest, ops_between) = scan_leading_operators(after);
    OpInfo {
        is: rest.as_bytes().first() == Some(&b'$'),
        ops_between,
    }
}

fn is_function_before(before: &str) -> bool {
    static RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"[A-Za-z0-9_-]\(.*?\)\s*$").expect("regex"));
    RE.is_match(before.trim())
}

fn is_function_after(after: &str) -> OpInfo {
    static RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^\s*(-\s+|[+/*%]\s*)*[a-z_-][A-Za-z0-9_-]*\(").expect("regex")
    });
    static OPS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^\s*(-\s+|[+/*%]\s*)").expect("regex"));
    if let Some(m) = RE.find(after) {
        let prefix_len = OPS
            .find(after)
            .map_or(0, |prefix| prefix.end().min(m.end()));
        let ops = after[..prefix_len].trim();
        return OpInfo {
            is: true,
            ops_between: !ops.is_empty(),
        };
    }
    OpInfo::default()
}

fn is_comparison_operator_before(before: &str) -> bool {
    let trimmed = before.trim_end();
    if trimmed.len() == before.len() {
        return false;
    }
    let bytes = trimmed.as_bytes();
    bytes.ends_with(b">=")
        || bytes.ends_with(b"<=")
        || bytes.ends_with(b"!=")
        || bytes.ends_with(b"==")
        || matches!(bytes.last(), Some(b'<' | b'>'))
}

// Only 3- and 6-digit hex forms are recognized by this heuristic.
fn is_hex_color_token(bytes: &[u8]) -> bool {
    let Some(hex) = bytes.strip_prefix(b"#") else {
        return false;
    };
    (hex.len() == 3 || hex.len() == 6) && hex.iter().all(u8::is_ascii_hexdigit)
}

fn is_hex_color_after(after: &str) -> bool {
    let mut end = 0usize;
    for (offset, ch) in after.char_indices() {
        if matches!(ch, ')' | '}' | ',' | '+' | '/' | '*' | '%' | '-') || ch.is_whitespace() {
            break;
        }
        end = offset + ch.len_utf8();
    }
    is_hex_color_token(&after.as_bytes()[..end])
}

fn is_hex_color_before(before: &str) -> bool {
    let bytes = before.as_bytes();
    let hex_len = if bytes.len() >= 7 && bytes[bytes.len() - 6..].iter().all(u8::is_ascii_hexdigit)
    {
        6
    } else if bytes.len() >= 4 && bytes[bytes.len() - 3..].iter().all(u8::is_ascii_hexdigit) {
        3
    } else {
        return false;
    };
    let hash_index = bytes.len() - hex_len - 1;
    if bytes[hash_index] != b'#' {
        return false;
    }
    if hash_index == 0 {
        return true;
    }
    matches!(
        bytes[hash_index - 1],
        b'/' | b'(' | b')' | b'{' | b'}' | b',' | b'+' | b'*' | b'%' | b'-' | b's' | b'S'
    )
}

fn is_no_operand_before(string: &str, index: usize) -> bool {
    let before = string[..index].trim();
    before.is_empty()
        || before.contains("(&")
        || before.contains("{&")
        || before.contains(",&")
        || before.contains("]&")
}

// Whether the last non-whitespace token before `index` classifies as a binary
// operator, used to treat a following `+`/`-` as a sign.
fn is_preceding_operator(string: &str, index: usize) -> bool {
    let mut prev = None;
    for (i, ch) in string[..index].char_indices().rev() {
        if !ch.is_whitespace() {
            prev = Some(i);
            break;
        }
    }
    prev.is_some_and(|i| math_operator_char_type(string, i, false) == "op")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ops(input: &str) -> Vec<&str> {
        find_operators(input, false)
            .into_iter()
            .map(|op| &input[op.start..op.end])
            .collect()
    }

    fn ops_after_colon(input: &str) -> Vec<&str> {
        find_operators(input, true)
            .into_iter()
            .map(|op| &input[op.start..op.end])
            .collect()
    }

    #[test]
    fn find_operators_classifies_arithmetic_and_comparisons() {
        assert_eq!(ops("1 + 2"), ["+"]);
        assert_eq!(ops("1+2"), ["+"]);
        assert_eq!(ops("1 +2"), Vec::<&str>::new());
        assert_eq!(ops_after_colon("1 +2"), ["+"]);
        assert_eq!(ops("1 - 2"), ["-"]);
        assert_eq!(ops("1-2"), ["-"]);
        assert_eq!(ops("1 -2"), Vec::<&str>::new());
        assert_eq!(ops_after_colon("1 -2"), Vec::<&str>::new());
        assert_eq!(ops("1- 2"), ["-"]);
        assert_eq!(ops("1px- 2"), Vec::<&str>::new());
        assert_eq!(ops("2*3"), ["*"]);
        assert_eq!(ops("2 * 3"), ["*"]);
        assert_eq!(ops("2 *3"), ["*"]);
        assert_eq!(ops("2* 3"), ["*"]);

        assert_eq!(ops("$var != 1"), ["!="]);
        assert_eq!(ops("$var !=1"), ["!="]);
        assert_eq!(ops("$var ==1"), ["=="]);
        assert_eq!(ops("$var >= 1"), [">="]);
        assert_eq!(ops("$var <= 1"), ["<="]);
        assert_eq!(ops("$var < 1"), ["<"]);
        assert_eq!(ops("$var > 1"), [">"]);
        assert_eq!(ops("$var <1"), ["<"]);
        assert_eq!(ops("$var = 1"), Vec::<&str>::new());

        assert_eq!(ops("-1"), Vec::<&str>::new());
        assert_eq!(ops("1 + -2"), ["+"]);
        assert_eq!(ops("($var + 1)"), ["+"]);
        assert_eq!(ops("#{1 + 2}"), ["+"]);
        assert_eq!(ops("\"1 + 2\""), Vec::<&str>::new());
        assert_eq!(ops("'1 * 2'"), Vec::<&str>::new());
        assert_eq!(ops("\"escaped \\\" 1+2\""), Vec::<&str>::new());
        assert_eq!(ops("\"#{1 + 2}\""), ["+"]);
        assert_eq!(ops("calc(1px + 2px)"), ["+"]);
        assert_eq!(ops("calc(1px+2px)"), ["+"]);
        assert_eq!(ops("url(\"x+1\")"), Vec::<&str>::new());
        assert_eq!(ops("url(a+b.png)"), ["+"]);
        assert_eq!(ops("1 + \"text\""), ["+"]);
        assert_eq!(ops("1 + \"text + more\""), ["+"]);
        assert_eq!(ops("a (1 + 2)"), ["+"]);
        assert_eq!(ops("10px -(1 + 1)"), ["-", "+"]);
        assert_eq!(ops("(10px)- 1"), ["-"]);
        assert_eq!(ops("type($var)< 1"), ["<"]);
        assert_eq!(ops("type($var) >1"), [">"]);
        assert_eq!(ops("attr(data-color type(<color>))"), Vec::<&str>::new());
        assert_eq!(
            ops("attr(data-size type(<length> | <percentage>))"),
            Vec::<&str>::new()
        );
        assert_eq!(
            ops("attr(data-color type(<color>), red)"),
            Vec::<&str>::new()
        );
        assert_eq!(ops("TYPE(<COLOR>) > 1"), [">"]);
    }

    #[test]
    fn find_operators_handles_slashes_percent_and_adjacent_tokens() {
        assert_eq!(ops("10px / 2px"), Vec::<&str>::new());
        assert_eq!(ops_after_colon("10px / 2px"), ["/"]);
        assert_eq!(ops("10px/2px"), Vec::<&str>::new());
        assert_eq!(ops("10px/ 2px"), Vec::<&str>::new());
        assert_eq!(ops("10px /2px"), Vec::<&str>::new());
        assert_eq!(ops("(10px)/ 1"), ["/"]);
        assert_eq!(ops("$var/ 1"), ["/"]);
        assert_eq!(ops("2px /-fn()"), ["/"]);
        assert_eq!(ops("2px / fn()"), ["/"]);
        assert_eq!(ops("url(a/b)"), Vec::<&str>::new());
        assert_eq!(ops("url(#{1 / 2})"), ["/"]);
        assert_eq!(ops("1 / 2"), Vec::<&str>::new());
        assert_eq!(ops_after_colon("1 / 2"), ["/"]);
        assert_eq!(ops("1/2"), Vec::<&str>::new());
        assert_eq!(ops_after_colon("1/2"), ["/"]);

        assert_eq!(ops("10 % 2"), Vec::<&str>::new());
        assert_eq!(ops("10 %2"), ["%"]);
        assert_eq!(ops("$var% 2"), ["%"]);
        assert_eq!(ops("fn()% 2"), ["%"]);
        assert_eq!(ops("(10 + 1)% 2"), ["+", "%"]);
        assert_eq!(ops("10% 2"), Vec::<&str>::new());
        assert_eq!(ops("#{1 %1}"), ["%"]);
        assert_eq!(ops("10 %"), Vec::<&str>::new());
        assert_eq!(ops("%2"), Vec::<&str>::new());
    }

    #[test]
    fn find_operators_handles_multiplication_inside_calls_and_hex() {
        assert_eq!(ops("foo(1 * 2)"), ["*"]);
        assert_eq!(ops("foo(* 2)"), ["*"]);
        assert_eq!(ops("#fff - #000"), ["-"]);
        assert_eq!(ops("1- #fff"), ["-"]);
        assert_eq!(ops("#0f0- 1"), ["-"]);
        assert_eq!(ops("#0f0- #0ff"), ["-"]);
        assert_eq!(ops("1 -#ffc"), Vec::<&str>::new());
        assert_eq!(ops("1 -#ffff"), Vec::<&str>::new());
        assert_eq!(ops("#ff4 -#ffc"), ["-"]);
        assert_eq!(ops("1 + #ffc"), ["+"]);
        assert_eq!(ops("1 + $var"), ["+"]);
        assert_eq!(ops("1 +$var"), ["+"]);
        assert_eq!(ops_after_colon("1 +$var"), ["+"]);
        assert_eq!(ops("1 + fn()"), ["+"]);
        assert_eq!(ops("1 +fn()"), ["+"]);
        assert_eq!(ops("1 -$var"), ["-"]);
        assert_eq!(ops_after_colon("1 -$var"), ["-"]);
        assert_eq!(ops("1 - $var"), ["-"]);
    }

    #[test]
    fn character_classifiers_match_their_contexts() {
        assert_eq!(math_operator_char_type("+", 0, false), "sign");
        assert_eq!(math_operator_char_type("x+", 1, false), "op");
        assert_eq!(math_operator_char_type("", 0, false), "char");
        assert_eq!(math_operator_char_type_for("\\+", 1, '+', false), "char");
        assert_eq!(math_operator_char_type_for("x", 0, 'x', false), "char");

        assert!(is_string_after("\"x\""));
        assert!(is_string_after("'x'"));
        assert!(is_string_after("abc"));
        assert!(is_string_after("-foo"));
        assert!(is_string_after("foo)"));
        assert!(is_string_after("foo, bar"));
        assert!(is_string_after("foo "));
        assert!(!is_string_after(""));
        assert!(!is_string_after("1"));
        assert!(!is_string_after("foo+bar"));
        assert!(!is_string_after("-"));
        assert!(is_string_after("--foo"));
        assert!(is_string_after("-_foo"));

        assert_eq!(number_prefix("123"), Some((3, false)));
        assert_eq!(number_prefix(".5"), Some((2, false)));
        assert_eq!(number_prefix("1.5"), Some((3, false)));
        assert_eq!(number_prefix("1."), Some((1, false)));
        assert_eq!(number_prefix(".x"), None);
        assert_eq!(number_prefix("."), None);
        assert_eq!(number_prefix("+5"), Some((1, true)));
        assert_eq!(number_prefix("--5"), Some((1, true)));
        assert_eq!(number_prefix("x"), None);

        assert!(is_number_after("2").is && !is_number_after("2").ops_between);
        assert!(!is_number_after("2px").is);
        assert!(is_number_after("2 ").is);
        assert!(is_number_after("2)").is);
        assert!(is_number_after("2}").is);
        assert!(is_number_after("2,").is);
        assert!(is_number_after("+2").is && is_number_after("+2").ops_between);
        assert!(!is_number_after("").is);

        assert!(is_value_with_unit_after("2px").is);
        assert!(is_value_with_unit_after("2px)").is);
        assert!(!is_value_with_unit_after("2 px").is);
        assert!(is_value_with_unit_after("2px foo").is);
        assert!(!is_value_with_unit_after("2").is);
        assert!(!is_value_with_unit_after("2px!").is);

        assert!(is_number_before("1"));
        assert!(is_number_before(" 1"));
        assert!(is_number_before("1.5"));
        assert!(is_number_before(".5"));
        assert!(is_number_before("(1"));
        assert!(is_number_before("/1"));
        assert!(is_number_before("a 1"));
        assert!(!is_number_before("a1"));
        assert!(!is_number_before("1."));
        assert!(!is_number_before(""));
        assert!(!is_number_before("a-1"));

        assert!(is_value_with_unit_before("1px"));
        assert!(is_value_with_unit_before("1.5px"));
        assert!(is_value_with_unit_before("a 1px"));
        assert!(!is_value_with_unit_before("foo"));
        assert!(!is_value_with_unit_before("1"));
        assert!(!is_value_with_unit_before("a1px"));

        assert!(is_variable_after("$var").is);
        assert!(is_variable_after("+$var").is && is_variable_after("+$var").ops_between);
        assert!(!is_variable_after("foo").is);
        assert!(is_variable_before("$var"));
        assert!(is_variable_before("a + $var"));
        assert!(!is_variable_before("var"));

        assert!(is_function_after("fn()").is);
        assert!(is_function_after("fn(").is);
        assert!(is_function_after("+ fn(").is && is_function_after("+ fn(").ops_between);
        assert!(is_function_after("+fn(").is);
        assert!(!is_function_after("1").is);
        assert!(is_function_before("fn()"));
        assert!(is_function_before("fn() "));
        assert!(is_function_before("a.b()"));
        assert!(!is_function_before("fn("));

        assert!(is_hex_color_after("#fff"));
        assert!(is_hex_color_after("#ffffff"));
        assert!(is_hex_color_after("#fff)"));
        assert!(is_hex_color_after("#fff+"));
        assert!(!is_hex_color_after("#ff"));
        assert!(!is_hex_color_after("#ffff"));
        assert!(!is_hex_color_after("#ggg"));
        assert!(is_hex_color_before("#fff"));
        assert!(!is_hex_color_before("a #fff"));
        assert!(is_hex_color_before("a/#fff"));
        assert!(!is_hex_color_before("a#fff"));
        assert!(!is_hex_color_before("#ffff"));
        assert!(!is_hex_color_before("a #ffffff"));
        assert!(is_hex_color_before("a+#ffffff"));

        assert!(is_preceding_operator("1 + 2", 4));
        assert!(!is_preceding_operator("a ", 2));
        assert!(!is_preceding_operator("", 0));

        assert!(is_at_start(" + 1", 1));
        assert!(is_at_start("(+1)", 1));
        assert!(!is_at_start("1+1", 1));
        assert!(is_at_end("1 + ", 2));
        assert!(is_at_end("1+)", 2));
        assert!(!is_at_end("1 + 2", 2));

        assert!(is_inside_parens("( 1 + 2 )", 5));
        assert!(!is_inside_parens("1 + 2", 2));
        assert!(is_inside_interpolation("#{1 + 2}", 5));
        assert!(!is_inside_interpolation("#{1} + 2", 5));
        assert!(!is_inside_interpolation("1 + 2", 2));

        assert!(is_interpolation_after("#{x}").is);
        assert!(is_interpolation_after("+ #{").is && is_interpolation_after("+ #{").ops_between);
        assert!(!is_interpolation_after("foo").is);
        assert!(is_parens_after("(1)").is);
        assert!(is_parens_after("+ (1)").is && is_parens_after("+ (1)").ops_between);
        assert!(!is_parens_after("x").is);
        assert!(is_parens_before("(x)"));
        assert!(is_parens_before("(x) "));
        assert!(!is_parens_before("x"));
        assert!(is_interpolation_before("x}").is);
        assert!(is_interpolation_before("x} +").is && is_interpolation_before("x} +").ops_between);
        assert!(!is_interpolation_before("x").is);

        assert!(is_comparison_operator_before("a >= "));
        assert!(is_comparison_operator_before("a <= "));
        assert!(is_comparison_operator_before("a != "));
        assert!(is_comparison_operator_before("a == "));
        assert!(is_comparison_operator_before("a < "));
        assert!(is_comparison_operator_before("a > "));
        assert!(!is_comparison_operator_before("a + "));
        assert!(!is_comparison_operator_before("a"));

        assert!(is_no_operand_before("(& + 1", 3));
        assert!(is_no_operand_before("a{& + 1", 4));
        assert!(is_no_operand_before("a,& + 1", 4));
        assert!(is_no_operand_before("a]& + 1", 4));
        assert!(is_no_operand_before(" + 1", 1));
        assert!(!is_no_operand_before("a + 1", 2));
    }

    #[test]
    fn function_call_detection_and_names() {
        let inner = is_inside_function_call("calc(1 + 2)", 7);
        assert!(inner.is);
        assert_eq!(inner.fn_name, Some("calc"));
        let inner = is_inside_function_call("foo.bar(1 + 2)", 11);
        assert!(inner.is);
        assert_eq!(inner.fn_name, Some("bar"));
        let inner = is_inside_function_call("1é foo(1 + 2)", 10);
        assert!(inner.is);
        assert_eq!(inner.fn_name, Some("foo"));
        assert!(!is_inside_function_call("1 + 2", 2).is);
        assert!(!is_inside_function_call("calc(1 + 2", 7).is);
        assert!(is_inside_type_function_call("attr(type(<color>))", 10));
        assert!(is_inside_type_function_call("type(<color>)", 5));
        assert!(!is_inside_type_function_call("xtype(<color>)", 6));
        assert!(!is_inside_type_function_call("type(x) < 1", 9));

        assert_eq!(function_name_in_ascii_before("foo(1"), Some("foo"));
        assert_eq!(function_name_in_ascii_before("foo:bar(1"), Some(":bar"));
        assert_eq!(function_name_in_ascii_before("x calc(1"), Some("calc"));
        assert_eq!(function_name_in_ascii_before("foo(bar(1"), Some("bar"));
        assert_eq!(function_name_in_ascii_before("x"), None);
        assert_eq!(function_name_in_ascii_before("foo(-1"), Some("foo"));
        assert!(has_star_call("foo(*)", "foo"));
        assert!(!has_star_call("foo(*)", "bar"));
        assert!(!has_star_call("foo(*)", ""));
        assert!(!has_star_call("foo( * )", "foo"));
        assert!(!has_star_call("foo(*", "foo"));
        assert!(!has_star_call("foo()", "foo"));
        assert!(has_star_call("xfoo(*) foo(*)", "foo"));
    }

    #[test]
    fn leading_operator_scanner_and_number_prefixes() {
        assert_eq!(scan_leading_operators(" +*- 5"), ("5", true));
        assert_eq!(scan_leading_operators("5"), ("5", false));
        assert_eq!(scan_leading_operators("  "), ("", false));
        assert_eq!(number_prefix("-  .5px"), Some((2, true)));
        assert_eq!(number_prefix("+12.25"), Some((5, true)));
        assert_eq!(number_prefix("1.a"), Some((1, false)));
    }
}
