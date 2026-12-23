use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::atomic::{AtomicUsize, Ordering},
};

use serde_json::Value;

struct TempDir(PathBuf);

static TEMP_COUNTER: AtomicUsize = AtomicUsize::new(0);

impl TempDir {
    fn new(name: &str) -> Self {
        let id = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "oxstyle-cli-test-{}-{name}-{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn write(dir: &Path, name: &str, text: &str) {
    let path = dir.join(name);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, text).unwrap();
}

fn run(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_oxstyle"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap()
}

fn stderr_text(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn ci_formatters_produce_valid_reports() {
    let dir = TempDir::new("formatters");
    write(
        dir.path(),
        ".oxstylerc.json",
        r#"{"rules":{"block-no-empty":true}}"#,
    );
    write(dir.path(), "a.css", "a {}");

    let output = run(dir.path(), &["--formatter", "checkstyle", "a.css"]);
    assert_eq!(output.status.code(), Some(2));
    let text = stderr_text(&output);
    assert!(text.starts_with("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n"));
    assert!(text.contains("<file name=\"a.css\">"), "{text}");
    assert!(text.contains("source=\"block-no-empty\""), "{text}");
    assert!(text.contains("severity=\"error\""), "{text}");

    let output = run(dir.path(), &["--formatter", "junit", "a.css"]);
    assert_eq!(output.status.code(), Some(2));
    let text = stderr_text(&output);
    assert!(
        text.contains("<testsuites name=\"Oxstyle\" tests=\"1\" failures=\"0\" errors=\"1\">"),
        "{text}"
    );
    assert!(
        text.contains("<testcase name=\"block-no-empty\">"),
        "{text}"
    );
    assert!(text.contains("<error message="), "{text}");

    let output = run(dir.path(), &["--formatter", "sarif", "a.css"]);
    assert_eq!(output.status.code(), Some(2));
    let value: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(value["version"], "2.1.0");
    let run = &value["runs"][0];
    assert_eq!(run["tool"]["driver"]["name"], "oxstyle");
    assert_eq!(run["results"][0]["ruleId"], "block-no-empty");
    assert_eq!(run["results"][0]["level"], "error");
    assert_eq!(run["columnKind"], "utf16CodeUnits");
}

#[test]
fn rule_filters_deny_warnings_and_silent_work_end_to_end() {
    let dir = TempDir::new("filters");
    write(
        dir.path(),
        ".oxstylerc.json",
        r#"{"rules":{"block-no-empty":true}}"#,
    );
    write(dir.path(), "a.css", "a {}");

    let output = run(
        dir.path(),
        &["--formatter", "json", "-W", "block-no-empty", "a.css"],
    );
    assert_eq!(output.status.code(), Some(0));
    let value: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(value[0]["warnings"][0]["severity"], "warning");

    let output = run(
        dir.path(),
        &[
            "--formatter",
            "json",
            "-W",
            "block-no-empty",
            "--deny-warnings",
            "a.css",
        ],
    );
    assert_eq!(output.status.code(), Some(2));

    let output = run(
        dir.path(),
        &[
            "-W",
            "block-no-empty",
            "--deny-warnings",
            "--silent",
            "a.css",
        ],
    );
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    assert!(output.stderr.is_empty(), "{}", stderr_text(&output));

    let output = run(
        dir.path(),
        &["--formatter", "json", "-A", "block-no-empty", "a.css"],
    );
    assert_eq!(output.status.code(), Some(0));
    let value: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert!(value[0]["warnings"].as_array().unwrap().is_empty());

    let output = run(
        dir.path(),
        &[
            "--formatter",
            "json",
            "-A",
            "all",
            "-D",
            "block-no-empty",
            "a.css",
        ],
    );
    assert_eq!(output.status.code(), Some(2));
    let value: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(value[0]["warnings"][0]["rule"], "block-no-empty");
    assert_eq!(value[0]["warnings"][0]["severity"], "error");
}

#[test]
fn debug_timings_and_threads_work_end_to_end() {
    let dir = TempDir::new("timings");
    write(
        dir.path(),
        ".oxstylerc.json",
        r#"{"rules":{"block-no-empty":true}}"#,
    );
    write(dir.path(), "a.css", "a {}");

    let output = run(dir.path(), &["--debug=timings", "--threads", "1", "a.css"]);
    assert_eq!(output.status.code(), Some(2));
    let text = stderr_text(&output);
    assert!(text.contains("Rule timings:"), "{text}");
    assert!(text.contains("block-no-empty"), "{text}");
    assert!(text.contains("Time (ms)"), "{text}");
}

#[test]
fn no_ignore_kinds_filter_the_right_sources() {
    let dir = TempDir::new("no-ignore");
    write(
        dir.path(),
        ".oxstylerc.json",
        r#"{"rules":{"block-no-empty":true},"ignoreFiles":["config-ignored.css"]}"#,
    );
    write(dir.path(), ".oxstyleignore", "ignored.css\n");
    write(dir.path(), "a.css", "a {}");
    write(dir.path(), "ignored.css", "a {}");
    write(dir.path(), "config-ignored.css", "a {}");
    write(dir.path(), "node_modules/n.css", "a {}");

    let output = run(dir.path(), &["--debug=files", "."]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&output.stdout), "a.css\n");

    let output = run(dir.path(), &["--debug=files", "--no-ignore=cli", "."]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "a.css\nignored.css\n"
    );

    let output = run(dir.path(), &["--debug=files", "--no-ignore=config", "."]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "a.css\nconfig-ignored.css\n"
    );

    let output = run(
        dir.path(),
        &[
            "--debug=files",
            "--no-ignore=all",
            "--disable-default-ignores",
            ".",
        ],
    );
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "a.css\nconfig-ignored.css\nignored.css\nnode_modules/n.css\n"
    );

    let output = run(
        dir.path(),
        &[
            "--formatter",
            "json",
            "--no-ignore=config",
            "config-ignored.css",
        ],
    );
    assert_eq!(output.status.code(), Some(2));
    let value: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(value[0]["warnings"][0]["rule"], "block-no-empty");

    let output = run(dir.path(), &["--formatter", "json", "config-ignored.css"]);
    assert_eq!(output.status.code(), Some(0));
}
