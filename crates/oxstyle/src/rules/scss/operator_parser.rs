//! Finds Sass operators (`+ - * / % < > <= >= == !=`) in a declaration value, at-rule
//! params or interpolation so the three operator rules share one classifier.

use std::sync::LazyLock;

use regex::Regex;

#[derive(Debug, Clone, Copy)]
pub(super) struct SassOperator {
    pub start: usize,
    pub end: usize,
}

#[derive(Clone, Copy)]
struct Mode {
    kind: &'static str,
    calculation: bool,
    character: Option<char>,
}

#[derive(Clone, Copy, Default)]
struct OpInfo {
    is: bool,
    ops_between: bool,
}

pub(super) fn find_operators(string: &str, is_after_colon: bool) -> Vec<SassOperator> {
    let bytes = string.as_bytes();
    let mut modes: Vec<Mode> = Vec::new();
    let mut result = Vec::new();
    for (i, character) in string.char_indices() {
        let last_mode = modes.last().copied().unwrap_or(Mode {
            kind: "normal",
            calculation: true,
            character: None,
        });
        let after_char = i + character.len_utf8();
        let next_byte = bytes.get(after_char).copied();
        let next_is_brace = next_byte == Some(b'{');
        let has_brace_after = bytes.len() > after_char + 1;

        if character == '"' || character == '\'' {
            if last_mode.calculation {
                modes.push(Mode {
                    kind: "string",
                    calculation: false,
                    character: Some(character),
                });
            } else if last_mode.kind == "string"
                && last_mode.character == Some(character)
                && i.checked_sub(1).and_then(|prev| bytes.get(prev)) != Some(&b'\\')
            {
                modes.pop();
            }
        }

        if character == '#' && next_is_brace && has_brace_after {
            modes.push(Mode {
                kind: "interpolation",
                calculation: true,
                character: None,
            });
        } else if character == '}' && !modes.is_empty() {
            modes.pop();
        }

        if !modes.last().is_none_or(|mode| mode.calculation) {
            continue;
        }

        let is_math = matches!(character, '+' | '/' | '-' | '*' | '%')
            && math_operator_char_type(string, i, is_after_colon) == "op";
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
    if !matches!(character, '+' | '/' | '-' | '*' | '%') {
        return "char";
    }
    if string[..index].ends_with('\\') {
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

fn check_minus(string: &str, index: usize) -> &'static str {
    let before = &string[..index];
    let after = &string[index + 1..];
    let at_start = is_at_start(string, index);
    let at_end = is_at_end(string, index);
    let ws_before = before.chars().last().is_some_and(char::is_whitespace);
    let ws_after = after.chars().next().is_some_and(char::is_whitespace);
    let value_unit_after = is_value_with_unit_after(after);
    let value_unit_before = is_value_with_unit_before(before);
    let number_after = is_number_after(after);
    let number_before = is_number_before(before);
    let interpolation_after = is_interpolation_after(after);
    let parens_after = is_parens_after(after);
    let parens_before = is_parens_before(before);
    let preceding_op = is_preceding_operator(string, index);
    let inside_fn = is_inside_function_call(string, index);

    if is_comparison_operator_before(before) {
        return "sign";
    }
    if at_start {
        return "sign";
    }
    if !at_end && ws_before && ws_after {
        return "op";
    }
    if !at_end && ws_before && !ws_after {
        if parens_after.is && !parens_after.ops_between {
            return "op";
        }
        if is_inside_interpolation(string, index) {
            if inside_fn.is && inside_fn.fn_name == Some("url") {
                return "op";
            }
            if inside_fn.is {
                return "sign";
            }
            if ws_before && number_after.is && preceding_op {
                return "sign";
            }
            return "op";
        }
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
        if is_string_after(after) || (interpolation_after.is && !interpolation_after.ops_between) {
            return "char";
        }
        if is_hex_color_after(after) && is_hex_color_before(before.trim()) {
            return "op";
        }
        if after.starts_with('$') {
            if preceding_op {
                return "sign";
            }
            if at_start {
                return "sign";
            }
            return "op";
        }
        return "sign";
    }
    if !at_end && !ws_before && ws_after {
        if parens_before {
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
        if ((value_unit_after.is && !value_unit_after.ops_between)
            || (number_after.is && !number_after.ops_between))
            && (value_unit_before || number_before)
        {
            return "op";
        }
        if number_before && after.starts_with('$') {
            return "op";
        }
        if is_function_before(before)
            && ((number_after.is && !number_after.ops_between)
                || (value_unit_after.is && !value_unit_after.ops_between))
        {
            return "op";
        }
    }
    "char"
}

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
    before.is_empty() || before.ends_with(['(', '{', ','])
}

fn is_at_end(string: &str, index: usize) -> bool {
    let after = string[index + 1..].trim();
    after.is_empty() || after.starts_with([',', ')', '}'])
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
    static RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"#\{[^}]*$").expect("regex"));
    RE.is_match(string[..index].trim())
}

struct FunctionCallInfo<'a> {
    is: bool,
    fn_name: Option<&'a str>,
}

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

fn is_inside_type_function_call(string: &str, index: usize) -> bool {
    static RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)(?:^|[^A-Za-z0-9_-])type\([^()]*$").expect("regex"));
    RE.is_match(&string[..index])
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
    static RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^([a-z_][A-Za-z0-9_-]*|-+[a-z_][A-Za-z0-9_-]*)(?:$|[)}, ])")
            .expect("regex")
    });
    let trimmed = after.trim();
    trimmed.starts_with('"') || trimmed.starts_with('\'') || RE.is_match(trimmed)
}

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
        is: rest.starts_with("#{"),
        ops_between,
    }
}

fn is_parens_after(after: &str) -> OpInfo {
    let (rest, ops_between) = scan_leading_operators(after);
    OpInfo {
        is: rest.starts_with('('),
        ops_between,
    }
}

fn is_parens_before(before: &str) -> bool {
    static RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\)\s*$").expect("regex"));
    RE.is_match(before)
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
    static RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(^|[/(, .])\d[A-Za-z0-9_-]+$").expect("regex"));
    RE.is_match(before.trim())
}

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
    let boundary = &tail[unit_len..];
    let ok = boundary.is_empty()
        || boundary.starts_with(',')
        || boundary.starts_with('}')
        || boundary.starts_with(')')
        || boundary.starts_with(' ');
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
    let boundary = &rest[num_end..];
    let ok = boundary.is_empty()
        || boundary.starts_with(',')
        || boundary.starts_with('}')
        || boundary.starts_with(')')
        || boundary.starts_with(' ');
    OpInfo {
        is: ok,
        ops_between,
    }
}

fn is_number_before(before: &str) -> bool {
    static RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)(?:^|[/(){},\s])(\d+(\.\d+)?|\.\d+)$").expect("regex"));
    RE.is_match(before.trim())
}

fn is_variable_before(before: &str) -> bool {
    static RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\$[A-Za-z0-9_-]+$").expect("regex"));
    RE.is_match(before.trim())
}

fn is_variable_after(after: &str) -> OpInfo {
    let (rest, ops_between) = scan_leading_operators(after);
    OpInfo {
        is: rest.starts_with('$'),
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
    static RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"([><=!]=|[<>])\s+$").expect("regex"));
    RE.is_match(before)
}

fn is_hex_color(value: &str) -> bool {
    static RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)^#(?:[0-9a-f]{3}|[0-9a-f]{6})$").expect("regex"));
    RE.is_match(value.trim())
}

fn is_hex_color_after(after: &str) -> bool {
    let token: String = after
        .chars()
        .take_while(|ch| {
            !matches!(ch, ')' | '}' | ',' | '+' | '/' | '*' | '%' | '-') && !ch.is_whitespace()
        })
        .collect();
    is_hex_color(&token)
}

fn is_hex_color_before(before: &str) -> bool {
    static RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)(?:[/(){},+*%\-s]|^)#(?:[0-9a-f]{3}|[0-9a-f]{6})$").expect("regex")
    });
    RE.is_match(before)
}

fn is_no_operand_before(string: &str, index: usize) -> bool {
    let before = string[..index].trim();
    before.is_empty()
        || before.contains("(&")
        || before.contains("{&")
        || before.contains(",&")
        || before.contains("]&")
}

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
