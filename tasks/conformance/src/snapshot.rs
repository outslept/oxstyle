//! Deterministic rendering and checking of conformance snapshot files.

use cow_utils::CowUtils;

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use crate::corpus::SUITES;
use crate::model::{BySyntax, ExtractionMetadata, ExtractionStats, FailureKind, RuleReport, Tally};

fn syntax_table_header(first_col: &str) -> String {
    format!(
        "{first_col:<14} {:>8} {:>8} {:>8} {:>6} {:>7} {:>6} {:>7} {:>8}",
        "extract", "eval", "strict", "perr", "failed", "panic", "skip", "strict%"
    )
}

fn syntax_table_row(label: &str, t: &Tally) -> String {
    format!(
        "{label:<14} {:>8} {:>8} {:>8} {:>6} {:>7} {:>6} {:>7} {:>7.2}%",
        t.extracted,
        t.evaluated(),
        t.strict,
        t.perr,
        t.failed,
        t.panic,
        t.skipped(),
        t.strict_pct()
    )
}

fn extraction_suite_row(suite: &str, stats: &ExtractionStats) -> String {
    format!(
        "{suite:<16} {:>8} {:>8} {:>7} {:>8} {:>8} {:>8} {:>8} {:>8}",
        stats.files_discovered,
        stats.files_processed,
        stats.empty_files,
        stats.rules_discovered,
        stats.rules_with_tests,
        stats.groups_extracted,
        stats.accept_cases,
        stats.reject_cases
    )
}

/// Renders `summary.snap`: pinned inputs, extraction metadata, syntax breakdown,
/// failure categories, and one status row per rule.
pub(crate) fn render_summary_snapshot(
    rule_reports: &[RuleReport],
    total: &Tally,
    by_syntax: &BySyntax,
    global_failures: &BTreeMap<FailureKind, usize>,
    metadata: &ExtractionMetadata,
) -> String {
    let mut out = String::with_capacity(32 * 1024);
    let total_rules = rule_reports.len();
    // A rule counts toward `rules_100_pct_strict` only when it has strict
    // passes and no other outcomes.
    let strict_perfect_rules = rule_reports
        .iter()
        .filter(|r| {
            r.tally.failed == 0 && r.tally.panic == 0 && r.tally.perr == 0 && r.tally.strict > 0
        })
        .count();

    let _ = writeln!(
        out,
        "# oxstyle stylelint conformance - `cargo run --release -p oxstyle-conformance`"
    );
    for suite in SUITES {
        let _ = writeln!(out, "# upstream: {} @ {}", suite.url, suite.sha);
    }
    let _ = writeln!(
        out,
        "# status: PASS = 100% strict; PERR = passed with parse errors; FAIL = mismatches; PANIC = crash"
    );
    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "rules_100_pct_strict: {strict_perfect_rules}/{total_rules} ({:.2}%)",
        if total_rules == 0 {
            0.0
        } else {
            (strict_perfect_rules as f64 / total_rules as f64) * 100.0
        }
    );
    let _ = writeln!(
        out,
        "strict_pass_rate:     {}/{} ({:.2}%)",
        total.strict,
        total.evaluated(),
        total.strict_pct()
    );
    let _ = writeln!(
        out,
        "lenient_pass_rate:    {}/{} ({:.2}%)",
        total.strict + total.perr,
        total.evaluated(),
        total.lenient_pct()
    );
    let _ = writeln!(
        out,
        "accounting_balance:   extracted={} = strict({}) + perr({}) + failed({}) + panic({}) + skip_syntax({}) + skip_flag({})",
        total.extracted,
        total.strict,
        total.perr,
        total.failed,
        total.panic,
        total.skip_syntax,
        total.skip_flag
    );

    let _ = writeln!(out, "\n# extraction");
    let _ = writeln!(
        out,
        "files_discovered:     {}\nfiles_processed:      {}\nfiles_failed:         {}\nempty_files:          {}\nrules_discovered:     {}\nrules_with_tests:     {}\ngroups_extracted:     {}\naccept_cases:         {}\nreject_cases:         {}",
        metadata.totals.files_discovered,
        metadata.totals.files_processed,
        metadata.totals.files_failed,
        metadata.totals.empty_files,
        metadata.totals.rules_discovered,
        metadata.totals.rules_with_tests,
        metadata.totals.groups_extracted,
        metadata.totals.accept_cases,
        metadata.totals.reject_cases
    );

    let _ = writeln!(out, "\n# extraction by suite");
    let _ = writeln!(
        out,
        "{:<16} {:>8} {:>8} {:>7} {:>8} {:>8} {:>8} {:>8} {:>8}",
        "suite", "files", "processed", "empty", "rules", "tested", "groups", "accept", "reject"
    );
    let _ = writeln!(out, "{}", "-".repeat(92));
    for (suite, stats) in &metadata.suites {
        let _ = writeln!(out, "{}", extraction_suite_row(suite, stats));
    }

    let _ = writeln!(out, "\n# extraction limitations");
    let _ = writeln!(
        out,
        "test_rule_configs:        {}\nunsupported_generators:   {}\ndescribe_skip_blocks:     {}\nstub_operations_total:    {}\nempty_test_files:         {}\nrules_without_tests:      {}",
        metadata.limitations.test_rule_configs,
        metadata.limitations.unsupported_test_generators,
        metadata.limitations.describe_skip_blocks,
        metadata.limitations.stub_operation_total(),
        metadata.empty_test_files.len(),
        metadata.rules_without_tests.len()
    );
    for label in &metadata.empty_test_files {
        let _ = writeln!(out, "  empty test file: {label}");
    }
    for label in &metadata.rules_without_tests {
        let _ = writeln!(out, "  rule without tests: {label}");
    }
    let mut wrote_stub_ops = false;
    for (spec, operations) in &metadata.limitations.stub_operations {
        for (operation, count) in operations {
            // Property `get` dominates proxy usage; omit it so only meaningful
            // operations appear in the snapshot table.
            if operation == "get" {
                continue;
            }
            if !wrote_stub_ops {
                let _ = writeln!(out, "\nstub dependency           operation       count");
                let _ = writeln!(out, "{}", "-".repeat(48));
                wrote_stub_ops = true;
            }
            let _ = writeln!(out, "{spec:<24} {operation:<14} {count:>8}");
        }
    }

    let _ = writeln!(out, "\n# by syntax");
    let _ = writeln!(out, "{}", syntax_table_header("syntax"));
    let _ = writeln!(out, "{}", "-".repeat(80));
    let _ = writeln!(out, "{}", syntax_table_row("css", &by_syntax.css));
    let _ = writeln!(out, "{}", syntax_table_row("scss", &by_syntax.scss));
    let _ = writeln!(out, "{}", syntax_table_row("sass", &by_syntax.sass));
    let _ = writeln!(out, "{}", syntax_table_row("less", &by_syntax.less));
    let _ = writeln!(out, "{}", syntax_table_row("html", &by_syntax.html));
    let _ = writeln!(
        out,
        "{}",
        syntax_table_row("css-in-js", &by_syntax.css_in_js)
    );
    let _ = writeln!(
        out,
        "{}",
        syntax_table_row("other (skip)", &by_syntax.unsupported)
    );
    let _ = writeln!(out, "{}", "-".repeat(80));
    let _ = writeln!(out, "{}", syntax_table_row("total", total));

    let _ = writeln!(out, "\n# failures by category");
    let total_non_pass = total.failed + total.panic;
    if global_failures.is_empty() {
        let _ = writeln!(out, "none");
    } else {
        let _ = writeln!(out, "{:<24} {:>8} {:>9}", "category", "count", "share%");
        let _ = writeln!(out, "{}", "-".repeat(43));
        for (kind, &count) in global_failures {
            let pct = if total_non_pass == 0 {
                0.0
            } else {
                (count as f64 / total_non_pass as f64) * 100.0
            };
            let _ = writeln!(out, "{:<24} {:>8} {:>8.2}%", kind.as_str(), count, pct);
        }
    }

    let _ = writeln!(out, "\n# by rule");
    let _ = writeln!(
        out,
        "{:<7} {:<46} {:>6} {:>6} {:>5} {:>6} {:>5} {:>5} {:>8}",
        "status", "rule", "strict", "eval", "perr", "failed", "panic", "skip", "strict%"
    );
    let _ = writeln!(out, "{}", "-".repeat(102));
    for report in rule_reports {
        let t = &report.tally;
        let _ = writeln!(
            out,
            "[{}] {:<46} {:>6} {:>6} {:>5} {:>6} {:>5} {:>5} {:>7.1}%",
            report.status_tag(),
            report.rule_name,
            t.strict,
            t.evaluated(),
            t.perr,
            t.failed,
            t.panic,
            t.skipped(),
            t.strict_pct()
        );
    }

    out
}

/// Renders `failures.snap`: one line per failing or panicking case.
pub(crate) fn render_failures_snapshot(rule_reports: &[RuleReport], total: &Tally) -> String {
    let mut out = String::with_capacity(64 * 1024);
    let _ = writeln!(out, "# oxstyle stylelint conformance failures");
    for suite in SUITES {
        let _ = writeln!(out, "# upstream: {} @ {}", suite.url, suite.sha);
    }
    let _ = writeln!(
        out,
        "# total_failures: {} (failed: {}, panic: {})",
        total.failed + total.panic,
        total.failed,
        total.panic
    );
    let _ = writeln!(out);

    let mut count = 0usize;
    for report in rule_reports {
        for f in &report.failures {
            count += 1;
            let _ = writeln!(
                out,
                "{:<21} {:<48} ({:<4}) {} | code: {}",
                f.kind.as_str(),
                f.coord,
                f.syntax,
                f.detail,
                f.code_preview
            );
        }
    }
    // Keep the ledger self-checking against the total recorded in its header.
    assert_eq!(
        count,
        total.failed + total.panic,
        "failures.snap line count mismatch"
    );
    if count == 0 {
        let _ = writeln!(out, "none");
    }
    out
}

// Snapshot files are committed with LF; compare CRLF checkouts identically.
fn normalize_newlines(text: &str) -> Cow<'_, str> {
    text.cow_replace("\r\n", "\n")
}

/// Compares a snapshot file against freshly rendered content with normalized
/// line endings.
///
/// On mismatch prints up to 15 differing lines and returns false.
pub(crate) fn verify_snapshot_file(path: &Path, expected_content: &str) -> bool {
    let Ok(disk_raw) = fs::read_to_string(path) else {
        eprintln!("snapshot missing on disk: {}", path.display());
        return false;
    };
    let disk = normalize_newlines(&disk_raw);
    let expected = normalize_newlines(expected_content);
    if disk == expected {
        return true;
    }

    eprintln!("snapshot mismatch in {}:", path.display());
    let disk_lines: Vec<&str> = disk.lines().collect();
    let exp_lines: Vec<&str> = expected.lines().collect();
    let max_lines = disk_lines.len().max(exp_lines.len());
    let mut shown = 0usize;
    for idx in 0..max_lines {
        let d = disk_lines.get(idx).copied();
        let e = exp_lines.get(idx).copied();
        if d != e {
            eprintln!("  line {}:", idx + 1);
            if let Some(d_line) = d {
                eprintln!("    - disk:     {d_line}");
            }
            if let Some(e_line) = e {
                eprintln!("    + current:  {e_line}");
            }
            shown += 1;
            if shown >= 15 {
                eprintln!("  ... (further diff lines omitted)");
                break;
            }
        }
    }
    false
}
