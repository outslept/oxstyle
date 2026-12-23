//! Warm in-process files-API benchmark used by
//! `tasks/benchmark/scripts/warm.mjs`.
//!
//! Arguments: `<config> <warmup> <iterations> <extension> <root>...`.

#![expect(
    clippy::print_stdout,
    reason = "the benchmark example prints comparison measurements to stdout"
)]

use std::{
    fs,
    path::{Path, PathBuf},
    time::Instant,
};

use oxstyle::{LintPatch, LintSettings, LoadedConfig, lint_source};
use rayon::prelude::*;

// Recursively collect files matching `extension`, ignoring ASCII case.
fn collect_files(root: &Path, extension: &str, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(root).expect("read directory") {
        let entry = entry.expect("directory entry");
        let path = entry.path();
        if path.is_dir() {
            collect_files(&path, extension, out);
        } else if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case(extension))
        {
            out.push(path);
        }
    }
}

/// Returns median, nearest-rank p95, min and max in milliseconds.
///
/// Keep the percentile calculation in sync with `warm-stylelint.mjs` so the
/// comparison table uses identical statistics.
fn stats(mut times: Vec<f64>) -> (f64, f64, f64, f64) {
    times.sort_by(f64::total_cmp);
    let len = times.len();
    let median = if len.is_multiple_of(2) {
        (times[len / 2 - 1] + times[len / 2]) / 2.0
    } else {
        times[len / 2]
    };
    let p95_rank = ((len as f64 * 0.95).ceil() as usize).clamp(1, len);
    let p95 = times[p95_rank - 1];
    (median, p95, times[0], times[len - 1])
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let config_path = Path::new(&args[1]);
    // Positional arguments match `warm.mjs`; warmup defaults to 5, iterations to
    // 20, and the extension to `scss`.
    let warmup: usize = args
        .get(2)
        .and_then(|value| value.parse().ok())
        .unwrap_or(5);
    let iterations: usize = args
        .get(3)
        .and_then(|value| value.parse().ok())
        .filter(|&value| value > 0)
        .unwrap_or(20);
    let extension = args.get(4).map(String::as_str).unwrap_or("scss");
    let roots: Vec<&String> = args.iter().skip(5).collect();
    assert!(!roots.is_empty(), "at least one root directory is required");

    // Resolve the config once; every file and iteration reuses it.
    let config = LoadedConfig::from_file(config_path, LintPatch::default()).expect("load config");
    let mut paths = Vec::new();
    for root in roots {
        collect_files(Path::new(root), extension, &mut paths);
    }
    // Sort and deduplicate so overlapping roots do not lint a file twice.
    paths.sort();
    paths.dedup();
    let sources: Vec<(PathBuf, String)> = paths
        .into_iter()
        .map(|path| {
            let text = fs::read_to_string(&path).expect("read source");
            (path, text)
        })
        .collect();
    // Match `warm-stylelint.mjs`: `str::lines` ignores a trailing newline.
    let lines: usize = sources.iter().map(|(_, text)| text.lines().count()).sum();
    let bytes: usize = sources.iter().map(|(_, text)| text.len()).sum();
    // The `key=value` field order is parsed by `warm.mjs`; keep it stable.
    println!(
        "files={} lines={} bytes={} threads={} warmup={} iterations={}",
        sources.len(),
        lines,
        bytes,
        rayon::current_num_threads(),
        warmup,
        iterations
    );

    // Lint every source in parallel and return milliseconds plus warning count.
    let run_pass = || -> (f64, usize) {
        let start = Instant::now();
        let warnings: usize = sources
            .par_iter()
            .map(|(path, text)| {
                lint_source(text, Some(path), &config, LintSettings::default())
                    .warnings
                    .len()
            })
            .sum();
        (start.elapsed().as_secs_f64() * 1000.0, warnings)
    };

    for _ in 0..warmup {
        let _ = run_pass();
    }
    let mut times = Vec::with_capacity(iterations);
    let mut warnings = 0usize;
    for _ in 0..iterations {
        let (duration, count) = run_pass();
        times.push(duration);
        warnings = count;
    }
    let (median, p95, min, max) = stats(times);
    println!(
        "oxstyle api in-process: median={median:.3}ms p95={p95:.3}ms min={min:.3}ms max={max:.3}ms warnings={warnings}"
    );
}
