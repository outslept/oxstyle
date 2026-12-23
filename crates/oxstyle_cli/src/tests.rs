use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

use super::output::{has_output, max_warnings_exceeded_text, write_output_file};
use super::{CacheChoice, Cli, FixMode, checked_formatter, lint_settings};
use oxstyle::RuleOverrideAction;
use oxstyle::{LintPatch, LoadedConfig};
use oxstyle_report::{ColorChoice, Fixable, Formatter, Report, Severity, Terminal};
use serde_json::{Value, json};

fn lint_source(
    source: &str,
    path: Option<&Path>,
    config: &LoadedConfig,
    cli: &Cli,
) -> (Report, Option<String>) {
    let label = path.map_or_else(|| "<input css 1>".into(), |path| path.display().to_string());
    let linted = oxstyle::lint_source(source, path, config, lint_settings(cli));
    let fixed = linted.fixed.clone();
    let file = oxstyle::RunFile {
        source: label,
        linted: Some(linted),
        invalid_option_warnings: Vec::new(),
    };
    (Report::from_run_files_without_config_issues([file]), fixed)
}

fn loaded(config: Value) -> LoadedConfig {
    loaded_with(config, LintPatch::default())
}

fn loaded_with(config: Value, patch: LintPatch) -> LoadedConfig {
    LoadedConfig::from_json(config, &std::env::temp_dir(), patch).unwrap()
}

/// A terminal that is no tty, with Unicode symbols enabled.
fn terminal() -> Terminal {
    Terminal {
        stdout_is_tty: false,
        columns: 80,
        hyperlinks: false,
        unicode: true,
    }
}

#[test]
fn cli_exit_codes_follow_error_kinds() {
    use super::error::CliError;
    use oxstyle::{
        CacheError, ConfigFailure, ErrorKind, IoError, LintError, ProjectError, UsageError,
    };

    let exit_code = |error: ProjectError| CliError::from(error).exit_code();
    assert_eq!(
        exit_code(ProjectError::Usage(UsageError::InvalidGlob("bad".into()))),
        64
    );
    assert_eq!(
        exit_code(ProjectError::Config(ConfigFailure::NoConfig {
            subject: PathBuf::from("a.css"),
        })),
        78
    );
    assert_eq!(
        exit_code(ProjectError::Io(IoError::from_source(
            std::io::Error::other("boom")
        ))),
        1
    );
    assert_eq!(
        exit_code(ProjectError::Lint(LintError::InvalidCacheStrategy(
            CacheError::UnsupportedStrategy("foo".into()),
        ))),
        1
    );
    assert_eq!(
        ProjectError::Lint(LintError::NoFilesMatched).kind(),
        ErrorKind::Lint
    );
}

#[test]
fn short_version_and_output_flags_match_stylelint() {
    for flag in ["-v", "--version"] {
        let error = Cli::try_parse_from(["oxstyle", flag])
            .err()
            .unwrap_or_else(|| panic!("{flag} stops parsing"));
        assert_eq!(error.kind(), clap::error::ErrorKind::DisplayVersion);
    }
    let cli = Cli::try_parse_from(["oxstyle"]).unwrap();
    assert_eq!(cli.output_file, None);
    for (flag, value) in [("-o", "short.txt"), ("--output-file", "long.txt")] {
        let cli = Cli::try_parse_from(["oxstyle", flag, value]).unwrap();
        assert_eq!(
            cli.output_file,
            Some(std::path::PathBuf::from(value)),
            "{flag}"
        );
    }
}

#[test]
fn cache_flags_parse_and_print_config_errors_match_stylelint() {
    let cli = Cli::try_parse_from(["oxstyle"]).unwrap();
    assert_eq!(cli.cache_choice(), CacheChoice::Auto);
    let cli = Cli::try_parse_from(["oxstyle", "--cache"]).unwrap();
    assert_eq!(cli.cache_choice(), CacheChoice::Enabled);
    let cli = Cli::try_parse_from(["oxstyle", "--no-cache"]).unwrap();
    assert_eq!(cli.cache_choice(), CacheChoice::Disabled);
    let cli = Cli::try_parse_from(["oxstyle", "--cache", "--no-cache"]).unwrap();
    assert_eq!(cli.cache_choice(), CacheChoice::Disabled);
    let cli = Cli::try_parse_from(["oxstyle", "--no-cache", "--cache"]).unwrap();
    assert_eq!(cli.cache_choice(), CacheChoice::Enabled);
    let cli = Cli::try_parse_from([
        "oxstyle",
        "--cache",
        "--cache-location",
        ".cache",
        "--cache-strategy",
        "content",
    ])
    .unwrap();
    assert_eq!(cli.cache_location.as_deref(), Some(".cache"));
    assert_eq!(cli.cache_strategy.as_deref(), Some("content"));

    let cli = Cli::try_parse_from(["oxstyle", "--print-config"]).unwrap();
    let error = super::print_config(&cli).unwrap_err();
    assert_eq!(
        error.to_string(),
        "The --print-config option must be used with exactly one file path."
    );
    let cli = Cli::try_parse_from(["oxstyle", "--print-config", "*.css"]).unwrap();
    let error = super::print_config(&cli).unwrap_err();
    assert_eq!(
        error.to_string(),
        "The --print-config option does not support globs."
    );
}

#[test]
fn builtin_formatters_are_accepted() {
    for name in [
        "agent",
        "checkstyle",
        "compact",
        "github",
        "gitlab",
        "json",
        "junit",
        "sarif",
        "string",
        "tap",
        "unix",
        "verbose",
    ] {
        let cli = Cli::try_parse_from(["oxstyle", "--formatter", name]).unwrap();
        assert!(format!("{:?}", checked_formatter(&cli).unwrap()).eq_ignore_ascii_case(name));
    }
    for name in ["text", "JSON", "nope", "unknown"] {
        assert!(
            checked_formatter(&Cli::try_parse_from(["oxstyle", "--formatter", name]).unwrap())
                .is_err(),
            "Expected formatter {name:?} to be rejected"
        );
    }
}

#[test]
fn rule_metadata_comes_from_the_rules_that_ran() {
    let config = loaded(json!({
        "rules": { "color-hex-length": "short", "color-no-hex": true }
    }));
    let cli = Cli::try_parse_from(["oxstyle"]).unwrap();
    let (report, _) = lint_source("a { color: #ffffff; }", None, &config, &cli);
    let metadata = &report.rule_metadata;
    let mut names: Vec<&str> = metadata.keys().map(String::as_str).collect();
    names.sort_unstable();
    assert_eq!(names, ["color-hex-length", "color-no-hex"]);
    let short = &metadata["color-hex-length"];
    assert_eq!(
        short.url.as_deref(),
        Some("https://stylelint.io/user-guide/rules/color-hex-length/")
    );
    assert_eq!(short.fixable, Fixable::Yes);
    assert!(!short.deprecated);
    assert_eq!(metadata["color-no-hex"].fixable, Fixable::No);
}

#[test]
fn a_custom_url_is_put_on_the_warnings_of_its_rule_only() {
    // Stylelint copies the `url` secondary option of a rule to the warnings of that rule;
    // the warnings of other rules get none.
    let config = loaded(json!({
        "rules": {
            "color-hex-length": "short",
            "color-no-hex": [true, { "url": "https://example.com/hex" }]
        }
    }));
    let cli = Cli::try_parse_from(["oxstyle"]).unwrap();
    let (report, _) = lint_source("a { color: #ffffff; }", None, &config, &cli);
    let cwd = std::env::current_dir().unwrap();
    let text = report.render(Formatter::Json, &cwd, terminal(), ColorChoice::Never);
    let parsed: Value = serde_json::from_str(&text).unwrap();
    let warnings = parsed[0]["warnings"].as_array().unwrap();
    let url_of = |rule: &str| {
        warnings
            .iter()
            .find(|warning| warning["rule"] == rule)
            .map(|warning| warning["url"].clone())
    };
    assert_eq!(
        url_of("color-no-hex"),
        Some(json!("https://example.com/hex"))
    );
    assert_eq!(url_of("color-hex-length"), Some(Value::Null));
    // `url` is the last key of a warning, after `text`.
    assert!(
        text.contains(r#"(color-no-hex)","url":"https://example.com/hex"}"#),
        "{text}"
    );
}

#[test]
fn an_unknown_formatter_is_reported_without_a_stack_differs_from_stylelint() {
    let cli = Cli::try_parse_from(["oxstyle", "--formatter", "nope"]).unwrap();
    let message = checked_formatter(&cli).unwrap_err();
    assert_eq!(message, Formatter::invalid_option_message());
    assert!(!message.contains("\n    at "));
}

#[test]
fn the_verbose_formatter_reports_problems_fixed_like_stylelint() {
    let config = loaded(json!({ "rules": { "color-hex-length": "short" } }));
    let cli = Cli::try_parse_from(["oxstyle", "--fix"]).unwrap();
    let (report, fixed) = lint_source("a { color: #ffffff; }", None, &config, &cli);
    assert!(report.results[0].autofixed);
    assert!(fixed.is_some());
    let cwd = std::env::current_dir().unwrap();
    let text = report.render(Formatter::Verbose, &cwd, terminal(), ColorChoice::Never);
    assert!(
        text.contains("1 problem fixed\n  color-hex-length: 1\n"),
        "{text}"
    );
}

#[test]
fn the_max_warnings_notice_branches_match_the_output() {
    for (found, max, colored, eol, expected) in [
        (
            5,
            3,
            false,
            "\n",
            "\nMax warnings exceeded: 5 found. 3 allowed\n\n",
        ),
        (
            1,
            0,
            false,
            "\r\n",
            "\r\nMax warnings exceeded: 1 found. 0 allowed\r\n\r\n",
        ),
        (
            5,
            3,
            true,
            "\n",
            "\n\u{1b}[31mMax warnings exceeded: \u{1b}[39m5 found. \u{1b}[2m3 allowed\n\n\u{1b}[22m",
        ),
        (
            1,
            0,
            true,
            "\r\n",
            "\r\n\u{1b}[31mMax warnings exceeded: \u{1b}[39m1 found. \u{1b}[2m0 allowed\r\n\r\n\u{1b}[22m",
        ),
    ] {
        assert_eq!(
            max_warnings_exceeded_text(found, max, colored, eol),
            expected
        );
    }
}

#[test]
fn the_output_file_gets_the_report_without_control_sequences_in_new_directories() {
    assert!(has_output("", true));
    assert!(has_output("report", false));
    assert!(has_output("report", true));
    assert!(!has_output("", false));
    let dir = std::env::temp_dir().join(format!("oxstyle-output-file-{}", std::process::id()));
    let path = dir.join("nested").join("report.txt");
    write_output_file(&path, "\u{1b}[31mred\u{1b}[39m text\n").unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), "red text\n");
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn json_formatter_serializes_public_warning_fields_without_edit_data() {
    let cwd = Path::new("project");
    let cli = Cli::try_parse_from(["oxstyle", "--formatter", "json"]).unwrap();
    let config = loaded(json!({"rules": {"color-hex-length": "short"}}));
    let linted = oxstyle::lint_source("a { color: #ffffff; }", None, &config, lint_settings(&cli));
    assert!(linted.warnings[0].fix.is_some());
    let report = Report::from_run_files_without_config_issues([oxstyle::RunFile {
        source: "<input css 1>".into(),
        linted: Some(linted),
        invalid_option_warnings: Vec::new(),
    }]);
    let output = report.render(
        checked_formatter(&cli).unwrap(),
        cwd,
        terminal(),
        ColorChoice::Never,
    );
    // `JSON.stringify` output: no trailing newline, no `ignored`/`autofixed` unless true.
    assert!(!output.ends_with('\n'));
    assert_eq!(
        output,
        r##"[{"source":"<input css 1>","deprecations":[],"invalidOptionWarnings":[],"parseErrors":[],"errored":true,"warnings":[{"line":1,"column":12,"endLine":1,"endColumn":19,"rule":"color-hex-length","severity":"error","text":"Expected \"#ffffff\" to be \"#fff\" (color-hex-length)"}]}]"##
    );
}

#[test]
fn compute_edit_info_adds_fix_to_json_output() {
    let cwd = Path::new("project");
    let cli =
        Cli::try_parse_from(["oxstyle", "--formatter", "json", "--compute-edit-info"]).unwrap();
    let config = loaded_with(
        json!({"rules": {"color-hex-length": "short"}}),
        super::cli_patch(&cli),
    );
    let source = "a { color: #ffffff; }";
    let (report, _) = lint_source(source, None, &config, &cli);
    let output = report.render(
        checked_formatter(&cli).unwrap(),
        cwd,
        terminal(),
        ColorChoice::Never,
    );
    let value: Value = serde_json::from_str(&output).unwrap();
    let fix = &value[0]["warnings"][0]["fix"];
    let start = fix["range"][0].as_u64().unwrap() as usize;
    let end = fix["range"][1].as_u64().unwrap() as usize;
    let mut fixed = source.to_owned();
    fixed.replace_range(start..end, fix["text"].as_str().unwrap());
    assert_eq!(fixed, "a { color: #fff; }");
}

#[test]
fn fix_flag_parses_modes() {
    let mode = |args: &[&str]| Cli::try_parse_from(args).unwrap().fix_mode();
    assert_eq!(mode(&["oxstyle"]), None);
    assert_eq!(mode(&["oxstyle", "--fix"]), Some(FixMode::Strict));
    assert_eq!(mode(&["oxstyle", "--fix=strict"]), Some(FixMode::Strict));
    assert_eq!(mode(&["oxstyle", "--fix=lax"]), Some(FixMode::Lax));
    assert!(Cli::try_parse_from(["oxstyle", "--fix=bogus"]).is_err());
    // A bare `--fix` does not swallow the following path.
    let cli = Cli::try_parse_from(["oxstyle", "--fix", "a.css"]).unwrap();
    assert_eq!(cli.fix_mode(), Some(FixMode::Strict));
    assert_eq!(cli.paths, [std::path::PathBuf::from("a.css")]);
}

#[test]
fn fix_applies_safe_fixes_to_the_text() {
    let cli = Cli::try_parse_from(["oxstyle", "--fix=lax"]).unwrap();
    let config = loaded(json!({"rules": {"color-hex-length": "short"}}));
    let (report, fixed) = lint_source("a { color: #ffffff; }", None, &config, &cli);
    assert_eq!(fixed.as_deref(), Some("a { color: #fff; }"));
    assert!(report.results[0].autofixed);
    assert!(
        report.results[0]
            .warnings
            .iter()
            .all(|warning| warning.fix.is_none())
    );
}

#[test]
fn lax_fix_recovers_syntax_errors_like_safe_parse() {
    let cli = Cli::try_parse_from(["oxstyle", "--fix=lax"]).unwrap();
    let config = loaded(json!({"rules": {"length-zero-no-unit": true}}));
    let (report, fixed) = lint_source("a { top: 0px } a {", None, &config, &cli);
    assert_eq!(fixed.as_deref(), Some("a { top: 0 } a {}"));
    assert!(report.results[0].autofixed);
    assert!(report.results[0].warnings.is_empty());

    let (report, fixed) = lint_source("// comment", None, &config, &cli);
    assert_eq!(fixed.as_deref(), Some("// comment"));
    assert!(!report.results[0].autofixed);
    assert!(report.results[0].warnings.is_empty());

    let config_empty = loaded(json!({"rules": {"block-no-empty": true}}));
    let (report, fixed) = lint_source("a {", None, &config_empty, &cli);
    assert_eq!(fixed.as_deref(), Some("a {}"));
    assert_eq!(report.results[0].warnings.len(), 1);
    assert_eq!(
        report.results[0].warnings[0].rule.as_deref(),
        Some("block-no-empty")
    );
    assert_eq!(report.results[0].warnings[0].line, Some(1));
    assert_eq!(report.results[0].warnings[0].column, Some(3));

    let (report, fixed) = lint_source("a { color: red; /* unclosed", None, &config, &cli);
    assert_eq!(fixed.as_deref(), Some("a { color: red; /* unclosed*/}"));
    assert!(report.results[0].warnings.is_empty());

    let (report, fixed) = lint_source("a { color: red } } b { top: 0px; }", None, &config, &cli);
    assert_eq!(fixed.as_deref(), Some("a { color: red } b { top: 0; } }"));
    assert!(report.results[0].warnings.is_empty());
}

#[test]
fn disable_flags_reach_the_lint_run() {
    let cli = Cli::try_parse_from([
        "oxstyle",
        "--report-needless-disables",
        "--report-unscoped-disables",
    ])
    .unwrap();
    let config = loaded_with(
        json!({"rules": {"block-no-empty": true}}),
        super::cli_patch(&cli),
    );
    let source = "/* stylelint-disable */\na { color: red; }\n";
    let (report, _) = lint_source(source, None, &config, &cli);
    let rules: Vec<_> = report.results[0]
        .warnings
        .iter()
        .map(|warning| warning.rule.as_deref())
        .collect();
    assert!(rules.contains(&Some("--report-needless-disables")));
    assert!(rules.contains(&Some("--report-unscoped-disables")));
}

#[test]
fn a_false_flag_leaves_the_configured_report_alone() {
    let cli = Cli::try_parse_from(["oxstyle"]).unwrap();
    let patch = super::cli_patch(&cli);
    assert!(
        patch.report_needless_disables.is_none(),
        "an absent flag must not patch the configured value"
    );
    let config = loaded_with(
        json!({"rules": {"block-no-empty": true}, "reportNeedlessDisables": true}),
        patch,
    );
    let source = "/* stylelint-disable */\na { color: red; }\n";
    let (report, _) = lint_source(source, None, &config, &cli);
    assert!(
        report.results[0]
            .warnings
            .iter()
            .any(|warning| warning.rule.as_deref() == Some("--report-needless-disables"))
    );
}

#[test]
fn a_true_flag_replaces_the_configured_report_as_a_whole() {
    let cli = Cli::try_parse_from(["oxstyle", "--report-needless-disables"]).unwrap();
    let config_json = json!({
        "rules": {"block-no-empty": true},
        "reportNeedlessDisables": [true, {"except": ["block-no-empty"]}],
    });
    let source = "/* stylelint-disable block-no-empty */\na { color: red; }\n";
    let reports_needless = |patch: LintPatch| {
        let config = loaded_with(config_json.clone(), patch);
        let (report, _) = lint_source(source, None, &config, &cli);
        report.results[0]
            .warnings
            .iter()
            .any(|warning| warning.rule.as_deref() == Some("--report-needless-disables"))
    };
    assert!(!reports_needless(LintPatch::default()));
    let patch = super::cli_patch(&cli);
    assert!(patch.report_needless_disables.is_some());
    assert!(reports_needless(patch));
}

#[test]
fn colour_and_validate_flags_parse() {
    assert!(Cli::try_parse_from(["oxstyle", "--color", "--no-color"]).is_err());
    let cli = Cli::try_parse_from(["oxstyle", "--no-color"]).unwrap();
    assert_eq!(cli.color_flag(), ColorChoice::Never);
    let cli = Cli::try_parse_from(["oxstyle", "--color"]).unwrap();
    assert_eq!(cli.color_flag(), ColorChoice::Always);
    let cli = Cli::try_parse_from(["oxstyle"]).unwrap();
    assert_eq!(cli.color_flag(), ColorChoice::Auto);
    assert!(cli.validate());

    let cli = Cli::try_parse_from(["oxstyle", "--no-validate", "--validate"]).unwrap();
    assert!(cli.validate());
    let cli = Cli::try_parse_from(["oxstyle", "--validate", "--no-validate"]).unwrap();
    assert!(!cli.validate());
    let cli = Cli::try_parse_from(["oxstyle", "--no-validate"]).unwrap();
    assert!(!cli.validate());
}

#[test]
fn custom_syntax_overrides_the_extension() {
    let cli = Cli::try_parse_from(["oxstyle", "--custom-syntax", "postcss-scss"]).unwrap();
    let config = loaded(json!({"rules": {"block-no-empty": true}}));
    let (report, _) = lint_source("a { b { } }", None, &config, &cli);
    let warnings = &report.results[0].warnings;
    assert!(
        warnings
            .iter()
            .any(|warning| warning.rule.as_deref() == Some("block-no-empty")),
        "the nested empty block is reported: {warnings:?}"
    );
    assert!(
        warnings
            .iter()
            .all(|warning| warning.rule.as_deref() != Some("CssSyntaxError")),
        "{warnings:?}"
    );
}

#[test]
fn rule_filters_preserve_order_and_override_rules() {
    let cli = Cli::try_parse_from([
        "oxstyle",
        "-A",
        "all",
        "-D",
        "block-no-empty",
        "-W",
        "color-hex-length",
        "--allow",
        "suspicious",
    ])
    .unwrap();
    let filters: Vec<_> = cli
        .rule_filters
        .iter()
        .map(|filter| (filter.action, filter.target.as_str()))
        .collect();
    assert_eq!(
        filters,
        [
            (RuleOverrideAction::Allow, "all"),
            (RuleOverrideAction::Deny, "block-no-empty"),
            (RuleOverrideAction::Warn, "color-hex-length"),
            (RuleOverrideAction::Allow, "suspicious"),
        ]
    );

    let cli = Cli::try_parse_from(["oxstyle", "-A", "all", "-D", "block-no-empty"]).unwrap();
    let config = loaded_with(
        json!({"rules": {"color-no-invalid-hex": true}}),
        super::cli_patch(&cli),
    );
    let (report, _) = lint_source("a { color: #12; } b {}", None, &config, &cli);
    let warnings = &report.results[0].warnings;
    assert!(
        warnings
            .iter()
            .all(|warning| warning.rule.as_deref() != Some("color-no-invalid-hex")),
        "{warnings:?}"
    );
    assert!(
        warnings
            .iter()
            .any(|warning| warning.rule.as_deref() == Some("block-no-empty")
                && warning.severity == Some(Severity::Error)),
        "{warnings:?}"
    );

    let cli =
        Cli::try_parse_from(["oxstyle", "-D", "block-no-empty", "-A", "block-no-empty"]).unwrap();
    let config = loaded_with(json!({}), super::cli_patch(&cli));
    let (report, _) = lint_source("a {}", None, &config, &cli);
    assert!(report.results[0].warnings.is_empty());

    let cli = Cli::try_parse_from(["oxstyle", "-W", "block-no-empty"]).unwrap();
    let config = loaded_with(json!({}), super::cli_patch(&cli));
    let (report, _) = lint_source("a {}", None, &config, &cli);
    assert_eq!(
        report.results[0].warnings[0].severity,
        Some(Severity::Warning)
    );
}

#[test]
fn no_ignore_kinds_and_warning_flags_parse() {
    let cli = Cli::try_parse_from(["oxstyle", "--no-ignore", "a.css"]).unwrap();
    assert_eq!(cli.no_ignore, [super::IgnoreKind::All]);
    assert_eq!(cli.paths, [PathBuf::from("a.css")]);
    let cli = Cli::try_parse_from(["oxstyle", "--no-ignore=cli,config"]).unwrap();
    assert_eq!(
        cli.no_ignore,
        [super::IgnoreKind::Cli, super::IgnoreKind::Config]
    );
    let cli =
        Cli::try_parse_from(["oxstyle", "--threads", "2", "--silent", "--deny-warnings"]).unwrap();
    assert_eq!(cli.threads, Some(2));
    assert!(cli.silent);
    assert!(cli.deny_warnings);
}

struct TempDir(PathBuf);

static TEMP_COUNTER: AtomicUsize = AtomicUsize::new(0);

impl TempDir {
    fn new(name: &str) -> Self {
        let id = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("oxstyle-cli-{}-{name}-{id}", std::process::id()));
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

#[test]
fn init_creates_starter_config_and_preserves_existing_configs() {
    let dir = TempDir::new("init");
    assert_eq!(super::init_config(dir.path()).unwrap(), super::Exit::Ok);
    let path = dir.path().join(".oxstylerc.json");
    let text = fs::read_to_string(&path).unwrap();
    let value: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(
        value["$schema"],
        "./node_modules/oxstyle/configuration_schema.json"
    );
    assert_eq!(value["extends"], json!(["oxstyle:recommended"]));
    assert_eq!(value["rules"], json!({}));

    let error = super::init_config(dir.path()).unwrap_err();
    assert_eq!(
        error.to_string(),
        "Oxstyle config file already exists.\nRemove it and re-run."
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), text);

    for name in oxstyle::CONFIG_FILE_NAMES {
        let dir = TempDir::new("init-existing");
        let existing = dir.path().join(name);
        if *name == "oxstyle.config.ts" {
            fs::create_dir(&existing).unwrap();
        } else {
            fs::write(&existing, "custom").unwrap();
        }
        let error = super::create_init_config(dir.path()).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::AlreadyExists, "{name}");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1, "{name}");
        if existing.is_file() {
            assert_eq!(fs::read_to_string(&existing).unwrap(), "custom");
        }
    }
}

#[test]
fn init_handles_missing_directories_and_parent_configs() {
    let dir = TempDir::new("init-missing");
    let missing = dir.path().join("missing");
    let error = super::init_config(&missing).unwrap_err();
    assert_eq!(error.to_string(), "Failed to create configuration file");
    assert!(!missing.exists());

    let parent = TempDir::new("init-child");
    fs::write(parent.path().join(".oxstylerc.json"), r#"{"rules":{}}"#).unwrap();
    let child = parent.path().join("child");
    fs::create_dir(&child).unwrap();
    assert_eq!(super::init_config(&child).unwrap(), super::Exit::Ok);
    assert!(child.join(".oxstylerc.json").is_file());
}

#[test]
fn rules_lists_metadata_as_json_and_markdown() {
    let cli = Cli::try_parse_from(["oxstyle", "--rules", "--format", "json"]).unwrap();
    assert!(cli.rules);
    assert_eq!(cli.formatter.as_deref(), Some("json"));
    let text = super::rules_text(&cli).unwrap();
    let parsed: Value = serde_json::from_str(&text).unwrap();
    let rules = parsed.as_array().unwrap();
    assert_eq!(rules.len(), oxstyle::rules::all_rules().len());
    assert!(rules.len() > 300);
    let names: Vec<&str> = rules
        .iter()
        .map(|rule| rule["name"].as_str().unwrap())
        .collect();
    assert!(names.windows(2).all(|pair| pair[0] < pair[1]));
    let rule = rules
        .iter()
        .find(|rule| rule["name"] == "color-no-invalid-hex")
        .unwrap();
    assert_eq!(rule["category"], "correctness");
    assert_eq!(rule["fix"], "none");
    assert_eq!(rule["recommended"], true);
    assert_eq!(
        rule["docs_url"],
        "https://stylelint.io/user-guide/rules/color-no-invalid-hex/"
    );
    let fixable = rules
        .iter()
        .find(|rule| rule["name"] == "color-hex-length")
        .unwrap();
    assert_eq!(fixable["category"], "style");
    assert_eq!(fixable["fix"], "fixable");

    let cli = Cli::try_parse_from(["oxstyle", "--rules"]).unwrap();
    let table = super::rules_text(&cli).unwrap();
    assert!(table.contains("## Correctness ("), "{table}");
    assert!(
        table.contains(
            "| color-no-invalid-hex | none | yes | https://stylelint.io/user-guide/rules/color-no-invalid-hex/ |"
        ),
        "{table}"
    );
    let recommended = oxstyle::rules::all_rules()
        .iter()
        .filter(|rule| rule.recommended)
        .count();
    assert!(
        table.ends_with(&format!(
            "Recommended: {recommended}\nTotal: {}\n",
            oxstyle::rules::all_rules().len()
        )),
        "{table}"
    );

    let cli = Cli::try_parse_from(["oxstyle", "--rules", "--formatter", "nope"]).unwrap();
    assert_eq!(
        super::rules_text(&cli).unwrap_err().to_string(),
        Formatter::invalid_option_message()
    );
}

#[test]
fn debug_files_lists_resolved_paths_after_ignores_and_config_ignores() {
    let dir = TempDir::new("debug-files");
    for file in [
        "a.css",
        "ignored.css",
        "config-ignored.css",
        "sub/e.scss",
        "node_modules/c.css",
        "readme.txt",
    ] {
        let path = dir.path().join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "").unwrap();
    }
    fs::write(dir.path().join(".oxstyleignore"), "ignored.css\n").unwrap();
    fs::write(
        dir.path().join(".oxstylerc.json"),
        r#"{"ignoreFiles":["config-ignored.css"]}"#,
    )
    .unwrap();

    let cli = Cli::try_parse_from(["oxstyle", "--debug=files", "."]).unwrap();
    let files = super::debug_file_paths(&cli, dir.path()).unwrap();
    assert_eq!(
        super::debug_files_output(dir.path(), &files),
        "a.css\nsub/e.scss\n"
    );

    let cli = Cli::try_parse_from(["oxstyle", "--debug=files", "--disable-default-ignores", "."])
        .unwrap();
    let files = super::debug_file_paths(&cli, dir.path()).unwrap();
    let output = super::debug_files_output(dir.path(), &files);
    assert!(output.contains("node_modules/c.css\n"), "{output}");

    let cli = Cli::try_parse_from(["oxstyle", "--debug=files", "*.nope"]).unwrap();
    let files = super::debug_file_paths(&cli, dir.path()).unwrap();
    assert!(files.is_empty());

    let cli = Cli::try_parse_from(["oxstyle", "--debug=files", "--no-ignore=config", "."]).unwrap();
    let files = super::debug_file_paths(&cli, dir.path()).unwrap();
    let output = super::debug_files_output(dir.path(), &files);
    assert!(output.contains("config-ignored.css\n"), "{output}");

    let cli = Cli::try_parse_from(["oxstyle", "--debug=files", "--no-ignore=cli", "."]).unwrap();
    let files = super::debug_file_paths(&cli, dir.path()).unwrap();
    let output = super::debug_files_output(dir.path(), &files);
    assert!(output.contains("ignored.css\n"), "{output}");
}

#[test]
fn cli_error_constructors_map_to_messages_and_exit_codes() {
    use oxstyle::ResolveError;

    use super::error::CliError;

    let failure = CliError::failure("boom");
    assert_eq!(failure.exit_code(), 1);
    assert_eq!(failure.to_string(), "boom");
    let error: &dyn std::error::Error = &failure;
    assert!(error.source().is_none());

    let usage = CliError::usage("bad flag");
    assert_eq!(usage.exit_code(), 64);
    assert_eq!(usage.to_string(), "bad flag");

    let config = CliError::config(ResolveError::IgnoreFiles("bad ignore".into()));
    assert_eq!(config.exit_code(), 78);
    assert_eq!(config.to_string(), "bad ignore");
    let resolved = CliError::from(ResolveError::IgnoreFiles("broken".into()));
    assert_eq!(resolved.exit_code(), 78);
    assert_eq!(resolved.to_string(), "broken");

    let io = CliError::io(std::io::Error::new(std::io::ErrorKind::NotFound, "missing"));
    assert_eq!(io.exit_code(), 1);
    assert_eq!(io.to_string(), "missing");
    let path = CliError::io_path(Path::new("x.css"), std::io::Error::other("denied"));
    assert_eq!(path.exit_code(), 1);
    assert_eq!(path.to_string(), "x.css: denied");
}

#[test]
fn output_file_reports_directory_creation_and_write_errors() {
    let dir = TempDir::new("output-errors");
    let blocker = dir.path().join("blocker");
    fs::write(&blocker, "x").unwrap();
    let create_error =
        write_output_file(&blocker.join("nested").join("report.txt"), "x").unwrap_err();
    assert_eq!(create_error.exit_code(), 1);
    assert!(
        create_error
            .to_string()
            .starts_with(&blocker.join("nested").display().to_string()),
        "{create_error}"
    );

    let output_dir = dir.path().join("outdir");
    fs::create_dir(&output_dir).unwrap();
    let write_error = write_output_file(&output_dir, "x").unwrap_err();
    assert_eq!(write_error.exit_code(), 1);
    assert!(
        write_error
            .to_string()
            .starts_with(&output_dir.display().to_string()),
        "{write_error}"
    );
}

#[test]
fn rule_timings_merge_sort_and_render() {
    use std::time::Duration;

    use oxstyle::{Linted, RuleTiming, RunFile};

    let timing = |rule: &str, millis: u64, calls: usize| RuleTiming {
        rule: rule.to_owned(),
        duration: Duration::from_millis(millis),
        calls,
    };
    let file = |timings: Vec<RuleTiming>| RunFile {
        source: "a.css".into(),
        linted: Some(Linted {
            rule_timings: timings,
            ..Linted::cached()
        }),
        invalid_option_warnings: Vec::new(),
    };
    let ignored = RunFile {
        source: "ignored.css".into(),
        linted: None,
        invalid_option_warnings: Vec::new(),
    };
    let files = [
        ignored,
        file(vec![timing("b", 10, 2), timing("a", 5, 1)]),
        file(vec![timing("b", 5, 3), timing("c", 5, 4)]),
    ];
    let timings = super::collect_rule_timings(&files);
    let summary: Vec<_> = timings
        .iter()
        .map(|timing| {
            (
                timing.rule.as_str(),
                timing.duration.as_millis(),
                timing.calls,
            )
        })
        .collect();
    assert_eq!(summary, [("b", 15, 5), ("a", 5, 1), ("c", 5, 4)]);

    let text = super::rule_timings_text(&timings);
    assert!(text.starts_with("\nRule timings:\n"), "{text}");
    assert!(
        text.lines().any(|line| line.starts_with("b ")
            && line.contains("15.000")
            && line.contains("60.0%")),
        "{text}"
    );
    assert!(
        text.lines()
            .any(|line| line.starts_with("a ") && line.contains("5.000") && line.contains("20.0%")),
        "{text}"
    );

    let zero = super::rule_timings_text(&[timing("z", 0, 0)]);
    assert!(zero.contains("0.0%"), "{zero}");
    assert!(super::collect_rule_timings(&[]).is_empty());
}

#[test]
fn report_config_issues_returns_the_config_error() {
    use oxstyle::{RunConfigIssue, diagnostic::Issue};

    let issues = [
        RunConfigIssue {
            config_path: None,
            issue: Issue::error("rules.ignored", "inline issues are not printed"),
        },
        RunConfigIssue {
            config_path: Some(PathBuf::from("a.json")),
            issue: Issue::warning("rules.warn", "warned"),
        },
        RunConfigIssue {
            config_path: Some(PathBuf::from("b.json")),
            issue: Issue::error("rules.bad", "broken"),
        },
    ];
    super::report_config_issues(&issues, None).unwrap();
    super::report_config_issues(&[], None).unwrap();
    let error = super::report_config_issues(&issues, Some(Path::new("b.json"))).unwrap_err();
    assert_eq!(error.exit_code(), 78);
    assert_eq!(error.to_string(), "b.json: invalid configuration");
}
