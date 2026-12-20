//! `@stylistic/value-list-max-empty-lines` - limit adjacent empty lines in declaration values.
//!
//! The rule reads each declaration value including trailing whitespace before a semicolon
//! (Stylelint keeps that trailing run in the printed value), but not the run before a closing
//! brace that belongs to the block. Comments, bare `url()` address text and quoted strings are
//! blanked before counting so line breaks inside them are neither reported nor collapsed.

use serde_json::Value;

use super::common::{NodeKind, point, report_charset_warning, span, tree};
use super::value_list_comma_newline_after::{blank_spans, scan_text};
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Limit the number of adjacent empty lines within value lists.
    ///
    /// Reference: <https://github.com/stylelint-stylistic/stylelint-stylistic/blob/main/lib/rules/value-list-max-empty-lines/README.md>
    ///
    /// ### What it does
    ///
    /// Takes a number and reports the first value in each declaration that contains a run of
    /// more than that many consecutive line breaks (the option value plus one breaks). The
    /// fixer collapses every longer run to its first allowed breaks, preserving the spelling
    /// of each break (`\n` or `\r\n`).
    ///
    /// ### Why is this bad?
    ///
    /// Large vertical gaps inside a value make a declaration harder to read.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for `0`:
    /// ```css
    /// a { padding: 10px
    ///
    /// 10px; }
    /// ```
    ///
    /// Examples of **correct** code for `0`:
    /// ```css
    /// a { padding: 10px
    /// 10px; }
    /// ```
    "@stylistic/value-list-max-empty-lines", style, fix = fix;
    #[derive(Debug, Clone, Copy)]
    pub struct StylisticValueListMaxEmptyLines {
        /// Maximum number of empty lines allowed in a row.
        max: i64,
    }
}

impl CssRule for StylisticValueListMaxEmptyLines {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let max = primary?.as_i64()?;
        Some(Self { max })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        // Plain-CSS `@charset` rules are passed over; enable the core rule to check them.
        report_charset_warning(ctx, Self::NAME);
        let tree = tree(ctx);
        let source = tree.source;
        // A run of `primary + 1` line breaks is the longest allowed run; no empty line allows one break.
        let max_breaks = usize::try_from(self.max.saturating_add(1).max(0)).unwrap_or(0);
        for node in tree.nodes.iter().skip(1) {
            let NodeKind::Declaration {
                prop, value_span, ..
            } = node.kind
            else {
                continue;
            };
            let value_start = value_span.start as usize;
            // Stylelint reads trailing whitespace before a semicolon as part of the value, while
            // the run before a closing brace belongs to the block and is excluded here.
            let value_end = if node.has_semicolon {
                (node.range.end as usize).saturating_sub(1)
            } else {
                value_span.end as usize
            };
            if value_start >= value_end || value_start > source.len() || value_end > source.len() {
                continue;
            }
            let value = &source[value_start..value_end];
            if value.is_empty() {
                continue;
            }
            let custom = crate::utils::is_custom_property(prop);
            let scan = scan_text(value, ctx.syntax, custom);
            let comment_spans: Vec<(usize, usize)> =
                scan.comments.iter().map(|c| (c.start, c.end)).collect();
            // Blank comments to spaces (including any breaks inside them), then bare address
            // text and strings, so only line breaks of the value's code are counted.
            let mut blanked = blank_spans(value, &comment_spans, b' ');
            blanked = blank_spans(&blanked, &scan.addresses, b' ');
            blanked = blank_spans(&blanked, &scan.strings, b' ');

            // Find maximal runs of consecutive breaks (`\r?\n`) and count each break.
            let bytes = blanked.as_bytes();
            let len = bytes.len();
            let mut runs: Vec<(usize, usize, usize)> = Vec::new();
            let mut i = 0usize;
            while i < len {
                if (bytes[i] == b'\r' && i + 1 < len && bytes[i + 1] == b'\n') || bytes[i] == b'\n'
                {
                    let start = i;
                    let mut count = 0usize;
                    while i < len {
                        if bytes[i] == b'\r' && i + 1 < len && bytes[i + 1] == b'\n' {
                            count += 1;
                            i += 2;
                        } else if bytes[i] == b'\n' {
                            count += 1;
                            i += 1;
                        } else {
                            break;
                        }
                    }
                    runs.push((start, i, count));
                } else {
                    i += 1;
                }
            }
            if !runs.iter().any(|&(_, _, count)| count > max_breaks) {
                continue;
            }
            let message = if self.max == 1 {
                format!("Expected no more than {} empty line", self.max)
            } else {
                format!("Expected no more than {} empty lines", self.max)
            };
            // Rebuild the value, collapsing each overlong run to its first `max_breaks`
            // breaks as spelled in the original value.
            let mut fixed = String::with_capacity(value.len());
            let mut last = 0usize;
            let vbytes = value.as_bytes();
            for (start, end, count) in runs {
                if count <= max_breaks {
                    continue;
                }
                fixed.push_str(&value[last..start]);
                let mut kept = 0usize;
                let mut j = start;
                while j < end && kept < max_breaks {
                    if vbytes[j] == b'\r' && j + 1 < end && vbytes[j + 1] == b'\n' {
                        j += 2;
                    } else {
                        j += 1;
                    }
                    kept += 1;
                }
                fixed.push_str(&value[start..j]);
                last = end;
            }
            fixed.push_str(&value[last..]);
            // Stylelint reports at the declaration's start, not at the first empty line.
            ctx.report_with_fix(
                Self::NAME,
                point(node.start as usize),
                message,
                Fix::single(span(value_start, value_end), fixed),
            );
        }
    }
}

crate::impl_rule_runner!(StylisticValueListMaxEmptyLines, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::StylisticValueListMaxEmptyLines;

    use crate::tester::{Tester, reject_start};

    const NAME: &str = StylisticValueListMaxEmptyLines::NAME;

    #[test]
    fn stylelint_css_max_0() {
        let pass = vec![
            "a { padding: 10px 10px 10px 10px }",
            "a { padding:\n10px 10px 10px 10px }",
            "a { padding:\n\n10px 10px 10px 10px }",
            "a { padding:\r\n10px 10px 10px 10px }",
            "a { padding:\r\n\r\n10px 10px 10px 10px }",
            "a { padding: 10px 10px 10px 10px\n }",
            "a { padding: 10px 10px 10px 10px\r\n }",
            "a { padding: 10px 10px 10px 10px\n\n }",
            "a { padding: 10px 10px 10px 10px\r\n\r\n }",
            "a { padding: 10px\n10px\n10px\n10px }",
            "a { padding: 10px\r\n10px\r\n10px\r\n10px }",
            "a { box-shadow: inset 0 2px 0 #dcffa6, 0 2px 5px #000; }",
            "a { box-shadow: inset 0 2px 0 #dcffa6,\n0 2px 5px #000; }",
            "a { box-shadow: inset 0 2px 0 #dcffa6,\r\n0 2px 5px #000; }",
            "a { padding: 10px /*\n\n\n\n\n\n*/ 10px 10px 10px }",
            "a { padding: 10px /*\r\n\r\n\r\n\r\n\r\n\r\n*/ 10px 10px 10px }",
            "a { b: \"x\n\n\ny\", z; }",
            "a { b: f(\"x\n\n\ny\"), z; }",
            "a { b: 'x\n\n\ny', z; }",
            "a { b: url(\"x\n\n\ny\"), z; }",
            "a { --b: \"x\n\n\ny\"; }",
            "a { b: url(x\n\n\ny), z; }",
            "a {\n\tc: d;\n\t--b: red\n\n\n}",
        ];
        let fail = vec![
            reject_start(
                "a { padding: 10px\n\r\n10px 10px 10px }",
                Some("a { padding: 10px\n10px 10px 10px }"),
                "Expected no more than 0 empty lines (@stylistic/value-list-max-empty-lines)",
                (1, 5),
            ),
            reject_start(
                "a { padding: 10px\n\r\n\r\n\r\n10px 10px 10px }",
                Some("a { padding: 10px\n10px 10px 10px }"),
                "Expected no more than 0 empty lines (@stylistic/value-list-max-empty-lines)",
                (1, 5),
            ),
            reject_start(
                "a { padding: 10px /*\n\n\n*/\n\n10px 10px 10px }",
                Some("a { padding: 10px /*\n\n\n*/\n10px 10px 10px }"),
                "Expected no more than 0 empty lines (@stylistic/value-list-max-empty-lines)",
                (1, 5),
            ),
            reject_start(
                "a { b: 1px, \"x\n\n\ny\", \n\n\n2px; }",
                Some("a { b: 1px, \"x\n\n\ny\", \n2px; }"),
                "Expected no more than 0 empty lines (@stylistic/value-list-max-empty-lines)",
                (1, 5),
            ),
            reject_start(
                "a { padding: 10px\n\n10px 10px 10px }",
                Some("a { padding: 10px\n10px 10px 10px }"),
                "Expected no more than 0 empty lines (@stylistic/value-list-max-empty-lines)",
                (1, 5),
            ),
            reject_start(
                "a { padding: 10px\r\n\r\n10px 10px 10px }",
                Some("a { padding: 10px\r\n10px 10px 10px }"),
                "Expected no more than 0 empty lines (@stylistic/value-list-max-empty-lines)",
                (1, 5),
            ),
            reject_start(
                "a { padding: 10px 10px 10px\n\n10px }",
                Some("a { padding: 10px 10px 10px\n10px }"),
                "Expected no more than 0 empty lines (@stylistic/value-list-max-empty-lines)",
                (1, 5),
            ),
            reject_start(
                "a { padding: 10px 10px 10px\r\n\r\n10px }",
                Some("a { padding: 10px 10px 10px\r\n10px }"),
                "Expected no more than 0 empty lines (@stylistic/value-list-max-empty-lines)",
                (1, 5),
            ),
            reject_start(
                "a { box-shadow: inset 0 2px 0 #dcffa6,\n\n0 2px 5px #000; }",
                Some("a { box-shadow: inset 0 2px 0 #dcffa6,\n0 2px 5px #000; }"),
                "Expected no more than 0 empty lines (@stylistic/value-list-max-empty-lines)",
                (1, 5),
            ),
            reject_start(
                "a { box-shadow: inset 0 2px 0 #dcffa6,\r\n\r\n0 2px 5px #000; }",
                Some("a { box-shadow: inset 0 2px 0 #dcffa6,\r\n0 2px 5px #000; }"),
                "Expected no more than 0 empty lines (@stylistic/value-list-max-empty-lines)",
                (1, 5),
            ),
            reject_start(
                "a { padding: 10px\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n10px 10px 10px }",
                Some("a { padding: 10px\n10px 10px 10px }"),
                "Expected no more than 0 empty lines (@stylistic/value-list-max-empty-lines)",
                (1, 5),
            ),
            reject_start(
                "a { padding: 10px\n\n\n\n10px\n\n\n10px\n\n10px }",
                Some("a { padding: 10px\n10px\n10px\n10px }"),
                "Expected no more than 0 empty lines (@stylistic/value-list-max-empty-lines)",
                (1, 5),
            ),
            reject_start(
                "a { padding: 10px\r\n\r\n\r\n\r\n10px\r\n\r\n\r\n10px\r\n\r\n10px }",
                Some("a { padding: 10px\r\n10px\r\n10px\r\n10px }"),
                "Expected no more than 0 empty lines (@stylistic/value-list-max-empty-lines)",
                (1, 5),
            ),
            reject_start(
                "a { padding: 10px\n\n /*comment*/ 10px 10px 10px }",
                Some("a { padding: 10px\n /*comment*/ 10px 10px 10px }"),
                "Expected no more than 0 empty lines (@stylistic/value-list-max-empty-lines)",
                (1, 5),
            ),
            reject_start(
                "a { padding: 10px\r\n\r\n /*comment*/ 10px 10px 10px }",
                Some("a { padding: 10px\r\n /*comment*/ 10px 10px 10px }"),
                "Expected no more than 0 empty lines (@stylistic/value-list-max-empty-lines)",
                (1, 5),
            ),
            reject_start(
                "a { padding: 10px\n\n \n\n\t\n\n10px 10px 10px }",
                Some("a { padding: 10px\n \n\t\n10px 10px 10px }"),
                "Expected no more than 0 empty lines (@stylistic/value-list-max-empty-lines)",
                (1, 5),
            ),
            reject_start(
                "a {\n\tc: d;\n\t--b: red,\n\n\n\tblue\n\n\n}",
                Some("a {\n\tc: d;\n\t--b: red,\n\tblue\n\n\n}"),
                "Expected no more than 0 empty lines (@stylistic/value-list-max-empty-lines)",
                (3, 2),
            ),
            reject_start(
                "a {\n\tb: red\n\n\n;\n\t--z: q\n}",
                Some("a {\n\tb: red\n;\n\t--z: q\n}"),
                "Expected no more than 0 empty lines (@stylistic/value-list-max-empty-lines)",
                (2, 2),
            ),
            reject_start(
                "a {\n\t--b: red\n\n\n;\n\t--z: q\n}",
                Some("a {\n\t--b: red\n;\n\t--z: q\n}"),
                "Expected no more than 0 empty lines (@stylistic/value-list-max-empty-lines)",
                (2, 2),
            ),
        ];
        Tester::new(NAME, json!([0]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_css_max_1() {
        let pass = vec![
            "a { b: \"x\n\n\ny\", z; }",
            "a { padding: 10px\n\r\n10px 10px 10px }",
            "a { padding: 10px\n10px\n10px\n10px }",
            "a { padding: 10px\r\n10px\r\n10px\r\n10px }",
            "a { padding: 10px\n\n10px\n\n10px\n\n10px }",
            "a { padding: 10px\r\n\r\n10px\r\n\r\n10px\r\n\r\n10px }",
            "a { box-shadow: inset 0 2px 0 #dcffa6, 0 2px 5px #000; }",
            "a { box-shadow: inset 0 2px 0 #dcffa6,\n\n0 2px 5px #000; }",
            "a { box-shadow: inset 0 2px 0 #dcffa6,\r\n\r\n0 2px 5px #000; }",
        ];
        let fail = vec![
            reject_start(
                "a { padding: 10px\n\r\n\r\n10px 10px 10px }",
                Some("a { padding: 10px\n\r\n10px 10px 10px }"),
                "Expected no more than 1 empty line (@stylistic/value-list-max-empty-lines)",
                (1, 5),
            ),
            reject_start(
                "a { padding: 10px\n\n\n10px 10px 10px }",
                Some("a { padding: 10px\n\n10px 10px 10px }"),
                "Expected no more than 1 empty line (@stylistic/value-list-max-empty-lines)",
                (1, 5),
            ),
            reject_start(
                "a { padding: 10px\r\n\r\n\r\n10px 10px 10px }",
                Some("a { padding: 10px\r\n\r\n10px 10px 10px }"),
                "Expected no more than 1 empty line (@stylistic/value-list-max-empty-lines)",
                (1, 5),
            ),
            reject_start(
                "a { padding: 10px 10px 10px\n\n\n10px }",
                Some("a { padding: 10px 10px 10px\n\n10px }"),
                "Expected no more than 1 empty line (@stylistic/value-list-max-empty-lines)",
                (1, 5),
            ),
            reject_start(
                "a { padding: 10px 10px 10px\r\n\r\n\r\n10px }",
                Some("a { padding: 10px 10px 10px\r\n\r\n10px }"),
                "Expected no more than 1 empty line (@stylistic/value-list-max-empty-lines)",
                (1, 5),
            ),
            reject_start(
                "a { box-shadow: inset 0 2px 0 #dcffa6,\n\n\n0 2px 5px #000; }",
                Some("a { box-shadow: inset 0 2px 0 #dcffa6,\n\n0 2px 5px #000; }"),
                "Expected no more than 1 empty line (@stylistic/value-list-max-empty-lines)",
                (1, 5),
            ),
            reject_start(
                "a { box-shadow: inset 0 2px 0 #dcffa6,\r\n\r\n\r\n0 2px 5px #000; }",
                Some("a { box-shadow: inset 0 2px 0 #dcffa6,\r\n\r\n0 2px 5px #000; }"),
                "Expected no more than 1 empty line (@stylistic/value-list-max-empty-lines)",
                (1, 5),
            ),
        ];
        Tester::new(NAME, json!([1]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_less_max_0() {
        let pass = vec!["a {--b: red // c\n\n\n}"];
        let fail: Vec<crate::tester::FailCase> = Vec::new();
        Tester::new(
            "@stylistic/less/value-list-max-empty-lines",
            json!([0]),
            pass,
            fail,
        )
        .with_fix(true)
        .with_custom_syntax("postcss-less")
        .test();
    }

    #[test]
    fn stylelint_scss_max_0() {
        let pass = vec!["a {--b: red // c\n\n\n}"];
        let fail: Vec<crate::tester::FailCase> = Vec::new();
        Tester::new(
            "@stylistic/scss/value-list-max-empty-lines",
            json!([0]),
            pass,
            fail,
        )
        .with_fix(true)
        .with_custom_syntax("postcss-scss")
        .test();
    }
}
