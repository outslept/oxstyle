//! `@stylistic/declaration-block-single-line-max-declarations` - limit the number of declarations in a single-line block.

use serde_json::Value;

use super::common::{Tree, line_break, span, tree};
use super::declaration_block_semicolon_newline_after::{
    is_css_whitespace_byte, leading_whitespace_len, raw_range_before,
};
use crate::{
    context::LintContext,
    diagnostic::{Edit, Fix},
    rules::CssRule,
};

crate::define_oxstyle_rule! {
    /// Stylelint-stylistic rule `declaration-block-single-line-max-declarations`.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/declaration-block-single-line-max-declarations/README.md>
    "@stylistic/declaration-block-single-line-max-declarations", style, fix = fix;
    #[derive(Debug, Clone, Copy)]
    pub struct StylisticDeclarationBlockSingleLineMaxDeclarations {
        max: i64,
    }
}

impl CssRule for StylisticDeclarationBlockSingleLineMaxDeclarations {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let max = primary?.as_i64()?;
        if max < 0 {
            return None;
        }
        Some(Self { max })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        let source = tree.source;
        let lb = line_break(ctx, source);
        for id in 1..tree.nodes.len() {
            let node = &tree.nodes[id];
            // Less detached rulesets (`@name: { ... };`) have no parsed braces;
            // inspect their raw source text instead.
            if node.open_brace.is_none()
                && ctx.syntax == oxc_css_parser::Syntax::Less
                && node.is_at_rule()
            {
                check_less_detached_block(ctx, &tree, id, self.max);
                continue;
            }
            let (Some(open), Some(close)) = (node.open_brace, node.close_brace) else {
                continue;
            };
            let open = open as usize;
            let close = close as usize;
            let block_text = source.get(open..=close).unwrap_or("");
            if block_text.contains('\n') {
                continue;
            }
            let declarations = node
                .children
                .iter()
                .filter(|&&child| tree.nodes[child].is_declaration())
                .count();
            if declarations as i64 <= self.max {
                continue;
            }
            let mut edits: Vec<Edit> = Vec::new();
            // Fix by breaking the block: insert the file's line break before every
            // non-comment child and replace trailing whitespace before `}`.
            for &child_id in &node.children {
                let child = &tree.nodes[child_id];
                if child.is_comment() {
                    continue;
                }
                let (start, end) = raw_range_before(&tree, child_id);
                let run = source.get(start..end).unwrap_or("");
                let lead_len = leading_whitespace_len(run);
                let replacement = format!("{lb}{}", &run[lead_len..]);
                edits.push(Edit::new(span(start, end), replacement));
            }
            let after_start = node
                .children
                .last()
                .map_or(node.inner_start as usize, |&last| {
                    tree.nodes[last].range.end as usize
                });
            let after_end = close;
            let after = source.get(after_start..after_end).unwrap_or("");
            let trimmed_len = after
                .as_bytes()
                .iter()
                .rev()
                .take_while(|b| is_css_whitespace_byte(**b))
                .count();
            let trimmed = &after[..after.len() - trimmed_len];
            let replacement = format!("{trimmed}{lb}");
            edits.push(Edit::new(span(after_start, after_end), replacement));
            let fix = Fix::from_edits(edits);
            ctx.report_with_fix(
                Self::NAME,
                span(open, close + 1),
                format!("Too many declarations, maximum {}", self.max),
                fix,
            );
        }
    }
}

crate::impl_rule_runner!(StylisticDeclarationBlockSingleLineMaxDeclarations, run_once);

/// Reports a Less detached ruleset block with too many declarations, scanning
/// raw braces because the AST node does not expose their offsets.
fn check_less_detached_block(ctx: &mut LintContext<'_>, tree: &Tree<'_>, id: usize, max: i64) {
    let node = &tree.nodes[id];
    let source = tree.source;
    let start = node.start as usize;
    let end = node.end as usize;
    let Some(raw) = source.get(start..end) else {
        return;
    };
    let Some(open_rel) = raw.find('{') else {
        return;
    };
    let open = start + open_rel;
    let bytes = source.as_bytes();
    let mut depth = 0usize;
    let mut close = None;
    let mut i = open;
    let mut quote: Option<u8> = None;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        match b {
            b'"' | b'\'' => quote = Some(b),
            b'{' => depth += 1,
            b'}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    close = Some(i);
                    break;
                }
            }
            _ => {}
        }
        i += 1;
    }
    let Some(close) = close else {
        return;
    };
    let block = &source[open..=close];
    if block.contains('\n') {
        return;
    }
    let content = &source[open + 1..close];
    let declarations = count_simple_declarations(content);
    if declarations as i64 <= max {
        return;
    }
    let lb = line_break(ctx, source);
    let mut edits: Vec<Edit> = Vec::new();
    let content_bytes = content.as_bytes();
    let abs_content_start = open + 1;
    let mut paren = 0usize;
    let mut quote: Option<u8> = None;
    let mut j = 0;
    while j < content_bytes.len() {
        let b = content_bytes[j];
        if let Some(q) = quote {
            if b == b'\\' {
                j += 2;
                continue;
            }
            if b == q {
                quote = None;
            }
            j += 1;
            continue;
        }
        match b {
            b'"' | b'\'' => quote = Some(b),
            b'(' | b'[' => paren += 1,
            b')' | b']' => paren = paren.saturating_sub(1),
            b';' if paren == 0 => {
                let after = j + 1;
                let mut ws_end = after;
                while ws_end < content_bytes.len() && is_css_whitespace_byte(content_bytes[ws_end])
                {
                    ws_end += 1;
                }
                edits.push(Edit::new(
                    span(abs_content_start + after, abs_content_start + ws_end),
                    lb.to_string(),
                ));
                j = ws_end;
                continue;
            }
            _ => {}
        }
        j += 1;
    }
    let trimmed_len = content
        .trim_end_matches([' ', '\t', '\n', '\r', '\x0c'])
        .len();
    if trimmed_len > 0 && !content[..trimmed_len].ends_with(';') {
        edits.push(Edit::new(
            span(abs_content_start + trimmed_len, close),
            lb.to_string(),
        ));
    }
    let lead_len = content
        .bytes()
        .take_while(|b| is_css_whitespace_byte(*b))
        .count();
    edits.push(Edit::new(
        span(open + 1, open + 1 + lead_len),
        lb.to_string(),
    ));
    let fix = Fix::from_edits(edits);
    ctx.report_with_fix(
        StylisticDeclarationBlockSingleLineMaxDeclarations::NAME,
        span(open, close + 1),
        format!("Too many declarations, maximum {max}"),
        fix,
    );
}

// Count top-level semicolon-separated non-empty declarations, ignoring strings
// and values inside parentheses/brackets.
fn count_simple_declarations(content: &str) -> usize {
    let bytes = content.as_bytes();
    let mut count = 0usize;
    let mut non_ws = false;
    let mut paren = 0usize;
    let mut quote: Option<u8> = None;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        match b {
            b'"' | b'\'' => {
                quote = Some(b);
                non_ws = true;
            }
            b'(' | b'[' => {
                paren += 1;
                non_ws = true;
            }
            b')' | b']' => paren = paren.saturating_sub(1),
            b';' if paren == 0 => {
                if non_ws {
                    count += 1;
                }
                non_ws = false;
            }
            b if is_css_whitespace_byte(b) => {}
            _ => non_ws = true,
        }
        i += 1;
    }
    if non_ws {
        count += 1;
    }
    count
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::StylisticDeclarationBlockSingleLineMaxDeclarations;
    use crate::tester::{Tester, reject, reject_warnings};

    const NAME: &str = StylisticDeclarationBlockSingleLineMaxDeclarations::NAME;

    #[test]
    fn stylelint_max_1() {
        let pass: &[&str] = &[
            "a { color: pink; }",
            "a,\nb { color: pink; }",
            "a { color: pink; }\n",
            "a {\n color: pink; top: 3px; }",
            "a { color: pink;\n top: 3px; }",
            "@media screen {\na { color: pink; }}",
            "a { color: pink; }\r\n",
            "a {\r\n color: pink; top: 3px; }",
            "a { color: pink;\r\n top: 3px; }",
            "a {}",
            "a { color: pink; /* c */ }",
            "a { color: pink; & b { top: 0; } }",
            "a { color: pink; @media (x) { top: 0; } }",
            "@font-face { src: y; }",
            "@media screen { a { color: pink; } }",
            "@import \"x\";",
            "@font-face { font-family: x;\n src: y; }",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject(
                "a { color: pink; top: 3px; }",
                "a {\ncolor: pink;\ntop: 3px;\n}",
                "Too many declarations, maximum 1",
                (1, 3, 1, 29),
            ),
            reject(
                "a,\nb\n{ color: pink; top: 3px; }",
                "a,\nb\n{\ncolor: pink;\ntop: 3px;\n}",
                "Too many declarations, maximum 1",
                (3, 1, 3, 27),
            ),
            reject(
                "@media screen {\na { color: pink; top: 3px; }}",
                "@media screen {\na {\ncolor: pink;\ntop: 3px;\n}}",
                "Too many declarations, maximum 1",
                (2, 3, 2, 29),
            ),
            reject(
                "a { color: pink; /* c */ top: 3px; }",
                "a {\ncolor: pink; /* c */\ntop: 3px;\n}",
                "Too many declarations, maximum 1",
                (1, 3, 1, 37),
            ),
            reject(
                "a { --x: 1; --y: 2; }",
                "a {\n--x: 1;\n--y: 2;\n}",
                "Too many declarations, maximum 1",
                (1, 3, 1, 22),
            ),
            reject(
                "a { color: pink !important; top: 3px; }",
                "a {\ncolor: pink !important;\ntop: 3px;\n}",
                "Too many declarations, maximum 1",
                (1, 3, 1, 40),
            ),
            reject(
                "a { color: pink; top: 3px }",
                "a {\ncolor: pink;\ntop: 3px\n}",
                "Too many declarations, maximum 1",
                (1, 3, 1, 28),
            ),
            reject(
                "a /* c */ { color: pink; top: 3px; }",
                "a /* c */ {\ncolor: pink;\ntop: 3px;\n}",
                "Too many declarations, maximum 1",
                (1, 11, 1, 37),
            ),
            reject(
                "a { color: pink; & b { top: 0; left: 0; } }",
                "a { color: pink; & b {\ntop: 0;\nleft: 0;\n} }",
                "Too many declarations, maximum 1",
                (1, 22, 1, 42),
            ),
            reject(
                "@font-face { font-family: x; src: y; }",
                "@font-face {\nfont-family: x;\nsrc: y;\n}",
                "Too many declarations, maximum 1",
                (1, 12, 1, 39),
            ),
            reject(
                "@page { margin: 0; size: A4; }",
                "@page {\nmargin: 0;\nsize: A4;\n}",
                "Too many declarations, maximum 1",
                (1, 7, 1, 31),
            ),
            reject(
                "@property --x { syntax: \"<length>\"; inherits: false; initial-value: 0; }",
                "@property --x {\nsyntax: \"<length>\";\ninherits: false;\ninitial-value: 0;\n}",
                "Too many declarations, maximum 1",
                (1, 15, 1, 73),
            ),
            reject(
                "@media screen { color: pink; top: 0; }",
                "@media screen {\ncolor: pink;\ntop: 0;\n}",
                "Too many declarations, maximum 1",
                (1, 15, 1, 39),
            ),
            reject(
                "a { @media (x) { color: pink; top: 0; } }",
                "a { @media (x) {\ncolor: pink;\ntop: 0;\n} }",
                "Too many declarations, maximum 1",
                (1, 16, 1, 40),
            ),
            reject(
                "@media screen { @font-face { font-family: x; src: y; } }",
                "@media screen { @font-face {\nfont-family: x;\nsrc: y;\n} }",
                "Too many declarations, maximum 1",
                (1, 28, 1, 55),
            ),
            reject(
                "@font-face /* c */ { font-family: x; src: y; }",
                "@font-face /* c */ {\nfont-family: x;\nsrc: y;\n}",
                "Too many declarations, maximum 1",
                (1, 20, 1, 47),
            ),
            reject(
                "@font-face{font-family:x;src:y}",
                "@font-face{\nfont-family:x;\nsrc:y\n}",
                "Too many declarations, maximum 1",
                (1, 11, 1, 32),
            ),
            reject(
                "@font-face { font-family: x; src: y; };",
                "@font-face {\nfont-family: x;\nsrc: y;\n};",
                "Too many declarations, maximum 1",
                (1, 12, 1, 39),
            ),
            reject(
                "@media screen {\n@font-face { font-family: x; src: y; }}",
                "@media screen {\n@font-face {\nfont-family: x;\nsrc: y;\n}}",
                "Too many declarations, maximum 1",
                (2, 12, 2, 39),
            ),
            reject(
                "a { /* c */ color: pink; top: 3px; }",
                "a { /* c */\ncolor: pink;\ntop: 3px;\n}",
                "Too many declarations, maximum 1",
                (1, 3, 1, 37),
            ),
            reject(
                "a { color: pink; top: 3px; /* c */ }",
                "a {\ncolor: pink;\ntop: 3px; /* c */\n}",
                "Too many declarations, maximum 1",
                (1, 3, 1, 37),
            ),
            reject(
                "a { color: pink; /* c */ /* d */ top: 3px; }",
                "a {\ncolor: pink; /* c */ /* d */\ntop: 3px;\n}",
                "Too many declarations, maximum 1",
                (1, 3, 1, 45),
            ),
            reject(
                "a { color: pink;; top: 3px; }",
                "a {\ncolor: pink;\n; top: 3px;\n}",
                "Too many declarations, maximum 1",
                (1, 3, 1, 30),
            ),
            reject(
                "a { color: pink; top: 3px;; }",
                "a {\ncolor: pink;\ntop: 3px;;\n}",
                "Too many declarations, maximum 1",
                (1, 3, 1, 30),
            ),
            reject(
                "a{color:pink;top:3px}",
                "a{\ncolor:pink;\ntop:3px\n}",
                "Too many declarations, maximum 1",
                (1, 2, 1, 22),
            ),
            reject(
                "a { & b { x: 1; } color: pink; top: 3px; }",
                "a {\n& b { x: 1; }\ncolor: pink;\ntop: 3px;\n}",
                "Too many declarations, maximum 1",
                (1, 3, 1, 43),
            ),
            reject_warnings(
                "@media (x) { color: red; top: 0; a { y: 1; z: 2; } }",
                "@media (x) {\ncolor: red;\ntop: 0;\na {\ny: 1;\nz: 2;\n}\n}",
                vec![
                    (
                        "Too many declarations, maximum 1".to_string(),
                        (1, 12, 1, 53),
                    ),
                    (
                        "Too many declarations, maximum 1".to_string(),
                        (1, 36, 1, 51),
                    ),
                ],
            ),
            reject(
                "a { color: pink; top: 3px; }\r\nb {}\r\n",
                "a {\r\ncolor: pink;\r\ntop: 3px;\r\n}\r\nb {}\r\n",
                "Too many declarations, maximum 1",
                (1, 3, 1, 29),
            ),
            reject(
                "a { --b: red; --c: blue }",
                "a {\n--b: red;\n--c: blue\n}",
                "Too many declarations, maximum 1",
                (1, 3, 1, 26),
            ),
        ];
        Tester::new(NAME, json!([1]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_max_2() {
        let pass: &[&str] = &["a { color: pink; }", "a { color: pink; top: 1px; }"];
        let fail: &[crate::tester::FailCase<'_>] = &[reject(
            "a { color: pink; top: 3px; right: 2px; }",
            "a {\ncolor: pink;\ntop: 3px;\nright: 2px;\n}",
            "Too many declarations, maximum 2",
            (1, 3, 1, 41),
        )];
        Tester::new(NAME, json!([2]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_max_0() {
        let pass: &[&str] = &[
            "a {}",
            "@font-face {}",
            "@media screen { a {\n color: pink; } }",
            "a {\n\tcolor: pink;\n}",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject(
                "a { color: pink; }",
                "a {\ncolor: pink;\n}",
                "Too many declarations, maximum 0",
                (1, 3, 1, 19),
            ),
            reject(
                "@font-face { src: y; }",
                "@font-face {\nsrc: y;\n}",
                "Too many declarations, maximum 0",
                (1, 12, 1, 23),
            ),
        ];
        Tester::new(NAME, json!([0]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_max_1_scss() {
        let pass: &[&str] = &[
            "a { color: pink; // c\n top: 3px; }",
            "a { @include m; color: pink; }",
            "a { color: pink; @extend %p; }",
            "@font-face { font-family: x; // c\n src: y; }",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject(
                "a { $x: 1; color: pink; }",
                "a {\n$x: 1;\ncolor: pink;\n}",
                "Too many declarations, maximum 1",
                (1, 3, 1, 26),
            ),
            reject(
                "%p { color: pink; top: 3px; }",
                "%p {\ncolor: pink;\ntop: 3px;\n}",
                "Too many declarations, maximum 1",
                (1, 4, 1, 30),
            ),
            reject(
                "a { font: { family: x; size: 1px; } }",
                "a { font: {\nfamily: x;\nsize: 1px;\n} }",
                "Too many declarations, maximum 1",
                (1, 11, 1, 36),
            ),
            reject(
                "@include m { color: pink; top: 0; }",
                "@include m {\ncolor: pink;\ntop: 0;\n}",
                "Too many declarations, maximum 1",
                (1, 12, 1, 36),
            ),
            reject(
                "@mixin m($a) { color: pink; top: 0; }",
                "@mixin m($a) {\ncolor: pink;\ntop: 0;\n}",
                "Too many declarations, maximum 1",
                (1, 14, 1, 38),
            ),
            reject(
                "a { @include m { color: pink; top: 0; } }",
                "a { @include m {\ncolor: pink;\ntop: 0;\n} }",
                "Too many declarations, maximum 1",
                (1, 16, 1, 40),
            ),
            reject(
                "a { color: pink; top: 3px; @include m; }",
                "a {\ncolor: pink;\ntop: 3px;\n@include m;\n}",
                "Too many declarations, maximum 1",
                (1, 3, 1, 41),
            ),
        ];
        Tester::new(
            "@stylistic/scss/declaration-block-single-line-max-declarations",
            json!([1]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }

    #[test]
    fn stylelint_max_1_less() {
        let pass: &[&str] = &[
            "a { .tab-focus(); }",
            "a { .m(); color: pink; }",
            "a { @v: 1; color: pink; }",
            "a { color: pink; // c\n top: 3px; }",
            "a { @detached(); color: pink; }",
            "@media (x) { .m(); color: pink; }",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject(
                ".m() { color: pink; top: 3px; }",
                ".m() {\ncolor: pink;\ntop: 3px;\n}",
                "Too many declarations, maximum 1",
                (1, 6, 1, 32),
            ),
            reject(
                "a { color: pink; .m() !important; top: 3px; }",
                "a {\ncolor: pink;\n.m() !important;\ntop: 3px;\n}",
                "Too many declarations, maximum 1",
                (1, 3, 1, 46),
            ),
            reject(
                "@detached: { color: pink; top: 0; }",
                "@detached: {\ncolor: pink;\ntop: 0;\n}",
                "Too many declarations, maximum 1",
                (1, 12, 1, 36),
            ),
            reject(
                "a { color: pink; top: 3px; .m() }",
                "a {\ncolor: pink;\ntop: 3px;\n.m()\n}",
                "Too many declarations, maximum 1",
                (1, 3, 1, 34),
            ),
            reject(
                "a { color: pink; top: 3px; .m(); }",
                "a {\ncolor: pink;\ntop: 3px;\n.m();\n}",
                "Too many declarations, maximum 1",
                (1, 3, 1, 35),
            ),
            reject(
                "a { @v: 1; color: pink; top: 3px; }",
                "a {\n@v: 1;\ncolor: pink;\ntop: 3px;\n}",
                "Too many declarations, maximum 1",
                (1, 3, 1, 36),
            ),
        ];
        Tester::new(
            "@stylistic/less/declaration-block-single-line-max-declarations",
            json!([1]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-less")
        .with_fix(true)
        .test();
    }
}
