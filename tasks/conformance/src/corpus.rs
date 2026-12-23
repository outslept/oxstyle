//! Pinned upstream repositories and test corpus extraction.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::model::ExtractedCorpus;

/// An upstream test corpus, pinned to a fixed commit.
pub(crate) struct Suite {
    /// Directory name under `tasks/conformance/repos/` and the `--suite` selector.
    pub(crate) name: &'static str,
    /// Git remote to clone from.
    pub(crate) url: &'static str,
    /// Pinned commit SHA. Bump deliberately to ingest upstream changes.
    pub(crate) sha: &'static str,
    /// Cone-mode sparse-checkout directories; empty means a full checkout.
    pub(crate) sparse: &'static [&'static str],
    /// Extracted rule-group key; `standard` has no report prefix.
    pub(crate) key: &'static str,
}

/// The conformance corpora, pinned by tag-independent commit SHAs.
pub(crate) const SUITES: &[Suite] = &[
    Suite {
        name: "stylelint",
        url: "https://github.com/stylelint/stylelint.git",
        sha: "02f81bf67fe4f4b388ef1f87d66839d39269d57c",
        sparse: &["lib"],
        key: "standard",
    },
    Suite {
        name: "stylelint-order",
        url: "https://github.com/hudochenkov/stylelint-order.git",
        sha: "ec82b0c75369d26f84125fa2b46f80b2c79f681c",
        sparse: &["rules", "utils"],
        key: "order",
    },
    Suite {
        name: "stylelint-scss",
        url: "https://github.com/stylelint-scss/stylelint-scss.git",
        sha: "f45bafce3aac0b15dc66cb0db40076395c503015",
        sparse: &["src"],
        key: "scss",
    },
    Suite {
        name: "stylelint-less",
        url: "https://github.com/stylelint-less/stylelint-less.git",
        sha: "ac56c8bdb027ded5d73275dc2f0640d4cbe5d6e4",
        sparse: &["packages/stylelint-less/src"],
        key: "less",
    },
    Suite {
        name: "stylelint-stylistic",
        url: "https://github.com/stylelint-stylistic/stylelint-stylistic.git",
        sha: "4404f2ed0cfa52df526b0125ad6dabb67a691207",
        sparse: &["lib"],
        key: "stylistic",
    },
];

// All paths are anchored at `tasks/conformance` so the runner works from any cwd.
fn manifest_dir() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

/// Repository root resolved from the conformance crate's manifest directory.
pub(crate) fn workspace_root() -> PathBuf {
    manifest_dir().join("../..")
}

/// Directory holding pinned upstream checkouts (git-ignored).
pub(crate) fn repos_dir() -> PathBuf {
    manifest_dir().join("repos")
}

/// Directory holding committed conformance snapshots.
pub(crate) fn snapshots_dir() -> PathBuf {
    manifest_dir().join("snapshots")
}

fn git(dir: &Path, args: &[&str]) -> io::Result<std::process::Output> {
    Command::new("git").arg("-C").arg(dir).args(args).output()
}

// Convert non-zero exits into IO errors with trimmed stderr for diagnostics.
fn git_ok(dir: &Path, args: &[&str]) -> io::Result<()> {
    let output = git(dir, args)?;
    if output.status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "`git {}` failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        )))
    }
}

/// Clone or update `suite` to its pinned SHA. Returns `Ok(true)` if a network
/// fetch happened, `Ok(false)` if the checkout was already at the pinned SHA.
pub(crate) fn ensure_repo(suite: &Suite) -> io::Result<bool> {
    let dir = repos_dir().join(suite.name);

    // Initialize in place so `git -C dir` works even before the first fetch.
    if !dir.join(".git").is_dir() {
        fs::create_dir_all(&dir)?;
        git_ok(&dir, &["init", "-q"])?;
    }

    let has_origin = git(&dir, &["remote", "get-url", "origin"]).is_ok_and(|o| o.status.success());
    if !has_origin {
        git_ok(&dir, &["remote", "add", "origin", suite.url])?;
    }

    // Already at the pinned commit; no network fetch needed.
    if let Ok(out) = git(&dir, &["rev-parse", "HEAD"])
        && out.status.success()
        && String::from_utf8_lossy(&out.stdout).trim() == suite.sha
    {
        return Ok(false);
    }

    // Sparse suites fetch only the directories holding rules and tests.
    let sparse = !suite.sparse.is_empty();
    if sparse {
        git_ok(&dir, &["sparse-checkout", "init", "--cone"])?;
        let mut args = vec!["sparse-checkout", "set"];
        args.extend_from_slice(suite.sparse);
        git_ok(&dir, &args)?;
    }

    let mut fetch = vec!["fetch", "-q", "--depth", "1"];
    if sparse {
        fetch.push("--filter=blob:none");
    }
    fetch.extend_from_slice(&["origin", suite.sha]);
    git_ok(&dir, &fetch)?;
    git_ok(&dir, &["checkout", "-q", "FETCH_HEAD"])?;
    Ok(true)
}

/// Runs `scripts/extract-tests.mjs`, forwards its diagnostics and validates the
/// returned corpus metadata before use.
pub(crate) fn extract_all() -> io::Result<ExtractedCorpus> {
    let script = manifest_dir().join("scripts").join("extract-tests.mjs");
    if !script.exists() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("extractor script not found at {}", script.display()),
        ));
    }
    let output = Command::new("node").arg(&script).output()?;
    // Forward extractor diagnostics before checking status so failures include context.
    if !output.stderr.is_empty() {
        eprint!("{}", String::from_utf8_lossy(&output.stderr));
    }
    if !output.status.success() {
        return Err(io::Error::other(format!(
            "extract-tests.mjs failed (exit {})",
            output.status
        )));
    }
    let corpus: ExtractedCorpus = serde_json::from_slice(&output.stdout)
        .map_err(|err| io::Error::other(format!("failed to parse extracted tests: {err}")))?;
    // Fail early on mismatched counters or failed file imports.
    corpus
        .metadata
        .validate(&corpus.rules)
        .map_err(io::Error::other)?;
    Ok(corpus)
}
