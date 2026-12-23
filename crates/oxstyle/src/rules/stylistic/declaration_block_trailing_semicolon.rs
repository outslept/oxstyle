//! `@stylistic/declaration-block-trailing-semicolon` - require or disallow a trailing semicolon.

use cow_utils::CowUtils;

use serde_json::Value;

use super::common::{Node, Tree, point, span, tree};
use super::declaration_block_semicolon_newline_after::{
    declaration_semicolon, first_non_comment_child, has_line_comment_before_semicolon,
    has_odd_trailing_backslashes, is_css_whitespace_byte, last_non_comment_child, mask_escapes,
    next_sibling, trailing_css_whitespace_len,
};
use crate::{
    context::LintContext,
    diagnostic::{Edit, Fix},
    rules::CssRule,
};

crate::define_oxstyle_rule! {
    /// Stylelint-stylistic rule `declaration-block-trailing-semicolon`.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/declaration-block-trailing-semicolon/README.md>
    "@stylistic/declaration-block-trailing-semicolon", style, fix = fix;
    #[derive(Debug, Clone, Copy)]
    pub struct StylisticDeclarationBlockTrailingSemicolon {
        always: bool,
        ignore_single_declaration: bool,
    }
}

impl CssRule for StylisticDeclarationBlockTrailingSemicolon {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        let always = match primary?.as_str()? {
            "always" => true,
            "never" => false,
            _ => return None,
        };
        let mut ignore_single_declaration = false;
        if let Some(sec) = secondary
            && !sec.is_null()
        {
            let obj = sec.as_object()?;
            for (key, value) in obj {
                if key != "ignore" {
                    return None;
                }
                let mut apply = |s: &str| -> bool {
                    if s == "single-declaration" {
                        ignore_single_declaration = true;
                        true
                    } else {
                        false
                    }
                };
                match value {
                    Value::String(s) => {
                        if !apply(s) {
                            return None;
                        }
                    }
                    Value::Array(arr) => {
                        for item in arr {
                            if !apply(item.as_str()?) {
                                return None;
                            }
                        }
                    }
                    _ => return None,
                }
            }
        }
        Some(Self {
            always,
            ignore_single_declaration,
        })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        let syntax = ctx.syntax;
        // Only the last non-comment child of a block can need a trailing
        // semicolon; inside inline style roots only declarations are checked.
        for id in 1..tree.nodes.len() {
            let node = &tree.nodes[id];
            let less_leaf = syntax == oxc_css_parser::Syntax::Less
                && node.is_rule()
                && node.open_brace.is_none();
            if node.is_comment() || (!node.semicolon_node && !less_leaf) {
                continue;
            }
            let Some(parent) = node.parent else {
                continue;
            };
            let inline_root = ctx.inline_style_root();
            if parent == 0 && (!inline_root || !node.is_declaration()) {
                continue;
            }
            if parent != 0 && inline_root {
                continue;
            }
            if last_non_comment_child(&tree, parent) != Some(id) {
                continue;
            }
            if self.ignore_single_declaration && first_non_comment_child(&tree, parent) == Some(id)
            {
                continue;
            }
            if self.always {
                self.check_always(ctx, &tree, id, parent, syntax);
            } else {
                self.check_never(ctx, &tree, id, parent, syntax);
            }
        }
    }
}

crate::impl_rule_runner!(StylisticDeclarationBlockTrailingSemicolon, run_once);

impl StylisticDeclarationBlockTrailingSemicolon {
    /// Adds a missing trailing semicolon unless a semicolon already follows the
    /// node, including parser-synthesized ones after comments or in Less.
    fn check_always<'a>(
        &self,
        ctx: &mut LintContext<'a>,
        tree: &Tree<'a>,
        id: usize,
        parent: usize,
        syntax: oxc_css_parser::Syntax,
    ) {
        let node = &tree.nodes[id];
        let source = tree.source;
        if node.open_brace.is_some() {
            let close = node.close_brace.unwrap_or(node.end) as usize;
            if has_code_semicolon_after_block(
                ctx,
                source,
                close + 1,
                tree.nodes[parent].inner_end as usize,
            ) {
                return;
            }
        } else if node.is_declaration() {
            if declaration_semicolon(tree, id, syntax).is_some() {
                return;
            }
            if syntax == oxc_css_parser::Syntax::Less {
                let reads = less_reads_comment(node, source);
                let semis = less_scan_semicolons(
                    source,
                    node.range.end as usize,
                    tree.nodes[parent].inner_end as usize,
                    reads,
                );
                if !semis.is_empty() {
                    return;
                }
            }
        } else if node.has_semicolon {
            return;
        } else if syntax == oxc_css_parser::Syntax::Less {
            let reads = less_reads_comment(node, source);
            let semis = less_scan_semicolons(
                source,
                node.range.end as usize,
                tree.nodes[parent].inner_end as usize,
                reads,
            );
            if !semis.is_empty() {
                return;
            }
        }
        let start = node.start as usize;
        let base_end = node.end as usize;
        let is_custom = node.decl().is_some_and(|d| d.prop.starts_with("--"));
        let is_at_rule = !node.is_declaration();
        let inner_end = tree.nodes[parent].inner_end as usize;
        let mut fixable = true;
        let mut print_end = base_end;

        // A backslash ending a declaration value directly in front of a comment
        // opener ends the declaration at the backslash in PostCSS.
        if syntax != oxc_css_parser::Syntax::Less
            && let Some(raw) = source.get(start..base_end)
            && let Some(pos) = find_backslash_before_comment(raw)
        {
            print_end = start + pos + 1;
        }

        let mut comment_ids: Vec<usize> = Vec::new();
        let mut current = id;
        while let Some(next) = next_sibling(tree, current) {
            let next_node = &tree.nodes[next];
            if !next_node.is_comment() || next_node.start as usize >= inner_end {
                break;
            }
            comment_ids.push(next);
            current = next;
        }
        let mut records: Vec<CommentRecord> = comment_ids
            .iter()
            .map(|&cid| {
                let c = &tree.nodes[cid];
                let end = if syntax == oxc_css_parser::Syntax::Less && c.is_line_comment() {
                    less_line_comment_end(source, c.start as usize, c.range.end as usize)
                } else {
                    c.range.end as usize
                };
                CommentRecord {
                    start: c.start as usize,
                    end,
                    range_end: c.range.end as usize,
                    is_line: c.is_line_comment(),
                }
            })
            .collect();

        // Less can keep a trailing line comment out of the child list.
        if syntax == oxc_css_parser::Syntax::Less && records.is_empty() {
            let mut pos = print_end;
            let bytes = source.as_bytes();
            while pos < inner_end && is_css_whitespace_byte(bytes[pos]) {
                pos += 1;
            }
            if pos + 1 < inner_end && bytes[pos] == b'/' && bytes[pos + 1] == b'/' {
                let end = less_line_comment_end(source, pos, inner_end);
                records.push(CommentRecord {
                    start: pos,
                    end,
                    range_end: inner_end,
                    is_line: true,
                });
            }
        }

        // In Less a custom property whose value is only whitespace keeps that
        // whitespace before the semicolon.
        let mut custom_whitespace_only = false;
        if is_custom && let Some(colon) = source.get(start..base_end).and_then(|t| t.find(':')) {
            let after_colon = source.get(start + colon + 1..inner_end).unwrap_or("");
            if !after_colon.is_empty() && after_colon.bytes().all(is_css_whitespace_byte) {
                custom_whitespace_only = true;
                print_end = inner_end;
            }
        }

        // Custom properties and preprocessor declarations keep trailing comments
        // attached when deciding where the semicolon must go; CSS nested rules
        // do not.
        let has_line_comment = records.iter().any(|r| r.is_line);
        let extend_comments = if is_custom {
            !records.is_empty()
        } else if node.open_brace.is_some() {
            false
        } else if (is_at_rule && syntax != oxc_css_parser::Syntax::Css)
            || (node.is_declaration() && syntax == oxc_css_parser::Syntax::Less)
        {
            !records.is_empty()
        } else {
            false
        };

        let mut warn_end = print_end;
        let mut insertion_end = print_end;
        let mut custom_after_line_comment = false;
        if extend_comments {
            if let Some(last) = records.last() {
                warn_end = last.end;
            }
            if has_line_comment && !is_custom {
                let first_line = records
                    .iter()
                    .find(|r| r.is_line)
                    .expect("has_line_comment guarantees a line comment");
                insertion_end = first_line.start;
            } else if is_custom && has_line_comment {
                let last = records
                    .iter()
                    .rev()
                    .find(|r| r.is_line)
                    .expect("has_line_comment guarantees a line comment");
                insertion_end = after_line_break(source, last.end, inner_end);
                custom_after_line_comment = true;
            } else {
                insertion_end = warn_end;
            }
        } else if is_custom {
            // The `//` comment may sit inside the declaration's own span.
            if let Some(lp) = find_line_comment_start(source.get(start..print_end).unwrap_or(""))
                .map(|i| start + i)
            {
                insertion_end = after_line_break(source, lp + 2, inner_end);
                warn_end = less_line_comment_end(source, lp, inner_end);
                custom_after_line_comment = true;
            }
        }
        if is_custom && has_line_comment {
            // Ensure a line comment kept in the node's own text puts the
            // semicolon after its closing break.
            if let Some(lp) = find_line_comment_start(source.get(start..warn_end).unwrap_or(""))
                .map(|i| start + i)
            {
                insertion_end = after_line_break(source, lp + 2, inner_end);
                custom_after_line_comment = true;
            }
        }
        if syntax == oxc_css_parser::Syntax::Less
            && has_line_comment
            && records.iter().any(|r| {
                r.range_end > r.end
                    && source
                        .get(r.end..r.range_end)
                        .is_some_and(|tail| tail.starts_with('\r') && !tail.starts_with("\r\n"))
            })
            && !is_custom
        {
            fixable = false;
        }
        if node.open_brace.is_some() && node.is_declaration() {
            fixable = false;
        }

        let warn_slice = source.get(start..warn_end).unwrap_or("");
        let warn_trimmed = warn_slice.trim_end_matches(|c: char| is_css_whitespace_char(c));
        let warning_pos = start + warn_trimmed.len().saturating_sub(1);

        let insert_end = insertion_end.min(inner_end);
        let insert_slice = source.get(start..insert_end).unwrap_or("");
        let insert_masked = mask_escapes(insert_slice);
        let insert_trimmed_len = if custom_whitespace_only || custom_after_line_comment {
            0
        } else {
            insert_masked
                .as_bytes()
                .iter()
                .rev()
                .take_while(|b| is_css_whitespace_byte(**b))
                .count()
        };
        let insert_pos = insert_end - insert_trimmed_len;
        let code_masked = &insert_masked[..insert_masked.len() - insert_trimmed_len];
        if has_odd_trailing_backslashes(code_masked) {
            fixable = false;
        }
        let fix = fixable.then(|| Fix::single(span(insert_pos, insert_pos), ";"));
        ctx.report_with_fix(
            Self::NAME,
            point(warning_pos),
            "Expected a trailing semicolon",
            fix,
        );
    }

    /// Reports and removes trailing semicolons, including synthetic ones and
    /// semicolons separated from a block by comments or whitespace.
    fn check_never<'a>(
        &self,
        ctx: &mut LintContext<'a>,
        tree: &Tree<'a>,
        id: usize,
        parent: usize,
        syntax: oxc_css_parser::Syntax,
    ) {
        let node = &tree.nodes[id];
        let source = tree.source;
        let inner_end = tree.nodes[parent].inner_end as usize;
        if node.open_brace.is_some() {
            let close = node.close_brace.unwrap_or(node.end) as usize;
            let semis = code_semicolons(ctx, source, close + 1, inner_end);
            if semis.is_empty() {
                return;
            }
            let last = *semis.last().unwrap_or(&0);
            let edits: Vec<Edit> = semis
                .into_iter()
                .map(|pos| Edit::delete(span(pos, pos + 1)))
                .collect();
            let fix = (!edits.is_empty()).then(|| Fix::from_edits(edits));
            ctx.report_with_fix(
                Self::NAME,
                point(last),
                "Unexpected trailing semicolon",
                fix,
            );
            return;
        }
        let mut own_pos: Option<usize> = None;
        let mut own_synthetic = false;
        if syntax == oxc_css_parser::Syntax::Less
            && node.is_rule()
            && node.open_brace.is_none()
            && !node.has_semicolon
        {
            let reads = less_reads_comment(node, source);
            let semis = less_scan_semicolons(source, node.range.end as usize, inner_end, reads);
            if semis.is_empty() {
                return;
            }
            let last = *semis.last().unwrap_or(&0);
            let mut edits: Vec<Edit> = semis
                .into_iter()
                .map(|pos| Edit::delete(span(pos, pos + 1)))
                .collect();
            let fixable = !less_requires_trailing(tree, node, id, source);
            if !fixable {
                edits.clear();
            }
            let fix = if !fixable || edits.is_empty() {
                None
            } else {
                Some(Fix::from_edits(edits.clone()))
            };
            ctx.report_with_fix(
                Self::NAME,
                point(last),
                "Unexpected trailing semicolon",
                fix,
            );
            return;
        }
        if node.has_semicolon {
            own_pos = Some(node.range.end as usize - 1);
        } else if node.is_declaration()
            && let Some(info) = declaration_semicolon(tree, id, syntax)
            && info.synthetic
        {
            own_pos = Some(info.pos);
            own_synthetic = true;
        }
        let tail_start = if own_synthetic {
            match own_pos {
                Some(pos) => pos + 1,
                None => node.range.end as usize,
            }
        } else {
            node.range.end as usize
        };
        let tail = if syntax == oxc_css_parser::Syntax::Less {
            let reads = less_reads_comment(node, source);
            less_scan_semicolons(source, tail_start, inner_end, reads)
        } else {
            code_semicolons(ctx, source, tail_start, inner_end)
        };
        if own_pos.is_none() && tail.is_empty() {
            return;
        }
        if syntax == oxc_css_parser::Syntax::Less
            && tail.is_empty()
            && let Some(pos) = own_pos
            && less_bare_cr_followed_by_code(source, pos + 1, inner_end)
        {
            return;
        }
        let last = tail.last().copied().or(own_pos).unwrap_or(0);
        let mut edits: Vec<Edit> = Vec::new();
        for pos in &tail {
            edits.push(Edit::delete(span(*pos, *pos + 1)));
        }
        let mut fixable = true;
        if let Some(pos) = own_pos {
            if own_synthetic {
                if syntax == oxc_css_parser::Syntax::Scss {
                    edits.push(scss_semicolon_behind_comment_edit(
                        source,
                        pos,
                        inner_end.min(source.len()),
                    ));
                } else if syntax == oxc_css_parser::Syntax::Less {
                    fixable = false;
                } else {
                    edits.push(Edit::delete(span(pos, pos + 1)));
                }
            } else {
                let before = source.get(node.start as usize..pos).unwrap_or("");
                let masked = mask_escapes(before);
                let run_len = trailing_css_whitespace_len(before);
                let code_masked = &masked[..masked.len() - run_len];
                let run = &before[before.len() - run_len..];
                let next_char = source[after_char_index(source, pos + 1)..].chars().next();
                if has_odd_trailing_backslashes(code_masked) {
                    let standing = run.chars().next();
                    if standing != next_char {
                        fixable = false;
                    }
                }
                if syntax == oxc_css_parser::Syntax::Scss
                    && has_line_comment_before_semicolon(source, node.start as usize, pos, true)
                {
                    edits.push(scss_semicolon_behind_comment_edit(
                        source,
                        pos,
                        inner_end.min(source.len()),
                    ));
                } else {
                    edits.push(Edit::delete(span(pos - run_len, pos + 1)));
                }
            }
        }
        if fixable {
            match syntax {
                oxc_css_parser::Syntax::Less => {
                    if less_requires_trailing(tree, node, id, source) {
                        fixable = false;
                    }
                }
                oxc_css_parser::Syntax::Scss if scss_requires_trailing(tree, id) => {
                    fixable = false;
                }
                _ => {}
            }
        }
        let fix = if !fixable || edits.is_empty() {
            None
        } else {
            Some(Fix::from_edits(edits))
        };
        ctx.report_with_fix(
            Self::NAME,
            point(last),
            "Unexpected trailing semicolon",
            fix,
        );
    }
}

// A comment preceding the declaration; `range_end` is the AST span end, which
// for Less line comments can include the closing line break beyond `end`.
struct CommentRecord {
    start: usize,
    end: usize,
    range_end: usize,
    is_line: bool,
}

// Delete a synthetic semicolon behind a same-line comment; when it occupies the
// line alone, remove the whole line including its ending.
fn scss_semicolon_behind_comment_edit(source: &str, pos: usize, inner_end: usize) -> Edit {
    let line_start = source[..pos].rfind('\n').map_or(0, |i| i + 1);
    let before_on_line = &source[line_start..pos];
    let after = &source[pos + 1..inner_end];
    let next_nl = if after.starts_with("\r\n") {
        Some(2)
    } else if after.starts_with('\n') {
        Some(1)
    } else {
        None
    };
    if before_on_line.bytes().all(|b| b == b' ' || b == b'\t')
        && let Some(nl_len) = next_nl
    {
        Edit::delete(span(line_start, pos + 1 + nl_len))
    } else {
        Edit::delete(span(pos, pos + 1))
    }
}

fn after_char_index(source: &str, mut index: usize) -> usize {
    index = index.min(source.len());
    while index < source.len() && !source.is_char_boundary(index) {
        index += 1;
    }
    index
}

fn is_css_whitespace_char(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0c')
}

fn find_backslash_before_comment(raw: &str) -> Option<usize> {
    let bytes = raw.as_bytes();
    let mut i = 0;
    while i + 2 < bytes.len() {
        if bytes[i] == b'\\' && bytes[i + 1] == b'/' && matches!(bytes[i + 2], b'/' | b'*') {
            let mut slashes = 0;
            let mut j = i + 1;
            while j > 0 && bytes[j - 1] == b'\\' {
                slashes += 1;
                j -= 1;
            }
            if slashes % 2 == 1 {
                return Some(i);
            }
        }
        i += 1;
    }
    None
}

fn less_bare_cr_followed_by_code(source: &str, start: usize, end: usize) -> bool {
    let bytes = source.as_bytes();
    let end = end.min(bytes.len());
    let mut i = start.min(end);
    while i < end {
        let b = bytes[i];
        if is_css_whitespace_byte(b) {
            i += 1;
            continue;
        }
        if b == b'/' && i + 1 < end && bytes[i + 1] == b'*' {
            if let Some(rel) = source[i + 2..end].find("*/") {
                i += 2 + rel + 2;
                continue;
            }
            return false;
        }
        if b == b'/' && i + 1 < end && bytes[i + 1] == b'/' {
            let mut j = i + 2;
            while j < end && bytes[j] != b'\r' && bytes[j] != b'\n' {
                j += 1;
            }
            if j >= end {
                return false;
            }
            if bytes[j] == b'\r' {
                let mut k = j + 1;
                while k < end && is_css_whitespace_byte(bytes[k]) {
                    k += 1;
                }
                if k < end {
                    let next = bytes[k];
                    let next_comment = next == b'/'
                        && k + 1 < end
                        && (bytes[k + 1] == b'/' || bytes[k + 1] == b'*');
                    if !next_comment && next != b';' && next != b'}' {
                        return true;
                    }
                    if next_comment {
                        i = k;
                        continue;
                    }
                }
            }
            i = j + 1;
            continue;
        }
        return false;
    }
    false
}

fn less_line_comment_end(source: &str, start: usize, limit: usize) -> usize {
    let bytes = source.as_bytes();
    let mut i = (start + 2).min(limit).min(bytes.len());
    let end = limit.min(bytes.len());
    while i < end {
        if bytes[i] == b'\n' || bytes[i] == b'\r' {
            return i;
        }
        i += 1;
    }
    end
}

fn after_line_break(source: &str, start: usize, limit: usize) -> usize {
    let bytes = source.as_bytes();
    let mut i = start.min(limit).min(bytes.len());
    let end = limit.min(bytes.len());
    while i < end {
        match bytes[i] {
            b'\r' => {
                i += 1;
                if i < end && bytes[i] == b'\n' {
                    i += 1;
                }
                return i;
            }
            b'\n' => return i + 1,
            _ => i += 1,
        }
    }
    limit
}

fn find_line_comment_start(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut i = 0;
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
            b'/' if i + 1 < bytes.len() && bytes[i + 1] == b'*' => {
                if let Some(rel) = text[i + 2..].find("*/") {
                    i += 2 + rel + 2;
                    continue;
                }
                return None;
            }
            b'/' if i + 1 < bytes.len() && bytes[i + 1] == b'/' => return Some(i),
            _ => {}
        }
        i += 1;
    }
    None
}

fn less_scan_semicolons(source: &str, start: usize, end: usize, reads_comment: bool) -> Vec<usize> {
    let bytes = source.as_bytes();
    let mut out = Vec::new();
    let mut i = start.min(bytes.len());
    let end = end.min(bytes.len());
    while i < end {
        let b = bytes[i];
        if b == b'/' && i + 1 < end && bytes[i + 1] == b'*' {
            if let Some(rel) = source[i + 2..end].find("*/") {
                i += 2 + rel + 2;
                continue;
            }
            break;
        }
        if b == b'/' && i + 1 < end && bytes[i + 1] == b'/' {
            let mut j = i + 2;
            while j < end && bytes[j] != b'\r' && bytes[j] != b'\n' {
                j += 1;
            }
            if !reads_comment && let Some(rel) = source[i + 2..j].find(';') {
                out.push(i + 2 + rel);
            }
            if j < end && bytes[j] == b'\r' {
                i = j + 1;
                if i < end && bytes[i] == b'\n' {
                    i += 1;
                }
            } else if j < end {
                i = j + 1;
            } else {
                i = j;
            }
            continue;
        }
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
        if b == b';' {
            out.push(i);
        }
        i += 1;
    }
    out
}

fn blank_comments(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            if let Some(rel) = text[i + 2..].find("*/") {
                i += 2 + rel + 2;
                out.push(b' ');
                continue;
            }
            break;
        }
        if bytes[i] == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            let mut j = i + 2;
            while j < bytes.len() && bytes[j] != b'\n' && bytes[j] != b'\r' {
                j += 1;
            }
            i = j;
            out.push(b' ');
            continue;
        }
        if bytes[i] == b'"' || bytes[i] == b'\'' {
            let q = bytes[i];
            let start = i;
            i += 1;
            while i < bytes.len() {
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
            out.extend_from_slice(&bytes[start..i.min(bytes.len())]);
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_default()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LessLeafKind {
    Declaration { custom: bool },
    MixinCall,
    DetachedCall,
    AtRule,
}

fn less_leaf_kind(node: &Node<'_>, source: &str) -> LessLeafKind {
    if node.is_declaration() {
        return LessLeafKind::Declaration {
            custom: node.decl().is_some_and(|d| d.prop.starts_with("--")),
        };
    }
    if node.is_at_rule()
        && let Some(at_rule) = node.at_rule()
    {
        if at_rule.is_mixin {
            return LessLeafKind::MixinCall;
        }
        // The parser splits `@name()[lookup]` into a name ending in `(`
        // and a params run starting with `)`, so read the raw call shape.
        if !at_rule.has_block
            && !at_rule.is_variable
            && node
                .text
                .trim()
                .strip_prefix('@')
                .and_then(|rest| {
                    let name_end = rest
                        .bytes()
                        .position(|b| !(b.is_ascii_alphanumeric() || b == b'_' || b == b'-'))
                        .unwrap_or(rest.len());
                    let name = &rest[..name_end];
                    let tail = &rest[name_end..];
                    (!name.is_empty() && tail.starts_with("()")).then_some(())
                })
                .is_some()
        {
            return LessLeafKind::DetachedCall;
        }
        if at_rule.is_variable {
            return LessLeafKind::AtRule;
        }
        let lower = at_rule.name.cow_to_ascii_lowercase();
        if matches!(lower.as_ref(), "extend" | "layer" | "import" | "plugin") {
            return LessLeafKind::AtRule;
        }
        return LessLeafKind::AtRule;
    }
    let text = source
        .get(node.start as usize..node.end as usize)
        .unwrap_or("")
        .trim();
    if text.starts_with('.') || text.starts_with('#') {
        return LessLeafKind::MixinCall;
    }
    if let Some(rest) = text.strip_prefix('@') {
        let name_end = rest
            .bytes()
            .position(|b| !(b.is_ascii_alphanumeric() || b == b'_' || b == b'-'))
            .unwrap_or(rest.len());
        let name = &rest[..name_end];
        let tail = &rest[name_end..];
        if !name.is_empty() && tail.starts_with("()") {
            return LessLeafKind::DetachedCall;
        }
        return LessLeafKind::AtRule;
    }
    LessLeafKind::AtRule
}

fn less_reads_comment(node: &Node<'_>, source: &str) -> bool {
    match less_leaf_kind(node, source) {
        LessLeafKind::Declaration { custom: false } => true,
        LessLeafKind::Declaration { custom: true } => {
            let start = node.start as usize;
            let end = node.end as usize;
            let text = source.get(start..end).unwrap_or("");
            let Some(colon) = text.find(':') else {
                return false;
            };
            let value = blank_comments(&text[colon + 1..]);
            let value = value.trim_matches(|c: char| is_css_whitespace_char(c));
            is_bare_entity(value) || is_balanced_call(value)
        }
        LessLeafKind::MixinCall | LessLeafKind::DetachedCall => true,
        LessLeafKind::AtRule => false,
    }
}

fn is_bare_entity(value: &str) -> bool {
    if value.is_empty() {
        return false;
    }
    if value
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return true;
    }
    if (value.starts_with('"') && value.ends_with('"') && value.len() >= 2)
        || (value.starts_with('\'') && value.ends_with('\'') && value.len() >= 2)
    {
        return true;
    }
    value.starts_with('[')
        && value.ends_with(']')
        && !value[1..value.len() - 1].contains(['[', ']'])
}

fn is_balanced_call(value: &str) -> bool {
    let Some(open) = value.find('(') else {
        return false;
    };
    if open == 0 || !value.ends_with(')') {
        return false;
    }
    if !value[..open]
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return false;
    }
    let bytes = value.as_bytes();
    let mut depth = 0usize;
    let mut i = open;
    let mut quote: Option<u8> = None;
    while i + 1 < bytes.len() {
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
            b'(' => depth += 1,
            b')' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return i == bytes.len() - 1;
                }
            }
            _ => {}
        }
        i += 1;
    }
    false
}

fn spells_no_value(node: &Node<'_>, source: &str) -> bool {
    let start = node.start as usize;
    let end = node.end as usize;
    let text = source.get(start..end).unwrap_or("");
    let Some(colon) = text.find(':') else {
        return true;
    };
    let value = blank_comments(&text[colon + 1..]);
    value
        .trim_matches(|c: char| is_css_whitespace_char(c))
        .is_empty()
}

fn has_line_comment_sibling(tree: &Tree<'_>, id: usize) -> bool {
    let mut current = id;
    while let Some(next) = next_sibling(tree, current) {
        if tree.nodes[next].is_line_comment() {
            return true;
        }
        current = next;
    }
    false
}

fn less_requires_trailing(tree: &Tree<'_>, node: &Node<'_>, id: usize, source: &str) -> bool {
    if node.open_brace.is_some() {
        return false;
    }
    match less_leaf_kind(node, source) {
        LessLeafKind::Declaration { custom: false } => true,
        LessLeafKind::Declaration { custom: true } => {
            if spells_no_value(node, source) {
                return true;
            }
            has_line_comment_sibling(tree, id) && less_reads_comment(node, source)
        }
        LessLeafKind::MixinCall | LessLeafKind::DetachedCall => has_line_comment_sibling(tree, id),
        LessLeafKind::AtRule => true,
    }
}

fn scss_requires_trailing(tree: &Tree<'_>, id: usize) -> bool {
    let node = &tree.nodes[id];
    if node.open_brace.is_some() {
        return false;
    }
    let mut any = false;
    let mut has_block_comment = false;
    let mut current = id;
    while let Some(next) = next_sibling(tree, current) {
        let sibling = &tree.nodes[next];
        if !sibling.is_comment() {
            return false;
        }
        any = true;
        if !sibling.is_line_comment() {
            has_block_comment = true;
        }
        current = next;
    }
    if !any {
        return false;
    }
    if node.is_declaration() {
        return node.decl().is_some_and(|d| d.prop.starts_with("--"));
    }
    node.is_at_rule() && has_block_comment
}

fn has_code_semicolon_after_block(
    ctx: &LintContext<'_>,
    source: &str,
    start: usize,
    end: usize,
) -> bool {
    !code_semicolons(ctx, source, start, end).is_empty()
}

fn code_semicolons(ctx: &LintContext<'_>, source: &str, start: usize, end: usize) -> Vec<usize> {
    let bytes = source.as_bytes();
    let mut out = Vec::new();
    let start = start.min(bytes.len());
    let end = end.min(bytes.len());
    let mut i = start;
    let comments = ctx.comments;
    while i < end {
        let b = bytes[i];
        if b == b'/' && i + 1 < end && bytes[i + 1] == b'*' {
            if let Some(rel) = source[i + 2..end].find("*/") {
                i += 2 + rel + 2;
                continue;
            }
            break;
        }
        if b == b'/' && i + 1 < end && bytes[i + 1] == b'/' {
            i += 2;
            while i < end && bytes[i] != b'\n' && bytes[i] != b'\r' {
                i += 1;
            }
            continue;
        }
        if b == b';' && !comment_contains(comments, i) {
            out.push(i);
        }
        i += 1;
    }
    out
}

fn comment_contains(comments: &[oxc_css_parser::token::Comment<'_>], pos: usize) -> bool {
    let pos = pos as u32;
    let idx = comments.partition_point(|c| c.span.start <= pos);
    idx > 0 && comments[idx - 1].span.end > pos
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::StylisticDeclarationBlockTrailingSemicolon;
    use crate::tester::{Tester, reject, reject_messages, reject_start};

    const NAME: &str = StylisticDeclarationBlockTrailingSemicolon::NAME;

    const EXPECTED: &str = "Expected a trailing semicolon";
    const REJECTED: &str = "Unexpected trailing semicolon";

    #[test]
    fn stylelint_always() {
        let pass: &[&str] = &[
            "a { color: pink; }",
            "a { background: orange; color: pink; }",
            "a { &:hover { color: pink; }}",
            "a { color: red; &:hover { color: pink; }}",
            "a { color: pink; /* keep me */ }",
            "a { /* keep me */ }",
            "a { color: red; &:hover { color: pink; } /* keep me */ }",
            "color: pink",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start("a { color: pink }", "a { color: pink; }", EXPECTED, (1, 15)),
            reject_start(
                "a { background: orange; color: pink }",
                "a { background: orange; color: pink; }",
                EXPECTED,
                (1, 35),
            ),
            reject_start(
                "a { color: pink // c }",
                "a { color: pink // c; }",
                EXPECTED,
                (1, 20),
            ),
            reject_start(
                "a { &:hover { color: pink }}",
                "a { &:hover { color: pink; }}",
                EXPECTED,
                (1, 25),
            ),
            reject_start(
                "a { color: red; &:hover { color: pink }}",
                "a { color: red; &:hover { color: pink; }}",
                EXPECTED,
                (1, 37),
            ),
            reject_start(
                "a { color: pink /* keep me */ }",
                "a { color: pink; /* keep me */ }",
                EXPECTED,
                (1, 15),
            ),
            reject_start(
                "a { color: pink /* keep me */ /* and me */ }",
                "a { color: pink; /* keep me */ /* and me */ }",
                EXPECTED,
                (1, 15),
            ),
            reject_start(
                "a { /* keep me */ color: pink /* and me */ }",
                "a { /* keep me */ color: pink; /* and me */ }",
                EXPECTED,
                (1, 29),
            ),
            reject_start(
                "a { color: /* keep me */ }",
                "a { color:; /* keep me */ }",
                EXPECTED,
                (1, 10),
            ),
            reject_start("a { color: red \\\n}", None, EXPECTED, (1, 16)),
            reject_start("a { color: red \\/* c */ }", None, EXPECTED, (1, 16)),
            reject_start("a { @extend .b \\\n}", None, EXPECTED, (1, 16)),
            reject_start(
                "a { color: red \\\\\n}",
                "a { color: red \\\\;\n}",
                EXPECTED,
                (1, 17),
            ),
            reject_start("a { --b: red \\ }", "a { --b: red \\ ;}", EXPECTED, (1, 14)),
            reject_start(
                "a {\n\t--b: red\n}",
                "a {\n\t--b: red;\n}",
                EXPECTED,
                (2, 9),
            ),
            reject_start(
                "a { --b: red !important }",
                "a { --b: red !important; }",
                EXPECTED,
                (1, 23),
            ),
            reject_start(
                "a { --b: red /*c*/ }",
                "a { --b: red /*c*/; }",
                EXPECTED,
                (1, 18),
            ),
        ];
        Tester::new(NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_always_ignore_single_declaration() {
        let pass: &[&str] = &[
            "a { color: pink }",
            "a { color: pink; }",
            "@keyframes foo { from { top: 0px } to { top: 1px; } }",
            "a { color: pink /* keep me */ }",
            "a { /* keep me */ color: pink }",
            "a { /* keep me */ color: pink /* keep me too */ }",
            "a { @include foo }",
            "a { /* keep me */ @include foo }",
            "a { /* keep me */ --custom: pink }",
            "/* keep me */ color: pink",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a { background: orange; color: pink }",
                "a { background: orange; color: pink; }",
                EXPECTED,
                (1, 35),
            ),
            reject_start(
                "a { /* keep me */ background: orange; color: pink }",
                "a { /* keep me */ background: orange; color: pink; }",
                EXPECTED,
                (1, 49),
            ),
            reject_start(
                "a { @include foo; color: pink }",
                "a { @include foo; color: pink; }",
                EXPECTED,
                (1, 29),
            ),
            reject_start(
                "a { color: pink; @include foo }",
                "a { color: pink; @include foo; }",
                EXPECTED,
                (1, 29),
            ),
            reject_start(
                "a { b { top: 0; } color: pink }",
                "a { b { top: 0; } color: pink; }",
                EXPECTED,
                (1, 29),
            ),
        ];
        Tester::new(
            NAME,
            json!(["always", { "ignore": "single-declaration" }]),
            pass,
            fail,
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn stylelint_never_ignore_single_declaration() {
        let pass: &[&str] = &[
            "a { color: pink }",
            "a { color: pink; }",
            "@keyframes foo { from { top: 0px } to { top: 1px; } }",
            "a { color: pink; /* keep me */ }",
            "a { /* keep me */ color: pink; }",
            "a { /* keep me */ color: pink; /* keep me too */ }",
            "a { /* keep me */ --custom: pink; }",
            "/* keep me */ color: pink;",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[reject_start(
            "a { /* keep me */ background: orange; color: pink; }",
            "a { /* keep me */ background: orange; color: pink }",
            REJECTED,
            (1, 50),
        )];
        Tester::new(
            NAME,
            json!(["never", { "ignore": ["single-declaration"] }]),
            pass,
            fail,
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn stylelint_never() {
        let pass: &[&str] = &[
            "a { color: pink }",
            "a { background: orange; color: pink }",
            "a { color: pink /* keep me */ }",
            "a { color: red; &:hover { color: pink } /* keep me */ }",
            "a { color: pink /* ; */ }",
            "color: pink;",
            "a { @content }",
            "a {\n\t@content\n}",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start("a { b: c\\\n; }", None, REJECTED, (2, 1)),
            reject_start("a { b: c\\\n;\n}", "a { b: c\\\n}", REJECTED, (2, 1)),
            reject_start(
                "a { color: red\\ ; }",
                "a { color: red\\  }",
                REJECTED,
                (1, 17),
            ),
            reject_start("a { color: pink; }", "a { color: pink }", REJECTED, (1, 16)),
            reject_start("a { b: c ; }", "a { b: c }", REJECTED, (1, 10)),
            reject_start("a {\n\tb: c\n\t;\n}", "a {\n\tb: c\n}", REJECTED, (3, 2)),
            reject_start(
                "a { b: c !important ; }",
                "a { b: c !important }",
                REJECTED,
                (1, 21),
            ),
            reject_start("a { --a: ; }", "a { --a: }", REJECTED, (1, 10)),
            reject_start("a { @foo bar ; }", "a { @foo bar }", REJECTED, (1, 14)),
            reject_start(
                "a { background: orange; color: pink; }",
                "a { background: orange; color: pink }",
                REJECTED,
                (1, 36),
            ),
            reject_start(
                "a { color: pink; /* keep me */ }",
                "a { color: pink /* keep me */ }",
                REJECTED,
                (1, 16),
            ),
            reject_start(
                "a { color: pink; /* keep me */ /* and me */ }",
                "a { color: pink /* keep me */ /* and me */ }",
                REJECTED,
                (1, 16),
            ),
            reject_start(
                "x {\n\ta {\n\t\tb: c;\n\t\t;\n\t}\n\n\t;\n}",
                "x {\n\ta {\n\t\tb: c\n\t\t\n\t}\n\n\t;\n}",
                REJECTED,
                (4, 3),
            ),
            reject_start(
                "a { --x: pink; /* keep me */ }",
                "a { --x: pink /* keep me */ }",
                REJECTED,
                (1, 14),
            ),
            reject_start(
                "a { --x: pink !important; /* keep me */ }",
                "a { --x: pink !important /* keep me */ }",
                REJECTED,
                (1, 25),
            ),
            reject_start(
                "a { @include x; /* keep me */ }",
                "a { @include x /* keep me */ }",
                REJECTED,
                (1, 15),
            ),
            reject_start(
                "a { color: pink;; }",
                "a { color: pink }",
                REJECTED,
                (1, 17),
            ),
            reject_start(
                "a { color: pink; ; }",
                "a { color: pink  }",
                REJECTED,
                (1, 18),
            ),
            reject_start(
                "a { color: pink; /* keep me */; }",
                "a { color: pink /* keep me */ }",
                REJECTED,
                (1, 31),
            ),
            reject_start(
                "a { color: pink;; /* keep me */ }",
                "a { color: pink /* keep me */ }",
                REJECTED,
                (1, 17),
            ),
            reject_start(
                "a {\n\tcolor: pink;\n\t;\n}",
                "a {\n\tcolor: pink\n\t\n}",
                REJECTED,
                (3, 2),
            ),
            reject_start("a { --x: pink;; }", "a { --x: pink }", REJECTED, (1, 15)),
            reject_start(
                "a { --x: pink;; /* keep me */ }",
                "a { --x: pink /* keep me */ }",
                REJECTED,
                (1, 15),
            ),
            reject_start(
                "a { color: pink; /* ; */; }",
                "a { color: pink /* ; */ }",
                REJECTED,
                (1, 25),
            ),
            reject_start(
                "a { &:hover { color: pink;; }; }",
                "a { &:hover { color: pink }; }",
                REJECTED,
                (1, 27),
            ),
            reject_start("a { @whatever x; }", "a { @whatever x }", REJECTED, (1, 16)),
        ];
        Tester::new(NAME, json!(["never"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_always_html() {
        let pass: &[&str] = &[
            "<div style=\"@import 'a'\">x</div>",
            "<div style=\"@import 'a'  /* keep me */\">x</div>",
            "<div style=\"@media x { a { color: red } }\">x</div>",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[reject_start(
            "<div style=\" color: pink \">x</div>",
            "<div style=\" color: pink; \">x</div>",
            EXPECTED,
            (1, 24),
        )];
        Tester::new(NAME, json!(["always"]), pass, fail)
            .with_custom_syntax("postcss-html")
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_never_html() {
        let pass: &[&str] = &[
            "<div style=\"@import 'a';\">x</div>",
            "<div style=\"@import 'a';  /* keep me */\">x</div>",
            "<div style=\"@media x { a { color: red } };\">x</div>",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "<div style=\"color: pink;\">x</div>",
                "<div style=\"color: pink\">x</div>",
                REJECTED,
                (1, 24),
            ),
            reject_start(
                "<div style=\"color: pink;;\">x</div>",
                "<div style=\"color: pink\">x</div>",
                REJECTED,
                (1, 25),
            ),
        ];
        Tester::new(NAME, json!(["never"]), pass, fail)
            .with_custom_syntax("postcss-html")
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_always_ignore_single_declaration_html() {
        let pass: &[&str] = &["<div style=\"/* keep me */ color: pink\">x</div>"];
        let fail: &[crate::tester::FailCase<'_>] = &[reject_start(
            "<div style=\"/* keep me */ background: orange; color: pink\">x</div>",
            "<div style=\"/* keep me */ background: orange; color: pink;\">x</div>",
            EXPECTED,
            (1, 57),
        )];
        Tester::new(
            NAME,
            json!(["always", { "ignore": ["single-declaration"] }]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-html")
        .with_fix(true)
        .test();
    }

    #[test]
    fn stylelint_never_ignore_single_declaration_html() {
        let pass: &[&str] = &["<div style=\"/* keep me */ color: pink;\">x</div>"];
        let fail: &[crate::tester::FailCase<'_>] = &[reject_start(
            "<div style=\"/* keep me */ background: orange; color: pink;\">x</div>",
            "<div style=\"/* keep me */ background: orange; color: pink\">x</div>",
            REJECTED,
            (1, 58),
        )];
        Tester::new(
            NAME,
            json!(["never", { "ignore": ["single-declaration"] }]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-html")
        .with_fix(true)
        .test();
    }

    #[test]
    fn stylelint_always_scss() {
        let pass: &[&str] = &[
            "a { font: 12px { family: serif; }; }",
            "a {\n\tfont: 12px {\n\t\tfamily: serif;\n\t};\n}",
            "a { @includes foo; }",
            "a { @foo { color: pink; } }",
            "a { @includes foo /* keep me */; }",
            "a { color: pink; /* keep me */ }",
            "a { color: red; &:hover { color: pink; } /* keep me */ }",
            "$var: pink",
            "$var: pink /* keep me */",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a { @includes foo }",
                "a { @includes foo; }",
                EXPECTED,
                (1, 17),
            ),
            reject_start(
                "a { @foo { color: pink } }",
                "a { @foo { color: pink; } }",
                EXPECTED,
                (1, 22),
            ),
            reject_start(
                "a { @includes foo /* keep me */ }",
                "a { @includes foo /* keep me */; }",
                EXPECTED,
                (1, 31),
            ),
            reject_start(
                "a { color: pink /* keep me */ }",
                "a { color: pink; /* keep me */ }",
                EXPECTED,
                (1, 15),
            ),
            reject_start(
                "a { @includes foo /* https://foo.bar/ */ }",
                "a { @includes foo /* https://foo.bar/ */; }",
                EXPECTED,
                (1, 40),
            ),
            reject_start(
                "a {\n\t@includes foo\n}",
                "a {\n\t@includes foo;\n}",
                EXPECTED,
                (2, 14),
            ),
            reject_start(
                "a {\n\t@includes foo /* keep me */\n}",
                "a {\n\t@includes foo /* keep me */;\n}",
                EXPECTED,
                (2, 28),
            ),
            reject_start(
                "a {\r\n\t@includes foo\r\n}",
                "a {\r\n\t@includes foo;\r\n}",
                EXPECTED,
                (2, 14),
            ),
            reject_start(
                "a {\n\t@includes foo // keep me\n}",
                "a {\n\t@includes foo; // keep me\n}",
                EXPECTED,
                (2, 25),
            ),
            reject_start(
                "a {\n\t@includes foo\n\t// keep me\n}",
                "a {\n\t@includes foo;\n\t// keep me\n}",
                EXPECTED,
                (3, 11),
            ),
            reject_start(
                "a {\n\tcolor: pink // keep me\n}",
                "a {\n\tcolor: pink; // keep me\n}",
                EXPECTED,
                (2, 12),
            ),
            reject_start(
                "a {\n\t--x: pink // keep me\n}",
                "a {\n\t--x: pink // keep me\n;}",
                EXPECTED,
                (2, 21),
            ),
            reject_start(
                "a {\n\t--x: pink !important // keep me\n}",
                "a {\n\t--x: pink !important // keep me\n;}",
                EXPECTED,
                (2, 32),
            ),
            reject_start(
                "a {\n\tfont: 12px\n\t{ family: serif; }\n}",
                None,
                EXPECTED,
                (3, 19),
            ),
            reject_start(
                "a {\n\tfont: 12px /* keep me */\n\t{ family: serif; }\n}",
                None,
                EXPECTED,
                (3, 19),
            ),
            reject_start(
                "a {\n\tfont: 12px // keep me\n\t{ family: serif; }\n}",
                None,
                EXPECTED,
                (3, 19),
            ),
            reject_start("a { color: red \\// c\n}", None, EXPECTED, (1, 16)),
            reject_start("a { @foo\\\n}", None, EXPECTED, (1, 9)),
            reject_start(
                "a { --b: red // c\n}",
                "a { --b: red // c\n;}",
                EXPECTED,
                (1, 17),
            ),
        ];
        Tester::new(
            "@stylistic/scss/declaration-block-trailing-semicolon",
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
        let pass: &[&str] = &[
            "a { @includes foo }",
            "a { @content }",
            "a { @foo { color: pink } }",
            "a { color: pink /* keep me */ }",
            "a { color: red; &:hover { color: pink } /* keep me */ }",
            "$var: pink;",
            "$var: pink; /* keep me */",
            "$m: (a: 1, b: 2);",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a { b: url($a #{c // it's\n}) // d, e\n; }",
                "a { b: url($a #{c // it's\n}) // d, e\n }",
                REJECTED,
                (3, 1),
            ),
            reject_start(
                "a { @includes foo; }",
                "a { @includes foo }",
                REJECTED,
                (1, 18),
            ),
            reject_start(
                "a { @foo { color: pink; } }",
                "a { @foo { color: pink } }",
                REJECTED,
                (1, 23),
            ),
            reject_start(
                "a { @includes foo /* keep me */; }",
                "a { @includes foo /* keep me */ }",
                REJECTED,
                (1, 32),
            ),
            reject_start(
                "a { color: pink; /* keep me */ }",
                "a { color: pink /* keep me */ }",
                REJECTED,
                (1, 16),
            ),
            reject_start(
                "a {\n\t@includes foo;\n\t/* keep me */\n}",
                None,
                REJECTED,
                (2, 15),
            ),
            reject_start(
                "a {\n\tcolor: pink; // keep me\n}",
                "a {\n\tcolor: pink // keep me\n}",
                REJECTED,
                (2, 13),
            ),
            reject_start(
                "a { color: pink \\// keep me\n; }",
                "a { color: pink \\// keep me\n }",
                REJECTED,
                (2, 1),
            ),
            reject_start(
                "a { color: pink; }\n$var: pink;",
                "a { color: pink }\n$var: pink;",
                REJECTED,
                (1, 16),
            ),
            reject_start(
                "a { color: pink;; }",
                "a { color: pink }",
                REJECTED,
                (1, 17),
            ),
            reject_start(
                "a {\n\tcolor: pink;; // keep me\n}",
                "a {\n\tcolor: pink // keep me\n}",
                REJECTED,
                (2, 14),
            ),
            {
                let mut case = reject_messages(
                    "a { font: 12px { family: serif; }; }",
                    "a { font: 12px { family: serif } }",
                    vec![REJECTED.to_string(), REJECTED.to_string()],
                );
                case.warnings[0].span = Some(((1, 34), None));
                case.warnings[1].span = Some(((1, 31), None));
                case
            },
            reject_start("a { @extend .b; }", "a { @extend .b }", REJECTED, (1, 15)),
        ];
        Tester::new(
            "@stylistic/scss/declaration-block-trailing-semicolon",
            json!(["never"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }

    #[test]
    fn stylelint_always_ignore_single_declaration_scss() {
        let pass: &[&str] = &["a {\n\t// keep me\n\tcolor: pink\n}"];
        let fail: &[crate::tester::FailCase<'_>] = &[reject_start(
            "a {\n\t// keep me\n\tbackground: orange;\n\tcolor: pink\n}",
            "a {\n\t// keep me\n\tbackground: orange;\n\tcolor: pink;\n}",
            EXPECTED,
            (4, 12),
        )];
        Tester::new(
            "@stylistic/scss/declaration-block-trailing-semicolon",
            json!(["always", { "ignore": ["single-declaration"] }]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }

    #[test]
    fn stylelint_never_ignore_single_declaration_scss() {
        let pass: &[&str] = &["a {\n\t// keep me\n\tcolor: pink;\n}"];
        let fail: &[crate::tester::FailCase<'_>] = &[];
        Tester::new(
            "@stylistic/scss/declaration-block-trailing-semicolon",
            json!(["never", { "ignore": ["single-declaration"] }]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }

    #[test]
    fn stylelint_always_scss_html() {
        let pass: &[&str] = &["<style lang=\"scss\">$var: pink</style>"];
        let fail: &[crate::tester::FailCase<'_>] = &[];
        Tester::new(
            "@stylistic/scss/declaration-block-trailing-semicolon",
            json!(["always"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-html")
        .test();
    }

    #[test]
    fn stylelint_never_scss_html() {
        let pass: &[&str] = &["<style lang=\"scss\">$var: pink;</style>"];
        let fail: &[crate::tester::FailCase<'_>] = &[reject_start(
            "<style lang=\"scss\">a { @extend .c; }</style>",
            "<style lang=\"scss\">a { @extend .c }</style>",
            REJECTED,
            (1, 34),
        )];
        Tester::new(
            "@stylistic/scss/declaration-block-trailing-semicolon",
            json!(["never"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-html")
        .with_fix(true)
        .test();
    }

    #[test]
    fn stylelint_never_scss_an_inline_comment_ending_the_declaration_whose() {
        let pass: &[&str] = &[];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject(
                "a { b: c // x\n; }",
                "a { b: c // x\n }",
                REJECTED,
                (2, 1, 2, 2),
            ),
            reject_start(
                "a {\n\tb: c // x;\n\t;\n}",
                "a {\n\tb: c // x;\n}",
                REJECTED,
                (3, 2),
            ),
        ];
        Tester::new(
            "@stylistic/scss/declaration-block-trailing-semicolon",
            json!(["never"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }

    #[test]
    fn stylelint_always_less() {
        let pass: &[&str] = &[
            "@var: pink",
            "a {\n\tcolor: pink // ;\n\t;\n}",
            "a {\n\t@extend .b // c;\n}",
            "a {\n\t--x: pink !important // ;\n}",
            "a {\n\tcolor: pink // c\r;\n}",
            "a {\n\tcolor: pink // ;\r\t;\n}",
            "a {\n\tcolor: pink // x; // c\r;\n}",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a {\n\tcolor: pink // ;\n}",
                "a {\n\tcolor: pink; // ;\n}",
                EXPECTED,
                (2, 17),
            ),
            reject_start(
                "a {\n\t.m() // ;\n}",
                "a {\n\t.m(); // ;\n}",
                EXPECTED,
                (2, 10),
            ),
            reject_start(
                "a {\n\tcolor: pink // keep me\n}",
                "a {\n\tcolor: pink; // keep me\n}",
                EXPECTED,
                (2, 23),
            ),
            reject_start(
                "a {\n\tcolor: pink !important // keep me\n}",
                "a {\n\tcolor: pink !important; // keep me\n}",
                EXPECTED,
                (2, 34),
            ),
            reject_start(
                "a {\n\tcolor: pink\n\t// c\n}",
                "a {\n\tcolor: pink;\n\t// c\n}",
                EXPECTED,
                (3, 5),
            ),
            reject_start(
                "a {\n\t@extend .b // c\n}",
                "a {\n\t@extend .b; // c\n}",
                EXPECTED,
                (2, 16),
            ),
            reject_start(
                "a {\n\t@extend .b\n\t// c\n}",
                "a {\n\t@extend .b;\n\t// c\n}",
                EXPECTED,
                (3, 5),
            ),
            reject_start(
                "a {\n\t.m() // c\n}",
                "a {\n\t.m(); // c\n}",
                EXPECTED,
                (2, 10),
            ),
            reject_start(
                "a {\n\t.m\n\t// c\n}",
                "a {\n\t.m;\n\t// c\n}",
                EXPECTED,
                (3, 5),
            ),
            reject_start(
                "a {\n\t@v: 1 // c\n}",
                "a {\n\t@v: 1; // c\n}",
                EXPECTED,
                (2, 11),
            ),
            reject_start(
                "a {\n\tcolor: pink // c\n\t// d\n}",
                "a {\n\tcolor: pink; // c\n\t// d\n}",
                EXPECTED,
                (3, 5),
            ),
            reject_start(
                "a {\n\tcolor: pink /* b */ // c\n}",
                "a {\n\tcolor: pink /* b */; // c\n}",
                EXPECTED,
                (2, 25),
            ),
            reject_start(
                "a {\n\tcolor: pink   // c\n}",
                "a {\n\tcolor: pink;   // c\n}",
                EXPECTED,
                (2, 19),
            ),
            reject_start(
                "a {\r\n\tcolor: pink // c\r\n}",
                "a {\r\n\tcolor: pink; // c\r\n}",
                EXPECTED,
                (2, 17),
            ),
            reject_start(
                "a {\n\t@extend .b // c /* d */\n}",
                "a {\n\t@extend .b; // c /* d */\n}",
                EXPECTED,
                (2, 24),
            ),
            reject_start(
                "a {\n\tcolor: pink // c /* d */\n}",
                "a {\n\tcolor: pink; // c /* d */\n}",
                EXPECTED,
                (2, 25),
            ),
            reject_start("a {\n\tcolor: pink // c\r}", None, EXPECTED, (2, 17)),
            reject_start(
                "a {\n\tcolor: red // c !important\n}",
                "a {\n\tcolor: red; // c !important\n}",
                EXPECTED,
                (2, 27),
            ),
            reject_start(
                "a {\n\t@include x // keep me\n}",
                "a {\n\t@include x; // keep me\n}",
                EXPECTED,
                (2, 22),
            ),
            reject_start(
                "a {\n\t--x: pink // keep me\n}",
                "a {\n\t--x: pink // keep me\n;}",
                EXPECTED,
                (2, 21),
            ),
            reject_start(
                "a {\n\t--x: pink !important // keep me\n}",
                "a {\n\t--x: pink !important // keep me\n;}",
                EXPECTED,
                (2, 32),
            ),
            reject_start(
                "a {\n\t@include x /* keep me */\n}",
                "a {\n\t@include x /* keep me */;\n}",
                EXPECTED,
                (2, 25),
            ),
            reject_start(
                "a {\n\tcontent: \"//\"\n}",
                "a {\n\tcontent: \"//\";\n}",
                EXPECTED,
                (2, 14),
            ),
            reject_start(
                "a {\n\tbackground: url(//a/b.png)\n}",
                "a {\n\tbackground: url(//a/b.png);\n}",
                EXPECTED,
                (2, 27),
            ),
            reject_start("a { --x:   }", "a { --x:   ;}", EXPECTED, (1, 8)),
            reject_start("a { color:   }", "a { color:;   }", EXPECTED, (1, 10)),
            reject_start(
                "a {\n\t.m() !important\n}",
                "a {\n\t.m() !important;\n}",
                EXPECTED,
                (2, 16),
            ),
            reject_start(
                "a { --b: red // c\n}",
                "a { --b: red // c\n;}",
                EXPECTED,
                (1, 17),
            ),
        ];
        Tester::new(
            "@stylistic/less/declaration-block-trailing-semicolon",
            json!(["always"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-less")
        .with_fix(true)
        .test();
    }

    #[test]
    fn stylelint_never_less() {
        let pass: &[&str] = &[
            "@var: pink;",
            "a { @v: }",
            "a { @v }",
            "a {\n\tcolor: pink // ;\n}",
            "a {\n\tcolor: pink !important // ;\n}",
            "a {\n\t--x: pink // ;\n}",
            "a {\n\t--x: [a] // ;\n}",
            "a {\n\t.m() // ;\n}",
            "a {\n\t@dr() // ;\n}",
            "a {\n\tcolor: pink // ;;\n}",
            "a {\n\tcolor: pink // ; /* c */ ;\n}",
            "a {\n\tb: c;\n\t// x\r\td: e\n}",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a {\n\tcolor: pink; // c\r top: 0;\n}",
                None,
                REJECTED,
                (2, 27),
            ),
            reject_start(
                "a {\n\t@extend .b; // c\r top: 0;\n}",
                None,
                REJECTED,
                (2, 26),
            ),
            reject_start(
                "a {\n\tcolor: pink; // \r top: 0;\n}",
                None,
                REJECTED,
                (2, 26),
            ),
            reject_start(
                "a {\n\tcolor: pink; // c\r // d\r top: 0;\n}",
                None,
                REJECTED,
                (2, 33),
            ),
            reject_start("a {\n\tcolor: pink; // c\r;\n}", None, REJECTED, (2, 20)),
            reject_start("a {\n\tcolor: pink; // \r;\n}", None, REJECTED, (2, 19)),
            reject_start(
                "a {\n\tcolor: pink; // c\r // d\n}",
                None,
                REJECTED,
                (2, 13),
            ),
            reject_start(
                "a {\n\tcolor: pink; // c\r; // d;\n}",
                None,
                REJECTED,
                (2, 20),
            ),
            reject_start(
                "a {\n\tcolor: pink // x; // c\r;\n}",
                None,
                REJECTED,
                (2, 25),
            ),
            reject_start(
                "a {\n\tcolor: pink // keep me\n\t;\n}",
                None,
                REJECTED,
                (3, 2),
            ),
            reject_start("a {\n\tcolor: pink // c\r;\n}", None, REJECTED, (2, 19)),
            reject_start("a {\n\tcolor: pink // ;\r\t;\n}", None, REJECTED, (2, 20)),
            reject_start("a {\n\tcolor: pink; // keep me\n}", None, REJECTED, (2, 13)),
            reject_start("a {\n\tcolor: pink // ;;\n\t;\n}", None, REJECTED, (3, 2)),
            reject_start("a { color: pink;; }", None, REJECTED, (1, 17)),
            reject_start("a {\n\t@extend .b;\n}", None, REJECTED, (2, 12)),
            reject_start(
                "a {\n\tcolor: pink;\n\t@extend .b;\n}",
                None,
                REJECTED,
                (3, 12),
            ),
            reject_start("a {\n\t@layer l;\n}", None, REJECTED, (2, 10)),
            reject_start(
                "a {\n\t@import(reference) \"x\";\n}",
                None,
                REJECTED,
                (2, 24),
            ),
            reject_start("a {\n\t@extend .b // c;\n}", None, REJECTED, (2, 17)),
            reject_start("a { @v: pink; }", None, REJECTED, (1, 13)),
            reject_start(
                "@dr: { color: pink }\na { @dr(); }",
                "@dr: { color: pink }\na { @dr() }",
                REJECTED,
                (2, 10),
            ),
            reject_start(
                "@dr: { color: pink }\na { @dr()[color]; }",
                "@dr: { color: pink }\na { @dr()[color] }",
                REJECTED,
                (2, 17),
            ),
            reject_start("a { .b(); }", "a { .b() }", REJECTED, (1, 9)),
            reject_start("a { @v: pink !IMPORTANT; }", None, REJECTED, (1, 24)),
            reject_start("a { color: pink !IMPORTANT; }", None, REJECTED, (1, 27)),
            reject_start("a { @v:; }", None, REJECTED, (1, 8)),
            reject_start("a { color:; }", None, REJECTED, (1, 11)),
            reject_start("a { color: /* c */; }", None, REJECTED, (1, 19)),
            reject_start("a { color: !important; }", None, REJECTED, (1, 22)),
            reject_start("a { --x:; }", None, REJECTED, (1, 9)),
            reject_start(
                "a { --x: !important; }",
                "a { --x: !important }",
                REJECTED,
                (1, 20),
            ),
            reject_start(
                "a {\n\t--x: (a) // ;\n}",
                "a {\n\t--x: (a) // \n}",
                REJECTED,
                (2, 14),
            ),
            reject_start(
                "a {\n\t.m() !important ;\n}",
                "a {\n\t.m() !important\n}",
                REJECTED,
                (2, 18),
            ),
        ];
        Tester::new(
            "@stylistic/less/declaration-block-trailing-semicolon",
            json!(["never"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-less")
        .with_fix(true)
        .test();
    }

    #[test]
    fn stylelint_always_ignore_single_declaration_less() {
        let pass: &[&str] = &[
            "a { /* keep me */ .mixin() }",
            "a {\n\t// keep me\n\t.mixin()\n}",
            "a { /* keep me */ @var: pink }",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[];
        Tester::new(
            "@stylistic/less/declaration-block-trailing-semicolon",
            json!(["always", { "ignore": ["single-declaration"] }]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-less")
        .test();
    }

    #[test]
    fn stylelint_never_less_html() {
        let pass: &[&str] = &[];
        let fail: &[crate::tester::FailCase<'_>] = &[reject_start(
            "<style lang=\"less\">a { @extend .b; }</style>",
            None,
            REJECTED,
            (1, 34),
        )];
        Tester::new(
            "@stylistic/less/declaration-block-trailing-semicolon",
            json!(["never"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-html")
        .with_fix(true)
        .test();
    }

    #[test]
    fn stylelint_never_less_an_inline_comment_ending_the_declaration_whose() {
        let pass: &[&str] = &[];
        let fail: &[crate::tester::FailCase<'_>] =
            &[reject("a { b: c // x\n; }", None, REJECTED, (2, 1, 2, 2))];
        Tester::new(
            "@stylistic/less/declaration-block-trailing-semicolon",
            json!(["never"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-less")
        .with_fix(true)
        .test();
    }

    #[test]
    fn stylelint_always_less_a_declaration_a_semicolon_in_the_text_of_its() {
        let pass: &[&str] = &[];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start(
                "a {\n\tcolor: pink // ; top: 0\n}",
                "a {\n\tcolor: pink; // ; top: 0\n}",
                EXPECTED,
                (2, 24),
            ),
            reject_start(
                "a {\n\tcolor: pink // ; .b { c: d }\n}",
                "a {\n\tcolor: pink; // ; .b { c: d }\n}",
                EXPECTED,
                (2, 29),
            ),
        ];
        Tester::new(
            "@stylistic/less/declaration-block-trailing-semicolon",
            json!(["always"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-less")
        .with_fix(true)
        .test();
    }

    #[test]
    fn stylelint_never_less_a_declaration_a_semicolon_in_the_text_of_its() {
        let pass: &[&str] = &[
            "a {\n\tcolor: pink // ; top: 0;\n}",
            "a {\n\tcolor: pink // ; .m();\n}",
        ];
        let fail: &[crate::tester::FailCase<'_>] = &[];
        Tester::new(
            "@stylistic/less/declaration-block-trailing-semicolon",
            json!(["never"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-less")
        .test();
    }

    #[test]
    fn stylelint_never_less_the_shape_of_a_detached_ruleset_call_under_a() {
        let pass: &[&str] = &[];
        let fail: &[crate::tester::FailCase<'_>] = &[
            reject_start("a {\n\t@dr$() // c\n\t;\n}", None, REJECTED, (3, 2)),
            reject_start("a {\n\t@dr$();\n}", None, REJECTED, (2, 8)),
        ];
        Tester::new(
            "@stylistic/less/declaration-block-trailing-semicolon",
            json!(["never"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-less")
        .with_fix(true)
        .test();
    }
}
