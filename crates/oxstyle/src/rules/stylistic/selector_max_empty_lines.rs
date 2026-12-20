//! `@stylistic/selector-max-empty-lines` - limit adjacent empty lines within selectors.
//!
//! Comments, quoted strings and bare `url()` addresses are blanked before counting
//! runs of PostCSS line breaks, so text inside them never counts as selector empty
//! lines. Fixes collapse only runs over the limit and preserve each kept break's
//! spelling (`\r\n` or `\n`). Only the selector range is edited.

use serde_json::Value;

use super::common::{point, report_charset_warning, span, tree};
use super::selector_list_comma_space_after::rule_selectors;
use super::selector_list_comma_space_after::scan_selector;
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Limit the number of adjacent empty lines within selectors.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/selector-max-empty-lines/README.md>
    ///
    /// ### Options
    ///
    /// `int`: maximum number of adjacent empty lines allowed inside a selector. The message uses the singular `"line"` for `1` and `"lines"` otherwise. Line breaks are counted as PostCSS does, treating `\r\n` and `\n` as one break each. Runs of breaks inside comments, quoted strings and bare `url()` addresses are text, not whitespace of the selector. Fix keeps the first allowed breaks of each run, preserving their spelling.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for `0`:
    ///
    /// ```css
    /// a
    ///
    /// b { color: red; }
    /// ```
    ///
    /// Examples of **correct** code for `0`:
    ///
    /// ```css
    /// a
    /// b { color: red; }
    /// ```
    "@stylistic/selector-max-empty-lines", style, fix = fix;
    #[derive(Debug, Clone, Copy)]
    pub struct StylisticSelectorMaxEmptyLines {
        /// Configured maximum number of adjacent empty lines.
        max: usize,
    }
}

fn blank_range(bytes: &mut [u8], start: usize, end: usize) {
    let end = end.min(bytes.len());
    let start = start.min(end);
    for b in &mut bytes[start..end] {
        *b = b' ';
    }
}

/// Collapses each run of PostCSS line breaks longer than `max_breaks`, keeping
/// the first breaks as the file spells them. Returns `None` when no run exceeds.
fn collapse_runs(selector: &str, blanked: &[u8], max_breaks: usize) -> Option<String> {
    let orig = selector.as_bytes();
    let len = blanked.len();
    let mut i = 0usize;
    let mut edits: Vec<(usize, usize, Vec<u8>)> = Vec::new();
    while i < len {
        let break_len = if blanked[i] == b'\n' {
            1
        } else if blanked[i] == b'\r' && blanked.get(i + 1) == Some(&b'\n') {
            2
        } else {
            0
        };
        if break_len == 0 {
            i += 1;
            continue;
        }
        let start = i;
        let mut count = 0usize;
        while i < len {
            if blanked[i] == b'\n' {
                count += 1;
                i += 1;
            } else if blanked[i] == b'\r' && blanked.get(i + 1) == Some(&b'\n') {
                count += 1;
                i += 2;
            } else {
                break;
            }
        }
        if count > max_breaks {
            // Keep the first `max_breaks` breaks as the file spells them.
            let mut kept = Vec::new();
            let mut j = start;
            let mut kept_count = 0usize;
            while j < i && kept_count < max_breaks {
                if orig[j] == b'\n' {
                    kept.push(b'\n');
                    j += 1;
                    kept_count += 1;
                } else if orig[j] == b'\r' && orig.get(j + 1) == Some(&b'\n') {
                    kept.push(b'\r');
                    kept.push(b'\n');
                    j += 2;
                    kept_count += 1;
                } else {
                    j += 1;
                }
            }
            edits.push((start, i, kept));
        }
    }
    if edits.is_empty() {
        return None;
    }
    let mut out = Vec::with_capacity(orig.len());
    let mut cursor = 0usize;
    for (start, end, replacement) in edits {
        out.extend_from_slice(&orig[cursor..start]);
        out.extend_from_slice(&replacement);
        cursor = end;
    }
    out.extend_from_slice(&orig[cursor..]);
    String::from_utf8(out).ok()
}

impl CssRule for StylisticSelectorMaxEmptyLines {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let max = primary?.as_i64()?;
        if max < 0 {
            return None;
        }
        Some(Self {
            max: usize::try_from(max).ok()?,
        })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        report_charset_warning(ctx, Self::NAME);
        let tree = tree(ctx);
        let source = tree.source;
        let syntax = ctx.syntax;
        let max_breaks = self.max.saturating_add(1);
        for (base, selector_cow, raw_before_cow) in rule_selectors(source, &tree, syntax) {
            let selector = selector_cow.as_ref();
            let _raw_before = raw_before_cow.as_ref();
            if selector.is_empty() {
                continue;
            }
            // Blank comments, bare addresses and quoted strings so line-break runs
            // inside their text are not counted as selector whitespace.
            let scan = scan_selector(selector, syntax);
            let mut blanked = selector.as_bytes().to_vec();
            for c in &scan.comments {
                blank_range(&mut blanked, c.start, c.end);
            }
            for a in &scan.addresses {
                blank_range(&mut blanked, a.start, a.end);
            }
            for s in &scan.strings {
                blank_range(&mut blanked, s.start, s.end);
            }
            let Some(fixed) = collapse_runs(selector, &blanked, max_breaks) else {
                continue;
            };
            // The upstream message is reported once per rule with the selector
            // span from its first significant character.
            let message = format!(
                "Expected no more than {} empty {}",
                self.max,
                if self.max == 1 { "line" } else { "lines" }
            );
            let span_end = base + selector.len();
            ctx.report_with_fix(
                Self::NAME,
                point(base),
                message,
                Fix::single(span(base, span_end), fixed),
            );
        }
    }
}

crate::impl_rule_runner!(StylisticSelectorMaxEmptyLines, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::StylisticSelectorMaxEmptyLines;
    use crate::tester::{Tester, reject_message, reject_start};

    const NAME: &str = StylisticSelectorMaxEmptyLines::NAME;

    #[test]
    fn css_zero_empty_lines() {
        let pass = &[
            "\n.foo { }",
            "\r\n.foo { }",
            "\n\n.foo { }",
            "\r\n\r\n.foo { }",
            "\n\n\n.foo { }",
            "\r\n\r\n\r\n.foo { }",
            ".foo\n{ }",
            ".foo\r\n{ }",
            ".foo\n\n{ }",
            ".foo\r\n\r\n{ }",
            ".foo\n\n\n{ }",
            ".foo\r\n\r\n\r\n{ }",
            ".foo {\n}",
            ".foo {\r\n}",
            ".foo {\n\n}",
            ".foo {\r\n\r\n}",
            ".foo {\n\n\n}",
            ".foo {\r\n\r\n\r\n}",
            ".foo { }\n",
            ".foo { }\r\n",
            ".foo { }\n\n",
            ".foo { }\r\n\r\n",
            ".foo { }\n\n\n",
            ".foo { }\r\n\r\n\r\n",
            "\n.foo, .bar { }",
            "\r\n.foo, .bar { }",
            "\n\n.foo, .bar { }",
            "\r\n\r\n.foo, .bar { }",
            "\n\n\n.foo, .bar { }",
            "\r\n\r\n\r\n.foo, .bar { }",
            ".foo, .bar { }",
            ".foo,\n.bar { }",
            ".foo,\r\n.bar { }",
            ".foo, .bar\n{ }",
            ".foo, .bar\r\n{ }",
            ".foo, .bar\n\n{ }",
            ".foo, .bar\r\n\r\n{ }",
            ".foo, .bar\n\n\n{ }",
            ".foo, .bar\r\n\r\n\r\n{ }",
            ".foo, .bar {\n}",
            ".foo, .bar {\r\n}",
            ".foo, .bar {\n\n}",
            ".foo, .bar {\r\n\r\n}",
            ".foo, .bar {\n\n\n}",
            ".foo, .bar {\r\n\r\n\r\n}",
            ".foo, .bar { }\n",
            ".foo, .bar { }\r\n",
            ".foo, .bar { }\n\n",
            ".foo, .bar { }\r\n\r\n",
            ".foo, .bar { }\n\n\n",
            ".foo, .bar { }\r\n\r\n\r\n",
            ".foo .bar { }",
            ".foo\n.bar { }",
            ".foo\r\n.bar { }",
            "\n.foo .bar { }",
            "\r\n.foo .bar { }",
            "\n\n.foo .bar { }",
            "\r\n\r\n.foo .bar { }",
            "\n\n\n.foo .bar { }",
            "\r\n\r\n\r\n.foo .bar { }",
            ".foo .bar\n{ }",
            ".foo .bar\r\n{ }",
            ".foo .bar\n\n{ }",
            ".foo .bar\r\n\r\n{ }",
            ".foo .bar\n\n\n{ }",
            ".foo .bar\r\n\r\n\r\n{ }",
            ".foo .bar {\n}",
            ".foo .bar {\r\n}",
            ".foo .bar {\n\n}",
            ".foo .bar {\r\n\r\n}",
            ".foo .bar {\n\n\n}",
            ".foo .bar {\r\n\r\n\r\n}",
            ".foo .bar { }\n",
            ".foo .bar { }\r\n",
            ".foo .bar { }\n\n",
            ".foo .bar { }\r\n\r\n",
            ".foo .bar { }\n\n\n",
            ".foo .bar { }\r\n\r\n\r\n",
            ".foo > .bar { }",
            "\n.foo > .bar { }",
            "\r\n.foo > .bar { }",
            "\n\n.foo > .bar { }",
            "\r\n\r\n.foo > .bar { }",
            "\n\n\n.foo > .bar { }",
            "\r\n\r\n\r\n.foo > .bar { }",
            ".foo\n> .bar { }",
            ".foo\r\n> .bar { }",
            ".foo >\n.bar { }",
            ".foo >\r\n.bar { }",
            ".foo > .bar\n{ }",
            ".foo > .bar\r\n{ }",
            ".foo > .bar\n\n{ }",
            ".foo > .bar\r\n\r\n{ }",
            ".foo > .bar\n\n\n{ }",
            ".foo > .bar\r\n\r\n\r\n{ }",
            ".foo > .bar {\n}",
            ".foo > .bar {\r\n}",
            ".foo > .bar {\n\n}",
            ".foo > .bar {\r\n\r\n}",
            ".foo > .bar {\n\n\n}",
            ".foo > .bar {\r\n\r\n\r\n}",
            ".foo > .bar { }\n",
            ".foo > .bar { }\r\n",
            ".foo > .bar { }\n\n",
            ".foo > .bar { }\r\n\r\n",
            ".foo > .bar { }\n\n\n",
            ".foo > .bar { }\r\n\r\n\r\n",
            "\na[itemprop=url] { }",
            "\r\na[itemprop=url] { }",
            "\n\na[itemprop=url] { }",
            "\r\n\r\na[itemprop=url] { }",
            "\n\n\na[itemprop=url] { }",
            "\r\n\r\n\r\na[itemprop=url] { }",
            "a\n[itemprop=url] { }",
            "a\r\n[itemprop=url] { }",
            "a[\nitemprop=url] { }",
            "a[\r\nitemprop=url] { }",
            "a[itemprop\n=url] { }",
            "a[itemprop\r\n=url] { }",
            "a[itemprop=\nurl] { }",
            "a[itemprop=\r\nurl] { }",
            "a[itemprop=url\n] { }",
            "a[itemprop=url\r\n] { }",
            "a[itemprop=url]\n{ }",
            "a[itemprop=url]\r\n{ }",
            "a[itemprop=url]\n\n{ }",
            "a[itemprop=url]\r\n\r\n{ }",
            "a[itemprop=url]\n\n\n{ }",
            "a[itemprop=url]\r\n\r\n\r\n{ }",
            "\na:hover { }",
            "\r\na:hover { }",
            "\n\na:hover { }",
            "\r\n\r\na:hover { }",
            "\n\n\na:hover { }",
            "\r\n\r\n\r\na:hover { }",
            "a\n:hover { }",
            "a\r\n:hover { }",
            "a:\nhover { }",
            "a:\r\nhover { }",
            "a:hover\n{ }",
            "a:hover\r\n{ }",
            "a:hover\n\n{ }",
            "a:hover\r\n\r\n{ }",
            "a:hover\n\n\n{ }",
            "a:hover\r\n\r\n\r\n{ }",
            "\na::before { }",
            "\r\na::before  { }",
            "\n\na::before { }",
            "\r\n\r\na::before  { }",
            "\n\n\na::before { }",
            "\r\n\r\n\r\na::before  { }",
            "a\n::before  { }",
            "a\r\n::before  { }",
            "a::\nbefore { }",
            "a::\r\nbefore { }",
            "a::before\n{ }",
            "a::before\r\n{ }",
            "a::before\n\n{ }",
            "a::before\r\n\r\n{ }",
            "a::before\n\n\n{ }",
            "a::before\r\n\r\n\r\n{ }",
            ":root { --foo: 1px; }",
            "html { --foo: 1px; }",
            ":root { --custom-property-set: {} }",
            "html { --custom-property-set: {} }",
            "/*comment*/\n.foo{ }",
            "/*comment*/\r\n.foo{ }",
            ".foo \n/*comment*/\n .bar { }",
            ".foo \r\n/*comment*/\n\r .bar { }",
            ".foo /*com\n\n\nment*/, .bar { }",
            ".foo /*com\r\n\r\n\r\nment*/, .bar { }",
            "a[href=\"x\n\n\ny\"] {\n\tb: c;\n}",
            "a[href=url(x\n\n\ny)] {\n\tb: c;\n}",
        ];
        let fail = vec![
            reject_start(
                ".foo\n\r\n.bar { }",
                Some(".foo\n.bar { }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo\n\r\n\r\n\r\n.bar { }",
                Some(".foo\n.bar { }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo[href=\"/*\"]\n\n\n/*comment*/, .bar { }",
                Some(".foo[href=\"/*\"]\n/*comment*/, .bar { }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo /*com\n\n\nment*/\n\n.bar { }",
                Some(".foo /*com\n\n\nment*/\n.bar { }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo[href=\"x\n\n\ny\"]\n\n\n.bar { }",
                Some(".foo[href=\"x\n\n\ny\"]\n.bar { }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo\n\n.bar { }",
                Some(".foo\n.bar { }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo\r\n\r\n.bar { }",
                Some(".foo\r\n.bar { }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo,\n\n.bar { }",
                Some(".foo,\n.bar { }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo,\r\n\r\n.bar { }",
                Some(".foo,\r\n.bar { }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo\n\n,.bar { }",
                Some(".foo\n,.bar { }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo\r\n\r\n,.bar { }",
                Some(".foo\r\n,.bar { }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo, .bar,\n\n.other { }",
                Some(".foo, .bar,\n.other { }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo, .bar,\r\n\r\n.other { }",
                Some(".foo, .bar,\r\n.other { }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo,\n.bar,\n\n.other { }",
                Some(".foo,\n.bar,\n.other { }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo,\r\n.bar,\r\n\r\n.other { }",
                Some(".foo,\r\n.bar,\r\n.other { }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo,\n.bar,\n\n.other\n{ }",
                Some(".foo,\n.bar,\n.other\n{ }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo,\r\n.bar,\r\n\r\n.other\r\n{ }",
                Some(".foo,\r\n.bar,\r\n.other\r\n{ }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo,\n.bar,\n\n.other\n\n{ }",
                Some(".foo,\n.bar,\n.other\n\n{ }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo,\r\n.bar,\r\n\r\n.other\r\n\r\n{ }",
                Some(".foo,\r\n.bar,\r\n.other\r\n\r\n{ }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                "\n.foo,\n.bar,\n\n.other\n\n{ }",
                Some("\n.foo,\n.bar,\n.other\n\n{ }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
                (2, 1),
            ),
            reject_start(
                "\r\n.foo,\r\n.bar,\r\n\r\n.other\r\n\r\n{ }",
                Some("\r\n.foo,\r\n.bar,\r\n.other\r\n\r\n{ }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
                (2, 1),
            ),
            reject_start(
                "\n\n.foo,\n.bar,\n\n.other\n\n{ }",
                Some("\n\n.foo,\n.bar,\n.other\n\n{ }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
                (3, 1),
            ),
            reject_start(
                "\r\n\r\n.foo,\r\n.bar,\r\n\r\n.other\r\n\r\n{ }",
                Some("\r\n\r\n.foo,\r\n.bar,\r\n.other\r\n\r\n{ }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
                (3, 1),
            ),
            reject_message(
                ".foo .bar\n\n.other { }",
                Some(".foo .bar\n.other { }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
            ),
            reject_message(
                ".foo .bar\r\n\r\n.other { }",
                Some(".foo .bar\r\n.other { }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
            ),
            reject_message(
                ".foo\n.bar\n\n.other { }",
                Some(".foo\n.bar\n.other { }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
            ),
            reject_message(
                ".foo\r\n.bar\r\n\r\n.other { }",
                Some(".foo\r\n.bar\r\n.other { }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
            ),
            reject_message(
                ".foo\n.bar\n\n.other\n{ }",
                Some(".foo\n.bar\n.other\n{ }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
            ),
            reject_message(
                ".foo\r\n.bar\r\n\r\n.other\r\n{ }",
                Some(".foo\r\n.bar\r\n.other\r\n{ }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
            ),
            reject_message(
                ".foo\n.bar\n\n.other\n\n{ }",
                Some(".foo\n.bar\n.other\n\n{ }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
            ),
            reject_message(
                ".foo\r\n.bar\r\n\r\n.other\r\n\r\n{ }",
                Some(".foo\r\n.bar\r\n.other\r\n\r\n{ }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
            ),
            reject_message(
                "\n.foo\n.bar\n\n.other\n\n{ }",
                Some("\n.foo\n.bar\n.other\n\n{ }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
            ),
            reject_message(
                "\r\n.foo\r\n.bar\r\n\r\n.other\r\n\r\n{ }",
                Some("\r\n.foo\r\n.bar\r\n.other\r\n\r\n{ }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
            ),
            reject_message(
                "\n\n.foo\n.bar\n\n.other\n\n{ }",
                Some("\n\n.foo\n.bar\n.other\n\n{ }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
            ),
            reject_message(
                "\r\n\r\n.foo\r\n.bar\r\n\r\n.other\r\n\r\n{ }",
                Some("\r\n\r\n.foo\r\n.bar\r\n.other\r\n\r\n{ }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
            ),
            reject_start(
                ".foo >\n\n.bar { }",
                Some(".foo >\n.bar { }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo >\r\n\r\n.bar { }",
                Some(".foo >\r\n.bar { }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo\n\n>.bar { }",
                Some(".foo\n>.bar { }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo\r\n\r\n> .bar { }",
                Some(".foo\r\n> .bar { }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo .bar >\n\n.other { }",
                Some(".foo .bar >\n.other { }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo .bar >\r\n\r\n .other { }",
                Some(".foo .bar >\r\n .other { }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_message(
                ".foo .bar\n\n> .other { }",
                Some(".foo .bar\n> .other { }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
            ),
            reject_start(
                ".foo .bar\r\n\r\n> .other { }",
                Some(".foo .bar\r\n> .other { }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo\n.bar >\n\n.other { }",
                Some(".foo\n.bar >\n.other { }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo\r\n.bar >\r\n\r\n.other { }",
                Some(".foo\r\n.bar >\r\n.other { }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo\n.bar\n\n> .other { }",
                Some(".foo\n.bar\n> .other { }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo\r\n.bar\r\n\r\n> .other { }",
                Some(".foo\r\n.bar\r\n> .other { }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo\n.bar >\n\n.other\n{ }",
                Some(".foo\n.bar >\n.other\n{ }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo\r\n.bar >\r\n\r\n.other\r\n{ }",
                Some(".foo\r\n.bar >\r\n.other\r\n{ }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo\n.bar\n\n> .other\n{ }",
                Some(".foo\n.bar\n> .other\n{ }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo\r\n.bar\r\n\r\n > .other\r\n{ }",
                Some(".foo\r\n.bar\r\n > .other\r\n{ }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo\n.bar >\n\n.other\n\n{ }",
                Some(".foo\n.bar >\n.other\n\n{ }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo\r\n.bar >\r\n\r\n.other\r\n\r\n{ }",
                Some(".foo\r\n.bar >\r\n.other\r\n\r\n{ }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_message(
                ".foo\n.bar\n\n> .other\n\n{ }",
                Some(".foo\n.bar\n> .other\n\n{ }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
            ),
            reject_message(
                ".foo\r\n.bar\r\n\r\n> .other\r\n\r\n{ }",
                Some(".foo\r\n.bar\r\n> .other\r\n\r\n{ }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
            ),
            reject_message(
                "\n.foo\n.bar >\n\n.other\n\n{ }",
                Some("\n.foo\n.bar >\n.other\n\n{ }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
            ),
            reject_start(
                "\r\n.foo\r\n.bar >\r\n\r\n.other\r\n\r\n{ }",
                Some("\r\n.foo\r\n.bar >\r\n.other\r\n\r\n{ }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
                (2, 1),
            ),
            reject_start(
                "\n.foo\n.bar\n\n> .other\n\n{ }",
                Some("\n.foo\n.bar\n> .other\n\n{ }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
                (2, 1),
            ),
            reject_start(
                "\r\n.foo\r\n.bar\r\n\r\n> .other\r\n\r\n{ }",
                Some("\r\n.foo\r\n.bar\r\n> .other\r\n\r\n{ }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
                (2, 1),
            ),
            reject_start(
                "\n\n.foo\n.bar >\n\n.other\n\n{ }",
                Some("\n\n.foo\n.bar >\n.other\n\n{ }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
                (3, 1),
            ),
            reject_start(
                "\r\n\r\n.foo\r\n.bar >\r\n\r\n.other\r\n\r\n{ }",
                Some("\r\n\r\n.foo\r\n.bar >\r\n.other\r\n\r\n{ }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
                (3, 1),
            ),
            reject_message(
                "\n\n.foo\n.bar\n\n >.other\n\n{ }",
                Some("\n\n.foo\n.bar\n >.other\n\n{ }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
            ),
            reject_message(
                "\r\n\r\n.foo\r\n.bar\r\n\r\n> .other\r\n\r\n{ }",
                Some("\r\n\r\n.foo\r\n.bar\r\n> .other\r\n\r\n{ }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
            ),
            reject_start(
                "a[\n\nitemprop=url] { }",
                Some("a[\nitemprop=url] { }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                "a[\r\n\r\nitemprop=url] { }",
                Some("a[\r\nitemprop=url] { }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                "a[itemprop\n\n=url] { }",
                Some("a[itemprop\n=url] { }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                "a[itemprop\r\n\r\n=url] { }",
                Some("a[itemprop\r\n=url] { }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                "a[itemprop=\n\nurl] { }",
                Some("a[itemprop=\nurl] { }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_message(
                "a[itemprop=\r\n\r\nurl] { }",
                Some("a[itemprop=\r\nurl] { }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
            ),
            reject_start(
                "a[itemprop=url\n\n] { }",
                Some("a[itemprop=url\n] { }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                "a[itemprop=url\r\n\r\n] { }",
                Some("a[itemprop=url\r\n] { }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                "a\n\n:hover { }",
                Some("a\n:hover { }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_message(
                "a\r\n\r\n:hover { }",
                Some("a\r\n:hover { }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
            ),
            reject_start(
                "a:\n\nhover { }",
                Some("a:\nhover { }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                "a:\r\n\r\nhover { }",
                Some("a:\r\nhover { }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                "a\n\n::before { }",
                Some("a\n::before { }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                "a\r\n\r\n::before { }",
                Some("a\r\n::before { }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                "a { }\na::\n\nbefore { }",
                Some("a { }\na::\nbefore { }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
                (2, 1),
            ),
            reject_start(
                "a::\r\n\r\nbefore { }",
                Some("a::\r\nbefore { }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo\n\n/*comment*/ .bar { }",
                Some(".foo\n/*comment*/ .bar { }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo\n/*comment*/\n\n.bar { }",
                Some(".foo\n/*comment*/\n.bar { }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo\r\n\r\n/*comment*/ .bar { }",
                Some(".foo\r\n/*comment*/ .bar { }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo\r\n/*comment*/\r\n\r\n.bar { }",
                Some(".foo\r\n/*comment*/\r\n.bar { }"),
                "Expected no more than 0 empty lines (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
        ];
        Tester::new(NAME, json!([0]), pass, &fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn css_one_empty_line() {
        let pass = &[
            ".foo\n\r\n.bar { }",
            "\n.foo { }",
            "\r\n.foo { }",
            "\n\n.foo { }",
            "\r\n\r\n.foo { }",
            "\n\n\n.foo { }",
            "\r\n\r\n\r\n.foo { }",
            ".foo\n{ }",
            ".foo\r\n{ }",
            ".foo\n\n{ }",
            ".foo\r\n\r\n{ }",
            ".foo\n\n\n{ }",
            ".foo\r\n\r\n\r\n{ }",
            ".foo {\n}",
            ".foo {\r\n}",
            ".foo {\n\n}",
            ".foo {\r\n\r\n}",
            ".foo {\n\n\n}",
            ".foo {\r\n\r\n\r\n}",
            ".foo { }\n",
            ".foo { }\r\n",
            ".foo { }\n\n",
            ".foo { }\r\n\r\n",
            ".foo { }\n\n\n",
            ".foo { }\r\n\r\n\r\n",
            "\n.foo, .bar { }",
            "\r\n.foo, .bar { }",
            "\n\n.foo, .bar { }",
            "\r\n\r\n.foo, .bar { }",
            "\n\n\n.foo, .bar { }",
            "\r\n\r\n\r\n.foo, .bar { }",
            ".foo, .bar { }",
            ".foo,\n.bar { }",
            ".foo,\r\n.bar { }",
            ".foo,\n\n.bar { }",
            ".foo,\r\n\r\n.bar { }",
            ".foo, .bar\n{ }",
            ".foo, .bar\r\n{ }",
            ".foo, .bar\n\n{ }",
            ".foo, .bar\r\n\r\n{ }",
            ".foo, .bar\n\n\n{ }",
            ".foo, .bar\r\n\r\n\r\n{ }",
            ".foo, .bar {\n}",
            ".foo, .bar {\r\n}",
            ".foo, .bar {\n\n}",
            ".foo, .bar {\r\n\r\n}",
            ".foo, .bar {\n\n\n}",
            ".foo, .bar {\r\n\r\n\r\n}",
            ".foo, .bar { }\n",
            ".foo, .bar { }\r\n",
            ".foo, .bar { }\n\n",
            ".foo, .bar { }\r\n\r\n",
            ".foo, .bar { }\n\n\n",
            ".foo, .bar { }\r\n\r\n\r\n",
            ".foo .bar { }",
            ".foo\n.bar { }",
            ".foo\r\n.bar { }",
            ".foo\n\n.bar { }",
            ".foo\r\n\r\n.bar { }",
            "\n.foo .bar { }",
            "\r\n.foo .bar { }",
            "\n\n.foo .bar { }",
            "\r\n\r\n.foo .bar { }",
            "\n\n\n.foo .bar { }",
            "\r\n\r\n\r\n.foo .bar { }",
            ".foo .bar\n{ }",
            ".foo .bar\r\n{ }",
            ".foo .bar\n\n{ }",
            ".foo .bar\r\n\r\n{ }",
            ".foo .bar\n\n\n{ }",
            ".foo .bar\r\n\r\n\r\n{ }",
            ".foo .bar {\n}",
            ".foo .bar {\r\n}",
            ".foo .bar {\n\n}",
            ".foo .bar {\r\n\r\n}",
            ".foo .bar {\n\n\n}",
            ".foo .bar {\r\n\r\n\r\n}",
            ".foo .bar { }\n",
            ".foo .bar { }\r\n",
            ".foo .bar { }\n\n",
            ".foo .bar { }\r\n\r\n",
            ".foo .bar { }\n\n\n",
            ".foo .bar { }\r\n\r\n\r\n",
            ".foo > .bar { }",
            "\n.foo > .bar { }",
            "\r\n.foo > .bar { }",
            "\n\n.foo > .bar { }",
            "\r\n\r\n.foo > .bar { }",
            "\n\n\n.foo > .bar { }",
            "\r\n\r\n\r\n.foo > .bar { }",
            ".foo\n> .bar { }",
            ".foo\r\n> .bar { }",
            ".foo\n\n> .bar { }",
            ".foo\r\n\r\n> .bar { }",
            ".foo >\n.bar { }",
            ".foo >\r\n.bar { }",
            ".foo >\n\n.bar { }",
            ".foo >\r\n\r\n.bar { }",
            ".foo > .bar\n{ }",
            ".foo > .bar\r\n{ }",
            ".foo > .bar\n\n{ }",
            ".foo > .bar\r\n\r\n{ }",
            ".foo > .bar\n\n\n{ }",
            ".foo > .bar\r\n\r\n\r\n{ }",
            ".foo > .bar {\n}",
            ".foo > .bar {\r\n}",
            ".foo > .bar {\n\n}",
            ".foo > .bar {\r\n\r\n}",
            ".foo > .bar {\n\n\n}",
            ".foo > .bar {\r\n\r\n\r\n}",
            ".foo > .bar { }\n",
            ".foo > .bar { }\r\n",
            ".foo > .bar { }\n\n",
            ".foo > .bar { }\r\n\r\n",
            ".foo > .bar { }\n\n\n",
            ".foo > .bar { }\r\n\r\n\r\n",
            "\na[itemprop=url] { }",
            "\r\na[itemprop=url] { }",
            "\n\na[itemprop=url] { }",
            "\r\n\r\na[itemprop=url] { }",
            "\n\n\na[itemprop=url] { }",
            "\r\n\r\n\r\na[itemprop=url] { }",
            "a\n[itemprop=url] { }",
            "a\r\n[itemprop=url] { }",
            "a\n\n[itemprop=url] { }",
            "a\r\n\r\n[itemprop=url] { }",
            "a[\nitemprop=url] { }",
            "a[\r\nitemprop=url] { }",
            "a[\n\nitemprop=url] { }",
            "a[\r\n\r\nitemprop=url] { }",
            "a[itemprop\n=url] { }",
            "a[itemprop\r\n=url] { }",
            "a[itemprop\n\n=url] { }",
            "a[itemprop\r\n\r\n=url] { }",
            "a[itemprop=\nurl] { }",
            "a[itemprop=\r\nurl] { }",
            "a[itemprop=\n\nurl] { }",
            "a[itemprop=\r\n\r\nurl] { }",
            "a[itemprop=url\n] { }",
            "a[itemprop=url\r\n] { }",
            "a[itemprop=url\n\n] { }",
            "a[itemprop=url\r\n\r\n] { }",
            "a[itemprop=url]\n{ }",
            "a[itemprop=url]\r\n{ }",
            "a[itemprop=url]\n\n{ }",
            "a[itemprop=url]\r\n\r\n{ }",
            "a[itemprop=url]\n\n\n{ }",
            "a[itemprop=url]\r\n\r\n\r\n{ }",
            "\na:hover { }",
            "\r\na:hover { }",
            "\n\na:hover { }",
            "\r\n\r\na:hover { }",
            "\n\n\na:hover { }",
            "\r\n\r\n\r\na:hover { }",
            "a\n:hover { }",
            "a\r\n:hover { }",
            "a\n\n:hover { }",
            "a\r\n\r\n:hover { }",
            "a:\nhover { }",
            "a:\r\nhover { }",
            "a:\n\nhover { }",
            "a:\r\n\r\nhover { }",
            "a:hover\n{ }",
            "a:hover\r\n{ }",
            "a:hover\n\n{ }",
            "a:hover\r\n\r\n{ }",
            "a:hover\n\n\n{ }",
            "a:hover\r\n\r\n\r\n{ }",
            "\na::before { }",
            "\r\na::before  { }",
            "\n\na::before { }",
            "\r\n\r\na::before  { }",
            "\n\n\na::before { }",
            "\r\n\r\n\r\na::before  { }",
            "a\n::before  { }",
            "a\r\n::before  { }",
            "a\n\n::before  { }",
            "a\r\n\r\n::before  { }",
            "a::\nbefore { }",
            "a::\r\nbefore { }",
            "a::\n\nbefore { }",
            "a::\r\n\r\nbefore { }",
            "a::before\n{ }",
            "a::before\r\n{ }",
            "a::before\n\n{ }",
            "a::before\r\n\r\n{ }",
            "a::before\n\n\n{ }",
            "a::before\r\n\r\n\r\n{ }",
            "\n/*comment*/\n.foo { }",
            "\n\n/*comment*/\n\n.foo { }",
            "\n\n\n/*comment*/\n\n\n.foo { }",
            "\r\n/*comment*/\r\n.foo { }",
            "\r\n\r\n/*comment*/\r\n\r\n.foo { }",
            "\r\n\r\n\r\n/*comment*/\r\n\r\n\r\n.foo { }",
            ".foo\n/*comment*/\n{ }",
            ".foo\n\n/*comment*/\n\n{ }",
            ".foo\n\n\n/*comment*/\n\n\n{ }",
            ".foo\r\n/*comment*/\r\n{ }",
            ".foo\r\n\r\n/*comment*/\r\n\r\n{ }",
            ".foo\r\n\r\n\r\n/*comment*/\r\n\r\n\r\n{ }",
            ".foo\n/*comment*/\n.bar{ }",
            ".foo\n\n/*comment*/\n\n.bar{ }",
            ".foo\r\n/*comment*/\r\n.bar{ }",
            ".foo\r\n\r\n/*comment*/\r\n\r\n.bar{ }",
        ];
        let fail = vec![
            reject_start(
                ".foo\n\r\n\r\n.bar { }",
                Some(".foo\n\r\n.bar { }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo\n\n\n.bar { }",
                Some(".foo\n\n.bar { }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo\r\n\r\n\r\n.bar { }",
                Some(".foo\r\n\r\n.bar { }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo,\n\n\n.bar { }",
                Some(".foo,\n\n.bar { }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo,\r\n\r\n\r\n.bar { }",
                Some(".foo,\r\n\r\n.bar { }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo, .bar,\n\n\n.other { }",
                Some(".foo, .bar,\n\n.other { }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo, .bar,\r\n\r\n\r\n.other { }",
                Some(".foo, .bar,\r\n\r\n.other { }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo,\n.bar,\n\n\n.other { }",
                Some(".foo,\n.bar,\n\n.other { }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo,\r\n.bar,\r\n\r\n\r\n.other { }",
                Some(".foo,\r\n.bar,\r\n\r\n.other { }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo,\n\n.bar,\n\n\n.other { }",
                Some(".foo,\n\n.bar,\n\n.other { }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo,\r\n\r\n.bar,\r\n\r\n\r\n.other { }",
                Some(".foo,\r\n\r\n.bar,\r\n\r\n.other { }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_message(
                ".foo,\n.bar,\n\n\n.other\n{ }",
                Some(".foo,\n.bar,\n\n.other\n{ }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
            ),
            reject_start(
                ".foo,\r\n.bar,\r\n\r\n\r\n.other\r\n{ }",
                Some(".foo,\r\n.bar,\r\n\r\n.other\r\n{ }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo,\n\n.bar,\n\n\n.other\n{ }",
                Some(".foo,\n\n.bar,\n\n.other\n{ }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo,\r\n\r\n.bar,\r\n\r\n\r\n.other\r\n{ }",
                Some(".foo,\r\n\r\n.bar,\r\n\r\n.other\r\n{ }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo,\n.bar,\n\n\n.other\n\n{ }",
                Some(".foo,\n.bar,\n\n.other\n\n{ }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo,\r\n.bar,\r\n\r\n\r\n.other\r\n\r\n{ }",
                Some(".foo,\r\n.bar,\r\n\r\n.other\r\n\r\n{ }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo,\n\n.bar,\n\n\n.other\n\n\n{ }",
                Some(".foo,\n\n.bar,\n\n.other\n\n\n{ }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo,\r\n\r\n.bar,\r\n\r\n\r\n.other\r\n\r\n\r\n{ }",
                Some(".foo,\r\n\r\n.bar,\r\n\r\n.other\r\n\r\n\r\n{ }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_message(
                "\n.foo,\n.bar,\n\n\n.other\n\n{ }",
                Some("\n.foo,\n.bar,\n\n.other\n\n{ }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
            ),
            reject_start(
                "\r\n.foo,\r\n.bar,\r\n\r\n\r\n.other\r\n\r\n{ }",
                Some("\r\n.foo,\r\n.bar,\r\n\r\n.other\r\n\r\n{ }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (2, 1),
            ),
            reject_start(
                "\n\n.foo,\n\n.bar,\n\n\n.other\n\n\n{ }",
                Some("\n\n.foo,\n\n.bar,\n\n.other\n\n\n{ }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (3, 1),
            ),
            reject_start(
                "\r\n\r\n.foo,\r\n\r\n.bar,\r\n\r\n\r\n.other\r\n\r\n\r\n{ }",
                Some("\r\n\r\n.foo,\r\n\r\n.bar,\r\n\r\n.other\r\n\r\n\r\n{ }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (3, 1),
            ),
            reject_start(
                "\n\n.foo,\n.bar,\n\n\n.other\n\n{ }",
                Some("\n\n.foo,\n.bar,\n\n.other\n\n{ }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (3, 1),
            ),
            reject_start(
                "\r\n\r\n.foo,\r\n.bar,\r\n\r\n\r\n.other\r\n\r\n{ }",
                Some("\r\n\r\n.foo,\r\n.bar,\r\n\r\n.other\r\n\r\n{ }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (3, 1),
            ),
            reject_start(
                "\n\n\n.foo,\n\n.bar,\n\n\n.other\n\n\n{ }",
                Some("\n\n\n.foo,\n\n.bar,\n\n.other\n\n\n{ }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (4, 1),
            ),
            reject_start(
                "\r\n\r\n\r\n.foo,\r\n\r\n.bar,\r\n\r\n\r\n.other\r\n\r\n\r\n{ }",
                Some("\r\n\r\n\r\n.foo,\r\n\r\n.bar,\r\n\r\n.other\r\n\r\n\r\n{ }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (4, 1),
            ),
            reject_message(
                ".foo .bar\n\n\n.other { }",
                Some(".foo .bar\n\n.other { }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
            ),
            reject_message(
                ".foo .bar\r\n\r\n\r\n.other { }",
                Some(".foo .bar\r\n\r\n.other { }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
            ),
            reject_message(
                ".foo\n.bar\n\n\n.other { }",
                Some(".foo\n.bar\n\n.other { }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
            ),
            reject_message(
                ".foo\r\n.bar\r\n\r\n\r\n.other { }",
                Some(".foo\r\n.bar\r\n\r\n.other { }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
            ),
            reject_message(
                ".foo\n\n.bar\n\n\n.other { }",
                Some(".foo\n\n.bar\n\n.other { }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
            ),
            reject_message(
                ".foo\r\n\r\n.bar\r\n\r\n\r\n.other { }",
                Some(".foo\r\n\r\n.bar\r\n\r\n.other { }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
            ),
            reject_message(
                ".foo\n.bar\n\n\n.other\n{ }",
                Some(".foo\n.bar\n\n.other\n{ }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
            ),
            reject_message(
                ".foo\r\n.bar\r\n\r\n\r\n.other\r\n{ }",
                Some(".foo\r\n.bar\r\n\r\n.other\r\n{ }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
            ),
            reject_message(
                ".foo\n\n.bar\n\n\n.other\n\n{ }",
                Some(".foo\n\n.bar\n\n.other\n\n{ }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
            ),
            reject_message(
                ".foo\r\n\r\n.bar\r\n\r\n\r\n.other\r\n\r\n{ }",
                Some(".foo\r\n\r\n.bar\r\n\r\n.other\r\n\r\n{ }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
            ),
            reject_message(
                ".foo\n.bar\n\n\n.other\n\n{ }",
                Some(".foo\n.bar\n\n.other\n\n{ }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
            ),
            reject_message(
                ".foo\r\n.bar\r\n\r\n\r\n.other\r\n\r\n{ }",
                Some(".foo\r\n.bar\r\n\r\n.other\r\n\r\n{ }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
            ),
            reject_message(
                ".foo\n\n.bar\n\n\n.other\n\n\n{ }",
                Some(".foo\n\n.bar\n\n.other\n\n\n{ }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
            ),
            reject_message(
                ".foo\r\n\r\n.bar\r\n\r\n\r\n.other\r\n\r\n\r\n{ }",
                Some(".foo\r\n\r\n.bar\r\n\r\n.other\r\n\r\n\r\n{ }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
            ),
            reject_message(
                "\n.foo\n.bar\n\n\n.other\n\n{ }",
                Some("\n.foo\n.bar\n\n.other\n\n{ }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
            ),
            reject_message(
                "\r\n.foo\r\n.bar\r\n\r\n\r\n.other\r\n\r\n{ }",
                Some("\r\n.foo\r\n.bar\r\n\r\n.other\r\n\r\n{ }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
            ),
            reject_message(
                "\n\n.foo\n\n.bar\n\n\n.other\n\n\n{ }",
                Some("\n\n.foo\n\n.bar\n\n.other\n\n\n{ }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
            ),
            reject_message(
                "\r\n\r\n.foo\r\n\r\n.bar\r\n\r\n\r\n.other\r\n\r\n\r\n{ }",
                Some("\r\n\r\n.foo\r\n\r\n.bar\r\n\r\n.other\r\n\r\n\r\n{ }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
            ),
            reject_message(
                "\n\n.foo\n.bar\n\n\n.other\n\n{ }",
                Some("\n\n.foo\n.bar\n\n.other\n\n{ }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
            ),
            reject_message(
                "\r\n\r\n.foo\r\n.bar\r\n\r\n\r\n.other\r\n\r\n{ }",
                Some("\r\n\r\n.foo\r\n.bar\r\n\r\n.other\r\n\r\n{ }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
            ),
            reject_message(
                "\n\n\n.foo\n\n.bar\n\n\n.other\n\n\n{ }",
                Some("\n\n\n.foo\n\n.bar\n\n.other\n\n\n{ }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
            ),
            reject_message(
                "\r\n\r\n\r\n.foo\r\n\r\n.bar\r\n\r\n\r\n.other\r\n\r\n\r\n{ }",
                Some("\r\n\r\n\r\n.foo\r\n\r\n.bar\r\n\r\n.other\r\n\r\n\r\n{ }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
            ),
            reject_start(
                ".foo >\n\n\n.bar { }",
                Some(".foo >\n\n.bar { }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo >\r\n\r\n\r\n.bar { }",
                Some(".foo >\r\n\r\n.bar { }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo\n\n\n>.bar { }",
                Some(".foo\n\n>.bar { }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo\r\n\r\n\r\n> .bar { }",
                Some(".foo\r\n\r\n> .bar { }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo .bar >\n\n\n.other { }",
                Some(".foo .bar >\n\n.other { }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo .bar >\r\n\r\n\r\n .other { }",
                Some(".foo .bar >\r\n\r\n .other { }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo .bar\n\n\n> .other { }",
                Some(".foo .bar\n\n> .other { }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo .bar\r\n\r\n\r\n> .other { }",
                Some(".foo .bar\r\n\r\n> .other { }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo\n.bar >\n\n\n.other { }",
                Some(".foo\n.bar >\n\n.other { }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo\r\n.bar >\r\n\r\n\r\n.other { }",
                Some(".foo\r\n.bar >\r\n\r\n.other { }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_message(
                ".foo\n\n.bar >\n\n\n.other { }",
                Some(".foo\n\n.bar >\n\n.other { }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
            ),
            reject_start(
                ".foo\r\n\r\n.bar >\r\n\r\n\r\n.other { }",
                Some(".foo\r\n\r\n.bar >\r\n\r\n.other { }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo\n.bar\n\n\n> .other { }",
                Some(".foo\n.bar\n\n> .other { }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo\r\n.bar\r\n\r\n\r\n> .other { }",
                Some(".foo\r\n.bar\r\n\r\n> .other { }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo\n\n.bar\n\n\n> .other { }",
                Some(".foo\n\n.bar\n\n> .other { }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo\r\n\r\n.bar\r\n\r\n\r\n> .other { }",
                Some(".foo\r\n\r\n.bar\r\n\r\n> .other { }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo\n.bar >\n\n\n.other\n{ }",
                Some(".foo\n.bar >\n\n.other\n{ }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo\r\n.bar >\r\n\r\n\r\n.other\r\n{ }",
                Some(".foo\r\n.bar >\r\n\r\n.other\r\n{ }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_message(
                ".foo\n\n.bar >\n\n\n.other\n\n{ }",
                Some(".foo\n\n.bar >\n\n.other\n\n{ }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
            ),
            reject_start(
                ".foo\r\n\r\n.bar >\r\n\r\n\r\n.other\r\n\r\n{ }",
                Some(".foo\r\n\r\n.bar >\r\n\r\n.other\r\n\r\n{ }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo\n.bar\n\n\n> .other\n{ }",
                Some(".foo\n.bar\n\n> .other\n{ }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo\r\n.bar\r\n\r\n\r\n > .other\r\n{ }",
                Some(".foo\r\n.bar\r\n\r\n > .other\r\n{ }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_message(
                ".foo\n\n.bar\n\n\n> .other\n\n{ }",
                Some(".foo\n\n.bar\n\n> .other\n\n{ }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
            ),
            reject_message(
                ".foo\r\n\r\n.bar\r\n\r\n\r\n > .other\r\n\r\n{ }",
                Some(".foo\r\n\r\n.bar\r\n\r\n > .other\r\n\r\n{ }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
            ),
            reject_message(
                ".foo\n.bar >\n\n\n.other\n\n{ }",
                Some(".foo\n.bar >\n\n.other\n\n{ }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
            ),
            reject_message(
                ".foo\r\n.bar >\r\n\r\n\r\n.other\r\n\r\n{ }",
                Some(".foo\r\n.bar >\r\n\r\n.other\r\n\r\n{ }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
            ),
            reject_message(
                ".foo\n\n.bar >\n\n\n.other\n\n\n{ }",
                Some(".foo\n\n.bar >\n\n.other\n\n\n{ }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
            ),
            reject_message(
                ".foo\r\n\r\n.bar >\r\n\r\n\r\n.other\r\n\r\n\r\n{ }",
                Some(".foo\r\n\r\n.bar >\r\n\r\n.other\r\n\r\n\r\n{ }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
            ),
            reject_message(
                ".foo\n.bar\n\n\n> .other\n\n{ }",
                Some(".foo\n.bar\n\n> .other\n\n{ }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
            ),
            reject_message(
                ".foo\r\n.bar\r\n\r\n\r\n> .other\r\n\r\n{ }",
                Some(".foo\r\n.bar\r\n\r\n> .other\r\n\r\n{ }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
            ),
            reject_message(
                ".foo\n\n.bar\n\n\n> .other\n\n\n{ }",
                Some(".foo\n\n.bar\n\n> .other\n\n\n{ }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
            ),
            reject_message(
                ".foo\r\n\r\n.bar\r\n\r\n\r\n> .other\r\n\r\n\r\n{ }",
                Some(".foo\r\n\r\n.bar\r\n\r\n> .other\r\n\r\n\r\n{ }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
            ),
            reject_message(
                "\n.foo\n.bar >\n\n\n.other\n\n{ }",
                Some("\n.foo\n.bar >\n\n.other\n\n{ }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
            ),
            reject_start(
                "\r\n.foo\r\n.bar >\r\n\r\n\r\n.other\r\n\r\n{ }",
                Some("\r\n.foo\r\n.bar >\r\n\r\n.other\r\n\r\n{ }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (2, 1),
            ),
            reject_start(
                "\n\n.foo\n\n.bar >\n\n\n.other\n\n\n{ }",
                Some("\n\n.foo\n\n.bar >\n\n.other\n\n\n{ }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (3, 1),
            ),
            reject_start(
                "\r\n\r\n.foo\r\n\r\n.bar >\r\n\r\n\r\n.other\r\n\r\n\r\n{ }",
                Some("\r\n\r\n.foo\r\n\r\n.bar >\r\n\r\n.other\r\n\r\n\r\n{ }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (3, 1),
            ),
            reject_message(
                "\n.foo\n.bar\n\n\n> .other\n\n{ }",
                Some("\n.foo\n.bar\n\n> .other\n\n{ }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
            ),
            reject_start(
                "\r\n.foo\r\n.bar\r\n\r\n\r\n> .other\r\n\r\n{ }",
                Some("\r\n.foo\r\n.bar\r\n\r\n> .other\r\n\r\n{ }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (2, 1),
            ),
            reject_start(
                "\n\n.foo\n\n.bar\n\n\n> .other\n\n\n{ }",
                Some("\n\n.foo\n\n.bar\n\n> .other\n\n\n{ }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (3, 1),
            ),
            reject_start(
                "\r\n\r\n.foo\r\n\r\n.bar\r\n\r\n\r\n> .other\r\n\r\n\r\n{ }",
                Some("\r\n\r\n.foo\r\n\r\n.bar\r\n\r\n> .other\r\n\r\n\r\n{ }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (3, 1),
            ),
            reject_start(
                "\n\n.foo\n.bar >\n\n\n.other\n\n{ }",
                Some("\n\n.foo\n.bar >\n\n.other\n\n{ }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (3, 1),
            ),
            reject_start(
                "\r\n\r\n.foo\r\n.bar >\r\n\r\n\r\n.other\r\n\r\n{ }",
                Some("\r\n\r\n.foo\r\n.bar >\r\n\r\n.other\r\n\r\n{ }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (3, 1),
            ),
            reject_start(
                "\n\n\n.foo\n\n.bar >\n\n\n.other\n\n\n{ }",
                Some("\n\n\n.foo\n\n.bar >\n\n.other\n\n\n{ }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (4, 1),
            ),
            reject_start(
                "\r\n\r\n\r\n.foo\r\n\r\n.bar >\r\n\r\n\r\n.other\r\n\r\n\r\n{ }",
                Some("\r\n\r\n\r\n.foo\r\n\r\n.bar >\r\n\r\n.other\r\n\r\n\r\n{ }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (4, 1),
            ),
            reject_start(
                "\n\n.foo\n.bar\n\n\n >.other\n\n{ }",
                Some("\n\n.foo\n.bar\n\n >.other\n\n{ }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (3, 1),
            ),
            reject_message(
                "\r\n\r\n.foo\r\n.bar\r\n\r\n\r\n> .other\r\n\r\n{ }",
                Some("\r\n\r\n.foo\r\n.bar\r\n\r\n> .other\r\n\r\n{ }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
            ),
            reject_message(
                "\n\n\n.foo\n\n.bar\n\n\n >.other\n\n\n{ }",
                Some("\n\n\n.foo\n\n.bar\n\n >.other\n\n\n{ }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
            ),
            reject_message(
                "\r\n\r\n\r\n.foo\r\n\r\n.bar\r\n\r\n\r\n> .other\r\n\r\n\r\n{ }",
                Some("\r\n\r\n\r\n.foo\r\n\r\n.bar\r\n\r\n> .other\r\n\r\n\r\n{ }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
            ),
            reject_start(
                "a[\n\n\nitemprop=url] { }",
                Some("a[\n\nitemprop=url] { }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                "a[\r\n\r\n\r\nitemprop=url] { }",
                Some("a[\r\n\r\nitemprop=url] { }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                "a[itemprop\n\n\n=url] { }",
                Some("a[itemprop\n\n=url] { }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                "a[itemprop\r\n\r\n\r\n=url] { }",
                Some("a[itemprop\r\n\r\n=url] { }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                "a[itemprop=\n\n\nurl] { }",
                Some("a[itemprop=\n\nurl] { }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                "a[itemprop=\r\n\r\n\r\nurl] { }",
                Some("a[itemprop=\r\n\r\nurl] { }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                "a[itemprop=url\n\n\n] { }",
                Some("a[itemprop=url\n\n] { }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                "a[itemprop=url\r\n\r\n\r\n] { }",
                Some("a[itemprop=url\r\n\r\n] { }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                "a\n\n\n:hover { }",
                Some("a\n\n:hover { }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                "a\r\n\r\n\r\n:hover { }",
                Some("a\r\n\r\n:hover { }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                "a:\n\n\nhover { }",
                Some("a:\n\nhover { }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                "a:\r\n\r\n\r\nhover { }",
                Some("a:\r\n\r\nhover { }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                "a\n\n\n::before { }",
                Some("a\n\n::before { }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                "a\r\n\r\n\r\n::before { }",
                Some("a\r\n\r\n::before { }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                "a::\n\n\nbefore { }",
                Some("a::\n\nbefore { }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                "a::\r\n\r\n\r\nbefore { }",
                Some("a::\r\n\r\nbefore { }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo\n\n\n/*comment*/.bar { }",
                Some(".foo\n\n/*comment*/.bar { }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
            reject_start(
                ".foo\r\n\r\n\r\n/*comment*/.bar { }",
                Some(".foo\r\n\r\n/*comment*/.bar { }"),
                "Expected no more than 1 empty line (@stylistic/selector-max-empty-lines)",
                (1, 1),
            ),
        ];
        Tester::new(NAME, json!([1]), pass, &fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn less_zero_empty_lines() {
        let pass = &[".a /*c\n\n\nd*/, .b { color: red }"];
        let fail = vec![reject_start(
            ".a // c /*\n, .b\n\n\n, .c /* d */ , .e { color: red }",
            Some(".a // c /*\n, .b\n, .c /* d */ , .e { color: red }"),
            "Expected no more than 0 empty lines (@stylistic/less/selector-max-empty-lines)",
            (1, 1),
        )];
        Tester::new(
            "@stylistic/less/selector-max-empty-lines",
            json!([0]),
            pass,
            &fail,
        )
        .with_custom_syntax("postcss-less")
        .with_fix(true)
        .test();
    }

    #[test]
    fn scss_zero_empty_lines() {
        let pass: &[&str] = &[];
        let fail = vec![reject_start(
            ".a // c\n\n\n.b {}",
            Some(".a // c\n.b {}"),
            "Expected no more than 0 empty lines (@stylistic/scss/selector-max-empty-lines)",
            (1, 1),
        )];
        Tester::new(
            "@stylistic/scss/selector-max-empty-lines",
            json!([0]),
            pass,
            &fail,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }
}
