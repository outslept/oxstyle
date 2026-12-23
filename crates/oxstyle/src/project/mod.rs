//! The parts of a lint run shared by the command line and the Node API.
//!
//! Loading configs, finding the config for a file, ignore handling, linting one text and
//! writing fixes back all live here: `file_kind` maps paths to syntaxes, `walk` expands
//! inputs, `pass`/`execute` run the configured rules, `fix` applies fixes,
//! `runner` lints a file (including embedded `<style>` sections), and `run` is the shared
//! lint-run service over those primitives for the CLI and Node API. Printing, exit codes
//! and the shape of the results belong to the callers.

mod error;
mod execute;
pub mod file_kind;
pub(crate) mod fix;
pub(crate) mod pass;
mod reference;
mod run;
pub mod runner;
mod safe_parse;
pub mod walk;

pub use self::{
    error::{CacheError, ConfigFailure, ErrorKind, IoError, LintError, ProjectError, UsageError},
    run::{
        Formatter, MaxWarningsExceeded, RunCache, RunConfig, RunConfigIssue, RunFile, RunIgnores,
        RunInput, RunOutput, RunOverrides, RunRequest, SuppressionOptions, UnknownFormatter, run,
    },
    walk::GlobOptions,
};

use self::{
    file_kind::FileKind,
    runner::{FixMode, RunOptions, edit_infos as compute_edit_infos, lint_file_text_with_path},
    walk::{Gitignore, WalkError, default_ignored, ignore_matcher, ignored_by, resolve_files},
};
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Component, Path, PathBuf},
    time::UNIX_EPOCH,
};

use rayon::prelude::*;
use serde_json::{Map, Value};

use crate::{
    Syntax,
    config::LoadedConfig,
    diagnostic::{EditInfo, RuleTiming, StylelintWarning},
    lint::{DisableReportSetting, LintPatch},
};

/// The rule name of the warning that reports a syntax error.
const PARSE_ERROR_RULE: &str = "CssSyntaxError";

/// Characters PostCSS treats as a byte order mark when they lead the text.
const BOM_CHARS: [char; 2] = ['\u{feff}', '\u{fffe}'];

impl From<WalkError> for ProjectError {
    fn from(error: WalkError) -> Self {
        match error {
            WalkError::Usage(message) => Self::Usage(UsageError::InvalidGlob(message)),
            WalkError::NoFilesMatched => Self::Lint(LintError::NoFilesMatched),
            WalkError::Io { path, source } => Self::Io(IoError::File { path, source }),
            WalkError::IoMessage { path, message } => Self::Io(IoError::Message { path, message }),
        }
    }
}

/// Resolves `path` against `cwd` and removes `.`/`..` components.
#[must_use]
pub fn absolute(cwd: &Path, path: &Path) -> PathBuf {
    walk::absolute(cwd, path)
}

/// Source text as the linter sees it: valid UTF-8 without a leading byte order mark.
///
/// This mirrors what Stylelint does before parsing: Node decodes the file as UTF-8,
/// replacing invalid sequences with U+FFFD instead of failing, and PostCSS drops one
/// leading BOM so that offsets and columns are counted without it.
///
/// Decoding is lossy by design, so writing the text back could destroy the original
/// bytes. [`SourceText::is_lossy`] lets callers refuse to do that.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceText {
    text: String,
    bom: Option<char>,
    lossy: bool,
}

impl SourceText {
    /// Decodes `bytes`, replacing invalid UTF-8 with U+FFFD and stripping one leading BOM.
    ///
    /// Never fails: input that is not text (a binary file, UTF-16) simply produces text
    /// that the syntax check will reject for that one file.
    #[must_use]
    pub fn from_bytes(bytes: Vec<u8>) -> Self {
        let (mut text, lossy) = match String::from_utf8(bytes) {
            // Fast path: valid UTF-8 is reused without copying.
            Ok(text) => (text, false),
            Err(error) => (String::from_utf8_lossy(error.as_bytes()).into_owned(), true),
        };
        let bom = text.chars().next().filter(|c| BOM_CHARS.contains(c));
        if let Some(bom) = bom {
            text.drain(..bom.len_utf8());
        }
        Self { text, bom, lossy }
    }

    /// Reads and decodes the file at `path`.
    ///
    /// # Errors
    ///
    /// Returns the underlying I/O error. Invalid UTF-8 is not an error.
    pub fn read(path: &Path) -> io::Result<Self> {
        fs::read(path).map(Self::from_bytes)
    }

    /// The text without its BOM. All offsets and positions refer to this text.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Moves the decoded text out, leaving an empty string while keeping the BOM
    /// and lossy flags for [`Self::restore_bom`].
    pub fn take_text(&mut self) -> String {
        std::mem::take(&mut self.text)
    }

    /// Whether the input started with a BOM.
    #[must_use]
    pub fn has_bom(&self) -> bool {
        self.bom.is_some()
    }

    /// Whether invalid UTF-8 was replaced while decoding.
    #[must_use]
    pub fn is_lossy(&self) -> bool {
        self.lossy
    }

    /// `text` with the original BOM put back, ready to be written out.
    #[must_use]
    pub fn restore_bom(&self, text: &str) -> String {
        match self.bom {
            Some(bom) => {
                let mut out = String::with_capacity(bom.len_utf8() + text.len());
                out.push(bom);
                out.push_str(text);
                out
            }
            None => text.to_owned(),
        }
    }
}

/// Options given on the command line or through the API that beat the config file.
///
/// As in Stylelint's `augmentConfig` (`addOptions`), a flag is applied only when it is true:
/// `None` and `Some(false)` leave the config's value alone, and `Some(true)` for a
/// `report*Disables` flag replaces that setting of the config as a whole.
#[derive(Clone, Copy, Debug, Default)]
pub struct LintFlags {
    pub ignore_disables: Option<bool>,
    pub report_needless_disables: Option<bool>,
    pub report_invalid_scope_disables: Option<bool>,
    pub report_descriptionless_disables: Option<bool>,
    pub report_unscoped_disables: Option<bool>,
    pub compute_edit_info: Option<bool>,
}

impl LintFlags {
    #[must_use]
    pub fn patch(self) -> LintPatch {
        let truthy = |flag: Option<bool>| flag.filter(|&on| on);
        let report = |flag: Option<bool>| {
            truthy(flag).map(|_| DisableReportSetting {
                enabled: true,
                ..DisableReportSetting::default()
            })
        };
        LintPatch {
            ignore_disables: truthy(self.ignore_disables),
            report_needless_disables: report(self.report_needless_disables),
            report_invalid_scope_disables: report(self.report_invalid_scope_disables),
            report_descriptionless_disables: report(self.report_descriptionless_disables),
            report_unscoped_disables: report(self.report_unscoped_disables),
            compute_edit_info: truthy(self.compute_edit_info),
            ..LintPatch::default()
        }
    }
}

/// Run-wide ignores: `.oxstyleignore` (or `.stylelintignore` as fallback, or the given files),
/// extra patterns and `node_modules`.
#[derive(Debug)]
pub struct Ignores {
    matcher: Gitignore,
    default_ignores: bool,
}

impl Ignores {
    /// An empty `files` list means `.oxstyleignore` in `cwd`, falling back to `.stylelintignore`.
    ///
    /// # Errors
    ///
    /// Returns a [`ProjectError::Lint`] error when an ignore pattern is invalid or an
    /// ignore file cannot be read.
    pub fn new(
        cwd: &Path,
        files: &[PathBuf],
        patterns: &[String],
        default_ignores: bool,
    ) -> Result<Self, ProjectError> {
        let default = if cwd.join(".oxstyleignore").try_exists().unwrap_or(false) {
            PathBuf::from(".oxstyleignore")
        } else {
            PathBuf::from(".stylelintignore")
        };
        let files: &[PathBuf] = if files.is_empty() {
            std::slice::from_ref(&default)
        } else {
            files
        };
        let matcher = ignore_matcher(cwd, files, patterns)
            .map_err(|message| ProjectError::Lint(LintError::IgnoreMatcher(message)))?;
        Ok(Self {
            matcher,
            default_ignores,
        })
    }

    /// Builds ignores from explicit patterns only, without reading the default
    /// `.oxstyleignore`/`.stylelintignore` file.
    ///
    /// # Errors
    ///
    /// Returns a [`ProjectError::Lint`] error when an ignore pattern is invalid.
    pub fn without_ignore_files(
        cwd: &Path,
        patterns: &[String],
        default_ignores: bool,
    ) -> Result<Self, ProjectError> {
        let matcher = ignore_matcher(cwd, &[], patterns)
            .map_err(|message| ProjectError::Lint(LintError::IgnoreMatcher(message)))?;
        Ok(Self {
            matcher,
            default_ignores,
        })
    }

    /// Expands files, directories and globs, dropping everything ignored.
    ///
    /// # Errors
    ///
    /// Returns a [`ProjectError`] when the paths cannot be walked or the input matches
    /// nothing and `allow_empty_input` is false.
    pub fn list_files(
        &self,
        paths: &[PathBuf],
        cwd: &Path,
        allow_empty_input: bool,
    ) -> Result<Vec<PathBuf>, ProjectError> {
        self.list_files_with_glob_options(paths, cwd, allow_empty_input, &GlobOptions::default())
    }

    /// Like [`Self::list_files`] with explicit `globbyOptions` glob behavior.
    ///
    /// # Errors
    ///
    /// Returns a [`ProjectError`] when the paths cannot be walked or the input matches
    /// nothing and `allow_empty_input` is false.
    pub fn list_files_with_glob_options(
        &self,
        paths: &[PathBuf],
        cwd: &Path,
        allow_empty_input: bool,
        glob_options: &GlobOptions,
    ) -> Result<Vec<PathBuf>, ProjectError> {
        Ok(resolve_files(
            paths,
            cwd,
            &self.matcher,
            self.default_ignores,
            allow_empty_input,
            glob_options,
        )?
        .into_iter()
        .collect())
    }

    /// Run-wide ignores only (`.oxstyleignore`/`.stylelintignore`, patterns and default
    /// `node_modules`).
    #[must_use]
    pub fn ignores_path_only(&self, path: &Path) -> bool {
        (self.default_ignores && default_ignored(path)) || ignored_by(&self.matcher, path)
    }

    /// For input that did not come from a directory walk (stdin, `code`): run-wide ignores
    /// plus the config's own `ignoreFiles`.
    #[must_use]
    pub fn ignores_input(&self, path: &Path, config: &LoadedConfig) -> bool {
        self.ignores_path_only(path) || config.is_ignored(path)
    }
}

/// How one text is linted.
#[derive(Clone, Copy, Debug)]
pub struct LintSettings {
    pub custom_syntax: Option<Syntax>,
    pub quiet: bool,
    pub fix: Option<FixMode>,
    pub compute_edit_info: bool,
    /// Whether the config's `ignoreFiles` apply to files in this run.
    pub ignore_config_files: bool,
    /// Collect per-rule execution timings.
    pub collect_timings: bool,
}

impl Default for LintSettings {
    fn default() -> Self {
        Self {
            custom_syntax: None,
            quiet: false,
            fix: None,
            compute_edit_info: false,
            ignore_config_files: true,
            collect_timings: false,
        }
    }
}

pub use crate::diagnostic::RunRule;

/// The custom `url` of the rule that reported a warning, like `customUrls` in Stylelint.
/// Only a rule that ran has one: the warnings of `CssSyntaxError` and of disable comments
/// never get a `url`.
#[must_use]
pub fn custom_url<'a>(rules: &'a [RunRule], rule: &str) -> Option<&'a str> {
    rules
        .iter()
        .find(|run| run.name == rule)
        .and_then(|run| run.url.as_deref())
}

/// The result of linting one text.
#[derive(Debug)]
pub struct Linted {
    pub warnings: Vec<StylelintWarning>,
    /// Parallel to `warnings`; empty unless edit info was requested and is meaningful.
    pub edit_infos: Vec<Option<EditInfo>>,
    /// The final text; `Some` only when fixing.
    pub fixed: Option<String>,
    pub autofixed: bool,
    /// Rules that applied at least one fix, with the number of applied fixes.
    pub fixed_rules: Vec<(String, usize)>,
    /// The rules that ran; empty when the text does not parse, as in Stylelint.
    pub rules: Vec<RunRule>,
    /// True for a clean result reused from the file cache.
    pub cached: bool,
    /// Per-rule execution timings, empty unless timings were requested.
    pub rule_timings: Vec<RuleTiming>,
}

const DEFAULT_SUPPRESSION_FILENAME: &str = "oxstyle-suppressions.json";
type RuleSuppressions = BTreeMap<String, u64>;
type SuppressionMap = BTreeMap<String, RuleSuppressions>;

fn suppression_relative_path(cwd: &Path, source: &str) -> String {
    let path = Path::new(source);
    if !path.is_absolute() {
        return path.to_string_lossy().replace('\\', "/");
    }
    let cwd_components: Vec<_> = cwd.components().collect();
    let path_components: Vec<_> = path.components().collect();
    let common = cwd_components
        .iter()
        .zip(&path_components)
        .take_while(|(left, right)| left == right)
        .count();
    if common == 0 {
        return path.to_string_lossy().replace('\\', "/");
    }
    let mut relative = PathBuf::new();
    for _ in common..cwd_components.len() {
        relative.push("..");
    }
    for component in &path_components[common..] {
        relative.push(component.as_os_str());
    }
    if relative.as_os_str().is_empty() {
        relative.push(".");
    }
    relative.to_string_lossy().replace('\\', "/")
}

fn suppression_counts(warnings: &[StylelintWarning]) -> RuleSuppressions {
    let mut counts = RuleSuppressions::new();
    for warning in warnings {
        if warning.severity == "error" && !warning.rule.is_empty() {
            *counts.entry(warning.rule.to_owned()).or_default() += 1;
        }
    }
    counts
}

fn load_suppressions(path: &Path) -> Result<SuppressionMap, ProjectError> {
    let invalid = || {
        ProjectError::Lint(LintError::Suppressions(format!(
            "Failed to parse suppressions file at {}",
            path.display()
        )))
    };
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(SuppressionMap::new()),
        Err(_) => return Err(invalid()),
    };
    let value: Value = serde_json::from_str(&text).map_err(|_| invalid())?;
    let root = value.as_object().ok_or_else(invalid)?;
    let mut suppressions = SuppressionMap::new();
    for (file, rules) in root {
        let rules = rules.as_object().ok_or_else(invalid)?;
        let mut parsed_rules = RuleSuppressions::new();
        for (rule, data) in rules {
            let count = data
                .get("count")
                .and_then(Value::as_u64)
                .ok_or_else(invalid)?;
            parsed_rules.insert(rule.clone(), count);
        }
        suppressions.insert(file.clone(), parsed_rules);
    }
    Ok(suppressions)
}

fn write_suppressions(path: &Path, suppressions: &SuppressionMap) -> Result<(), ProjectError> {
    let mut root = Map::new();
    for (file, rules) in suppressions {
        let mut rule_map = Map::new();
        for (rule, count) in rules {
            let mut data = Map::new();
            data.insert("count".into(), Value::from(*count));
            rule_map.insert(rule.clone(), Value::Object(data));
        }
        root.insert(file.clone(), Value::Object(rule_map));
    }
    let mut text = serde_json::to_string_pretty(&Value::Object(root))
        .map_err(|error| ProjectError::Lint(LintError::Serialization(error.to_string())))?;
    text.push('\n');
    fs::write(path, text).map_err(|error| ProjectError::io(path, error))
}

fn suppress_results(
    files: &[RunFile],
    cwd: &Path,
    suppressions: &mut SuppressionMap,
    rules: Option<&[String]>,
) {
    for file in files {
        let Some(linted) = &file.linted else {
            continue;
        };
        let key = suppression_relative_path(cwd, &file.source);
        let counts = suppression_counts(&linted.warnings);
        for (rule, count) in counts {
            if rules.is_some_and(|rules| !rules.contains(&rule)) {
                continue;
            }
            suppressions
                .entry(key.clone())
                .or_default()
                .insert(rule, count);
        }
    }
}

fn apply_to_results(
    files: &mut [RunFile],
    cwd: &Path,
    suppressions: &SuppressionMap,
) -> SuppressionMap {
    let mut unused = SuppressionMap::new();
    for file in files {
        let Some(linted) = &mut file.linted else {
            continue;
        };
        let key = suppression_relative_path(cwd, &file.source);
        let Some(file_rules) = suppressions.get(&key) else {
            continue;
        };
        let counts = suppression_counts(&linted.warnings);
        for (rule, suppressed) in file_rules {
            let problems = counts.get(rule).copied().unwrap_or(0);
            if problems > 0 && problems <= *suppressed {
                linted.warnings.retain(|warning| warning.rule != rule);
            }
            if problems == 0 || problems < *suppressed {
                unused
                    .entry(key.clone())
                    .or_default()
                    .insert(rule.clone(), suppressed - problems);
            }
        }
    }
    unused
}

fn prune_suppressions(suppressions: &mut SuppressionMap, unused: &SuppressionMap) {
    for (file, unused_rules) in unused {
        let mut remove_file = false;
        if let Some(file_rules) = suppressions.get_mut(file) {
            for (rule, unused_count) in unused_rules {
                let Some(saved) = file_rules.get_mut(rule) else {
                    continue;
                };
                if *saved == *unused_count {
                    file_rules.remove(rule);
                } else {
                    *saved -= *unused_count;
                }
            }
            remove_file = file_rules.is_empty();
        }
        if remove_file {
            suppressions.remove(file);
        }
    }
}

pub(crate) fn apply_suppressions(
    files: &mut [RunFile],
    cwd: &Path,
    options: &SuppressionOptions,
) -> Result<bool, ProjectError> {
    let raw_location = options
        .location
        .as_deref()
        .unwrap_or(DEFAULT_SUPPRESSION_FILENAME);
    let looks_like_directory = raw_location.ends_with(['/', '\\']);
    let resolved = absolute(cwd, Path::new(raw_location));
    let path = if looks_like_directory || resolved.is_dir() {
        resolved.join(DEFAULT_SUPPRESSION_FILENAME)
    } else {
        resolved
    };
    let exists = path.try_exists().unwrap_or(false);
    if options.location.is_some() && !exists && !options.all && options.rules.is_empty() {
        return Err(ProjectError::Usage(UsageError::SuppressionFileNotFound));
    }
    if !(options.all || !options.rules.is_empty() || exists) {
        return Ok(false);
    }
    let mut suppressions = load_suppressions(&path)?;
    if options.all || !options.rules.is_empty() {
        let rules = (!options.rules.is_empty()).then_some(options.rules.as_slice());
        suppress_results(files, cwd, &mut suppressions, rules);
        let unused = apply_to_results(files, cwd, &suppressions);
        prune_suppressions(&mut suppressions, &unused);
        write_suppressions(&path, &suppressions)?;
    } else {
        let _ = apply_to_results(files, cwd, &suppressions);
    }
    Ok(true)
}

/// The empty result Stylelint returns for a file that has not changed since the last run.
impl Linted {
    /// The empty result Stylelint returns for a file that has not changed since the last run.
    #[must_use]
    pub fn cached() -> Self {
        Self {
            warnings: Vec::new(),
            edit_infos: Vec::new(),
            fixed: None,
            autofixed: false,
            fixed_rules: Vec::new(),
            rules: Vec::new(),
            cached: true,
            rule_timings: Vec::new(),
        }
    }
}

/// Lints one text.
///
/// `source` must not start with a byte order mark: decode raw input with
/// [`SourceText`] first, so that columns and offsets are counted the way Stylelint does.
pub fn lint_source(
    source: &str,
    path: Option<&Path>,
    config: &LoadedConfig,
    settings: LintSettings,
) -> Linted {
    try_lint_source(source, path, config, settings).unwrap_or_else(|error| Linted {
        warnings: vec![StylelintWarning {
            line: 1,
            column: 1,
            end_line: 1,
            end_column: 1,
            rule: "configuration",
            severity: "error",
            text: error.to_string(),
            fix: None,
        }],
        edit_infos: Vec::new(),
        fixed: None,
        autofixed: false,
        fixed_rules: Vec::new(),
        rules: Vec::new(),
        cached: false,
        rule_timings: Vec::new(),
    })
}

pub(crate) fn try_lint_source(
    source: &str,
    path: Option<&Path>,
    config: &LoadedConfig,
    settings: LintSettings,
) -> Result<Linted, ProjectError> {
    let kind = path.and_then(FileKind::from_path).unwrap_or(FileKind::Css);
    let resolved = config.resolve(path);
    reference::load_reference_roots(&resolved)?;
    let quiet = settings.quiet || resolved.options.quiet;
    let fix = settings
        .fix
        .or_else(|| resolved.options.fix.then_some(FixMode::Strict));
    let compute_edit_info = settings.compute_edit_info || resolved.options.compute_edit_info;
    let run = RunOptions {
        quiet,
        fix,
        compute_edit_info,
        collect_timings: settings.collect_timings,
    };
    let custom_syntax = settings.custom_syntax.or(resolved.custom_syntax);
    let outcome = lint_file_text_with_path(source, kind, custom_syntax, &resolved, run, path);
    let warnings = outcome.warnings;
    let fixed_rules = if fix.is_some() {
        outcome.fixed_rules
    } else {
        Vec::new()
    };
    let rules = if warnings.iter().any(|w| w.rule == PARSE_ERROR_RULE) {
        Vec::new()
    } else {
        resolved.run_rules().to_vec()
    };
    // After fixing, warning positions describe the new text, so edit info (which is
    // relative to `source`) is only meaningful without a fix. A syntax error has none.
    let wants_edit_info =
        compute_edit_info && fix.is_none() && !warnings.iter().any(|w| w.rule == PARSE_ERROR_RULE);
    let edit_infos = if wants_edit_info {
        compute_edit_infos(source, &warnings)
    } else {
        Vec::new()
    };
    Ok(Linted {
        rules,
        fixed_rules,
        autofixed: outcome
            .fixed
            .as_deref()
            .is_some_and(|fixed| fixed != source),
        fixed: outcome.fixed,
        warnings,
        edit_infos,
        cached: false,
        rule_timings: outcome.rule_timings,
    })
}

/// Reads and lints one file, writing the fixed text back when something was fixed.
/// `None` means the config's `ignoreFiles` exclude the file.
///
/// A file that is not valid UTF-8 is linted as decoded text (invalid bytes become
/// U+FFFD) but is never rewritten: saving the fixed text would replace the original
/// bytes with replacement characters. In that case `autofixed` is reported as `false`.
/// Stylelint writes the file regardless; this is a deliberate divergence.
///
/// # Errors
///
/// A [`ProjectError::Io`] error when the file cannot be read or written.
pub fn lint_file(
    path: &Path,
    config: &LoadedConfig,
    settings: LintSettings,
) -> Result<Option<Linted>, ProjectError> {
    if settings.ignore_config_files && config.is_ignored(path) {
        return Ok(None);
    }
    let source = SourceText::read(path).map_err(|error| ProjectError::io(path, error))?;
    let mut linted = try_lint_source(source.text(), Some(path), config, settings)?;
    if let Some(fixed) = &linted.fixed
        && linted.autofixed
    {
        if source.is_lossy() {
            linted.autofixed = false;
        } else {
            fs::write(path, source.restore_bom(fixed))
                .map_err(|error| ProjectError::io(path, error))?;
        }
    }
    Ok(Some(linted))
}

/// Lints files in parallel. Each input is a path plus the index of its config in `configs`.
/// The result is in input order.
///
/// # Errors
///
/// Returns the first [`ProjectError`] produced while reading or writing a file.
pub fn lint_files(
    inputs: &[(PathBuf, usize)],
    configs: &[LoadedConfig],
    settings: LintSettings,
) -> Result<Vec<Option<Linted>>, ProjectError> {
    inputs
        .par_iter()
        .map(|(path, index)| lint_file(path, &configs[*index], settings))
        .collect()
}

/// Lints files in input order, reusing clean results recorded in `cache` and updating the
/// cache file at the end. With `use_cache` false the cache file is removed instead.
///
/// # Errors
///
/// Returns a [`ProjectError`] when a file cannot be read or written or the cache file
/// cannot be persisted.
pub fn lint_files_cached(
    inputs: &[(PathBuf, usize)],
    configs: &[LoadedConfig],
    settings: LintSettings,
    cache: &mut FileCache,
    use_cache: bool,
) -> Result<Vec<Option<Linted>>, ProjectError> {
    if !use_cache {
        cache.destroy();
        return lint_files(inputs, configs, settings);
    }
    let mut cached_state: Vec<bool> = Vec::with_capacity(inputs.len());
    let mut lint_inputs: Vec<(PathBuf, usize)> = Vec::new();
    for (path, config_index) in inputs {
        let ignored = settings.ignore_config_files && configs[*config_index].is_ignored(path);
        if !ignored {
            let resolved = configs[*config_index].resolve(Some(path));
            reference::load_reference_roots(&resolved)?;
        }
        // `has_file_changed` only reads `config_key` while establishing the cache's
        // first config hash; later files reuse that hash and ignore the argument.
        let config_key = if !ignored && cache.hash_of_config.is_none() {
            format!("{}|{settings:?}", configs[*config_index].cache_key(path))
        } else {
            String::new()
        };
        let changed = !ignored && cache.has_file_changed(path, &config_key);
        cached_state.push(!changed && !ignored);
        if changed || ignored {
            lint_inputs.push((path.clone(), *config_index));
        }
    }
    let linted = lint_files(&lint_inputs, configs, settings)?;
    let mut linted_iter = linted.into_iter();
    let mut results = Vec::with_capacity(inputs.len());
    for (index, input) in inputs.iter().enumerate() {
        if cached_state[index] {
            results.push(Some(Linted::cached()));
            continue;
        }
        let result = linted_iter.next().unwrap_or(None);
        match &result {
            // Stylelint leaves the entry of an ignored file alone and keeps a clean one.
            Some(linted) if linted.warnings.is_empty() => {}
            Some(_) => cache.remove_entry(&input.0),
            None => {}
        }
        results.push(result);
    }
    cache.reconcile();
    Ok(results)
}

/// The subset of `FileCache` state persisted between runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CacheStrategy {
    Metadata,
    Content,
}

/// Oxstyle's `.oxstylecache` file store: absolute path -> 10-character base64url
/// SHA-256 hash of the config hash plus file metadata or content.
#[derive(Debug)]
pub struct FileCache {
    cache_file: PathBuf,
    strategy: CacheStrategy,
    hashes: Vec<(String, String)>,
    loaded: bool,
    hash_of_config: Option<String>,
}

impl FileCache {
    /// Creates a cache for `cwd`; `cache_location` is a file or directory path relative
    /// to `cwd` (or absolute). Validates `cache_strategy` like Stylelint's `FileCache`.
    ///
    /// # Errors
    ///
    /// A [`CacheError`] when `cache_strategy` is neither `"metadata"` nor `"content"`.
    pub fn new(
        cache_location: Option<&str>,
        cache_strategy: &str,
        cwd: &Path,
    ) -> Result<Self, CacheError> {
        let strategy = match cache_strategy {
            "metadata" => CacheStrategy::Metadata,
            "content" => CacheStrategy::Content,
            other => {
                return Err(CacheError::UnsupportedStrategy(other.to_owned()));
            }
        };
        let location = cache_location.unwrap_or("./.oxstylecache");
        let looks_like_dir = location.ends_with(std::path::MAIN_SEPARATOR);
        let raw_path = Path::new(location);
        let resolved = if raw_path.is_absolute() {
            normalize_path(raw_path)
        } else {
            normalize_path(&cwd.join(raw_path))
        };
        let cache_file = if looks_like_dir || resolved.is_dir() {
            let default_name = format!(".oxstylecache_{}", short_hash(&cwd.to_string_lossy()));
            resolved.join(default_name)
        } else {
            resolved
        };
        Ok(Self {
            cache_file,
            strategy,
            hashes: Vec::new(),
            loaded: false,
            hash_of_config: None,
        })
    }

    /// Loads the cache file on first use; corrupt, missing or old-format files are empty.
    fn load(&mut self) {
        if self.loaded {
            return;
        }
        self.loaded = true;
        let Ok(text) = fs::read_to_string(&self.cache_file) else {
            return;
        };
        let Ok(serde_json::Value::Object(map)) = serde_json::from_str::<serde_json::Value>(&text)
        else {
            return;
        };
        for (key, value) in map {
            let Some(value) = value.as_str() else {
                self.hashes.clear();
                return;
            };
            self.hashes.push((key, value.to_owned()));
        }
    }

    /// Returns whether `path` changed since the previous run, updating its entry.
    pub fn has_file_changed(&mut self, path: &Path, config_key: &str) -> bool {
        self.load();
        let config_hash = self
            .hash_of_config
            .get_or_insert_with(|| {
                short_hash(&format!("{}_{}", env!("CARGO_PKG_VERSION"), config_key))
            })
            .clone();
        let content = match self.strategy {
            CacheStrategy::Content => fs::read(path)
                .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
                .unwrap_or_default(),
            CacheStrategy::Metadata => fs::metadata(path).map_or_else(
                |_| String::new(),
                |metadata| {
                    let mtime = metadata
                        .modified()
                        .ok()
                        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                        .map_or(0.0, |duration| duration.as_secs_f64() * 1000.0);
                    format!("{mtime}:{}", metadata.len())
                },
            ),
        };
        let hash = short_hash(&format!("{config_hash}_{content}"));
        let key = path.to_string_lossy().into_owned();
        let changed = self
            .hashes
            .iter()
            .find(|(cached, _)| *cached == key)
            .is_none_or(|(_, cached)| *cached != hash);
        if let Some((_, entry)) = self.hashes.iter_mut().find(|(cached, _)| *cached == key) {
            *entry = hash;
        } else {
            self.hashes.push((key, hash));
        }
        changed
    }

    /// Drops the entry for `path`.
    pub fn remove_entry(&mut self, path: &Path) {
        self.load();
        let key = path.to_string_lossy();
        self.hashes
            .retain(|(cached, _)| cached.as_str() != key.as_ref());
    }

    /// Removes entries for deleted files and writes the cache file.
    pub fn reconcile(&mut self) {
        self.load();
        self.hashes.retain(|(path, _)| Path::new(path).exists());
        if let Some(parent) = self.cache_file.parent()
            && !parent.as_os_str().is_empty()
        {
            let _ = fs::create_dir_all(parent);
        }
        let mut map = serde_json::Map::new();
        for (path, hash) in &self.hashes {
            map.insert(path.clone(), serde_json::Value::String(hash.clone()));
        }
        if let Ok(text) = serde_json::to_string(&serde_json::Value::Object(map)) {
            let _ = fs::write(&self.cache_file, text);
        }
    }

    /// Forgets all hashes and deletes the cache file.
    pub fn destroy(&mut self) {
        self.hashes.clear();
        self.loaded = true;
        let _ = fs::remove_file(&self.cache_file);
    }
}

fn normalize_path(path: &Path) -> PathBuf {
    let mut output = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => match output.components().next_back() {
                Some(Component::Normal(_)) => {
                    output.pop();
                }
                Some(Component::RootDir | Component::Prefix(_)) => {}
                _ => output.push(Component::ParentDir),
            },
            other => output.push(other.as_os_str()),
        }
    }
    if output.as_os_str().is_empty() {
        output.push(".");
    }
    output
}

/// SHA-256 of `input` encoded as unpadded base64url and truncated to 10 characters.
fn short_hash(input: &str) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let digest = sha256(input.as_bytes());
    let mut output = String::with_capacity(10);
    let mut index = 0;
    while output.len() < 10 && index < digest.len() {
        let b0 = digest[index];
        let b1 = digest.get(index + 1).copied().unwrap_or(0);
        let b2 = digest.get(index + 2).copied().unwrap_or(0);
        output.push(ALPHABET[(b0 >> 2) as usize] as char);
        if output.len() < 10 {
            output.push(ALPHABET[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
        }
        if output.len() < 10 && index + 1 < digest.len() {
            output.push(ALPHABET[(((b1 & 0x0f) << 2) | (b2 >> 6)) as usize] as char);
        }
        if output.len() < 10 && index + 2 < digest.len() {
            output.push(ALPHABET[(b2 & 0x3f) as usize] as char);
        }
        index += 3;
    }
    output
}

fn sha256(input: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut state: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let mut data = input.to_vec();
    let bit_len = (input.len() as u64).wrapping_mul(8);
    data.push(0x80);
    while data.len() % 64 != 56 {
        data.push(0);
    }
    data.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in data.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for (i, word) in w.iter_mut().take(16).enumerate() {
            *word = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = state;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);
            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        for (slot, value) in state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
            *slot = slot.wrapping_add(value);
        }
    }
    let mut output = [0u8; 32];
    for (index, word) in state.iter().enumerate() {
        output[index * 4..index * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    use crate::config::{Config, ConfigPool};

    const SOURCE: &str = "a { color: #ffffff; }";

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("oxstyle-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn write(&self, name: &str, bytes: &[u8]) -> PathBuf {
            let path = self.0.join(name);
            fs::write(&path, bytes).unwrap();
            path
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn loaded(config: Value) -> LoadedConfig {
        LoadedConfig::from_config(
            Config::from_json_for_tests(config).0,
            None,
            Vec::new(),
            LintPatch::default(),
        )
        .unwrap()
    }

    fn short_hex() -> LoadedConfig {
        loaded(json!({"rules": {"color-hex-length": "short"}}))
    }

    fn fixing() -> LintSettings {
        LintSettings {
            fix: Some(FixMode::Lax),
            ..LintSettings::default()
        }
    }

    // ---- cache ------------------------------------------------------------------------

    #[test]
    fn config_fix_and_quiet_apply_without_cli_flags() {
        let config = loaded(json!({
            "fix": true,
            "rules": { "color-hex-length": "short" }
        }));
        let linted = super::lint_source(
            "a { color: #ffffff; }",
            None,
            &config,
            LintSettings::default(),
        );
        assert!(linted.autofixed);
        assert_eq!(linted.fixed.as_deref(), Some("a { color: #fff; }"));

        let config = loaded(json!({
            "quiet": true,
            "defaultSeverity": "warning",
            "rules": { "block-no-empty": true }
        }));
        let linted = super::lint_source("a {}", None, &config, LintSettings::default());
        assert!(linted.warnings.is_empty(), "{:?}", linted.warnings);
    }

    #[test]
    fn lax_fix_marks_safe_parse_repairs_as_autofixed() {
        let config = loaded(json!({ "rules": { "length-zero-no-unit": true } }));
        let linted = super::lint_source("a { top: 0px } a {", None, &config, fixing());
        assert!(linted.autofixed);
        assert_eq!(linted.fixed.as_deref(), Some("a { top: 0 } a {}"));
        assert!(linted.warnings.is_empty());

        let linted = super::lint_source("// comment", None, &config, fixing());
        assert!(!linted.autofixed);
        assert_eq!(linted.fixed.as_deref(), Some("// comment"));
        assert!(linted.warnings.is_empty());
    }

    #[test]
    fn config_compute_edit_info_is_used() {
        let config = loaded(json!({
            "computeEditInfo": true,
            "rules": { "color-hex-length": "short" }
        }));
        let linted = super::lint_source(
            "a { color: #ffffff; }",
            None,
            &config,
            LintSettings::default(),
        );
        assert_eq!(linted.edit_infos.len(), 1);
        assert!(linted.edit_infos[0].is_some());
    }

    #[test]
    fn short_hash_matches_stylelint() {
        // Expected cache-key hashes.
        assert_eq!(super::short_hash("abc"), "ungWv48Bz-");
        assert_eq!(super::short_hash(""), "47DEQpj8HB");
        assert_eq!(super::short_hash("hello"), "LPJNul-wow");
    }

    #[test]
    fn invalid_cache_strategy_is_rejected_like_stylelint() {
        let dir = TempDir::new("cache-strategy");
        let error = super::FileCache::new(None, "foo", &dir.0).unwrap_err();
        assert_eq!(
            error.to_string(),
            "\"foo\" cache strategy is unsupported. Specify either \"metadata\" or \"content\""
        );
    }

    #[test]
    fn cache_reuses_clean_files_and_drops_files_with_warnings() {
        let dir = TempDir::new("cache-basic");
        let clean = dir.write("clean.css", b"a { color: red; }");
        let bad = dir.write("bad.css", b"a {}");
        let config = loaded(json!({"rules": {"block-no-empty": true}}));
        let inputs = vec![(clean, 0), (bad, 0)];
        let settings = LintSettings::default();
        let mut cache = super::FileCache::new(None, "metadata", &dir.0).unwrap();
        let first =
            super::lint_files_cached(&inputs, &[config], settings, &mut cache, true).unwrap();
        assert_eq!(first.len(), 2);
        assert!(!first[0].as_ref().unwrap().cached);
        assert!(!first[1].as_ref().unwrap().cached);
        assert!(!first[1].as_ref().unwrap().warnings.is_empty());
        let cache_text = std::fs::read_to_string(dir.0.join(".oxstylecache")).unwrap();
        assert!(cache_text.contains("clean.css"), "{cache_text}");
        assert!(!cache_text.contains("bad.css"), "{cache_text}");

        let config = loaded(json!({"rules": {"block-no-empty": true}}));
        let mut cache = super::FileCache::new(None, "metadata", &dir.0).unwrap();
        let second =
            super::lint_files_cached(&inputs, &[config], settings, &mut cache, true).unwrap();
        assert!(second[0].as_ref().unwrap().cached);
        assert!(!second[1].as_ref().unwrap().cached);
    }

    #[test]
    fn cache_directory_location_uses_the_cwd_hash() {
        let dir = TempDir::new("cache-dir");
        let cache_dir = dir.0.join("cache");
        fs::create_dir_all(&cache_dir).unwrap();
        let cache = super::FileCache::new(
            Some(cache_dir.to_string_lossy().as_ref()),
            "metadata",
            &dir.0,
        )
        .unwrap();
        let expected = cache_dir.join(format!(
            ".oxstylecache_{}",
            super::short_hash(&dir.0.to_string_lossy())
        ));
        assert_eq!(cache.cache_file, expected);

        let trailing = format!(
            "{}{}",
            dir.0.join("other").display(),
            std::path::MAIN_SEPARATOR
        );
        let cache = super::FileCache::new(Some(&trailing), "metadata", &dir.0).unwrap();
        assert_eq!(
            cache.cache_file,
            dir.0.join("other").join(format!(
                ".oxstylecache_{}",
                super::short_hash(&dir.0.to_string_lossy())
            ))
        );
    }

    #[test]
    fn content_strategy_rehashes_only_changed_content() {
        let dir = TempDir::new("cache-content");
        let file = dir.write("a.css", b"a { color: red; }");
        let mut cache = super::FileCache::new(None, "content", &dir.0).unwrap();
        assert!(cache.has_file_changed(&file, "config"));
        cache.reconcile();
        let mut cache = super::FileCache::new(None, "content", &dir.0).unwrap();
        assert!(!cache.has_file_changed(&file, "config"));
        fs::write(&file, b"a { color: blue; }").unwrap();
        let mut cache = super::FileCache::new(None, "content", &dir.0).unwrap();
        assert!(cache.has_file_changed(&file, "config"));
    }

    #[test]
    fn config_changes_invalidate_cached_files() {
        let dir = TempDir::new("cache-config");
        let file = dir.write("a.css", b"a { color: red; }");
        let inputs = vec![(file, 0)];
        let config = loaded(json!({"rules": {"block-no-empty": true}}));
        let mut cache = super::FileCache::new(None, "metadata", &dir.0).unwrap();
        let first = super::lint_files_cached(
            &inputs,
            &[config],
            LintSettings::default(),
            &mut cache,
            true,
        )
        .unwrap();
        assert!(!first[0].as_ref().unwrap().cached);

        let changed = loaded(json!({"rules": {"block-no-empty": false}}));
        let mut cache = super::FileCache::new(None, "metadata", &dir.0).unwrap();
        let second = super::lint_files_cached(
            &inputs,
            &[changed],
            LintSettings::default(),
            &mut cache,
            true,
        )
        .unwrap();
        assert!(!second[0].as_ref().unwrap().cached);
    }

    #[test]
    fn disabling_cache_removes_the_cache_file() {
        let dir = TempDir::new("cache-disable");
        let clean = dir.write("clean.css", b"a { color: red; }");
        let config = loaded(json!({"rules": {"block-no-empty": true}}));
        let inputs = vec![(clean, 0)];
        let mut cache = super::FileCache::new(None, "metadata", &dir.0).unwrap();
        let _ = super::lint_files_cached(
            &inputs,
            &[config],
            LintSettings::default(),
            &mut cache,
            true,
        )
        .unwrap();
        assert!(dir.0.join(".oxstylecache").exists());
        let config = loaded(json!({"rules": {"block-no-empty": true}}));
        let mut cache = super::FileCache::new(None, "metadata", &dir.0).unwrap();
        let _ = super::lint_files_cached(
            &inputs,
            &[config],
            LintSettings::default(),
            &mut cache,
            false,
        )
        .unwrap();
        assert!(!dir.0.join(".oxstylecache").exists());
    }

    // ---- SourceText -------------------------------------------------------------------

    #[test]
    fn valid_utf8_is_kept_as_is() {
        let source = SourceText::from_bytes(b"a {}".to_vec());
        assert_eq!(source.text(), "a {}");
        assert!(!source.has_bom());
        assert!(!source.is_lossy());
    }

    #[test]
    fn invalid_utf8_is_replaced_instead_of_rejected() {
        let source = SourceText::from_bytes(b"a { content: \"\xff\" }".to_vec());
        assert_eq!(source.text(), "a { content: \"\u{fffd}\" }");
        assert!(source.is_lossy());
    }

    #[test]
    fn a_truncated_sequence_becomes_one_replacement_character() {
        let source = SourceText::from_bytes(b"\xe2\x82a".to_vec());
        assert_eq!(source.text().matches('\u{fffd}').count(), 1);
    }

    #[test]
    fn utf16_input_does_not_panic() {
        let source = SourceText::from_bytes(vec![0xff, 0xfe, b'a', 0, b'{', 0, b'}', 0]);
        assert!(source.is_lossy());
    }

    #[test]
    fn a_leading_bom_is_stripped_once_and_restored_on_output() {
        let source = SourceText::from_bytes("\u{feff}\u{feff}a".as_bytes().to_vec());
        assert_eq!(source.text(), "\u{feff}a");
        assert!(source.has_bom());
        assert_eq!(source.restore_bom("b"), "\u{feff}b");

        let reversed = SourceText::from_bytes("\u{fffe}a".as_bytes().to_vec());
        assert_eq!(reversed.text(), "a");
        assert_eq!(reversed.restore_bom("a"), "\u{fffe}a");

        let plain = SourceText::from_bytes(b"a".to_vec());
        assert_eq!(plain.restore_bom("b"), "b");

        let mut taken = SourceText::from_bytes("\u{feff}a".as_bytes().to_vec());
        let text = taken.take_text();
        assert_eq!(text, "a");
        assert_eq!(taken.text(), "");
        assert_eq!(taken.restore_bom("b"), "\u{feff}b");

        assert_eq!(SourceText::from_bytes(Vec::new()).text(), "");
        assert_eq!(
            SourceText::from_bytes("\u{feff}".as_bytes().to_vec()).text(),
            ""
        );
    }

    // ---- missing config ---------------------------------------------------------------

    #[test]
    fn a_run_without_any_config_uses_the_default_presets() {
        let dir = TempDir::new("no-config");
        let file = dir.0.join("a.css");
        let mut pool = ConfigPool::without_config_discovery(&dir.0, LintPatch::default());
        let index = pool
            .config_index(&dir.0, &file)
            .expect("default config applies");
        let config = pool.configs()[index].config();
        assert!(config.rules().contains_key("block-no-empty"));
        assert!(!config.rules().contains_key("color-no-hex"));
        assert!(!config.rules().contains_key("color-hex-length"));
        assert_eq!(pool.configs().len(), 1);
        assert_eq!(pool.configs()[index].path(), None);
    }

    #[test]
    fn a_discovered_config_replaces_the_default_presets() {
        let dir = TempDir::new("config-replaces-default");
        dir.write(".oxstylerc.json", br#"{"rules": {"color-no-hex": true}}"#);
        let file = dir.0.join("a.css");
        let mut pool = ConfigPool::new(None, &dir.0, LintPatch::default());
        let index = pool
            .config_index(&dir.0, &file)
            .expect("discovered config applies");
        let config = pool.configs()[index].config();
        assert!(config.rules().contains_key("color-no-hex"));
        assert!(!config.rules().contains_key("block-no-empty"));
        assert!(!config.rules().contains_key("color-hex-length"));
    }

    #[test]
    fn a_config_above_the_file_is_found_and_loaded_once() {
        let dir = TempDir::new("pool");
        dir.write(".oxstylerc.json", br#"{"rules": {"block-no-empty": true}}"#);
        let nested = dir.0.join("a").join("b");
        fs::create_dir_all(&nested).unwrap();
        let mut pool = ConfigPool::new(None, &dir.0, LintPatch::default());
        let first = pool.config_index(&nested, &nested.join("x.css")).unwrap();
        let second = pool.config_index(&dir.0, &dir.0.join("y.css")).unwrap();
        assert_eq!(first, second);
        assert_eq!(pool.configs().len(), 1);
    }

    #[test]
    fn an_unreadable_explicit_config_is_a_config_error() {
        let dir = TempDir::new("explicit-missing");
        let mut pool = ConfigPool::new(
            Some(Path::new("missing.json")),
            &dir.0,
            LintPatch::default(),
        );
        let error = pool
            .config_index(&dir.0, &dir.0.join("a.css"))
            .map_err(ProjectError::from)
            .unwrap_err();
        assert!(matches!(error, ProjectError::Config(_)));
    }

    // ---- lint_source ------------------------------------------------------------------

    #[test]
    fn without_fix_the_text_is_reported_and_left_alone() {
        let linted = lint_source(SOURCE, None, &short_hex(), LintSettings::default());
        assert_eq!(linted.warnings.len(), 1);
        assert_eq!(linted.fixed, None);
        assert!(!linted.autofixed);
        assert!(linted.edit_infos.is_empty());
    }

    #[test]
    fn with_fix_the_fixed_text_is_returned() {
        let linted = lint_source(SOURCE, None, &short_hex(), fixing());
        assert_eq!(linted.fixed.as_deref(), Some("a { color: #fff; }"));
        assert!(linted.autofixed);
        assert!(linted.edit_infos.is_empty());
    }

    #[test]
    fn edit_info_is_parallel_to_the_warnings() {
        let settings = LintSettings {
            compute_edit_info: true,
            ..LintSettings::default()
        };
        let linted = lint_source(SOURCE, None, &short_hex(), settings);
        assert_eq!(linted.edit_infos.len(), linted.warnings.len());
        assert!(linted.edit_infos[0].is_some());
    }

    #[test]
    fn a_syntax_error_has_no_edit_info() {
        let settings = LintSettings {
            custom_syntax: super::file_kind::syntax_from_name("postcss-scss"),
            compute_edit_info: true,
            ..LintSettings::default()
        };
        let config = loaded(json!({"rules": {"block-no-empty": true}}));
        let linted = lint_source("}", None, &config, settings);
        assert!(linted.warnings.iter().any(|w| w.rule == PARSE_ERROR_RULE));
        assert!(linted.edit_infos.is_empty());
    }

    // ---- lint_file --------------------------------------------------------------------

    #[test]
    fn a_file_with_invalid_utf8_is_linted_and_not_rewritten() {
        let dir = TempDir::new("lossy");
        let bytes = b"/* \xff */ a { color: #ffffff; }";
        let path = dir.write("a.css", bytes);
        let linted = lint_file(&path, &short_hex(), fixing()).unwrap().unwrap();
        assert_eq!(linted.warnings.len(), 0, "the fixed text is clean");
        assert!(!linted.autofixed);
        assert_eq!(fs::read(&path).unwrap(), bytes, "original bytes survive");
    }

    #[test]
    fn a_bom_does_not_shift_columns() {
        let dir = TempDir::new("bom-columns");
        let plain = dir.write("plain.css", SOURCE.as_bytes());
        let bom = dir.write("bom.css", format!("\u{feff}{SOURCE}").as_bytes());
        let config = short_hex();
        let settings = LintSettings::default();
        let plain = lint_file(&plain, &config, settings).unwrap().unwrap();
        let bom = lint_file(&bom, &config, settings).unwrap().unwrap();
        assert_eq!(plain.warnings[0].column, bom.warnings[0].column);
        assert_eq!(plain.warnings[0].end_column, bom.warnings[0].end_column);
    }

    #[test]
    fn fixing_a_file_keeps_its_bom() {
        let dir = TempDir::new("bom-fix");
        let path = dir.write("a.css", format!("\u{feff}{SOURCE}").as_bytes());
        let linted = lint_file(&path, &short_hex(), fixing()).unwrap().unwrap();
        assert!(linted.autofixed);
        assert_eq!(
            fs::read(&path).unwrap(),
            "\u{feff}a { color: #fff; }".as_bytes()
        );
    }

    #[test]
    fn an_unfixable_file_is_not_touched() {
        let dir = TempDir::new("untouched");
        let path = dir.write("a.css", b"a { color: #fff; }");
        let before = fs::metadata(&path).unwrap().modified().unwrap();
        let linted = lint_file(&path, &short_hex(), fixing()).unwrap().unwrap();
        assert!(!linted.autofixed);
        assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), before);
    }

    // ---- flags, lookup, ignores -------------------------------------------------------

    #[test]
    fn flags_become_a_patch_that_only_sets_what_is_true() {
        let patch = LintFlags::default().patch();
        assert_eq!(patch.ignore_disables, None);
        assert!(patch.report_needless_disables.is_none());
        assert_eq!(patch.compute_edit_info, None);

        // Stylelint's `addOptions` applies a flag only when its value is truthy.
        let patch = LintFlags {
            ignore_disables: Some(false),
            report_needless_disables: Some(false),
            report_invalid_scope_disables: Some(false),
            report_descriptionless_disables: Some(false),
            report_unscoped_disables: Some(false),
            compute_edit_info: Some(false),
        }
        .patch();
        assert_eq!(patch.ignore_disables, None);
        assert!(patch.report_needless_disables.is_none());
        assert!(patch.report_invalid_scope_disables.is_none());
        assert!(patch.report_descriptionless_disables.is_none());
        assert!(patch.report_unscoped_disables.is_none());
        assert_eq!(patch.compute_edit_info, None);

        let patch = LintFlags {
            ignore_disables: Some(true),
            report_unscoped_disables: Some(true),
            compute_edit_info: Some(true),
            ..LintFlags::default()
        }
        .patch();
        assert_eq!(patch.ignore_disables, Some(true));
        assert_eq!(patch.compute_edit_info, Some(true));
        assert_eq!(
            patch.report_unscoped_disables.as_ref().map(|s| s.enabled),
            Some(true)
        );
        assert_eq!(
            patch
                .report_unscoped_disables
                .as_ref()
                .map(|s| s.except.is_empty()),
            Some(true)
        );
        assert!(patch.report_invalid_scope_disables.is_none());
    }

    #[test]
    fn run_wide_ignores_cover_node_modules_and_extra_patterns() {
        let cwd = std::env::current_dir().unwrap();
        let config = LoadedConfig::standard(LintPatch::default());
        let patterns = ["vendor/**".to_owned()];

        let ignores = Ignores::new(&cwd, &[], &patterns, true).unwrap();
        assert!(ignores.ignores_input(&cwd.join("node_modules/a.css"), &config));
        assert!(ignores.ignores_input(&cwd.join("vendor/a.css"), &config));
        assert!(!ignores.ignores_input(&cwd.join("src/a.css"), &config));

        let ignores = Ignores::new(&cwd, &[], &patterns, false).unwrap();
        assert!(!ignores.ignores_input(&cwd.join("node_modules/a.css"), &config));
    }

    #[test]
    fn oxstyle_ignore_file_is_preferred_and_stylelint_is_a_fallback() {
        let config = LoadedConfig::standard(LintPatch::default());

        let dir = TempDir::new("ignore-oxstyle");
        dir.write(".oxstyleignore", b"ours/**\n");
        dir.write(".stylelintignore", b"legacy/**\n");
        let ignores = Ignores::new(&dir.0, &[], &[], true).unwrap();
        assert!(ignores.ignores_input(&dir.0.join("ours/a.css"), &config));
        assert!(!ignores.ignores_input(&dir.0.join("legacy/a.css"), &config));

        let fallback = TempDir::new("ignore-stylelint-fallback");
        fallback.write(".stylelintignore", b"vendor/**\n");
        let ignores = Ignores::new(&fallback.0, &[], &[], true).unwrap();
        assert!(ignores.ignores_input(&fallback.0.join("vendor/a.css"), &config));
        assert!(!ignores.ignores_input(&fallback.0.join("src/a.css"), &config));
    }
}
