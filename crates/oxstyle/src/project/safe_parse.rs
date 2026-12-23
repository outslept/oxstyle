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
    let mut paren_depth = 0usize;
    // Root-level stray `}` are held with their preceding whitespace and appended
    // after the balanced content, matching postcss-safe-parser stringification.
    let mut stray_closes: Vec<String> = Vec::new();
    let mut i = 0usize;

    while i < bytes.len() {
        // Interpolations and URL tokens are copied verbatim: their braces/quotes
        // are not structural for the outer block.
        if let Some(end) = skip_interpolation(input, bytes, i, syntax) {
            out.push_str(&input[i..end]);
            i = end;
            continue;
        }
        if matches!(bytes[i], b'u' | b'U')
            && starts_token(bytes, i)
            && let Some(end) = skip_url(input, bytes, i, syntax)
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
        if syntax != Syntax::Css
            && bytes[i] == b'/'
            && bytes.get(i + 1) == Some(&b'/')
            && starts_token(bytes, i)
        {
            let mut end = i + 2;
            while end < bytes.len() && !matches!(bytes[end], b'\n' | b'\r' | b'\x0c') {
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
            // PostCSS closes an unclosed string at EOF and then closes any open
            // blocks unless the text already ends with a brace.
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
        if bytes[i] == b'(' {
            if let Some(close) = simple_paren_close(bytes, i) {
                out.push_str(&input[i..=close]);
                i = close + 1;
                continue;
            }
            paren_depth += 1;
            out.push('(');
            i += 1;
            continue;
        }
        if bytes[i] == b')' {
            paren_depth = paren_depth.saturating_sub(1);
            out.push(')');
            i += 1;
            continue;
        }
        if bytes[i] == b'\\' {
            let start = i;
            i = advance_char(input, i);
            if i < bytes.len() {
                i = advance_char(input, i);
            }
            out.push_str(&input[start..i]);
            continue;
        }
        match bytes[i] {
            b'{' => {
                if paren_depth == 0 {
                    depth += 1;
                }
                out.push('{');
                i += 1;
            }
            b'}' => {
                i += 1;
                if paren_depth > 0 {
                    out.push('}');
                } else if depth > 0 {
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
                let start = i;
                i = advance_char(input, i);
                out.push_str(&input[start..i]);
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

// Advance over one UTF-8 character; `at + 1` is the fallback for an out-of-range
// or non-boundary offset so callers always make progress.
fn advance_char(input: &str, at: usize) -> usize {
    input
        .get(at..)
        .and_then(|text| text.chars().next())
        .map_or(at + 1, |character| at + character.len_utf8())
}

/// Whether `url(` at `at` is not glued to a preceding word character.
fn starts_token(bytes: &[u8], at: usize) -> bool {
    at == 0 || is_word_end(bytes[at - 1])
}

fn is_word_end(byte: u8) -> bool {
    matches!(
        byte,
        b',' | b'!'
            | b'"'
            | b'\''
            | b'#'
            | b'('
            | b')'
            | b':'
            | b';'
            | b'@'
            | b'['
            | b']'
            | b'{'
            | b'}'
            | b' '
            | b'\t'
            | b'\n'
            | b'\r'
            | b'\x0c'
    )
}

/// End of a simple `(...)` token PostCSS groups without descending into it.
fn simple_paren_close(bytes: &[u8], open: usize) -> Option<usize> {
    let offset = bytes[open + 1..].iter().position(|&byte| byte == b')')?;
    let close = open + 1 + offset;
    let bad = bytes[open + 1..close]
        .iter()
        .any(|&byte| matches!(byte, b'\r' | b'\n' | b'"' | b'\'' | b'(' | b'/' | b'\\'));
    (!bad).then_some(close)
}

/// End of a `url(...)` token starting at `at`, following the tokenizer for
/// `syntax`. Braces and quotes inside URLs are not structural.
fn skip_url(input: &str, bytes: &[u8], at: usize, syntax: Syntax) -> Option<usize> {
    if bytes
        .get(at..at + 3)
        .is_none_or(|part| !part.eq_ignore_ascii_case(b"url"))
        || bytes.get(at + 3) != Some(&b'(')
    {
        return None;
    }
    let after = at + 4;
    match syntax {
        Syntax::Css => {
            let mut first = after;
            while matches!(
                bytes.get(first),
                Some(b' ' | b'\t' | b'\n' | b'\r' | b'\x0c')
            ) {
                first += 1;
            }
            if matches!(bytes.get(first), Some(b'"' | b'\'')) {
                return None;
            }
            scan_closing_paren(input, bytes, after, false)
        }
        Syntax::Scss | Syntax::Sass => {
            if matches!(bytes.get(after), Some(b'"' | b'\'')) {
                return None;
            }
            scan_closing_paren(input, bytes, after, true)
        }
        Syntax::Less => {
            if matches!(
                bytes.get(after),
                Some(b'"' | b'\'' | b' ' | b'\t' | b'\n' | b'\r' | b'\x0c')
            ) {
                return None;
            }
            scan_closing_paren(input, bytes, after, false)
        }
    }
}

fn scan_closing_paren(
    input: &str,
    bytes: &[u8],
    start: usize,
    balance_parens: bool,
) -> Option<usize> {
    let mut i = start;
    let mut depth = 0usize;
    while i < bytes.len() {
        let byte = bytes[i];
        if byte == b'\\' && !balance_parens {
            i = advance_char(input, i);
            if i < bytes.len() {
                i = advance_char(input, i);
            }
            continue;
        }
        if balance_parens {
            if byte == b'(' {
                depth += 1;
                i += 1;
                continue;
            }
            if byte == b')' {
                if depth == 0 {
                    return Some(i + 1);
                }
                depth -= 1;
                i += 1;
                continue;
            }
        } else if byte == b')' {
            return Some(i + 1);
        }
        i = advance_char(input, i);
    }
    None
}

/// End of an SCSS `#{...}` or Less `@{...}` / `${...}` interpolation starting
/// at `at`. Interpolation contents are copied verbatim.
fn skip_interpolation(input: &str, bytes: &[u8], at: usize, syntax: Syntax) -> Option<usize> {
    let (scss, less) = match syntax {
        Syntax::Css => return None,
        Syntax::Scss | Syntax::Sass => (true, false),
        Syntax::Less => (false, true),
    };
    let Some(&first) = bytes.get(at) else {
        return None;
    };
    let starts = if scss {
        first == b'#' && bytes.get(at + 1) == Some(&b'{')
    } else if first == b'@' || first == b'$' {
        bytes.get(at + 1) == Some(&b'{') && starts_token(bytes, at)
    } else {
        false
    };
    if !starts {
        return None;
    }

    let mut depth = 1usize;
    let mut i = at + 2;
    let mut quote: Option<u8> = None;
    let mut escaped = false;
    while i < bytes.len() {
        let byte = bytes[i];
        if let Some(active_quote) = quote {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == active_quote {
                quote = None;
            }
            i = advance_char(input, i);
            continue;
        }
        if byte == b'"' || byte == b'\'' {
            quote = Some(byte);
            i += 1;
            continue;
        }
        if byte == b'\\' {
            i = advance_char(input, i);
            if i < bytes.len() {
                i = advance_char(input, i);
            }
            continue;
        }
        if byte == b'}' {
            depth -= 1;
            i += 1;
            if depth == 0 {
                return Some(i);
            }
            continue;
        }
        if scss && byte == b'#' && bytes.get(i + 1) == Some(&b'{') {
            depth += 1;
            i += 2;
            continue;
        }
        if less && (byte == b'@' || byte == b'$') && bytes.get(i + 1) == Some(&b'{') {
            depth += 1;
            i += 2;
            continue;
        }
        i = advance_char(input, i);
    }
    None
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
    fn leaves_balanced_parentheses_urls_and_interpolations_unchanged() {
        for (source, syntax) in [
            ("a { b: 1! url(a\"b) 2px; }", Syntax::Css),
            ("a { --b: f(a,{b); }", Syntax::Css),
            ("@media a (a,{b) {}", Syntax::Css),
            ("a { b: url(x'y) c(d) e; }", Syntax::Css),
            ("a { b: f(a{b,c); }", Syntax::Css),
            ("a { b: url( a( b ) \\//c ) 1px; }", Syntax::Scss),
            ("a { b: #{a // b} \"x\" // c\n\"e\"; }", Syntax::Scss),
            ("a { --b: 1//2; }", Syntax::Scss),
            ("a { b: 1px // c\x0c,2px ,3px; }", Syntax::Scss),
            ("a { b: x /url(a/* ) // */) 1px ; }", Syntax::Less),
            ("a { b: 1px // c\x0c\t2px; }", Syntax::Less),
        ] {
            assert!(
                matches!(repair(source, syntax), Cow::Borrowed(_)),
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
