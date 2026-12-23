//! Shared inputs and Criterion harness re-exports for the `benches/` targets.
//!
//! Like the oxc benchmarks, real-world inputs are pinned by URL and cached in
//! `target/benchmark-inputs` on first use, so repeated runs are offline.

use std::{
    fs,
    io::Read as _,
    path::{Path, PathBuf},
};

pub use criterion::{BenchmarkId, Criterion, black_box, criterion_group, criterion_main};
use oxstyle::{LintPatch, LoadedConfig, Syntax};

#[derive(Debug)]
pub struct BenchmarkFile {
    /// Display name of the cached input.
    pub name: String,
    /// Stylesheet source text.
    pub source: String,
    /// Syntax matching the source file extension.
    pub syntax: Syntax,
}

// Pinned upstream inputs. Each URL is hashed into the cache filename, so
// bumping a URL version creates a fresh cache entry instead of reusing stale
// content.
const INPUTS: &[(&str, &str, Syntax)] = &[
    (
        "normalize.css",
        "https://cdn.jsdelivr.net/npm/normalize.css@8.0.1/normalize.css",
        Syntax::Css,
    ),
    (
        "bootstrap-reboot.css",
        "https://cdn.jsdelivr.net/npm/bootstrap@5.3.8/dist/css/bootstrap-reboot.css",
        Syntax::Css,
    ),
    (
        "github-markdown.css",
        "https://cdn.jsdelivr.net/npm/github-markdown-css@5.8.1/github-markdown.css",
        Syntax::Css,
    ),
    (
        "bootstrap-grid.css",
        "https://cdn.jsdelivr.net/npm/bootstrap@5.3.8/dist/css/bootstrap-grid.css",
        Syntax::Css,
    ),
    (
        "bootstrap-v5-variables.scss",
        "https://cdn.jsdelivr.net/gh/twbs/bootstrap@v5.3.8/scss/_variables.scss",
        Syntax::Scss,
    ),
    (
        "bootstrap-v5-reboot.scss",
        "https://cdn.jsdelivr.net/gh/twbs/bootstrap@v5.3.8/scss/_reboot.scss",
        Syntax::Scss,
    ),
    (
        "bootstrap-v3-scaffolding.less",
        "https://cdn.jsdelivr.net/gh/twbs/bootstrap@v3.4.1/less/scaffolding.less",
        Syntax::Less,
    ),
    (
        "bulma-card.sass",
        "https://cdn.jsdelivr.net/npm/bulma@0.9.4/sass/components/card.sass",
        Syntax::Sass,
    ),
];

/// The standard preset matching a file's syntax, including plugin rules.
///
/// # Panics
///
/// Panics if the built-in standard preset fails to load.
#[must_use]
pub fn config_for(syntax: Syntax) -> LoadedConfig {
    let preset = match syntax {
        Syntax::Css => "stylelint-config-standard",
        Syntax::Scss | Syntax::Sass => "stylelint-config-standard-scss",
        Syntax::Less => "stylelint-config-standard-less",
    };
    let value = serde_json::json!({ "extends": preset });
    LoadedConfig::from_json(
        value,
        Path::new(env!("CARGO_MANIFEST_DIR")),
        LintPatch::default(),
    )
    .expect("standard preset config is valid")
}

// Keep downloaded inputs under the workspace `target/` directory: shared across
// bench targets and ignored by git.
fn data_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/benchmark-inputs")
}

// FNV-1a: stable across Rust and platform versions, with no URL characters to
// escape in cache filenames.
fn url_hash(url: &str) -> u64 {
    url.bytes().fold(0xcbf2_9ce4_8422_2325u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

// Key cache files by URL hash so inputs with the same basename do not share
// content. Rename legacy name-only caches on first access.
fn cache_path(name: &str, url: &str) -> PathBuf {
    let parsed = Path::new(name);
    let stem = parsed
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or(name);
    let extension = parsed
        .extension()
        .and_then(|value| value.to_str())
        .map_or_else(String::new, |value| format!(".{value}"));
    let keyed = data_dir().join(format!("{stem}-{:016x}{extension}", url_hash(url)));
    let legacy = data_dir().join(name);
    if !keyed.exists() && legacy.exists() {
        let _ = fs::rename(&legacy, &keyed);
    }
    keyed
}

// Read from the cache first; only a cache miss touches the network.
fn load(name: &str, url: &str) -> String {
    let path = cache_path(name, url);
    if let Ok(source) = fs::read_to_string(&path) {
        return source;
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("failed to create benchmark input directory");
    }
    let mut response = ureq::get(url)
        .call()
        .unwrap_or_else(|error| panic!("failed to download {url}: {error}"));
    let mut source = String::new();
    response
        .body_mut()
        .as_reader()
        .read_to_string(&mut source)
        .unwrap_or_else(|error| panic!("failed to read response body for {url}: {error}"));
    fs::write(&path, &source).unwrap_or_else(|error| {
        panic!(
            "failed to cache benchmark input {}: {error}",
            path.display()
        )
    });
    source
}

/// Loads every pinned input through the on-disk cache.
///
/// The returned order matches `INPUTS`, so benchmark IDs and reports stay stable.
#[must_use]
pub fn inputs() -> Vec<BenchmarkFile> {
    INPUTS
        .iter()
        .map(|&(name, url, syntax)| BenchmarkFile {
            name: name.to_string(),
            source: load(name, url),
            syntax,
        })
        .collect()
}
