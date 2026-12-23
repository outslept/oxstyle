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

const DEFAULT_WARMUP: usize = 5;
const DEFAULT_ITERATIONS: usize = 20;
const DEFAULT_EXTENSION: &str = "scss";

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

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let config_path = Path::new(&args[1]);
    let warmup: usize = args
        .get(2)
        .and_then(|value| value.parse().ok())
        .unwrap_or(DEFAULT_WARMUP);
    let iterations: usize = args
        .get(3)
        .and_then(|value| value.parse().ok())
        .filter(|&value| value > 0)
        .unwrap_or(DEFAULT_ITERATIONS);
    let extension = args.get(4).map(String::as_str).unwrap_or(DEFAULT_EXTENSION);
    let roots: Vec<&String> = args.iter().skip(5).collect();
    assert!(!roots.is_empty(), "at least one root directory is required");

    let config = LoadedConfig::from_file(config_path, LintPatch::default()).expect("load config");
    let mut paths = Vec::new();
    for root in roots {
        collect_files(Path::new(root), extension, &mut paths);
    }
    paths.sort();
    paths.dedup();
    let sources: Vec<(PathBuf, String)> = paths
        .into_iter()
        .map(|path| {
            let text = fs::read_to_string(&path).expect("read source");
            (path, text)
        })
        .collect();
    let lines: usize = sources.iter().map(|(_, text)| text.lines().count()).sum();
    let bytes: usize = sources.iter().map(|(_, text)| text.len()).sum();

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
    let output = serde_json::json!({
        "files": sources.len(),
        "lines": lines,
        "bytes": bytes,
        "threads": rayon::current_num_threads(),
        "warmup": warmup,
        "iterations": iterations,
        "samples": times,
        "warnings": warnings,
    });
    println!("{output}");
}
