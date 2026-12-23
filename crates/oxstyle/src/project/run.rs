//! Shared lint-run orchestration for the CLI, Node API and embedders.
//!
//! This is the application service above the individual primitives in
//! [`super`]: it resolves option precedence from the config and overrides,
//! discovers configs, applies ignores and the file cache, lints code or files,
//! and returns canonical per-file results plus the config issues the caller
//! decides how to present.

use std::path::{Path, PathBuf};

use serde_json::Value;

use super::{
    FileCache, GlobOptions, Ignores, LintError, LintSettings, Linted, ProjectError, UsageError,
    absolute, apply_suppressions, error::INVALID_FORMATTER_OPTION_MESSAGE, lint_files_cached,
    try_lint_source,
};
use crate::{
    config::{ConfigPool, LoadedConfig},
    diagnostic::Issue,
    lint::LintPatch,
};

const DEFAULT_CACHE_STRATEGY: &str = "metadata";
const DEFAULT_CODE_LABEL: &str = "<input css 1>";

/// The built-in report formatter selected by a run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Formatter {
    Agent,
    Checkstyle,
    Compact,
    Github,
    Gitlab,
    Json,
    Junit,
    Sarif,
    String,
    Tap,
    Unix,
    Verbose,
}

impl Formatter {
    /// Resolves a `--formatter` value.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "agent" => Some(Self::Agent),
            "checkstyle" => Some(Self::Checkstyle),
            "compact" => Some(Self::Compact),
            "github" => Some(Self::Github),
            "gitlab" => Some(Self::Gitlab),
            "json" => Some(Self::Json),
            "junit" => Some(Self::Junit),
            "sarif" => Some(Self::Sarif),
            "string" => Some(Self::String),
            "tap" => Some(Self::Tap),
            "unix" => Some(Self::Unix),
            "verbose" => Some(Self::Verbose),
            _ => None,
        }
    }

    /// The message reported when `--formatter` names nothing known. The CLI prints it
    /// without Node's stack trace (D21).
    #[must_use]
    pub fn invalid_option_message() -> &'static str {
        INVALID_FORMATTER_OPTION_MESSAGE
    }
}

impl std::str::FromStr for Formatter {
    type Err = UnknownFormatter;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        Self::from_name(name).ok_or(UnknownFormatter)
    }
}

/// The error returned when a formatter name is not one of the built-ins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnknownFormatter;

impl std::fmt::Display for UnknownFormatter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(Formatter::invalid_option_message())
    }
}

impl std::error::Error for UnknownFormatter {}

/// What a run lints.
#[derive(Debug)]
pub enum RunInput {
    /// In-memory code, optionally associated with a virtual filename.
    Code {
        text: String,
        filename: Option<PathBuf>,
    },
    /// Files, directories or globs, resolved by the ignore matcher and walker.
    Files(Vec<PathBuf>),
}

/// Where the configuration comes from.
#[derive(Debug)]
pub enum RunConfig {
    /// An explicit config file or config discovery starting at `cwd`.
    File {
        path: Option<PathBuf>,
        basedir: Option<PathBuf>,
    },
    /// An inline config object, resolved against `basedir` or `cwd`.
    Inline {
        value: Value,
        basedir: Option<PathBuf>,
    },
}

/// Frontend option overrides that beat the config file (`override > config > default`).
#[derive(Debug, Default)]
pub struct RunOverrides {
    pub formatter: Option<String>,
    pub max_warnings: Option<usize>,
    pub allow_empty_input: Option<bool>,
    pub cache: Option<bool>,
    pub validate: Option<bool>,
}

/// Run-wide ignore inputs.
#[derive(Debug)]
pub struct RunIgnores {
    pub paths: Vec<PathBuf>,
    pub patterns: Vec<String>,
    pub default_ignores: bool,
    /// Whether to read the default ignore file (`.oxstyleignore`/`.stylelintignore`).
    pub ignore_files: bool,
}

impl Default for RunIgnores {
    fn default() -> Self {
        Self {
            paths: Vec::new(),
            patterns: Vec::new(),
            default_ignores: true,
            ignore_files: true,
        }
    }
}

/// File cache inputs.
#[derive(Debug, Default)]
pub struct RunCache {
    pub location: Option<String>,
    pub strategy: Option<String>,
}

/// Report suppression inputs matching Stylelint's experimental suppressions options.
#[derive(Debug, Clone, Default)]
pub struct SuppressionOptions {
    pub all: bool,
    pub location: Option<String>,
    pub rules: Vec<String>,
}

/// One complete lint run request.
#[derive(Debug)]
pub struct RunRequest {
    pub cwd: PathBuf,
    pub input: RunInput,
    pub config: RunConfig,
    pub patch: LintPatch,
    pub settings: LintSettings,
    pub overrides: RunOverrides,
    pub default_formatter: Formatter,
    pub ignores: RunIgnores,
    pub globby_options: GlobOptions,
    pub suppressions: SuppressionOptions,
    pub cache: RunCache,
    /// Abort before linting (and before fixing) when an error config issue is found
    /// and validation is enabled. The CLI uses this; the Node API reports issues per file.
    pub abort_on_config_error: bool,
}

/// One config issue with the config file it came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunConfigIssue {
    /// `None` for inline or preset configs.
    pub config_path: Option<PathBuf>,
    pub issue: Issue,
}

/// One file's lint result.
#[derive(Debug)]
pub struct RunFile {
    /// The display label the result and formatters use as `source`.
    pub source: String,
    /// `None` when the config's `ignoreFiles` exclude the file.
    pub linted: Option<Linted>,
    /// Config issues reported as `invalidOptionWarnings` when validation is enabled.
    pub invalid_option_warnings: Vec<String>,
}

/// Summary of the effective `maxWarnings` check.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MaxWarningsExceeded {
    pub max_warnings: usize,
    pub found_warnings: usize,
}

/// The result of one lint run.
#[derive(Debug)]
pub struct RunOutput {
    pub cwd: PathBuf,
    pub formatter: Formatter,
    pub files: Vec<RunFile>,
    /// The fixed text for a [`RunInput::Code`] run, when fixing was requested.
    pub fixed_code: Option<String>,
    /// Config issues from every config loaded for the run.
    pub config_issues: Vec<RunConfigIssue>,
    /// Whether the suppressions feature applied to this run.
    pub suppressions_active: bool,
    /// Set when [`RunRequest::abort_on_config_error`] stopped the run before linting.
    pub config_error_path: Option<PathBuf>,
    pub max_warnings_exceeded: Option<MaxWarningsExceeded>,
}

#[derive(Default)]
struct Globals {
    formatter: Option<String>,
    max_warnings: Option<usize>,
    allow_empty_input: Option<bool>,
    cache: Option<bool>,
    validate: Option<bool>,
}

fn globals(config: &LoadedConfig) -> Globals {
    let config = config.config();
    Globals {
        formatter: config.formatter().map(str::to_owned),
        max_warnings: config.max_warnings(),
        allow_empty_input: config.allow_empty_input(),
        cache: config.cache(),
        validate: config.validate(),
    }
}

fn config_issues(inline: Option<&LoadedConfig>, pool: &ConfigPool) -> Vec<RunConfigIssue> {
    let mut issues = Vec::new();
    if let Some(config) = inline {
        issues.extend(config.issues().iter().cloned().map(|issue| RunConfigIssue {
            config_path: config.path().map(Path::to_path_buf),
            issue,
        }));
    }
    for config in pool.configs() {
        let config_path = config.path().map(Path::to_path_buf);
        issues.extend(config.issues().iter().cloned().map(|issue| RunConfigIssue {
            config_path: config_path.clone(),
            issue,
        }));
    }
    issues
}

fn first_config_error(issues: &[RunConfigIssue], validate: bool, abort: bool) -> Option<PathBuf> {
    if !validate || !abort {
        return None;
    }
    issues.iter().find_map(|entry| {
        (entry.issue.is_error() && entry.config_path.is_some())
            .then(|| entry.config_path.clone())
            .flatten()
    })
}

fn invalid_warnings(config: &LoadedConfig, validate: bool) -> Vec<String> {
    if validate {
        config.issues().iter().map(ToString::to_string).collect()
    } else {
        Vec::new()
    }
}

/// Runs one lint request through config discovery, ignores, cache and linting.
///
/// # Errors
///
/// Returns [`ProjectError`] for invalid options, missing or unreadable configs,
/// file walk/cache failures and missing inputs. Config *issues* are returned in
/// [`RunOutput::config_issues`] so each frontend can present them in its own shape.
pub fn run(request: RunRequest) -> Result<RunOutput, ProjectError> {
    let RunRequest {
        cwd,
        input,
        config,
        patch,
        settings,
        overrides,
        default_formatter,
        ignores: ignore_options,
        globby_options,
        suppressions,
        cache: cache_options,
        abort_on_config_error,
    } = request;

    let (inline, config_file, config_basedir) = match config {
        RunConfig::Inline { value, basedir } => {
            if !value.is_object() {
                return Err(ProjectError::Usage(UsageError::ConfigNotObject));
            }
            let base = basedir.map_or_else(|| cwd.clone(), |dir| absolute(&cwd, &dir));
            let loaded = LoadedConfig::from_json_with_cwd(value, &base, &cwd, patch.clone())?;
            (Some(loaded), None, None)
        }
        RunConfig::File { path, basedir } => (None, path, basedir.map(|dir| absolute(&cwd, &dir))),
    };

    let mut pool = ConfigPool::with_config_basedir(
        config_file.as_deref(),
        &cwd,
        patch,
        config_basedir.as_deref(),
    );

    let globals = match &inline {
        Some(config) => globals(config),
        None => match pool.maybe_config_index(&cwd, &cwd)? {
            Some(index) => globals(&pool.configs()[index]),
            None => Globals::default(),
        },
    };

    let formatter = match overrides.formatter.or(globals.formatter) {
        Some(name) => {
            Formatter::from_name(&name).ok_or(ProjectError::Lint(LintError::UnknownFormatter))?
        }
        None => default_formatter,
    };
    let max_warnings = overrides.max_warnings.or(globals.max_warnings);
    let allow_empty_input = overrides
        .allow_empty_input
        .or(globals.allow_empty_input)
        .unwrap_or(false);
    let use_cache = overrides.cache.or(globals.cache).unwrap_or(false);
    let validate = overrides.validate.or(globals.validate).unwrap_or(true);
    let cache_strategy = cache_options
        .strategy
        .as_deref()
        .unwrap_or(DEFAULT_CACHE_STRATEGY);
    let mut file_cache = FileCache::new(cache_options.location.as_deref(), cache_strategy, &cwd)?;
    if !use_cache {
        file_cache.destroy();
    }
    let ignores = if ignore_options.ignore_files {
        Ignores::new(
            &cwd,
            &ignore_options.paths,
            &ignore_options.patterns,
            ignore_options.default_ignores,
        )?
    } else {
        Ignores::without_ignore_files(
            &cwd,
            &ignore_options.patterns,
            ignore_options.default_ignores,
        )?
    };

    let mut files = Vec::new();
    let mut fixed_code = None;
    let mut reported_issues = Vec::new();
    let mut config_error_path = None;
    let file_input = matches!(&input, RunInput::Files(_));

    match input {
        RunInput::Code { text, filename } => {
            let path = filename.map(|name| absolute(&cwd, &name));
            let label = path.as_ref().map_or_else(
                || DEFAULT_CODE_LABEL.to_owned(),
                |path| path.display().to_string(),
            );
            // Run-wide ignores win before any config lookup and do not report config issues.
            if !path
                .as_ref()
                .is_some_and(|path| ignores.ignores_path_only(path))
            {
                let search_dir = path.as_deref().and_then(Path::parent).unwrap_or(&cwd);
                let subject = path.as_deref().unwrap_or(&cwd);
                let config = match &inline {
                    Some(config) => config,
                    None => {
                        let index = pool.config_index(search_dir, subject)?;
                        &pool.configs()[index]
                    }
                };
                reported_issues = config_issues(inline.as_ref(), &pool);
                config_error_path =
                    first_config_error(&reported_issues, validate, abort_on_config_error);
                let config_ignored = settings.ignore_config_files
                    && path.as_ref().is_some_and(|path| config.is_ignored(path));
                if config_error_path.is_none()
                    && !config_ignored
                    && !path
                        .as_ref()
                        .is_some_and(|path| ignores.ignores_path_only(path))
                {
                    let invalid_option_warnings = invalid_warnings(config, validate);
                    let linted = try_lint_source(&text, path.as_deref(), config, settings)?;
                    fixed_code.clone_from(&linted.fixed);
                    files.push(RunFile {
                        source: label,
                        linted: Some(linted),
                        invalid_option_warnings,
                    });
                }
            }
        }
        RunInput::Files(paths) => {
            if paths.is_empty() {
                if !allow_empty_input {
                    return Err(ProjectError::Usage(UsageError::MissingInput));
                }
                lint_files_cached(&[], &[], settings, &mut file_cache, use_cache)?;
                reported_issues = config_issues(inline.as_ref(), &pool);
                config_error_path =
                    first_config_error(&reported_issues, validate, abort_on_config_error);
            } else {
                let matched = ignores.list_files_with_glob_options(
                    &paths,
                    &cwd,
                    allow_empty_input,
                    &globby_options,
                )?;
                let mut inputs = Vec::with_capacity(matched.len());
                for path in matched {
                    let index = if inline.is_some() {
                        0
                    } else {
                        pool.config_index(path.parent().unwrap_or(&cwd), &path)?
                    };
                    inputs.push((path, index));
                }
                reported_issues = config_issues(inline.as_ref(), &pool);
                config_error_path =
                    first_config_error(&reported_issues, validate, abort_on_config_error);
                if config_error_path.is_none() {
                    let configs: &[LoadedConfig] = match &inline {
                        Some(config) => std::slice::from_ref(config),
                        None => pool.configs(),
                    };
                    let statuses: Vec<Vec<String>> = if validate {
                        configs
                            .iter()
                            .map(|config| invalid_warnings(config, validate))
                            .collect()
                    } else {
                        Vec::new()
                    };
                    let linted =
                        lint_files_cached(&inputs, configs, settings, &mut file_cache, use_cache)?;
                    for ((path, index), linted) in inputs.into_iter().zip(linted) {
                        let source = path.display().to_string();
                        match linted {
                            Some(linted) => files.push(RunFile {
                                source,
                                linted: Some(linted),
                                invalid_option_warnings: if validate {
                                    statuses.get(index).cloned().unwrap_or_default()
                                } else {
                                    Vec::new()
                                },
                            }),
                            None => files.push(RunFile {
                                source,
                                linted: None,
                                invalid_option_warnings: Vec::new(),
                            }),
                        }
                    }
                }
            }
        }
    }

    let mut suppressions_active = false;
    if file_input {
        suppressions_active = apply_suppressions(&mut files, &cwd, &suppressions)?;
    }

    let found_warnings = files
        .iter()
        .filter_map(|file| file.linted.as_ref())
        .map(|linted| linted.warnings.len())
        .sum();
    let max_warnings_exceeded = max_warnings.and_then(|max| {
        (found_warnings > max).then_some(MaxWarningsExceeded {
            max_warnings: max,
            found_warnings,
        })
    });

    Ok(RunOutput {
        cwd,
        formatter,
        files,
        fixed_code,
        config_issues: reported_issues,
        suppressions_active,
        config_error_path,
        max_warnings_exceeded,
    })
}

#[cfg(test)]
mod tests {
    use std::{
        fs,
        path::{Path, PathBuf},
    };

    use serde_json::json;

    use super::*;
    use crate::project::walk::GlobOptions;
    use crate::{lint::LintPatch, project::runner::FixMode};

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let path =
                std::env::temp_dir().join(format!("oxstyle-run-{name}-{}", std::process::id()));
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

    fn request(cwd: &Path, input: RunInput, config: RunConfig) -> RunRequest {
        RunRequest {
            cwd: cwd.to_path_buf(),
            input,
            config,
            patch: LintPatch::default(),
            settings: LintSettings::default(),
            overrides: RunOverrides::default(),
            default_formatter: Formatter::String,
            ignores: RunIgnores::default(),
            globby_options: GlobOptions::default(),
            suppressions: SuppressionOptions::default(),
            cache: RunCache::default(),
            abort_on_config_error: false,
        }
    }

    #[test]
    fn run_code_lints_fixes_and_returns_labels() {
        let dir = TempDir::new("code");
        let mut request = request(
            dir.path(),
            RunInput::Code {
                text: "a { color: #ffffff; }".into(),
                filename: None,
            },
            RunConfig::Inline {
                value: json!({"rules": {"color-hex-length": "short"}}),
                basedir: None,
            },
        );
        request.settings.fix = Some(FixMode::Strict);

        let output = run(request).unwrap();
        assert_eq!(output.files.len(), 1);
        let file = &output.files[0];
        assert_eq!(file.source, "<input css 1>");
        let linted = file.linted.as_ref().unwrap();
        assert!(linted.autofixed);
        assert!(linted.warnings.is_empty());
        assert_eq!(output.fixed_code.as_deref(), Some("a { color: #fff; }"));
    }

    #[test]
    fn run_files_uses_adjacent_config_and_marks_config_ignored_files() {
        let dir = TempDir::new("files");
        fs::write(
            dir.path().join(".oxstylerc.json"),
            r#"{"rules":{"color-no-hex":true},"ignoreFiles":["ignored.css"]}"#,
        )
        .unwrap();
        fs::write(dir.path().join("a.css"), "a { color: #fff; }").unwrap();
        fs::write(dir.path().join("ignored.css"), "a { color: #fff; }").unwrap();

        let output = run(request(
            dir.path(),
            RunInput::Files(vec![PathBuf::from("*.css")]),
            RunConfig::File {
                path: None,
                basedir: None,
            },
        ))
        .unwrap();

        assert_eq!(output.files.len(), 2);
        let file = |name: &str| {
            output
                .files
                .iter()
                .find(|file| file.source == dir.path().join(name).display().to_string())
                .unwrap_or_else(|| panic!("missing result for {name}"))
        };
        let ignored = file("ignored.css");
        assert!(ignored.linted.is_none());
        let linted = file("a.css").linted.as_ref().unwrap();
        assert_eq!(linted.warnings.len(), 1);
        assert_eq!(linted.warnings[0].rule, "color-no-hex");
    }

    #[test]
    fn config_custom_syntax_applies_from_config_and_overrides() {
        let dir = TempDir::new("custom-syntax");
        fs::write(dir.path().join("a.css"), "$x: 1; a {}").unwrap();
        let output = run(request(
            dir.path(),
            RunInput::Files(vec![dir.path().join("a.css")]),
            RunConfig::Inline {
                value: json!({
                    "customSyntax": "scss",
                    "rules": { "block-no-empty": true }
                }),
                basedir: Some(dir.path().to_path_buf()),
            },
        ))
        .unwrap();
        let linted = output.files[0].linted.as_ref().unwrap();
        assert_eq!(linted.warnings.len(), 1);
        assert_eq!(linted.warnings[0].rule, "block-no-empty");

        let output = run(request(
            dir.path(),
            RunInput::Files(vec![dir.path().join("a.css")]),
            RunConfig::Inline {
                value: json!({
                    "customSyntax": "css",
                    "overrides": [{
                        "files": ["*.css"],
                        "customSyntax": "postcss-scss"
                    }],
                    "rules": { "block-no-empty": true }
                }),
                basedir: Some(dir.path().to_path_buf()),
            },
        ))
        .unwrap();
        let linted = output.files[0].linted.as_ref().unwrap();
        assert_eq!(linted.warnings.len(), 1);
        assert_eq!(linted.warnings[0].rule, "block-no-empty");
    }

    #[test]
    fn language_options_wire_into_rules() {
        let dir = TempDir::new("language-options");
        let config = json!({
            "languageOptions": {
                "syntax": {
                    "atRules": {
                        "example": {
                            "comment": "Example at-rule",
                            "prelude": "<custom-ident>",
                            "descriptors": { "foo": "<number>", "bar": "<color>" }
                        }
                    },
                    "cssWideKeywords": ["my-global-value"],
                    "properties": { "top": "| <--foo()>", "bar": "<color>" },
                    "types": { "--foo()": "--foo( <length-percentage> )" },
                    "units": { "length": ["--foo"] }
                }
            },
            "rules": {
                "at-rule-descriptor-no-unknown": true,
                "at-rule-descriptor-value-no-unknown": true,
                "at-rule-no-unknown": true,
                "at-rule-prelude-no-invalid": true,
                "declaration-property-value-no-unknown": true,
                "property-no-unknown": true,
                "unit-no-unknown": true
            }
        });
        let check = |code: &str| {
            let output = run(request(
                dir.path(),
                RunInput::Code {
                    text: code.into(),
                    filename: None,
                },
                RunConfig::Inline {
                    value: config.clone(),
                    basedir: Some(dir.path().to_path_buf()),
                },
            ))
            .unwrap();
            output.files[0].linted.as_ref().unwrap().warnings.clone()
        };

        let warnings = check(
            "@example custom-ident {\n  foo: 10;\n  bar: red;\n}\na { color: my-global-value; bar: red; top: var(--foo); top: --foo(5px); }\na { top: 10--foo; }",
        );
        assert!(warnings.is_empty(), "{warnings:?}");

        let rules = |code: &str| -> Vec<&'static str> {
            check(code).iter().map(|warning| warning.rule).collect()
        };
        assert_eq!(rules("@foo { foo: bar; }"), ["at-rule-no-unknown"]);
        assert_eq!(
            rules("@example custom-ident { baz: red; }"),
            ["at-rule-descriptor-no-unknown"]
        );
        assert_eq!(
            rules("@example custom-ident { foo: red; }"),
            ["at-rule-descriptor-value-no-unknown"]
        );
        assert_eq!(rules("@example 123 {}"), ["at-rule-prelude-no-invalid"]);
        assert!(rules("a { color: foo; }").contains(&"declaration-property-value-no-unknown"));
        assert!(rules("a { bar: 10px; }").contains(&"declaration-property-value-no-unknown"));
        assert!(rules("a { top: --foo(red); }").contains(&"declaration-property-value-no-unknown"));
        assert!(rules("a { foo: 10px; }").contains(&"property-no-unknown"));
        assert!(rules("a { top: 10--bar; }").contains(&"unit-no-unknown"));
        assert!(rules("a { top: --foo(red); }").contains(&"declaration-property-value-no-unknown"));
    }

    #[test]
    fn reference_files_are_loaded_for_rules_and_follow_overrides() {
        let dir = TempDir::new("reference-files");
        fs::write(
            dir.path().join("tokens.css"),
            "@keyframes foo {}\n:root { --bar: red; }\n@property --baz { syntax: \"<color>\"; inherits: false; initial-value: red; }\n@custom-media --qux (width > 10em);\n",
        )
        .unwrap();
        fs::write(
            dir.path().join("tokens.scss"),
            ".#{$foo} {}\n@keyframes baz {}\n",
        )
        .unwrap();
        fs::write(
            dir.path().join("document.html"),
            "<style>@keyframes bar {}</style><style>@keyframes baz {}</style>",
        )
        .unwrap();
        fs::write(
            dir.path().join("entrypoint.css"),
            "@import url(\"./tokens/animations.css\");\n",
        )
        .unwrap();
        fs::create_dir_all(dir.path().join("tokens")).unwrap();
        fs::write(
            dir.path().join("tokens/animations.css"),
            "@keyframes bar {}",
        )
        .unwrap();
        fs::write(
            dir.path().join("entrypoint-ordered.css"),
            "@import url(\"./ordered/a.css\");\n@import url(\"./ordered/b.css\");\n",
        )
        .unwrap();
        fs::create_dir_all(dir.path().join("ordered")).unwrap();
        fs::write(
            dir.path().join("ordered/a.css"),
            "@property --foo { syntax: \"<color>\"; }\n:root { --foo: red; }\n",
        )
        .unwrap();
        fs::write(
            dir.path().join("ordered/b.css"),
            "@property --foo { syntax: \"<number>\"; }\n",
        )
        .unwrap();

        let lint = |code: &str, rules: serde_json::Value, reference: serde_json::Value| {
            let value = json!({ "rules": rules, "referenceFiles": reference });
            run(request(
                dir.path(),
                RunInput::Code {
                    text: code.into(),
                    filename: None,
                },
                RunConfig::Inline {
                    value,
                    basedir: Some(dir.path().to_path_buf()),
                },
            ))
            .unwrap()
        };

        for (code, rule) in [
            ("a { animation-name: foo; }", "no-unknown-animations"),
            (
                "@media (--qux) { a { color: red; } }",
                "no-unknown-custom-media",
            ),
            ("a { color: var(--bar); }", "no-unknown-custom-properties"),
            ("a { color: var(--baz); }", "no-unknown-custom-properties"),
        ] {
            let output = lint(
                code,
                json!({ rule: true }),
                json!([{ "files": ["tokens.css"] }]),
            );
            let linted = output.files[0].linted.as_ref().unwrap();
            assert!(
                linted.warnings.is_empty(),
                "{rule}: {code}: {:?}",
                linted.warnings
            );
        }

        let output = lint(
            "a { color: --bar; }",
            json!({ "custom-property-no-missing-var-function": true }),
            json!([{ "files": ["tokens.css"] }]),
        );
        assert_eq!(
            output.files[0].linted.as_ref().unwrap().warnings[0].text,
            "Missing var function for \"--bar\" (custom-property-no-missing-var-function)"
        );
        let output = lint(
            "a { color: --bar; }",
            json!({ "custom-property-no-missing-var-function": true }),
            json!([]),
        );
        assert!(output.files[0].linted.as_ref().unwrap().warnings.is_empty());

        let output = lint(
            "a { color: var(--unknown); }",
            json!({ "no-unknown-custom-properties": true }),
            json!([{ "files": ["tokens.css"] }]),
        );
        assert_eq!(output.files[0].linted.as_ref().unwrap().warnings.len(), 1);

        let output = lint(
            "a { top: var(--bar); }",
            json!({ "declaration-property-value-no-unknown": true }),
            json!([{ "files": ["tokens.css"] }]),
        );
        assert_eq!(
            output.files[0].linted.as_ref().unwrap().warnings[0].text,
            "Unknown value \"red\" for property \"top\", via \"var(--bar)\" (declaration-property-value-no-unknown)"
        );

        let output = lint(
            "a { border: 1px solid var(--bar); }",
            json!({ "value-type-custom-property-required-list": ["color", "length"] }),
            json!([{ "files": ["tokens.css"] }]),
        );
        assert_eq!(
            output.files[0].linted.as_ref().unwrap().warnings[0].text,
            "Expected \"1px\" to be a custom property, as of type \"<length>\" (value-type-custom-property-required-list)"
        );

        let output = lint(
            "a { border: 1px solid var(--missing); }",
            json!({ "value-type-custom-property-required-list": ["color", "length"] }),
            json!([{ "files": ["tokens.css"] }]),
        );
        assert!(output.files[0].linted.as_ref().unwrap().warnings.is_empty());

        let output = lint(
            "a { animation-name: baz; }",
            json!({ "no-unknown-animations": true }),
            json!(["tokens.css", { "files": ["tokens.scss"], "customSyntax": "postcss-scss" }]),
        );
        assert!(output.files[0].linted.as_ref().unwrap().warnings.is_empty());

        let output = lint(
            "a { animation-name: baz; } b { animation-name: bar; }",
            json!({ "no-unknown-animations": true }),
            json!([{ "files": ["document.html"], "customSyntax": "postcss-html" }]),
        );
        assert!(output.files[0].linted.as_ref().unwrap().warnings.is_empty());

        let output = lint(
            "a { animation-name: bar; }",
            json!({ "no-unknown-animations": true }),
            json!([{ "files": ["entrypoint.css"], "loader": "postcss-import" }]),
        );
        assert!(output.files[0].linted.as_ref().unwrap().warnings.is_empty());

        let output = run(request(
            dir.path(),
            RunInput::Code {
                text: "@property --foo { syntax: \"<color>\"; }\n:root { --foo: red; }\n".into(),
                filename: Some(dir.path().join("ordered/a.css")),
            },
            RunConfig::Inline {
                value: json!({
                    "rules": { "declaration-property-value-no-unknown": true },
                    "referenceFiles": [{ "files": ["entrypoint-ordered.css"], "loader": "postcss-import" }]
                }),
                basedir: Some(dir.path().to_path_buf()),
            },
        ))
        .unwrap();
        assert_eq!(
            output.files[0].linted.as_ref().unwrap().warnings[0].text,
            "Unknown value \"red\" for property \"--foo\", registered as \"<number>\" (declaration-property-value-no-unknown)"
        );

        let output = run(request(
            dir.path(),
            RunInput::Code {
                text: "a { animation-name: foo; }".into(),
                filename: None,
            },
            RunConfig::Inline {
                value: json!({
                    "rules": { "no-unknown-animations": true },
                    "referenceFiles": ["tokens.css"],
                    "overrides": [{
                        "files": ["*.module.css"],
                        "referenceFiles": ["entrypoint.css"]
                    }]
                }),
                basedir: Some(dir.path().to_path_buf()),
            },
        ))
        .unwrap();
        assert!(output.files[0].linted.as_ref().unwrap().warnings.is_empty());

        for reference in [
            json!(["missing.css"]),
            json!([{ "files": ["none-*.css"] }]),
            json!([{}]),
        ] {
            let error = run(request(
                dir.path(),
                RunInput::Code {
                    text: "a {}".into(),
                    filename: None,
                },
                RunConfig::Inline {
                    value: json!({ "referenceFiles": reference }),
                    basedir: Some(dir.path().to_path_buf()),
                },
            ))
            .unwrap_err();
            assert_eq!(error.kind(), crate::ErrorKind::Config, "{reference}");
        }

        fs::write(dir.path().join("malformed.css"), "{").unwrap();
        let error = run(request(
            dir.path(),
            RunInput::Code {
                text: "a {}".into(),
                filename: None,
            },
            RunConfig::Inline {
                value: json!({ "referenceFiles": ["malformed.css"] }),
                basedir: Some(dir.path().to_path_buf()),
            },
        ))
        .unwrap_err();
        assert_eq!(error.kind(), crate::ErrorKind::Config);
    }

    #[test]
    fn override_ignore_files_and_stylelint_only_keys_are_accepted() {
        let dir = TempDir::new("override-ignore-files");
        fs::write(dir.path().join("a.css"), "a {}").unwrap();
        fs::write(dir.path().join("b.css"), "b {}").unwrap();
        let output = run(request(
            dir.path(),
            RunInput::Files(vec![PathBuf::from("*.css")]),
            RunConfig::Inline {
                value: json!({
                    "rules": { "block-no-empty": true },
                    "overrides": [{
                        "files": ["b.css"],
                        "ignoreFiles": ["b.css"],
                        "plugins": ["stylelint-order"],
                        "customSyntax": "scss",
                        "processors": [],
                        "validate": true
                    }]
                }),
                basedir: Some(dir.path().to_path_buf()),
            },
        ))
        .unwrap();
        let file = |name: &str| {
            output
                .files
                .iter()
                .find(|file| file.source.ends_with(name))
                .unwrap()
        };
        let a = file("a.css").linted.as_ref().unwrap();
        assert_eq!(a.warnings.len(), 1);
        assert!(file("b.css").linted.is_none());
        assert!(
            output
                .config_issues
                .iter()
                .all(|entry| !entry.issue.is_error()),
            "{:?}",
            output.config_issues
        );
    }

    #[test]
    fn suppressions_apply_create_prune_and_report_errors() {
        let dir = TempDir::new("suppressions");
        fs::write(dir.path().join("a.css"), "a {}").unwrap();
        fs::write(dir.path().join("b.css"), "b {}").unwrap();
        let lint = |options: SuppressionOptions, files: Vec<PathBuf>| {
            let mut request = request(
                dir.path(),
                RunInput::Files(files),
                RunConfig::Inline {
                    value: json!({
                        "rules": {
                            "block-no-empty": true,
                            "color-no-invalid-hex": true
                        }
                    }),
                    basedir: Some(dir.path().to_path_buf()),
                },
            );
            request.suppressions = options;
            run(request)
        };

        let location = dir.path().join("custom-suppressions.json");
        let output = lint(
            SuppressionOptions {
                all: true,
                location: Some(location.display().to_string()),
                rules: Vec::new(),
            },
            vec![dir.path().join("a.css")],
        )
        .unwrap();
        assert!(output.files[0].linted.as_ref().unwrap().warnings.is_empty());
        let saved: Value = serde_json::from_str(&fs::read_to_string(&location).unwrap()).unwrap();
        assert_eq!(saved["a.css"]["block-no-empty"]["count"], 1);

        fs::write(dir.path().join("c.css"), "c { color: #12; }").unwrap();
        let output = lint(
            SuppressionOptions {
                all: false,
                location: Some(location.display().to_string()),
                rules: vec!["color-no-invalid-hex".into()],
            },
            vec![dir.path().join("c.css")],
        )
        .unwrap();
        assert!(output.files[0].linted.as_ref().unwrap().warnings.is_empty());

        fs::write(dir.path().join("b.css"), "b { color: #12; }").unwrap();
        let output = lint(
            SuppressionOptions {
                all: false,
                location: Some(location.display().to_string()),
                rules: vec!["block-no-empty".into()],
            },
            vec![dir.path().join("b.css")],
        )
        .unwrap();
        let rules: Vec<_> = output.files[0]
            .linted
            .as_ref()
            .unwrap()
            .warnings
            .iter()
            .map(|warning| warning.rule)
            .collect();
        assert_eq!(rules, ["color-no-invalid-hex"]);
        let saved: Value = serde_json::from_str(&fs::read_to_string(&location).unwrap()).unwrap();
        assert_eq!(saved.as_object().unwrap().len(), 2);

        let default_location = dir.path().join("oxstyle-suppressions.json");
        let output = lint(
            SuppressionOptions {
                all: true,
                location: None,
                rules: Vec::new(),
            },
            vec![dir.path().join("a.css")],
        )
        .unwrap();
        assert!(output.files[0].linted.as_ref().unwrap().warnings.is_empty());
        let saved: Value =
            serde_json::from_str(&fs::read_to_string(&default_location).unwrap()).unwrap();
        assert_eq!(saved["a.css"]["block-no-empty"]["count"], 1);
        let output = lint(
            SuppressionOptions::default(),
            vec![dir.path().join("a.css")],
        )
        .unwrap();
        assert!(output.files[0].linted.as_ref().unwrap().warnings.is_empty());
        fs::remove_file(&default_location).unwrap();

        let missing = dir.path().join("missing-suppressions.json");
        let error = lint(
            SuppressionOptions {
                all: false,
                location: Some(missing.display().to_string()),
                rules: Vec::new(),
            },
            vec![dir.path().join("a.css")],
        )
        .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("suppressions file does not exist")
        );

        fs::write(&location, "not json").unwrap();
        let error = lint(
            SuppressionOptions {
                all: false,
                location: Some(location.display().to_string()),
                rules: Vec::new(),
            },
            vec![dir.path().join("a.css")],
        )
        .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("Failed to parse suppressions file at")
        );
    }

    #[test]
    fn run_errors_carry_the_domain_kind() {
        use crate::ErrorKind;

        let dir = TempDir::new("error-kinds");
        let code = || RunInput::Code {
            text: "a {}".into(),
            filename: None,
        };
        let inline = || RunConfig::Inline {
            value: json!({}),
            basedir: None,
        };

        let error = run(request(
            dir.path(),
            code(),
            RunConfig::Inline {
                value: json!([]),
                basedir: None,
            },
        ))
        .unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Usage);

        let error = run(request(dir.path(), RunInput::Files(Vec::new()), inline())).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Usage);

        let mut unknown_formatter = request(dir.path(), code(), inline());
        unknown_formatter.overrides.formatter = Some("nope".into());
        let error = run(unknown_formatter).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Lint);
        assert_eq!(
            error.to_string(),
            crate::project::Formatter::invalid_option_message()
        );

        let output = run(request(
            dir.path(),
            code(),
            RunConfig::File {
                path: None,
                basedir: None,
            },
        ))
        .unwrap();
        assert_eq!(output.files.len(), 1);
        let linted = output.files[0].linted.as_ref().unwrap();
        assert!(
            linted
                .warnings
                .iter()
                .any(|warning| warning.rule == "block-no-empty")
        );
    }

    #[test]
    fn run_config_errors_abort_or_become_invalid_option_warnings() {
        let dir = TempDir::new("config-errors");
        let config = dir.path().join(".oxstylerc.json");
        fs::write(&config, r#"{"rules":{"not-a-rule":true}}"#).unwrap();
        let code = || RunInput::Code {
            text: "a {}".into(),
            filename: None,
        };
        let config_input = || RunConfig::File {
            path: None,
            basedir: None,
        };

        let mut abort = request(dir.path(), code(), config_input());
        abort.abort_on_config_error = true;
        let output = run(abort).unwrap();
        assert_eq!(output.config_error_path.as_deref(), Some(config.as_path()));
        assert!(output.files.is_empty());
        assert!(output.config_issues.iter().any(
            |entry| entry.issue.is_error() && entry.issue.to_string().contains("Unknown rule")
        ));

        let output = run(request(dir.path(), code(), config_input())).unwrap();
        assert!(output.config_error_path.is_none());
        assert_eq!(output.files.len(), 1);
        assert!(
            output.files[0]
                .invalid_option_warnings
                .iter()
                .any(|warning| warning.contains("Unknown rule"))
        );
    }
}
