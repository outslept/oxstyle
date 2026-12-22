//! Text repairs matching `postcss-safe-parser` for the `--fix=lax` output.
//!
//! Stylelint parses `fix: "lax"` with `postcss-safe-parser`, whose AST
//! stringifies back with repaired blocks and comments. The linter itself runs
//! over the original text, so these repairs are applied to the final text.

use std::borrow::Cow;

use oxc_css_parser::Syntax;

/// Applies the structural repairs `postcss-safe-parser` makes when stringifying
/// a recovered tree. Returns the input unchanged when it is already balanced.
pub(crate) fn repair(input: &str, syntax: Syntax) -> Cow<'_, str> {
    if input.is_empty() {
        return Cow::Borrowed(input);
    }
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len() + 8);
    let mut depth = 0usize;
    let mut stray_closes: Vec<String> = Vec::new();
    let mut i = 0usize;

    while i < bytes.len() {
        if matches!(bytes[i], b'u' | b'U')
            && let Some(end) = skip_url(input, bytes, i)
        {
            out.push_str(&input[i..end]);
            i = end;
            continue;
        }
        if bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'*') {
            if let Some(offset) = bytes[i + 2..].windows(2).position(|pair| pair == b"*/") {
                let end = i + 2 + offset + 2;
                out.push_str(&input[i..end]);
                i = end;
                continue;
            }
            out.push_str(&input[i..]);
            out.push_str("*/");
            for _ in 0..depth {
                out.push('}');
            }
            if depth == 0 {
                for stray in &stray_closes {
                    out.push_str(stray);
                }
            }
            return finish(input, out);
        }
        if syntax != Syntax::Css && bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'/') {
            let mut end = i + 2;
            while end < bytes.len() && !matches!(bytes[end], b'\n' | b'\r') {
                end += 1;
            }
            out.push_str(&input[i..end]);
            i = end;
            continue;
        }
        if matches!(bytes[i], b'"' | b'\'') {
            let start = i;
            let quote = bytes[i];
            i += 1;
            let mut closed = false;
            let mut linebreak = false;
            while i < bytes.len() {
                let byte = bytes[i];
                if byte == b'\\' {
                    i += 1;
                    if i < bytes.len()
                        && let Some(character) = input[i..].chars().next()
                    {
                        i += character.len_utf8();
                    }
                    continue;
                }
                if byte == quote {
                    i += 1;
                    closed = true;
                    break;
                }
                if matches!(byte, b'\n' | b'\r') {
                    linebreak = true;
                    break;
                }
                if let Some(character) = input[i..].chars().next() {
                    i += character.len_utf8();
                } else {
                    break;
                }
            }
            if !closed && !linebreak && i >= bytes.len() {
                out.push_str(&input[start..]);
                let ends_with_close = out.trim_end_matches([' ', '\t', '\r', '\n']).ends_with('}');
                if !ends_with_close {
                    for _ in 0..depth {
                        out.push('}');
                    }
                }
                if depth == 0 {
                    for stray in &stray_closes {
                        out.push_str(stray);
                    }
                }
                return finish(input, out);
            }
            out.push_str(&input[start..i]);
            continue;
        }
        match bytes[i] {
            b'{' => {
                depth += 1;
                out.push('{');
                i += 1;
            }
            b'}' => {
                i += 1;
                if depth > 0 {
                    depth -= 1;
                    out.push('}');
                } else {
                    let keep = out
                        .trim_end_matches(|character: char| character.is_whitespace())
                        .len();
                    let mut moved = out.split_off(keep);
                    moved.push('}');
                    stray_closes.push(moved);
                }
            }
            _ => {
                if let Some(character) = input[i..].chars().next() {
                    out.push(character);
                    i += character.len_utf8();
                } else {
                    break;
                }
            }
        }
    }

    for _ in 0..depth {
        out.push('}');
    }
    if depth == 0 {
        for stray in &stray_closes {
            out.push_str(stray);
        }
    }
    finish(input, out)
}

fn finish(input: &str, out: String) -> Cow<'_, str> {
    if out == input {
        Cow::Borrowed(input)
    } else {
        Cow::Owned(out)
    }
}

/// End of a `url(...)` token starting at `at`, so braces inside URLs are copied
/// verbatim instead of being counted as blocks.
fn skip_url(input: &str, bytes: &[u8], at: usize) -> Option<usize> {
    let rest = bytes.get(at..at + 3)?;
    if !rest.eq_ignore_ascii_case(b"url") {
        return None;
    }
    if at > 0 {
        let previous = bytes[at - 1];
        if previous.is_ascii_alphanumeric() || matches!(previous, b'-' | b'_') || previous >= 0x80 {
            return None;
        }
    }
    if bytes.get(at + 3) != Some(&b'(') {
        return None;
    }
    let mut i = at + 4;
    let mut quote: Option<u8> = None;
    while i < bytes.len() {
        let byte = bytes[i];
        if byte == b'\\' {
            i += 1;
            if let Some(character) = input.get(i..).and_then(|text| text.chars().next()) {
                i += character.len_utf8();
            }
            continue;
        }
        if let Some(open) = quote {
            if byte == open {
                quote = None;
            }
            i += 1;
            continue;
        }
        match byte {
            b'"' | b'\'' => {
                quote = Some(byte);
                i += 1;
            }
            b')' => return Some(i + 1),
            _ => {
                if let Some(character) = input[i..].chars().next() {
                    i += character.len_utf8();
                } else {
                    break;
                }
            }
        }
    }
    Some(bytes.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixed(source: &str) -> String {
        repair(source, Syntax::Css).into_owned()
    }

    #[test]
    fn closes_unclosed_blocks_and_comments() {
        assert_eq!(fixed("a {"), "a {}");
        assert_eq!(fixed("a { color: red"), "a { color: red}");
        assert_eq!(fixed("a { top: 0px } a {"), "a { top: 0px } a {}");
        assert_eq!(fixed("a {{{{"), "a {{{{}}}}");
        assert_eq!(fixed("/* unclosed"), "/* unclosed*/");
        assert_eq!(
            fixed("a { color: red; /* unclosed"),
            "a { color: red; /* unclosed*/}"
        );
        assert_eq!(fixed("a { b: \"x"), "a { b: \"x}");
    }

    #[test]
    fn moves_root_level_closing_braces_to_the_end() {
        assert_eq!(fixed("a { color: red } } b {}"), "a { color: red } b {} }");
        assert_eq!(fixed("a { color: red } }"), "a { color: red } }");
        assert_eq!(fixed("a {} } b {} } c {}"), "a {} b {} c {} } }");
        assert_eq!(fixed("a { color: red } } b {"), "a { color: red } b {}");
        assert_eq!(fixed("} a {"), " a {}");
    }

    #[test]
    fn leaves_balanced_input_unchanged() {
        for source in [
            "",
            "a { color: red; }",
            "a { background: url(data:image/svg+xml,<svg>{x}</svg>); }",
            "a { content: \"{\"; }",
            "/* { } */ a {}",
            "a { b: 'x}y'; }",
        ] {
            assert!(
                matches!(repair(source, Syntax::Css), Cow::Borrowed(_)),
                "{source}"
            );
        }
    }

    #[test]
    fn ignores_line_comments_in_preprocessor_syntaxes() {
        let source = "// {\na { color: red; }";
        assert!(matches!(repair(source, Syntax::Scss), Cow::Borrowed(_)));
    }
}
