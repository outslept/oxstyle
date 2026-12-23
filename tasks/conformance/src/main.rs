//! Stylelint conformance runner and snapshot ratchet for `oxstyle`.
//!
//! Evaluates upstream rule test suites (Stylelint standard, `stylelint-order`,
//! `stylelint-scss`, `stylelint-less`, `stylelint-stylistic`) against `oxstyle` across all supported
//! syntaxes (`css`, `scss`, `sass`, `less`), isolating panics per test case and
//! writing deterministic snapshot files under `tasks/conformance/snapshots/`.
//!
//! Upstream repositories are pinned by URL and commit SHA, cloned shallowly
//! into git-ignored `tasks/conformance/repos/`, and their JavaScript rule tests
//! are extracted at runtime with `scripts/extract-tests.mjs` (Node, no `node_modules`).
//! No generated fixture corpus is committed.
//!
//! - `summary.snap` - global metrics, per-syntax breakdown, failure kind
//!   distribution, and per-rule conformance table.
//! - `failures.snap` - one-line-per-case ledger of every failing or panicking
//!   test case with canonical coordinates for `git diff`.
//!
//! ```text
//! cargo run --release -p oxstyle-conformance                    # full run, write snapshots
//! cargo run --release -p oxstyle-conformance -- --check         # CI mode: verify snapshots match
//! cargo run --release -p oxstyle-conformance -- color -v        # filter rules & print failures
//! cargo run --release -p oxstyle-conformance -- --suite stylelint-scss  # only selected suite(s)
//! cargo run --release -p oxstyle-conformance -- --clone         # clone/update pinned repos only
//! cargo run --release -p oxstyle-conformance -- --clean         # remove cloned upstream repos
//! ```

#![expect(
    clippy::print_stdout,
    clippy::print_stderr,
    reason = "the conformance CLI writes its report to stdout and diagnostics to stderr"
)]

mod corpus;
mod evaluate;
mod model;
mod snapshot;

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Write as _};
use std::panic;
use std::process::ExitCode;

use clap::Parser;

use crate::corpus::{SUITES, Suite, ensure_repo, extract_all, repos_dir, snapshots_dir};
use crate::evaluate::run_group;
use crate::model::{BySyntax, ExtractionMetadata, FailureKind, RuleReport, Tally, TestGroup};
use crate::snapshot::{render_failures_snapshot, render_summary_snapshot, verify_snapshot_file};

/// Stack size (64 MiB) for the conformance worker thread so deeply nested CSS
/// fixtures do not overflow the default stack on Windows (1 MiB) or Linux (8 MiB).
const WORKER_STACK_SIZE: usize = 64 * 1024 * 1024;

#[derive(Parser, Debug)]
#[command(
    name = "oxstyle-conformance",
    about = "Stylelint conformance suite runner"
)]
struct Cli {
    /// Filter rules by substring (e.g. `color`, `block-no-empty`).
    /// Partial runs print to stdout and leave snapshot files untouched.
    filters: Vec<String>,

    /// Only run the named upstream suite(s): stylelint, stylelint-order,
    /// stylelint-scss, stylelint-less, stylelint-stylistic. Repeatable; defaults to all suites.
    #[arg(short, long = "suite", value_name = "NAME")]
    suites: Vec<String>,

    /// Print individual failure records to stdout.
    /// Automatically enabled when rule filters or suite selection are provided.
    #[arg(short, long)]
    verbose: bool,

    /// Verify that generated snapshots match `tasks/conformance/snapshots/*.snap`
    /// and that zero panics occurred. Returns non-zero exit code on mismatch.
    #[arg(long)]
    check: bool,

    /// Only clone/update the selected upstream suites at their pinned SHAs.
    #[arg(long)]
    clone: bool,

    /// Remove `tasks/conformance/repos`.
    #[arg(long)]
    clean: bool,
}

/// Runs the selected extracted rules, prints the report, and either verifies or
/// writes snapshots. Returns failure on snapshot mismatch or any case panic.
fn execute_suite(
    cli: &Cli,
    extracted: &BTreeMap<String, Vec<TestGroup>>,
    metadata: &ExtractionMetadata,
    full_run: bool,
) -> ExitCode {
    // Partial runs print failures by default; full runs only do when requested.
    let verbose = cli.verbose || !full_run || std::env::var_os("VERBOSE").is_some();

    let mut total = Tally::default();
    let mut total_by_syntax = BySyntax::default();
    let mut global_failures: BTreeMap<FailureKind, usize> = BTreeMap::new();
    let mut rule_reports: Vec<RuleReport> = Vec::with_capacity(extracted.len());

    for (rule_name, groups) in extracted {
        if !cli.filters.is_empty() && !cli.filters.iter().any(|f| rule_name.contains(f.as_str())) {
            continue;
        }

        let mut report = RuleReport::new(rule_name.clone());
        for (group_idx, group) in groups.iter().enumerate() {
            run_group(group, group_idx, &mut report);
        }

        // Invariant 1: Per-rule balance
        report.tally.assert_balanced(&report.rule_name);
        // Invariant 2: Per-rule syntax sum matches rule tally
        assert_eq!(
            report.tally,
            report.by_syntax.total(),
            "syntax breakdown mismatch for rule {}",
            report.rule_name
        );
        // Invariant 3: Failure records match failed + panic count
        assert_eq!(
            report.failures.len(),
            report.tally.failed + report.tally.panic,
            "failure record count mismatch for rule {}",
            report.rule_name
        );

        total.add(&report.tally);
        total_by_syntax.add(&report.by_syntax);
        for (&kind, &count) in &report.failures_by_kind {
            *global_failures.entry(kind).or_insert(0) += count;
        }
        rule_reports.push(report);
    }

    // Invariant 4: Global balances
    total.assert_balanced("global total");
    assert_eq!(
        total,
        total_by_syntax.total(),
        "global syntax breakdown mismatch"
    );
    assert_eq!(
        global_failures.values().sum::<usize>(),
        total.failed + total.panic,
        "global failure kind sum mismatch"
    );

    let summary_text = render_summary_snapshot(
        &rule_reports,
        &total,
        &total_by_syntax,
        &global_failures,
        metadata,
    );
    // Partial runs leave `failures.snap` untouched; check mode always verifies it.
    let failures_text =
        (full_run || cli.check).then(|| render_failures_snapshot(&rule_reports, &total));

    println!("\n{summary_text}");

    if verbose {
        let mut printed = 0usize;
        for report in &rule_reports {
            if report.failures.is_empty() {
                continue;
            }
            println!(
                "--- {} ({} failures) ---",
                report.rule_name,
                report.failures.len()
            );
            for f in &report.failures {
                println!(
                    "  [{:<19}] {} ({}) {} | code: {}",
                    f.kind.as_str(),
                    f.coord,
                    f.syntax,
                    f.detail,
                    f.code_preview
                );
                printed += 1;
            }
        }
        if printed > 0 {
            println!();
        }
    }

    let snap_dir = snapshots_dir();
    let summary_path = snap_dir.join("summary.snap");
    let failures_path = snap_dir.join("failures.snap");

    if cli.check {
        if !full_run {
            eprintln!("error: `--check` cannot be combined with rule filters or suite selection");
            return ExitCode::FAILURE;
        }
        let summary_ok = verify_snapshot_file(&summary_path, &summary_text);
        let failures_ok = failures_text
            .as_deref()
            .is_some_and(|text| verify_snapshot_file(&failures_path, text));
        if total.panic > 0 {
            eprintln!(
                "error: {} case(s) panicked during conformance run",
                total.panic
            );
            return ExitCode::FAILURE;
        }
        if summary_ok && failures_ok {
            println!("conformance snapshots are up to date.");
            return ExitCode::SUCCESS;
        }
        eprintln!(
            "\nsnapshots out of date. Run `cargo run --release -p oxstyle-conformance` and review `git diff`."
        );
        return ExitCode::FAILURE;
    }

    if full_run {
        if let Err(err) = fs::create_dir_all(&snap_dir) {
            eprintln!("failed to create {}: {err}", snap_dir.display());
            return ExitCode::FAILURE;
        }
        if let Err(err) = fs::write(&summary_path, &summary_text) {
            eprintln!("failed to write {}: {err}", summary_path.display());
            return ExitCode::FAILURE;
        }
        if let Some(failures_text) = &failures_text
            && let Err(err) = fs::write(&failures_path, failures_text)
        {
            eprintln!("failed to write {}: {err}", failures_path.display());
            return ExitCode::FAILURE;
        }
        println!("snapshots written to {}", snap_dir.display());
    } else {
        println!("(partial run — snapshots left unchanged)");
    }

    if total.panic > 0 {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

fn main() -> ExitCode {
    let mut cli = Cli::parse();
    // Support the legacy `RULE` environment variable when no positional filter
    // is supplied.
    if cli.filters.is_empty()
        && let Ok(env_rule) = std::env::var("RULE")
        && !env_rule.is_empty()
    {
        cli.filters.push(env_rule);
    }

    if cli.clean {
        let dir = repos_dir();
        match fs::remove_dir_all(&dir) {
            Ok(()) => println!("removed {}", dir.display()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => println!("nothing to remove"),
            Err(e) => {
                eprintln!("failed to remove {}: {e}", dir.display());
                return ExitCode::FAILURE;
            }
        }
        return ExitCode::SUCCESS;
    }

    if let Some(unknown) = cli
        .suites
        .iter()
        .find(|name| !SUITES.iter().any(|s| s.name == name.as_str()))
    {
        let available = SUITES
            .iter()
            .map(|suite| suite.name)
            .collect::<Vec<_>>()
            .join(", ");
        eprintln!("unknown suite `{unknown}`; available: {available}");
        return ExitCode::FAILURE;
    }
    let selected: Vec<&Suite> = SUITES
        .iter()
        .filter(|suite| cli.suites.is_empty() || cli.suites.iter().any(|name| name == suite.name))
        .collect();
    if cli.check && (!cli.filters.is_empty() || selected.len() != SUITES.len()) {
        eprintln!("error: `--check` cannot be combined with rule filters or suite selection");
        return ExitCode::FAILURE;
    }

    // Extraction imports every suite regardless of `--suite`, so a normal run
    // ensures all checkouts exist; `--clone` updates only the selected ones.
    let clone_targets: Vec<&Suite> = if cli.clone {
        selected.clone()
    } else {
        SUITES.iter().collect()
    };

    println!("cloning into {}", repos_dir().display());
    let mut clone_failed = false;
    for suite in &clone_targets {
        print!("  {:<16} {}  ", suite.name, &suite.sha[..12]);
        io::stdout().flush().ok();
        match ensure_repo(suite) {
            Ok(true) => println!("fetched"),
            Ok(false) => println!("up-to-date"),
            Err(err) => {
                println!("ERROR: {err}");
                clone_failed = true;
            }
        }
    }
    if clone_failed {
        eprintln!("\none or more clones failed (network?); re-run or use `--clone` to retry.");
        return ExitCode::FAILURE;
    }

    if cli.clone {
        return ExitCode::SUCCESS;
    }

    println!("extracting tests");
    let corpus = match extract_all() {
        Ok(corpus) => corpus,
        Err(err) => {
            eprintln!("failed to extract tests: {err}");
            return ExitCode::FAILURE;
        }
    };
    let metadata = corpus.metadata;
    let mut extracted = corpus.rules;

    // Rule keys use suite prefixes (`order__`, `scss__`, ...); standard rules
    // have no prefix, so exclude the other suites explicitly.
    if selected.len() != SUITES.len() {
        extracted.retain(|rule_name, _| {
            selected.iter().any(|suite| {
                if suite.key == "standard" {
                    !["order__", "scss__", "less__", "stylistic__"]
                        .iter()
                        .any(|prefix| rule_name.starts_with(prefix))
                } else {
                    rule_name
                        .strip_prefix(suite.key)
                        .is_some_and(|rest| rest.starts_with("__"))
                }
            })
        });
    }

    let full_run = cli.filters.is_empty() && selected.len() == SUITES.len();
    // Per-case panics are captured and reported by `evaluate`; silence the
    // default hook so they do not flood stderr before the summary.
    let prev_hook = panic::take_hook();
    panic::set_hook(Box::new(|_| {}));

    // A dedicated worker with a large stack keeps deeply nested fixtures from
    // overflowing the platform's default thread stack.
    let worker = std::thread::Builder::new()
        .name("oxstyle-conformance".to_string())
        .stack_size(WORKER_STACK_SIZE)
        .spawn(move || execute_suite(&cli, &extracted, &metadata, full_run));

    let exit_code = match worker {
        Ok(handle) => handle.join().unwrap_or_else(|_| {
            eprintln!("conformance worker thread crashed unexpectedly");
            ExitCode::FAILURE
        }),
        Err(err) => {
            eprintln!("failed to spawn conformance worker thread: {err}");
            ExitCode::FAILURE
        }
    };

    panic::set_hook(prev_hook);
    exit_code
}
