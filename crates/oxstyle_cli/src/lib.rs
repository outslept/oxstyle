//! Command line application and library entry point for `oxstyle`.
//!
//! `main.rs` only delegates to [`run`]; argument parsing, exit codes and the
//! lint workflow live here, with output writing and LSP dispatch in flat
//! submodules. The lint run itself (configs, ignores, linting, fixes) lives in
//! the `oxstyle` library, and report rendering lives in `oxstyle_report`.

mod error;
mod lsp;
mod output;

use std::{
    ffi::OsString,
    fmt::Write as _,
    fs,
    io::{self, IsTerminal, Read as _, Write as _},
    path::{Path, PathBuf},
};

use clap::{CommandFactory, FromArgMatches, Parser, ValueEnum};

use oxstyle::{
    CONFIG_FILE_NAMES, ConfigPool, Ignores, LintFlags, LintPatch, LintSettings, ProjectError,
    RuleOverride, RuleOverrideAction, RuleTiming, RunCache, RunConfig, RunConfigIssue, RunFile,
    RunIgnores, RunInput, RunOutput, RunOverrides, RunRequest, SourceText, UsageError, absolute,
    file_kind::syntax_from_name,
    rules::{RuleCategory, all_rules},
    runner::FixMode,
};
use oxstyle_report::{ColorChoice, Formatter, Report, Terminal, color_enabled};

use self::{
    error::{CliError, CliResult},
    lsp::run_lsp,
    output::{
        LINE_ENDING, has_output, max_warnings_exceeded_text, write_output_file, write_stdout,
    },
};

/// Process exit codes.
const EXIT_OK: u8 = 0;
/// A runtime failure (I/O, nothing to lint, ...).
const EXIT_FAILURE: u8 = 1;
/// Lint errors were found, or `--max-warnings` was exceeded.
const EXIT_LINT: u8 = 2;
/// Bad command line.
const EXIT_USAGE: u8 = 64;
/// Configuration problems, including a missing config.
const EXIT_CONFIG: u8 = 78;

/// Successful run outcome: clean or lint problems found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Exit {
    Ok,
    Lint,
}

impl Exit {
    const fn exit_code(self) -> u8 {
        match self {
            Self::Ok => EXIT_OK,
            Self::Lint => EXIT_LINT,
        }
    }
}

/// Value of `--fix=<MODE>`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
enum FixArg {
    /// Fix only files without syntax errors (the default).
    Strict,
    /// Fix as much as possible, even when the file has syntax errors.
    Lax,
}

impl From<FixArg> for FixMode {
    fn from(arg: FixArg) -> Self {
        match arg {
            FixArg::Strict => Self::Strict,
            FixArg::Lax => Self::Lax,
        }
    }
}

/// Value of `--debug=<OPTIONS>`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
enum DebugOption {
    /// Print the files that will be linted, then exit.
    Files,
    /// Collect per-rule execution timings.
    Timings,
}

/// Values accepted by `--no-ignore[=<KINDS>]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
enum IgnoreKind {
    /// VCS ignore files (accepted; oxstyle does not read `.gitignore`).
    Vcs,
    /// Command-line ignore files and patterns (`.oxstyleignore`/`.stylelintignore`,
    /// `--ignore-path`, `--ignore-pattern`).
    Cli,
    /// Config `ignoreFiles`.
    Config,
    /// All ignore sources.
    All,
}

#[derive(Parser)]
#[command(
    name = "oxstyle",
    version,
    disable_version_flag = true,
    about = "CSS, SCSS, Sass, and Less linter"
)]
struct Cli {
    #[arg(
        value_name = "PATH_OR_GLOB",
        help = "Files, directories, or quoted globs (prefix a glob with ! to exclude)"
    )]
    paths: Vec<PathBuf>,

    #[arg(short, long, help = "Path to a JSON config file")]
    config: Option<PathBuf>,

    #[arg(
        long,
        value_name = "DIR",
        help = "Base directory recorded in the config (relative extends/overrides)"
    )]
    config_basedir: Option<PathBuf>,

    #[arg(
        long,
        value_name = "MODE",
        value_enum,
        num_args = 0..=1,
        require_equals = true,
        default_missing_value = "strict",
        help = "Fix problems in place, or write fixed stdin to stdout (--fix[=strict|lax])"
    )]
    fix: Option<FixArg>,

    #[arg(
        long,
        help = "Attach edit info to warnings in json output (ignored with --fix)"
    )]
    compute_edit_info: bool,

    #[arg(
        short,
        long,
        visible_alias = "format",
        help = "Report format (written to stderr): agent, checkstyle, compact, github, gitlab, json, junit, sarif, string, tap, unix or verbose"
    )]
    formatter: Option<String>,

    #[arg(long, conflicts_with = "no_color", help = "Force colored output")]
    color: bool,

    #[arg(long, help = "Disable colored output")]
    no_color: bool,

    #[arg(short, long, help = "Only report problems with error severity")]
    quiet: bool,

    #[arg(
        long = "quiet-deprecation-warnings",
        help = "Do not print deprecation warnings"
    )]
    _quiet_deprecation_warnings: bool,

    #[arg(
        long,
        overrides_with = "no_validate",
        help = "Fail on config validation errors (default)"
    )]
    validate: bool,

    #[arg(
        long,
        overrides_with = "validate",
        help = "Do not fail on config validation errors"
    )]
    no_validate: bool,

    #[arg(
        long,
        value_name = "NAME",
        help = "Parse every file with this syntax (css, scss, sass, less, postcss-scss, ΓÇª)"
    )]
    custom_syntax: Option<String>,

    #[arg(
        long = "globby-options",
        value_name = "JSON",
        help = "Options in JSON format used to match input globs (braceExpansion, caseSensitiveMatch, dot, extglob, followSymbolicLinks and ignore)"
    )]
    globby_options: Option<String>,

    #[arg(long, help = "Accept stdin, even if empty")]
    stdin: bool,

    #[arg(
        long,
        help = "Virtual filename for stdin (used for syntax and config lookup)"
    )]
    stdin_filename: Option<PathBuf>,

    #[arg(long, help = "Succeed when no files matched")]
    allow_empty_input: bool,

    #[arg(
        long,
        overrides_with = "no_cache",
        help = "Store lint results in a cache file"
    )]
    cache: bool,

    #[arg(
        long = "no-cache",
        overrides_with = "cache",
        help = "Disable the cache and remove the cache file"
    )]
    no_cache: bool,

    #[arg(
        long,
        value_name = "PATH",
        help = "Path to the cache file or directory"
    )]
    cache_location: Option<String>,

    #[arg(
        long,
        value_name = "STRATEGY",
        help = "Cache strategy: metadata or content"
    )]
    cache_strategy: Option<String>,

    #[arg(long, help = "Print the configuration for the given input path")]
    print_config: bool,

    #[arg(
        long,
        help = "Create a starter .oxstylerc.json configuration file and exit"
    )]
    init: bool,

    #[arg(long, help = "List all built-in rules and exit")]
    rules: bool,

    #[arg(
        long,
        value_name = "OPTIONS",
        value_delimiter = ',',
        help = "Debug output options: files (print files, then exit) and timings (per-rule timings)"
    )]
    debug: Vec<DebugOption>,

    #[arg(
        long,
        value_name = "KINDS",
        value_delimiter = ',',
        num_args = 0..=1,
        require_equals = true,
        default_missing_value = "all",
        help = "Ignore no files, or only disable cli, config, vcs or all (comma-separated)"
    )]
    no_ignore: Vec<IgnoreKind>,

    #[arg(
        short = 'i',
        long,
        help = "Read ignore patterns from this file instead of .oxstyleignore or .stylelintignore"
    )]
    ignore_path: Vec<PathBuf>,

    #[arg(long, help = "Additional Git-ignore pattern")]
    ignore_pattern: Vec<String>,

    #[arg(long, help = "Do not automatically ignore node_modules")]
    disable_default_ignores: bool,

    #[arg(long, help = "Fail when the number of warnings exceeds this limit")]
    max_warnings: Option<usize>,

    #[arg(long, help = "Ensure warnings produce a non-zero exit code")]
    deny_warnings: bool,

    #[arg(long, help = "Do not display any diagnostics")]
    silent: bool,

    #[arg(
        long,
        value_name = "INT",
        help = "Number of threads to use (0 uses the default)"
    )]
    threads: Option<usize>,

    #[arg(
        short = 'A',
        long = "allow",
        value_name = "NAME",
        help = "Disable a rule or category (repeatable, applied left to right)"
    )]
    allow: Vec<String>,

    #[arg(
        short = 'W',
        long = "warn",
        value_name = "NAME",
        help = "Enable a rule or category as a warning (repeatable, applied left to right)"
    )]
    warn: Vec<String>,

    #[arg(
        short = 'D',
        long = "deny",
        value_name = "NAME",
        help = "Enable a rule or category as an error (repeatable, applied left to right)"
    )]
    deny: Vec<String>,

    #[arg(skip)]
    rule_filters: Vec<RuleOverride>,

    #[arg(long, help = "Ignore oxstyle-disable and stylelint-disable comments")]
    ignore_disables: bool,

    #[arg(long, help = "Report disable comments that suppress nothing")]
    report_needless_disables: bool,

    #[arg(long, help = "Report disable comments for rules that are not enabled")]
    report_invalid_scope_disables: bool,

    #[arg(long, help = "Report disable comments without a `-- description`")]
    report_descriptionless_disables: bool,

    #[arg(long, help = "Report disable comments that are not scoped to a rule")]
    report_unscoped_disables: bool,

    #[arg(
        long,
        value_name = "RULE",
        num_args = 0..=1,
        require_equals = true,
        default_missing_value = "",
        help = "Suppress all problems, or problems for the given rule"
    )]
    suppress: Vec<String>,

    #[arg(
        long,
        value_name = "PATH",
        help = "Path to the suppressions file or its directory (default oxstyle-suppressions.json)"
    )]
    suppress_location: Option<String>,

    #[arg(
        short = 'o',
        long,
        help = "Also write the (uncolored) report to this file"
    )]
    output_file: Option<PathBuf>,

    #[arg(
        long,
        conflicts_with = "paths",
        help = "Start the oxstyle language server over stdio"
    )]
    lsp: bool,

    #[arg(
        short = 'v',
        long = "version",
        action = clap::ArgAction::Version,
        help = "Print the version"
    )]
    version: (),
}

impl Cli {
    fn try_parse_from<I, T>(args: I) -> Result<Self, clap::Error>
    where
        I: IntoIterator<Item = T>,
        T: Into<OsString> + Clone,
    {
        let matches = <Self as CommandFactory>::command().try_get_matches_from(args)?;
        let mut cli = <Self as FromArgMatches>::from_arg_matches(&matches)?;
        cli.rule_filters = collect_rule_filters(&matches);
        Ok(cli)
    }

    // `--validate` and `--no-validate` are overrides; validation defaults on.
    fn validate(&self) -> bool {
        self.validate || !self.no_validate
    }

    fn no_ignore(&self, kind: IgnoreKind) -> bool {
        self.no_ignore
            .iter()
            .any(|selected| matches!(selected, IgnoreKind::All) || *selected == kind)
    }

    fn color_flag(&self) -> ColorChoice {
        if self.color {
            ColorChoice::Always
        } else if self.no_color {
            ColorChoice::Never
        } else {
            ColorChoice::Auto
        }
    }

    fn fix_mode(&self) -> Option<FixMode> {
        self.fix.map(FixMode::from)
    }

    #[cfg(test)]
    fn formatter_name(&self) -> &str {
        self.formatter.as_deref().unwrap_or("string")
    }

    fn cache_choice(&self) -> CacheChoice {
        if self.cache {
            CacheChoice::Enabled
        } else if self.no_cache {
            CacheChoice::Disabled
        } else {
            CacheChoice::Auto
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum CacheChoice {
    #[default]
    Auto,
    Enabled,
    Disabled,
}

fn collect_rule_filters(matches: &clap::ArgMatches) -> Vec<RuleOverride> {
    let mut filters = Vec::new();
    for (id, action) in [
        ("allow", RuleOverrideAction::Allow),
        ("warn", RuleOverrideAction::Warn),
        ("deny", RuleOverrideAction::Deny),
    ] {
        let Some(indices) = matches.indices_of(id) else {
            continue;
        };
        let Some(values) = matches.get_many::<String>(id) else {
            continue;
        };
        for (index, value) in indices.zip(values) {
            filters.push((
                index,
                RuleOverride {
                    action,
                    target: value.clone(),
                },
            ));
        }
    }
    filters.sort_by_key(|(index, _)| *index);
    filters.into_iter().map(|(_, filter)| filter).collect()
}

/// CLI flags that beat the config file (CLI > override > config > default).
/// A flag that is absent leaves the config's value alone.
fn cli_patch(cli: &Cli) -> LintPatch {
    let mut patch = LintFlags {
        ignore_disables: cli.ignore_disables.then_some(true),
        report_needless_disables: cli.report_needless_disables.then_some(true),
        report_invalid_scope_disables: cli.report_invalid_scope_disables.then_some(true),
        report_descriptionless_disables: cli.report_descriptionless_disables.then_some(true),
        report_unscoped_disables: cli.report_unscoped_disables.then_some(true),
        compute_edit_info: cli.compute_edit_info.then_some(true),
    }
    .patch();
    patch.rule_overrides.clone_from(&cli.rule_filters);
    patch
}

const GLOBBY_OPTION_NAMES: [&str; 6] = [
    "braceExpansion",
    "caseSensitiveMatch",
    "dot",
    "extglob",
    "followSymbolicLinks",
    "ignore",
];

fn parse_globby_options(raw: &str) -> CliResult<oxstyle::GlobOptions> {
    let invalid = || {
        CliError::usage(format!(
            "Invalid option \"--globby-options\". The value \"{raw}\" is not valid JSON object."
        ))
    };
    let value: serde_json::Value = serde_json::from_str(raw).map_err(|_| invalid())?;
    let serde_json::Value::Object(map) = value else {
        return Err(invalid());
    };
    if let Some(unknown) = map
        .keys()
        .find(|name| !GLOBBY_OPTION_NAMES.contains(&name.as_str()))
    {
        let supported = GLOBBY_OPTION_NAMES
            .iter()
            .map(|name| format!("\"{name}\""))
            .collect::<Vec<_>>()
            .join(", ");
        return Err(CliError::config(format!(
            "ConfigurationError: Invalid globbyOptions configuration: unknown option \"{unknown}\". Supported options: {supported}."
        )));
    }
    let flag = |name: &str, default: bool| {
        map.get(name)
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(default)
    };
    let ignore = match map.get("ignore") {
        Some(serde_json::Value::String(pattern)) => vec![pattern.clone()],
        Some(serde_json::Value::Array(patterns)) => patterns
            .iter()
            .filter_map(serde_json::Value::as_str)
            .map(str::to_owned)
            .collect(),
        _ => Vec::new(),
    };
    Ok(oxstyle::GlobOptions {
        brace_expansion: flag("braceExpansion", true),
        case_sensitive_match: flag("caseSensitiveMatch", true),
        dot: flag("dot", false),
        extglob: flag("extglob", true),
        follow_symbolic_links: flag("followSymbolicLinks", true),
        ignore,
    })
}

fn lint_settings(cli: &Cli) -> LintSettings {
    LintSettings {
        custom_syntax: cli.custom_syntax.as_deref().and_then(syntax_from_name),
        quiet: cli.quiet,
        fix: cli.fix_mode(),
        compute_edit_info: cli.compute_edit_info,
        ignore_config_files: !cli.no_ignore(IgnoreKind::Config),
        collect_timings: cli.debug.contains(&DebugOption::Timings),
    }
}

/// Prints config issues to stderr. Fails if any of them is an error and validation is on.
fn report_config_issues(
    issues: &[RunConfigIssue],
    config_error_path: Option<&Path>,
) -> CliResult<()> {
    let mut stderr = io::stderr().lock();
    for entry in issues {
        let Some(path) = &entry.config_path else {
            continue;
        };
        let label = if entry.issue.is_error() {
            "error"
        } else {
            "warning"
        };
        let _ = writeln!(
            stderr,
            "oxstyle: {}: config {label}: {}",
            path.display(),
            entry.issue
        );
    }
    match config_error_path {
        Some(path) => Err(CliError::config(format!(
            "{}: invalid configuration",
            path.display()
        ))),
        None => Ok(()),
    }
}

/// Prints the report and picks the exit code.
fn finish(
    cli: &Cli,
    cwd: &Path,
    report: &Report,
    code_printed: bool,
    formatter: Formatter,
    max_warnings: Option<usize>,
    rule_timings: &[RuleTiming],
) -> CliResult<Exit> {
    let warnings = report.warning_count();

    // Stylelint decides on colour, links and wrapping from `process.stdout`, although the
    // report itself goes to stderr.
    let terminal = Terminal::detect();
    let text = report.render(formatter, cwd, terminal, cli.color_flag());

    if !cli.silent {
        io::stderr()
            .lock()
            .write_all(text.as_bytes())
            .map_err(CliError::io)?;
        // The output file is written once there is a report or printed code.
        if let Some(path) = &cli.output_file
            && has_output(&text, code_printed)
        {
            write_output_file(path, &text)?;
        }
    }
    if !rule_timings.is_empty() {
        io::stderr()
            .lock()
            .write_all(rule_timings_text(rule_timings).as_bytes())
            .map_err(CliError::io)?;
    }

    if report.errored() || (cli.deny_warnings && warnings > 0) {
        Ok(Exit::Lint)
    } else if let Some(max) = max_warnings
        && warnings > max
    {
        if !cli.silent {
            let colored = color_enabled(cli.color_flag(), &terminal);
            let notice = max_warnings_exceeded_text(warnings, max, colored, LINE_ENDING);
            let _ = io::stderr().write_all(notice.as_bytes());
        }
        Ok(Exit::Lint)
    } else {
        Ok(Exit::Ok)
    }
}

fn rule_timings_text(timings: &[RuleTiming]) -> String {
    let mut output = String::from("\nRule timings:\n");
    let total: u128 = timings
        .iter()
        .map(|timing| timing.duration.as_nanos())
        .sum();
    let rule_width = timings
        .iter()
        .map(|timing| timing.rule.len())
        .max()
        .unwrap_or("Rule".len())
        .max("Rule".len());
    let _ = writeln!(
        output,
        "{:<rule_width$}  {:>10}  {:>8}  {:>5}",
        "Rule", "Time (ms)", "Relative", "Calls"
    );
    let _ = writeln!(
        output,
        "{:-<rule_width$}  {:-<10}  {:-<8}  {:-<5}",
        "", "", "", ""
    );
    for timing in timings {
        let millis = timing.duration.as_secs_f64() * 1000.0;
        let relative = if total > 0 {
            (timing.duration.as_nanos() as f64 / total as f64) * 100.0
        } else {
            0.0
        };
        let _ = writeln!(
            output,
            "{:<rule_width$}  {:>10.3}  {:>7.1}%  {:>5}",
            timing.rule, millis, relative, timing.calls
        );
    }
    output
}

fn collect_rule_timings(files: &[RunFile]) -> Vec<RuleTiming> {
    let mut merged: Vec<RuleTiming> = Vec::new();
    for file in files {
        let Some(linted) = &file.linted else {
            continue;
        };
        for timing in &linted.rule_timings {
            if let Some(existing) = merged.iter_mut().find(|entry| entry.rule == timing.rule) {
                existing.duration += timing.duration;
                existing.calls += timing.calls;
            } else {
                merged.push(timing.clone());
            }
        }
    }
    merged.sort_by(|left, right| {
        right
            .duration
            .cmp(&left.duration)
            .then_with(|| left.rule.cmp(&right.rule))
    });
    merged
}

fn run_with_threads(cli: &Cli, request: RunRequest) -> CliResult<RunOutput> {
    if let Some(threads) = cli.threads.filter(|threads| *threads > 0) {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .map_err(CliError::failure)?;
        pool.install(|| oxstyle::run(request))
            .map_err(CliError::from)
    } else {
        oxstyle::run(request).map_err(CliError::from)
    }
}

/// The formatter that `--formatter` names. Stylelint accepts any string and reports an
/// error when it is none of its built-in formatters, so clap does not check the name.
#[cfg(test)]
fn checked_formatter(cli: &Cli) -> Result<Formatter, &'static str> {
    Formatter::from_name(cli.formatter_name()).ok_or_else(Formatter::invalid_option_message)
}

const INIT_CONFIG_NAME: &str = ".oxstylerc.json";

/// Creates a starter config that keeps the recommended preset enabled. Refuses to
/// replace any existing config file or directory, including a dangling symlink.
fn init_config(cwd: &Path) -> CliResult<Exit> {
    match create_init_config(cwd) {
        Ok(()) => {
            write_stdout("Configuration file created\n")?;
            Ok(Exit::Ok)
        }
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Err(CliError::failure(
            "Oxstyle config file already exists.\nRemove it and re-run.",
        )),
        Err(_) => Err(CliError::failure("Failed to create configuration file")),
    }
}

fn create_init_config(cwd: &Path) -> io::Result<()> {
    for name in CONFIG_FILE_NAMES {
        match fs::symlink_metadata(cwd.join(name)) {
            Ok(_) => {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "configuration file already exists",
                ));
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    let config = serde_json::json!({
        "$schema": "./node_modules/oxstyle/configuration_schema.json",
        "extends": ["oxstyle:recommended"],
        "rules": {},
    });
    let mut text = serde_json::to_string_pretty(&config).map_err(io::Error::other)?;
    text.push('\n');
    let mut file = fs::File::create_new(cwd.join(INIT_CONFIG_NAME))?;
    file.write_all(text.as_bytes())?;
    Ok(())
}

fn print_rules(cli: &Cli) -> CliResult<Exit> {
    let text = rules_text(cli)?;
    write_stdout(&text)?;
    Ok(Exit::Ok)
}

fn rules_text(cli: &Cli) -> CliResult<String> {
    let formatter = match cli.formatter.as_deref() {
        Some(name) => Formatter::from_name(name)
            .ok_or_else(|| CliError::failure(Formatter::invalid_option_message()))?,
        None => Formatter::String,
    };
    if formatter == Formatter::Json {
        rules_json()
    } else {
        Ok(rules_table())
    }
}

fn rule_docs_url(name: &str) -> String {
    oxstyle_report::RuleMetadata::new(name, oxstyle_report::Fixable::No)
        .url
        .unwrap_or_default()
}

fn rules_json() -> CliResult<String> {
    let mut rules = all_rules().to_vec();
    rules.sort_unstable_by_key(|rule| rule.name);
    let values: Vec<_> = rules
        .into_iter()
        .map(|rule| {
            let mut object = serde_json::Map::new();
            object.insert("name".into(), serde_json::Value::String(rule.name.into()));
            object.insert(
                "category".into(),
                serde_json::Value::String(rule.category.as_str().into()),
            );
            object.insert(
                "fix".into(),
                serde_json::Value::String(rule.fix.as_str().into()),
            );
            object.insert(
                "recommended".into(),
                serde_json::Value::Bool(rule.recommended),
            );
            object.insert(
                "description".into(),
                serde_json::Value::String(rule.description.into()),
            );
            object.insert(
                "docs_url".into(),
                serde_json::Value::String(rule_docs_url(rule.name)),
            );
            serde_json::Value::Object(object)
        })
        .collect();
    serde_json::to_string_pretty(&values).map_err(CliError::failure)
}

fn rules_table() -> String {
    let rules = all_rules();
    let mut out = String::new();
    for (category, title, description) in [
        (
            RuleCategory::Correctness,
            "Correctness",
            "Rules that catch invalid, unknown, or broken CSS.",
        ),
        (
            RuleCategory::Suspicious,
            "Suspicious",
            "Rules that catch likely mistakes, overrides, or duplicates.",
        ),
        (
            RuleCategory::Style,
            "Style",
            "Rules that enforce stylistic conventions and notations.",
        ),
        (
            RuleCategory::Restriction,
            "Restriction",
            "Rules that restrict specific CSS features.",
        ),
    ] {
        let mut rows: Vec<_> = rules
            .iter()
            .filter(|rule| rule.category == category)
            .collect();
        rows.sort_unstable_by_key(|rule| rule.name);
        let _ = writeln!(out, "## {title} ({})\n", rows.len());
        let _ = writeln!(out, "{description}\n");
        let _ = writeln!(out, "| Rule name | Fix | Recommended | Docs |");
        let _ = writeln!(out, "| --- | --- | --- | --- |");
        for rule in rows {
            let recommended = if rule.recommended { "yes" } else { "no" };
            let _ = writeln!(
                out,
                "| {} | {} | {recommended} | {} |",
                rule.name,
                rule.fix.as_str(),
                rule_docs_url(rule.name)
            );
        }
        out.push('\n');
    }
    let recommended = rules.iter().filter(|rule| rule.recommended).count();
    let _ = writeln!(out, "Recommended: {recommended}");
    let _ = writeln!(out, "Total: {}", rules.len());
    out
}

fn debug_file_paths(cli: &Cli, cwd: &Path) -> CliResult<Vec<PathBuf>> {
    let ignore_cli = cli.no_ignore(IgnoreKind::Cli);
    let ignores = if ignore_cli {
        Ignores::without_ignore_files(cwd, &[], !cli.disable_default_ignores)?
    } else {
        Ignores::new(
            cwd,
            &cli.ignore_path,
            &cli.ignore_pattern,
            !cli.disable_default_ignores,
        )?
    };
    let inputs: Vec<PathBuf> = if cli.paths.is_empty() {
        vec![PathBuf::from(".")]
    } else {
        cli.paths.clone()
    };
    let globby_options = match cli.globby_options.as_deref() {
        Some(raw) => parse_globby_options(raw)?,
        None => oxstyle::GlobOptions::default(),
    };
    let matched = ignores.list_files_with_glob_options(&inputs, cwd, true, &globby_options)?;
    let config_basedir = cli.config_basedir.as_deref().map(|dir| absolute(cwd, dir));
    let mut pool = ConfigPool::with_config_basedir(
        cli.config.as_deref(),
        cwd,
        cli_patch(cli),
        config_basedir.as_deref(),
    );
    let ignore_config = !cli.no_ignore(IgnoreKind::Config);
    let mut files = Vec::with_capacity(matched.len());
    for path in matched {
        let directory = path.parent().unwrap_or(cwd);
        if let Some(index) = pool.maybe_config_index(directory, &path)?
            && ignore_config
            && pool.configs()[index].is_ignored(&path)
        {
            continue;
        }
        files.push(path);
    }
    Ok(files)
}

fn debug_files_output(cwd: &Path, files: &[PathBuf]) -> String {
    let mut out = String::new();
    for path in files {
        let relative = path.strip_prefix(cwd).unwrap_or(path);
        out.push_str(&relative.to_string_lossy().replace('\\', "/"));
        out.push('\n');
    }
    out
}

fn debug_files(cli: &Cli) -> CliResult<Exit> {
    let cwd = std::env::current_dir().map_err(CliError::io)?;
    let files = debug_file_paths(cli, &cwd)?;
    write_stdout(&debug_files_output(&cwd, &files))?;
    Ok(Exit::Ok)
}

// `--print-config` accepts exactly one non-glob path and writes the resolved
// JSON config for it (or `null` when no config applies).
fn print_config(cli: &Cli) -> CliResult<Exit> {
    if cli.paths.len() != 1 {
        return Err(CliError::failure(
            "The --print-config option must be used with exactly one file path.",
        ));
    }
    let raw = cli.paths[0].to_string_lossy();
    if raw.contains(['*', '?', '[', ']', '{', '}', '(', ')']) {
        return Err(CliError::failure(
            "The --print-config option does not support globs.",
        ));
    }
    let cwd = std::env::current_dir().map_err(CliError::io)?;
    let file = absolute(&cwd, &cli.paths[0]);
    let config_basedir = cli.config_basedir.as_deref().map(|dir| absolute(&cwd, dir));
    let mut pool = ConfigPool::with_config_basedir(
        cli.config.as_deref(),
        &cwd,
        LintPatch::default(),
        config_basedir.as_deref(),
    );
    let directory = file.parent().map_or_else(|| cwd.clone(), Path::to_path_buf);
    let value = match pool.maybe_config_index(&directory, &file)? {
        Some(index) => pool.configs()[index].config().print_value(&file),
        None => serde_json::Value::Null,
    };
    let text = serde_json::to_string_pretty(&value).map_err(CliError::failure)?;
    write_stdout(&text)?;
    Ok(Exit::Ok)
}

fn lint(mut cli: Cli) -> CliResult<Exit> {
    if cli.debug.contains(&DebugOption::Files) && cli.debug.contains(&DebugOption::Timings) {
        return Err(CliError::usage(
            "debug option 'files' cannot be combined with other debug options",
        ));
    }
    if cli.init {
        let cwd = std::env::current_dir().map_err(CliError::io)?;
        return init_config(&cwd);
    }
    if cli.print_config {
        return print_config(&cli);
    }
    if cli.rules {
        return print_rules(&cli);
    }
    let globby_options = match cli.globby_options.as_deref() {
        Some(raw) => parse_globby_options(raw)?,
        None => oxstyle::GlobOptions::default(),
    };
    let suppress_all = cli.suppress.iter().any(String::is_empty);
    let suppress_rules: Vec<String> = cli
        .suppress
        .iter()
        .filter(|value| !value.is_empty())
        .cloned()
        .collect();
    if suppress_all && !suppress_rules.is_empty() {
        return Err(CliError::usage(
            "The --suppress and --suppress=<rule> options cannot be used together.",
        ));
    }
    if (suppress_all || !suppress_rules.is_empty()) && cli.paths.is_empty() {
        return Err(CliError::usage(
            "The --suppress and --suppress=<rule> options cannot be used with piped-in code.",
        ));
    }
    if let Some(name) = cli.custom_syntax.as_deref()
        && syntax_from_name(name).is_none()
    {
        return Err(
            ProjectError::Usage(UsageError::UnsupportedCustomSyntax(name.to_owned())).into(),
        );
    }
    if cli.lsp {
        return run_lsp(&cli);
    }
    if cli.debug.contains(&DebugOption::Files) {
        return debug_files(&cli);
    }
    if cli.paths.is_empty() && io::stdin().is_terminal() {
        if cli.stdin {
            return Err(CliError::failure("No piped input for --stdin"));
        }
        Cli::command().print_help().map_err(CliError::io)?;
        return Ok(Exit::Ok);
    }
    let cwd = std::env::current_dir().map_err(CliError::io)?;
    let config_basedir = cli.config_basedir.as_deref().map(|dir| absolute(&cwd, dir));
    let patch = cli_patch(&cli);
    let settings = lint_settings(&cli);
    let validate = cli.validate();
    let cache_choice = cli.cache_choice();
    let (input, stdin_source) = if cli.paths.is_empty() {
        // Decode like a file: invalid UTF-8 is replaced and a BOM is stripped, so a stray
        // byte on stdin does not abort the run and positions match the file case.
        let mut bytes = Vec::new();
        io::stdin().read_to_end(&mut bytes).map_err(CliError::io)?;
        let mut source = SourceText::from_bytes(bytes);
        let text = source.take_text();
        (
            RunInput::Code {
                text,
                filename: cli.stdin_filename.take(),
            },
            Some(source),
        )
    } else {
        (RunInput::Files(std::mem::take(&mut cli.paths)), None)
    };
    let overrides = RunOverrides {
        formatter: cli.formatter.take(),
        max_warnings: cli.max_warnings,
        allow_empty_input: cli.allow_empty_input.then_some(true),
        cache: match cache_choice {
            CacheChoice::Enabled => Some(true),
            CacheChoice::Disabled => Some(false),
            CacheChoice::Auto => None,
        },
        validate: Some(validate),
    };
    let ignore_cli = cli.no_ignore(IgnoreKind::Cli);
    let request = RunRequest {
        cwd,
        input,
        config: RunConfig::File {
            path: cli.config.take(),
            basedir: config_basedir,
        },
        patch,
        settings,
        overrides,
        default_formatter: Formatter::String,
        ignores: RunIgnores {
            paths: if ignore_cli {
                Vec::new()
            } else {
                std::mem::take(&mut cli.ignore_path)
            },
            patterns: if ignore_cli {
                Vec::new()
            } else {
                std::mem::take(&mut cli.ignore_pattern)
            },
            default_ignores: !cli.disable_default_ignores,
            ignore_files: !ignore_cli,
        },
        globby_options,
        suppressions: oxstyle::SuppressionOptions {
            all: suppress_all,
            location: cli.suppress_location.take(),
            rules: suppress_rules,
        },
        cache: RunCache {
            location: cli.cache_location.take(),
            strategy: cli.cache_strategy.take(),
        },
        abort_on_config_error: true,
    };
    let RunOutput {
        cwd,
        formatter,
        files,
        fixed_code,
        config_issues,
        suppressions_active,
        config_error_path,
        ..
    } = run_with_threads(&cli, request)?;
    report_config_issues(&config_issues, config_error_path.as_deref())?;
    if suppressions_active {
        writeln!(
            io::stderr(),
            "The suppressions feature is experimental.\nSee https://oxstyle.vercel.app/guide/cli for more information."
        )
        .map_err(CliError::io)?;
    }
    let mut code_printed = false;
    if let Some(fixed) = fixed_code {
        // Fixed stdin loses the BOM when decoded for linting; restore it for the
        // stdout stream just as file fixes preserve it.
        let fixed = match stdin_source {
            Some(source) if source.has_bom() => source.restore_bom(&fixed),
            _ => fixed,
        };
        write_stdout(&fixed)?;
        // The `code` of Stylelint counts only when it is not empty.
        code_printed = !fixed.is_empty();
    }
    let rule_timings = if cli.debug.contains(&DebugOption::Timings) {
        collect_rule_timings(&files)
    } else {
        Vec::new()
    };
    let report = Report::from_run_files_without_config_issues(files);
    // Stylelint's CLI only prints the notice and exits 2 when `--max-warnings` was
    // passed; a `maxWarnings` in the config still fills `maxWarningsExceeded` in the
    // Node API result, but the CLI ignores it.
    finish(
        &cli,
        &cwd,
        &report,
        code_printed,
        formatter,
        cli.max_warnings,
        &rule_timings,
    )
}

/// Runs the CLI and returns the process exit code.
pub fn run(args: impl IntoIterator<Item = OsString>) -> u8 {
    match Cli::try_parse_from(args) {
        Ok(cli) => match lint(cli) {
            Ok(exit) => exit.exit_code(),
            Err(failure) => {
                let _ = writeln!(io::stderr(), "{failure}");
                failure.exit_code()
            }
        },
        Err(error) => {
            // clap reports help/version on stdout (exit 0) and usage errors on
            // stderr (exit 64).
            let invalid = error.use_stderr();
            if error.print().is_err() {
                return EXIT_FAILURE;
            }
            if invalid { EXIT_USAGE } else { EXIT_OK }
        }
    }
}

#[cfg(test)]
mod tests;
