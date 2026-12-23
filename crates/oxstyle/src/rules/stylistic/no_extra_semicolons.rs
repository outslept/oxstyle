//! `@stylistic/no-extra-semicolons` - disallow extra semicolons.

use rustc_hash::FxHashSet;

use serde_json::Value;

use super::common::{Tree, point, report_charset_warning, span, tree};
use super::declaration_block_semicolon_newline_after::{
    declaration_semicolon, is_css_whitespace_byte, raw_start_before,
};
use crate::{
    context::LintContext,
    diagnostic::{Edit, Fix},
    rules::CssRule,
};

crate::define_oxstyle_rule! {
    /// Stylelint-stylistic rule `no-extra-semicolons`.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/no-extra-semicolons/README.md>
    "@stylistic/no-extra-semicolons", style, fix = fix;
    #[derive(Debug, Clone, Copy)]
    pub struct StylisticNoExtraSemicolons {}
}

impl CssRule for StylisticNoExtraSemicolons {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        primary?.as_bool()?.then_some(Self {})
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        report_charset_warning(ctx, Self::NAME);
        let tree = tree(ctx);
        let source = tree.source;
        let is_less = ctx.syntax == oxc_css_parser::Syntax::Less;
        // Semicolons that the parser synthesized or Less syntax requires; never
        // report or delete these.
        let mut legit: FxHashSet<usize> = FxHashSet::default();
        for id in 1..tree.nodes.len() {
            let node = &tree.nodes[id];
            if node.is_declaration()
                && let Some(semi) = declaration_semicolon(&tree, id, ctx.syntax)
                && semi.synthetic
            {
                legit.insert(semi.pos);
            }
            if is_less && node.semicolon_node && node.open_brace.is_none() && !node.is_comment() {
                if node.has_semicolon {
                    let pos = node.range.end as usize - 1;
                    if is_less_mixin_call(node, source)
                        && source.as_bytes().get(pos + 1) == Some(&b';')
                    {
                        legit.insert(pos + 1);
                    }
                } else if declaration_semicolon(&tree, id, ctx.syntax).is_none()
                    && let Some(parent) = node.parent
                {
                    let end = tree.nodes[parent].inner_end as usize;
                    if let Some(pos) =
                        closing_semicolon_after_comment(source, node.range.end as usize, end)
                    {
                        legit.insert(pos);
                    }
                }
            }
        }
        // Less detached ruleset calls can put a semicolon outside AST statement
        // ranges; classify each raw semicolon as closing a call or extra.
        let mut extra_detached_semis: Vec<usize> = Vec::new();
        if is_less {
            let mut pos = 0;
            while let Some(rel) = source[pos..].find(';') {
                let at = pos + rel;
                if let Some(name) = detached_declaration_before_semicolon(source, at) {
                    if followed_by_same_call(source, at, name) {
                        legit.insert(at);
                    } else {
                        extra_detached_semis.push(at);
                    }
                }
                if semicolon_closes_detached_call(source, at) {
                    legit.insert(at);
                }
                pos = at + 1;
            }
        }
        // Semicolon immediately after a block belongs to that block, so raw gap
        // scans must skip it instead of reporting it a second time.
        let mut own_semicolon: Vec<Option<usize>> = vec![None; tree.nodes.len()];
        for id in 1..tree.nodes.len() {
            let node = &tree.nodes[id];
            let (Some(_open), Some(close)) = (node.open_brace, node.close_brace) else {
                continue;
            };
            let mut pos = close as usize + 1;
            let bytes = source.as_bytes();
            while pos < bytes.len() && is_css_whitespace_byte(bytes[pos]) {
                pos += 1;
            }
            if bytes.get(pos) == Some(&b';') {
                own_semicolon[id] = Some(pos);
            }
        }
        let mut warnings: Vec<usize> = extra_detached_semis;
        // 1. Root trailing raw (root.raws.after), excluding the last top-level
        // block's own semicolon.
        let root_last = tree.nodes[0].children.last().copied();
        let root_start = root_last.map_or(0, |last| tree.nodes[last].range.end as usize);
        let root_end = source.len();
        let root_own = root_last.and_then(|last| own_semicolon[last]);
        scan_semis(source, root_start, root_end, &legit, &mut |pos| {
            if root_own != Some(pos) {
                warnings.push(pos);
            }
        });
        // 2. Preorder walk of every node.
        for id in 1..tree.nodes.len() {
            let node = &tree.nodes[id];
            let before_start = raw_start_before(&tree, id);
            let before_end = node.start as usize;
            let prev_own = prev_sibling_own(&tree, id, &own_semicolon);
            scan_semis(source, before_start, before_end, &legit, &mut |pos| {
                if prev_own != Some(pos) {
                    warnings.push(pos);
                }
            });
            if let Some(close) = node.close_brace {
                let children = &node.children;
                let after_start = children.last().map_or(node.inner_start as usize, |&last| {
                    tree.nodes[last].range.end as usize
                });
                let after_end = close as usize;
                let last_own = children.last().and_then(|&last| own_semicolon[last]);
                scan_semis(source, after_start, after_end, &legit, &mut |pos| {
                    if last_own != Some(pos) {
                        warnings.push(pos);
                    }
                });
            }
            if let Some(pos) = own_semicolon[id]
                && !legit.contains(&pos)
            {
                warnings.push(pos);
            }
            if is_less && node.is_line_comment() {
                for pos in less_comment_code_extra_semis(
                    source,
                    node.start as usize,
                    node.range.end as usize,
                ) {
                    if !legit.contains(&pos) {
                        warnings.push(pos);
                    }
                }
            }
        }
        // Preserve Stylelint's fix: on the first warning, escape `<!--` markers so
        // removing a semicolon cannot expose an HTML comment opening.
        let escape_positions: Vec<usize> = if ctx.syntax == oxc_css_parser::Syntax::Css {
            find_all(source, "<!--")
        } else {
            Vec::new()
        };
        for (index, pos) in warnings.into_iter().enumerate() {
            let mut edits = vec![Edit::delete(span(pos, pos + 1))];
            if index == 0 {
                for escape_pos in &escape_positions {
                    edits.push(Edit::new(span(*escape_pos, escape_pos + 4), "\\3c !--"));
                }
            }
            ctx.report_with_fix(
                Self::NAME,
                point(pos),
                "Unexpected extra semicolon",
                Fix::from_edits(edits),
            );
        }
    }
}

crate::impl_rule_runner!(StylisticNoExtraSemicolons, run_once);

fn find_all(source: &str, needle: &str) -> Vec<usize> {
    let mut out = Vec::new();
    let mut pos = 0;
    while let Some(rel) = source[pos..].find(needle) {
        let at = pos + rel;
        out.push(at);
        pos = at + needle.len();
    }
    out
}

fn is_less_mixin_call(node: &super::common::Node<'_>, source: &str) -> bool {
    if node.is_at_rule() && node.at_rule().is_some_and(|a| a.is_mixin) {
        return true;
    }
    let text = source
        .get(node.start as usize..node.end as usize)
        .unwrap_or("")
        .trim();
    text.starts_with('.') || text.starts_with('#')
}

// Find a semicolon after comments that terminates a declaration whose semicolon
// the parser attached to a trailing line comment.
fn closing_semicolon_after_comment(source: &str, start: usize, end: usize) -> Option<usize> {
    let bytes = source.as_bytes();
    let end = end.min(bytes.len());
    let mut i = start.min(end);
    let mut saw_line = false;
    while i < end {
        if is_css_whitespace_byte(bytes[i]) {
            i += 1;
            continue;
        }
        if i + 1 < end && bytes[i] == b'/' && bytes[i + 1] == b'/' {
            saw_line = true;
            i += 2;
            while i < end && bytes[i] != b'\n' && bytes[i] != b'\r' {
                i += 1;
            }
            continue;
        }
        if i + 1 < end && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            if let Some(rel) = source[i + 2..end].find("*/") {
                i += 2 + rel + 2;
                continue;
            }
            break;
        }
        if bytes[i] == b';' && saw_line {
            return Some(i);
        }
        break;
    }
    None
}

fn detached_declaration_before_semicolon(source: &str, pos: usize) -> Option<&str> {
    let bytes = source.as_bytes();
    if bytes.get(pos) != Some(&b';') {
        return None;
    }
    let mut j = pos;
    while j > 0 && is_css_whitespace_byte(bytes[j - 1]) {
        j -= 1;
    }
    if j == 0 || bytes[j - 1] != b'}' {
        return None;
    }
    let mut depth = 0usize;
    let mut k = j;
    let mut brace_pos = None;
    while k > 0 {
        k -= 1;
        match bytes[k] {
            b'}' => depth += 1,
            b'{' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    brace_pos = Some(k);
                    break;
                }
            }
            _ => {}
        }
    }
    let brace = brace_pos?;
    let mut m = brace;
    while m > 0 && is_css_whitespace_byte(bytes[m - 1]) {
        m -= 1;
    }
    if m == 0 || bytes[m - 1] != b':' {
        return None;
    }
    m -= 1;
    while m > 0 && is_css_whitespace_byte(bytes[m - 1]) {
        m -= 1;
    }
    let name_end = m;
    while m > 0
        && (bytes[m - 1].is_ascii_alphanumeric() || bytes[m - 1] == b'_' || bytes[m - 1] == b'-')
    {
        m -= 1;
    }
    if m >= name_end || m == 0 || bytes[m - 1] != b'@' {
        return None;
    }
    source.get(m..name_end)
}

fn followed_by_same_call(source: &str, pos: usize, name: &str) -> bool {
    let bytes = source.as_bytes();
    let mut i = pos + 1;
    while i < bytes.len() && is_css_whitespace_byte(bytes[i]) {
        i += 1;
    }
    let Some(rest) = source.get(i..) else {
        return false;
    };
    let Some(rest) = rest.strip_prefix('@') else {
        return false;
    };
    let Some(rest) = rest.strip_prefix(name) else {
        return false;
    };
    rest.starts_with("()")
}

fn semicolon_closes_detached_call(source: &str, pos: usize) -> bool {
    let bytes = source.as_bytes();
    if bytes.get(pos) != Some(&b';') {
        return false;
    }
    let mut j = pos;
    while j > 0 && is_css_whitespace_byte(bytes[j - 1]) {
        j -= 1;
    }
    // Allow an optional lookup group after the call's `()`.
    if j > 0 && bytes[j - 1] == b']' {
        let mut depth = 0usize;
        let mut k = j;
        while k > 0 {
            k -= 1;
            match bytes[k] {
                b']' => depth += 1,
                b'[' => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        j = k;
                        break;
                    }
                }
                _ => {}
            }
        }
    }
    if j < 2 || bytes[j - 2] != b'(' || bytes[j - 1] != b')' {
        return false;
    }
    let mut m = j - 2;
    let name_end = m;
    while m > 0
        && (bytes[m - 1].is_ascii_alphanumeric() || bytes[m - 1] == b'_' || bytes[m - 1] == b'-')
    {
        m -= 1;
    }
    !(m == name_end || m == 0 || bytes[m - 1] != b'@')
}

fn less_comment_code_extra_semis(
    source: &str,
    comment_start: usize,
    comment_end: usize,
) -> Vec<usize> {
    let bytes = source.as_bytes();
    let end = comment_end.min(bytes.len());
    let Some(rest) = source.get(comment_start..end) else {
        return Vec::new();
    };
    if !rest.starts_with("//") {
        return Vec::new();
    }
    let mut i = (comment_start + 2).min(end);
    let mut break_at = None;
    while i < end {
        if bytes[i] == b'\r' || bytes[i] == b'\n' {
            break_at = Some(i);
            break;
        }
        i += 1;
    }
    let Some(mut i) = break_at else {
        return Vec::new();
    };
    if bytes[i] == b'\r' {
        i += 1;
        if i < end && bytes[i] == b'\n' {
            i += 1;
        }
    } else {
        i += 1;
    }
    let code_start = i;
    let mut opens = i;
    let mut out = Vec::new();
    let mut paren = 0usize;
    while i < end {
        let b = bytes[i];
        if b == b'"' || b == b'\'' {
            let q = b;
            i += 1;
            while i < end {
                if bytes[i] == b'\\' {
                    i += 2;
                    continue;
                }
                if bytes[i] == q {
                    i += 1;
                    break;
                }
                i += 1;
            }
            continue;
        }
        if b == b'(' || b == b'[' {
            paren += 1;
            i += 1;
            continue;
        }
        if b == b')' || b == b']' {
            paren = paren.saturating_sub(1);
            i += 1;
            continue;
        }
        if b == b';' && paren == 0 {
            let mixin_second =
                i > code_start && bytes[i - 1] == b';' && i >= 2 && bytes[i - 2] == b')';
            if !mixin_second
                && source
                    .get(opens..i)
                    .is_some_and(|seg| seg.bytes().all(is_css_whitespace_byte))
            {
                out.push(i);
            }
            opens = i + 1;
        }
        i += 1;
    }
    out
}

fn prev_sibling_own(tree: &Tree<'_>, id: usize, own_semicolon: &[Option<usize>]) -> Option<usize> {
    let parent = tree.nodes[id].parent?;
    let pos = tree.nodes[parent]
        .children
        .iter()
        .position(|&child| child == id)?;
    if pos == 0 {
        return None;
    }
    let prev = tree.nodes[parent].children[pos - 1];
    own_semicolon[prev]
}

fn scan_semis(
    source: &str,
    start: usize,
    end: usize,
    legit: &FxHashSet<usize>,
    out: &mut impl FnMut(usize),
) {
    let bytes = source.as_bytes();
    let mut i = start.min(bytes.len());
    let end = end.min(bytes.len());
    while i < end {
        if bytes[i] == b';' && !legit.contains(&i) {
            out(i);
        }
        i += 1;
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::StylisticNoExtraSemicolons;
    use crate::tester::{Tester, reject_messages, reject_start};

    const NAME: &str = StylisticNoExtraSemicolons::NAME;

    const REJECTED: &str = "Unexpected extra semicolon";

    #[test]
    fn stylelint_true() {
        let pass: &[&str] = &[
            "@import 'x.css';",
            ".foo { color: red }",
            ".foo { color: red; }",
            ".foo { color: red; display: block; }",
            ".foo { color: red; display: block }",
            "@media screen { a { color: red; } }",
            "/* comment */",
            "/* comment; */",
            "/* ;;comment;; words;; */",
            "a { content: ''; }",
            "a { content: ';'; }",
            "a { content: ';;'; }",
            "a { content: ';\t; ;'; }",
            ":root { --foo: red; --bar: blue; }",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(";", "", REJECTED, (1, 1)),
            reject_start(" ;", " ", REJECTED, (1, 2)),
            reject_start("  ;", "  ", REJECTED, (1, 3)),
            reject_start("\n;", "\n", REJECTED, (2, 1)),
            reject_start("\n\n;", "\n\n", REJECTED, (3, 1)),
            reject_start("\r\n;", "\r\n", REJECTED, (2, 1)),
            reject_start("\r\n\r\n;", "\r\n\r\n", REJECTED, (3, 1)),
            reject_start("\r;", "\r", REJECTED, (1, 2)),
            reject_start("\r\r;", "\r\r", REJECTED, (1, 3)),
            reject_start("\t;", "\t", REJECTED, (1, 2)),
            reject_start("\t\t;", "\t\t", REJECTED, (1, 3)),
            {
                let mut case = reject_messages(
                    "a {b: c;;\n}\n;",
                    "a {b: c;\n}\n",
                    vec![REJECTED.to_string(), REJECTED.to_string()],
                );
                case.warnings[0].span = Some(((1, 9), None));
                case.warnings[1].span = Some(((3, 1), None));
                case
            },
            {
                let mut case = reject_messages(
                    "a[x=\"<!--\"] {b: c;;} ;",
                    "a[x=\"\\3c !--\"] {b: c;} ",
                    vec![REJECTED.to_string(), REJECTED.to_string()],
                );
                case.warnings[0].span = Some(((1, 19), None));
                case.warnings[1].span = Some(((1, 22), None));
                case
            },
            {
                let mut case = reject_messages(
                    "a {b: c;;} ;",
                    "a {b: c;} ",
                    vec![REJECTED.to_string(), REJECTED.to_string()],
                );
                case.warnings[0].span = Some(((1, 9), None));
                case.warnings[1].span = Some(((1, 12), None));
                case
            },
            {
                let mut case = reject_messages(
                    "; ; ;",
                    "  ",
                    vec![
                        REJECTED.to_string(),
                        REJECTED.to_string(),
                        REJECTED.to_string(),
                    ],
                );
                case.warnings[0].span = Some(((1, 1), None));
                case.warnings[1].span = Some(((1, 3), None));
                case.warnings[2].span = Some(((1, 5), None));
                case
            },
            reject_start("a {;}", "a {}", REJECTED, (1, 4)),
            reject_start("a { ;}", "a { }", REJECTED, (1, 5)),
            reject_start("a {; }", "a { }", REJECTED, (1, 4)),
            reject_start("a { ; }", "a {  }", REJECTED, (1, 5)),
            reject_start("a {  ;}", "a {  }", REJECTED, (1, 6)),
            reject_start("a {;  }", "a {  }", REJECTED, (1, 4)),
            reject_start("a {  ;  }", "a {    }", REJECTED, (1, 6)),
            reject_start("a {   ;   }", "a {      }", REJECTED, (1, 7)),
            reject_start("a {\n;}", "a {\n}", REJECTED, (2, 1)),
            reject_start("a {;\n}", "a {\n}", REJECTED, (1, 4)),
            reject_start("a {\n;\n}", "a {\n\n}", REJECTED, (2, 1)),
            reject_start("a {\r\n;}", "a {\r\n}", REJECTED, (2, 1)),
            reject_start("a {;\r\n}", "a {\r\n}", REJECTED, (1, 4)),
            reject_start("a {\r\n;\r\n}", "a {\r\n\r\n}", REJECTED, (2, 1)),
            reject_start("a {\t;}", "a {\t}", REJECTED, (1, 5)),
            reject_start("a {;\t}", "a {\t}", REJECTED, (1, 4)),
            reject_start("a {\t;\t}", "a {\t\t}", REJECTED, (1, 5)),
            {
                let mut case = reject_messages(
                    "a { ;\n;\t; }",
                    "a { \n\t }",
                    vec![
                        REJECTED.to_string(),
                        REJECTED.to_string(),
                        REJECTED.to_string(),
                    ],
                );
                case.warnings[0].span = Some(((1, 5), None));
                case.warnings[1].span = Some(((2, 1), None));
                case.warnings[2].span = Some(((2, 3), None));
                case
            },
            reject_start(
                "@layer(a);; @layer(l);",
                "@layer(a); @layer(l);",
                REJECTED,
                (1, 11),
            ),
            reject_start("a { color: red; };", "a { color: red; }", REJECTED, (1, 18)),
            reject_start(
                "a { color: red; } ;",
                "a { color: red; } ",
                REJECTED,
                (1, 19),
            ),
            reject_start(
                "a { color: red; }\n;",
                "a { color: red; }\n",
                REJECTED,
                (2, 1),
            ),
            reject_start(
                "a { color: red; }\n\n;",
                "a { color: red; }\n\n",
                REJECTED,
                (3, 1),
            ),
            reject_start(
                "a { color: red; }\r\n;",
                "a { color: red; }\r\n",
                REJECTED,
                (2, 1),
            ),
            reject_start(
                "a { color: red; }\r\n\r\n;",
                "a { color: red; }\r\n\r\n",
                REJECTED,
                (3, 1),
            ),
            reject_start(
                "a { color: red; }\r;",
                "a { color: red; }\r",
                REJECTED,
                (1, 19),
            ),
            reject_start(
                "a { color: red; }\r\r;",
                "a { color: red; }\r\r",
                REJECTED,
                (1, 20),
            ),
            reject_start(
                "a { color: red; }\t;",
                "a { color: red; }\t",
                REJECTED,
                (1, 19),
            ),
            reject_start(
                "a { color: red; }\t\t;",
                "a { color: red; }\t\t",
                REJECTED,
                (1, 20),
            ),
            {
                let mut case = reject_messages(
                    "a { color: red; };\t;\n; ;",
                    "a { color: red; }\t\n ",
                    vec![
                        REJECTED.to_string(),
                        REJECTED.to_string(),
                        REJECTED.to_string(),
                        REJECTED.to_string(),
                    ],
                );
                case.warnings[0].span = Some(((1, 20), None));
                case.warnings[1].span = Some(((2, 1), None));
                case.warnings[2].span = Some(((2, 3), None));
                case.warnings[3].span = Some(((1, 18), None));
                case
            },
            reject_start(";a { color: red; }", "a { color: red; }", REJECTED, (1, 1)),
            reject_start(
                "; a { color: red; }",
                " a { color: red; }",
                REJECTED,
                (1, 1),
            ),
            reject_start(
                ";  a { color: red; }",
                "  a { color: red; }",
                REJECTED,
                (1, 1),
            ),
            reject_start(
                ";\na { color: red; }",
                "\na { color: red; }",
                REJECTED,
                (1, 1),
            ),
            reject_start(
                ";\n\na { color: red; }",
                "\n\na { color: red; }",
                REJECTED,
                (1, 1),
            ),
            reject_start(
                ";\r\na { color: red; }",
                "\r\na { color: red; }",
                REJECTED,
                (1, 1),
            ),
            reject_start(
                ";\r\n\r\na { color: red; }",
                "\r\n\r\na { color: red; }",
                REJECTED,
                (1, 1),
            ),
            reject_start(
                ";\ta { color: red; }",
                "\ta { color: red; }",
                REJECTED,
                (1, 1),
            ),
            reject_start(
                ";\t\ta { color: red; }",
                "\t\ta { color: red; }",
                REJECTED,
                (1, 1),
            ),
            {
                let mut case = reject_messages(
                    ";\n;\t; ;a { color: red; }",
                    "\n\t a { color: red; }",
                    vec![
                        REJECTED.to_string(),
                        REJECTED.to_string(),
                        REJECTED.to_string(),
                        REJECTED.to_string(),
                    ],
                );
                case.warnings[0].span = Some(((1, 1), None));
                case.warnings[1].span = Some(((2, 1), None));
                case.warnings[2].span = Some(((2, 3), None));
                case.warnings[3].span = Some(((2, 5), None));
                case
            },
            {
                let mut case = reject_messages(
                    "/*comment*/\n;\t; ;a { color: red; }",
                    "/*comment*/\n\t a { color: red; }",
                    vec![
                        REJECTED.to_string(),
                        REJECTED.to_string(),
                        REJECTED.to_string(),
                    ],
                );
                case.warnings[0].span = Some(((2, 1), None));
                case.warnings[1].span = Some(((2, 3), None));
                case.warnings[2].span = Some(((2, 5), None));
                case
            },
            {
                let mut case = reject_messages(
                    ";/*comment*/\n;\t; ;a { color: red; }",
                    "/*comment*/\n\t a { color: red; }",
                    vec![
                        REJECTED.to_string(),
                        REJECTED.to_string(),
                        REJECTED.to_string(),
                        REJECTED.to_string(),
                    ],
                );
                case.warnings[0].span = Some(((1, 1), None));
                case.warnings[1].span = Some(((2, 1), None));
                case.warnings[2].span = Some(((2, 3), None));
                case.warnings[3].span = Some(((2, 5), None));
                case
            },
            reject_start(
                "@media screen { ; }",
                "@media screen {  }",
                REJECTED,
                (1, 17),
            ),
            reject_start(
                "@media screen { ;a { color: red; } }",
                "@media screen { a { color: red; } }",
                REJECTED,
                (1, 17),
            ),
            reject_start(
                "@media screen { a { color: red; }; }",
                "@media screen { a { color: red; } }",
                REJECTED,
                (1, 34),
            ),
            reject_start("@media screen { };", "@media screen { }", REJECTED, (1, 18)),
            reject_start(";@media screen { }", "@media screen { }", REJECTED, (1, 1)),
            reject_start(";/* comment */", "/* comment */", REJECTED, (1, 1)),
            reject_start("/* comment */;", "/* comment */", REJECTED, (1, 14)),
            reject_start(
                "/* comment */ ; /*comment */",
                "/* comment */  /*comment */",
                REJECTED,
                (1, 15),
            ),
            reject_start(
                "/* comment */\n;\n/* comment */",
                "/* comment */\n\n/* comment */",
                REJECTED,
                (2, 1),
            ),
            reject_start(
                "/* comment */\r\n;\r\n/* comment */",
                "/* comment */\r\n\r\n/* comment */",
                REJECTED,
                (2, 1),
            ),
            reject_start(
                "/* comment */\t;\t/* comment */",
                "/* comment */\t\t/* comment */",
                REJECTED,
                (1, 15),
            ),
            {
                let mut case = reject_messages(
                    "a {;/*c*/;/*c*/; color: red;; }",
                    "a {/*c*//*c*/ color: red; }",
                    vec![
                        REJECTED.to_string(),
                        REJECTED.to_string(),
                        REJECTED.to_string(),
                        REJECTED.to_string(),
                    ],
                );
                case.warnings[0].span = Some(((1, 29), None));
                case.warnings[1].span = Some(((1, 4), None));
                case.warnings[2].span = Some(((1, 10), None));
                case.warnings[3].span = Some(((1, 16), None));
                case
            },
            reject_start("a { color: red;; }", "a { color: red; }", REJECTED, (1, 16)),
            reject_start(
                "a { color: red; ; }",
                "a { color: red;  }",
                REJECTED,
                (1, 17),
            ),
            reject_start(
                "a { color: red;  ; }",
                "a { color: red;   }",
                REJECTED,
                (1, 18),
            ),
            reject_start(
                "a { color: red;\n; }",
                "a { color: red;\n }",
                REJECTED,
                (2, 1),
            ),
            reject_start(
                "a { color: red;\n\n; }",
                "a { color: red;\n\n }",
                REJECTED,
                (3, 1),
            ),
            reject_start(
                "a { color: red;\r\n; }",
                "a { color: red;\r\n }",
                REJECTED,
                (2, 1),
            ),
            reject_start(
                "a { color: red;\r\n\r\n; }",
                "a { color: red;\r\n\r\n }",
                REJECTED,
                (3, 1),
            ),
            reject_start(
                "a { color: red;\t; }",
                "a { color: red;\t }",
                REJECTED,
                (1, 17),
            ),
            reject_start(
                "a { color: red;\t\t; }",
                "a { color: red;\t\t }",
                REJECTED,
                (1, 18),
            ),
            reject_start(
                "a { color: red ;; }",
                "a { color: red ; }",
                REJECTED,
                (1, 17),
            ),
            reject_start(
                "a { color: red  ;; }",
                "a { color: red  ; }",
                REJECTED,
                (1, 18),
            ),
            reject_start(
                "a { color: red   ;; }",
                "a { color: red   ; }",
                REJECTED,
                (1, 19),
            ),
            reject_start(
                "a { color: red\n;; }",
                "a { color: red\n; }",
                REJECTED,
                (2, 2),
            ),
            reject_start(
                "a { color: red\n\n;; }",
                "a { color: red\n\n; }",
                REJECTED,
                (3, 2),
            ),
            reject_start(
                "a { color: red\r\n;; }",
                "a { color: red\r\n; }",
                REJECTED,
                (2, 2),
            ),
            reject_start(
                "a { color: red\r\n\r\n;; }",
                "a { color: red\r\n\r\n; }",
                REJECTED,
                (3, 2),
            ),
            reject_start(
                "a { color: red\t;; }",
                "a { color: red\t; }",
                REJECTED,
                (1, 17),
            ),
            reject_start(
                "a {\n  color: #FFF;;\n  /* foo */\n  /* bar */\n}",
                "a {\n  color: #FFF;\n  /* foo */\n  /* bar */\n}",
                REJECTED,
                (2, 15),
            ),
            reject_start(
                "a {\n  /* foo */\n  /* bar */\n  color: #FFF;;\n}",
                "a {\n  /* foo */\n  /* bar */\n  color: #FFF;\n}",
                REJECTED,
                (4, 15),
            ),
            reject_start(
                "a {\n  /* foo */\n  color: #FFF;;\n  /* bar */\n}",
                "a {\n  /* foo */\n  color: #FFF;\n  /* bar */\n}",
                REJECTED,
                (3, 15),
            ),
            reject_start("@import 'x.css';;", "@import 'x.css';", REJECTED, (1, 17)),
            {
                let mut case = reject_messages("@charset \"utf-8\";;", "@charset \"utf-8\";", vec!["The \"@stylistic/\" rules pass over \"@charset\"; enable the \"at-charset-rule-no-invalid\" rule to have its spelling checked".to_string(), REJECTED.to_string()]);
                case.warnings[0].span = Some(((1, 1), None));
                case.warnings[1].span = Some(((1, 18), None));
                case
            },
            reject_start("@import 'x.css'; ;", "@import 'x.css'; ", REJECTED, (1, 18)),
            reject_start(
                "@import 'x.css';  ;",
                "@import 'x.css';  ",
                REJECTED,
                (1, 19),
            ),
            reject_start(
                "@import 'x.css';\n;",
                "@import 'x.css';\n",
                REJECTED,
                (2, 1),
            ),
            reject_start(
                "@import 'x.css';\n\n;",
                "@import 'x.css';\n\n",
                REJECTED,
                (3, 1),
            ),
            reject_start(
                "@import 'x.css';\r\n;",
                "@import 'x.css';\r\n",
                REJECTED,
                (2, 1),
            ),
            reject_start(
                "@import 'x.css';\r\n\r\n;",
                "@import 'x.css';\r\n\r\n",
                REJECTED,
                (3, 1),
            ),
            reject_start(
                "@import 'x.css';\t;",
                "@import 'x.css';\t",
                REJECTED,
                (1, 18),
            ),
            reject_start(
                "div a {\n  float: left;\n}\ndiv {\n  float: left;;\n}",
                "div a {\n  float: left;\n}\ndiv {\n  float: left;\n}",
                REJECTED,
                (5, 15),
            ),
            reject_start(
                "div a {\n  float: left;\n}\ndiv {\n  float: left;  ;\n}",
                "div a {\n  float: left;\n}\ndiv {\n  float: left;  \n}",
                REJECTED,
                (5, 17),
            ),
            reject_start(
                "div a {\n  float: left;\n}\ndiv {\n  float: left;\n;\n}",
                "div a {\n  float: left;\n}\ndiv {\n  float: left;\n\n}",
                REJECTED,
                (6, 1),
            ),
            reject_start(
                ":root { --foo: red;; --bar: blue; }",
                ":root { --foo: red; --bar: blue; }",
                REJECTED,
                (1, 20),
            ),
            reject_start(
                ":root { --foo: red; --bar: blue;; }",
                ":root { --foo: red; --bar: blue; }",
                REJECTED,
                (1, 33),
            ),
        ];
        Tester::new(NAME, json!([true]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_true_html() {
        let pass: &[&str] = &["<div>\n<style>\na {\n  color: red;\n}\n</style>\n</div>"];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "<div>\n<style>\n;\n</style>\n</div>",
                "<div>\n<style>\n\n</style>\n</div>",
                REJECTED,
                (3, 1),
            ),
            reject_start(
                "<div>\n<style>\na {\n  color: red;;\n}\n</style>\n</div>",
                "<div>\n<style>\na {\n  color: red;\n}\n</style>\n</div>",
                REJECTED,
                (4, 14),
            ),
        ];
        Tester::new(NAME, json!([true]), pass, fail)
            .with_custom_syntax("postcss-html")
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_true_html_extra_semicolons_of_a_style_block_below_the() {
        let pass: &[&str] = &[
            "<p>x</p>\n<style>\n/* stylelint-disable-next-line @stylistic/no-extra-semicolons */\na {/* c */ b: c;; }\n</style>",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            {
                let mut case = reject_messages(
                    "<p>x</p>\n<style>\na {/* c */ b: c;; }\nx { a {b: c;;} ; }\n</style>",
                    "<p>x</p>\n<style>\na {/* c */ b: c; }\nx { a {b: c;}  }\n</style>",
                    vec![
                        REJECTED.to_string(),
                        REJECTED.to_string(),
                        REJECTED.to_string(),
                    ],
                );
                case.warnings[0].span = Some(((3, 17), None));
                case.warnings[1].span = Some(((4, 13), None));
                case.warnings[2].span = Some(((4, 16), None));
                case
            },
            reject_start(
                "<p>x</p>\n<div style=\"a: b; ;c: d\">y</div>",
                "<p>x</p>\n<div style=\"a: b; c: d\">y</div>",
                REJECTED,
                (2, 19),
            ),
        ];
        Tester::new(NAME, json!([true]), pass, fail)
            .with_custom_syntax("postcss-html")
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_true_scss() {
        let pass: &[&str] = &[];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a {\n\tcolor: pink // c\n\t;;\n}",
                "a {\n\tcolor: pink // c\n\t;\n}",
                REJECTED,
                (3, 3),
            ),
            reject_start(
                "a { b { color: pink } // c\n};",
                "a { b { color: pink } // c\n}",
                REJECTED,
                (2, 2),
            ),
        ];
        Tester::new(
            "@stylistic/scss/no-extra-semicolons",
            json!([true]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }

    #[test]
    fn stylelint_true_less() {
        let pass: &[&str] = &[
            "a {\n\tcolor: pink; // c\r top: 0;\n}",
            "a {\n\tcolor: pink; // c\r content: \"a;;\"; background: url(a;;b);\n}",
            "a {\n\tcolor: pink; // c\u{c};\n}",
            "@import 'x.css';",
            "a { .mixin(); .mixin2; }",
            "a { .mixin();; .mixin2;; }",
            "@dr: { color: red; }; @dr();",
            "a {\n\tcolor: pink; // c\r .m();;\n}",
            "a {\n\tcolor: pink // ;;\n}",
            "a {\n\tcolor: pink // ;\n\t;\n\ttop: 0;\n}",
            "a {\n\tcolor: pink // ; // d ;\n\t;\n\ttop: 0;\n}",
            "a {\n\t@include x // ;\n\t;\n}",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            {
                let mut case = reject_messages(
                    "a { // don't\n  b: url('x');;\n} ;",
                    "a { // don't\n  b: url('x');\n} ",
                    vec![REJECTED.to_string(), REJECTED.to_string()],
                );
                case.warnings[0].span = Some(((2, 15), None));
                case.warnings[1].span = Some(((3, 3), None));
                case
            },
            reject_start(
                "a {\n\tcolor: pink; // c\r;\n}",
                "a {\n\tcolor: pink; // c\r\n}",
                REJECTED,
                (2, 20),
            ),
            {
                let mut case = reject_messages(
                    "a {\n\tcolor: pink; // c\r; ;\n}",
                    "a {\n\tcolor: pink; // c\r \n}",
                    vec![REJECTED.to_string(), REJECTED.to_string()],
                );
                case.warnings[0].span = Some(((2, 20), None));
                case.warnings[1].span = Some(((2, 22), None));
                case
            },
            reject_start(
                "a {\n\tcolor: pink; // c\r top: 0; ;\n}",
                "a {\n\tcolor: pink; // c\r top: 0; \n}",
                REJECTED,
                (2, 29),
            ),
            reject_start(
                "a { .mixin();\ncolor: red;; }",
                "a { .mixin();\ncolor: red; }",
                REJECTED,
                (2, 12),
            ),
            reject_start(
                "@dr: { color: red; }; @import(reference) \"x\";",
                "@dr: { color: red; } @import(reference) \"x\";",
                REJECTED,
                (1, 21),
            ),
            reject_start(
                "a {\n\tcolor: pink // ;\n\t;;\n\ttop: 0;\n}",
                "a {\n\tcolor: pink // ;\n\t;\n\ttop: 0;\n}",
                REJECTED,
                (3, 3),
            ),
        ];
        Tester::new(
            "@stylistic/less/no-extra-semicolons",
            json!([true]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-less")
        .with_fix(true)
        .test();
    }
}
