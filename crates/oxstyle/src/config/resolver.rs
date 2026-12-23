//! Loading, discovering and caching resolved configuration for files.
//!
//! This layer sits above raw config parsing: it finds the config file that
//! applies to a directory, loads it with its `extends` and `overrides`, builds
//! the ignore matcher for `ignoreFiles`, and serves the per-file override
//! resolution through [`ConfigStore`].

use std::{
    error::Error,
    fmt,
    path::{Path, PathBuf},
};

use ignore::gitignore::{Gitignore, GitignoreBuilder};
use rustc_hash::FxHashMap;
use serde_json::{Value, json};

use super::{ConfigError, ConfigStore, load, model::Config};
use crate::{diagnostic::Issue, lint::LintPatch};

/// Failures while discovering or loading a config for a run or file.
#[derive(Debug)]
pub enum ResolveError {
    /// Loading a config file failed; the outer path preserves the `path: error` wording.
    Load {
        path: PathBuf,
        error: ConfigError,
    },
    /// An inline configuration could not be parsed.
    Inline(ConfigError),
    /// Ignore patterns from a config's `ignoreFiles` could not be compiled.
    IgnoreFiles(String),
    NoConfig {
        subject: PathBuf,
    },
}

impl fmt::Display for ResolveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Load { path, error } => write!(f, "{}: {error}", path.display()),
            Self::Inline(error) => error.fmt(f),
            Self::IgnoreFiles(message) => f.write_str(message),
            Self::NoConfig { subject } => {
                write!(f, "No configuration provided for {}", subject.display())
            }
        }
    }
}

impl Error for ResolveError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Load { error, .. } | Self::Inline(error) => Some(error),
            Self::IgnoreFiles(_) | Self::NoConfig { .. } => None,
        }
    }
}

/// A config store together with the ignore matcher built from its `ignoreFiles`.
#[derive(Debug)]
pub struct LoadedConfig {
    store: ConfigStore,
    ignores: Gitignore,
    issues: Vec<Issue>,
    path: Option<PathBuf>,
}

impl LoadedConfig {
    /// Stable key of the effective configuration for `path`, used by the file cache.
    #[must_use]
    pub fn cache_key(&self, path: &Path) -> String {
        self.store.resolve(Some(path)).cache_key().to_owned()
    }

    pub(crate) fn resolve(&self, path: Option<&Path>) -> std::sync::Arc<super::ResolvedConfig> {
        self.store.resolve(path)
    }

    /// The configuration of this loaded config (for global options and `--print-config`).
    #[must_use]
    pub fn config(&self) -> &Config {
        self.store.config()
    }

    /// The standard preset.
    ///
    /// Config discovery uses the default config when no config file exists: the recommended
    /// preset, with SCSS and Less variants. This method is for callers that explicitly ask
    /// for standard alone.
    #[must_use]
    pub fn standard(patch: LintPatch) -> Self {
        Self {
            store: ConfigStore::new(Config::standard(), patch),
            ignores: Gitignore::empty(),
            issues: Vec::new(),
            path: None,
        }
    }

    /// Loads a config file.
    ///
    /// # Errors
    ///
    /// Returns a [`ResolveError`] when the file cannot be read, parsed, or its
    /// `ignoreFiles` patterns are invalid.
    pub fn from_file(path: &Path, patch: LintPatch) -> Result<Self, ResolveError> {
        Self::from_file_with_basedir(path, None, patch)
    }

    /// Loads a config file, resolving relative paths against `basedir` (`configBasedir`).
    ///
    /// # Errors
    ///
    /// Returns a [`ResolveError`] when the file cannot be read, parsed, or its
    /// `ignoreFiles` patterns are invalid.
    pub fn from_file_with_basedir(
        path: &Path,
        basedir: Option<&Path>,
        patch: LintPatch,
    ) -> Result<Self, ResolveError> {
        Self::from_file_with_context(path, basedir, &load::current_dir(), patch)
    }

    fn from_file_with_context(
        path: &Path,
        basedir: Option<&Path>,
        cwd: &Path,
        patch: LintPatch,
    ) -> Result<Self, ResolveError> {
        let (config, issues) =
            Config::from_file_with_context(path, basedir, cwd).map_err(|error| {
                ResolveError::Load {
                    path: path.to_path_buf(),
                    error,
                }
            })?;
        Self::from_config(config, Some(path.to_path_buf()), issues, patch)
    }

    /// Builds a config from an inline JSON object; `base_dir` anchors relative paths.
    ///
    /// # Errors
    ///
    /// Returns a [`ResolveError`] when the object is not a valid config or its
    /// `ignoreFiles` patterns are invalid.
    pub fn from_json(
        value: Value,
        base_dir: &Path,
        patch: LintPatch,
    ) -> Result<Self, ResolveError> {
        Self::from_json_with_cwd(value, base_dir, &load::current_dir(), patch)
    }

    /// Builds an inline config whose relative `extends` resolve from `base_dir`,
    /// falling back to `cwd` for package modules.
    ///
    /// # Errors
    ///
    /// Returns a [`ResolveError`] when the object is not a valid config or its
    /// `ignoreFiles` patterns are invalid.
    pub fn from_json_with_cwd(
        value: Value,
        base_dir: &Path,
        cwd: &Path,
        patch: LintPatch,
    ) -> Result<Self, ResolveError> {
        let (config, issues) =
            Config::from_json_with_cwd(value, base_dir, cwd).map_err(ResolveError::Inline)?;
        Self::from_config(config, None, issues, patch)
    }

    pub(crate) fn from_config(
        config: Config,
        path: Option<PathBuf>,
        issues: Vec<Issue>,
        patch: LintPatch,
    ) -> Result<Self, ResolveError> {
        let ignores = config_ignore_matcher(&config).map_err(ResolveError::IgnoreFiles)?;
        Ok(Self {
            store: ConfigStore::new(config, patch),
            ignores,
            issues,
            path,
        })
    }

    /// The file this config was read from; `None` for the preset and inline configs.
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// Problems found while loading. The caller decides which of them are fatal.
    pub fn issues(&self) -> &[Issue] {
        &self.issues
    }

    /// Every rule the config enables, in the base rules or in any override.
    pub fn rule_names(&self) -> impl Iterator<Item = &str> {
        self.store.config().rule_names()
    }

    /// Whether the config's own `ignoreFiles` exclude `path`.
    pub fn is_ignored(&self, path: &Path) -> bool {
        ignored_by(&self.ignores, path)
    }
}

fn config_ignore_matcher(config: &Config) -> Result<Gitignore, String> {
    let mut builder = GitignoreBuilder::new(config.base_dir());
    for pattern in config.ignore_files() {
        builder
            .add_line(None, pattern)
            .map_err(|error| error.to_string())?;
    }
    builder.build().map_err(|error| error.to_string())
}

fn ignored_by(ignorer: &Gitignore, path: &Path) -> bool {
    path.strip_prefix(ignorer.path()).is_ok_and(|relative| {
        ignorer
            .matched_path_or_any_parents(relative, false)
            .is_ignore()
    })
}

/// Config file selection: an explicit file wins, then the nearest config above the
/// file's directory, then the one found from the working directory.
///
/// Only paths are resolved here; parsing happens once per path in [`ConfigPool`].
#[derive(Debug)]
struct ConfigLookup {
    explicit: Option<PathBuf>,
    fallback: Option<PathBuf>,
    /// Directory -> config path. Filled for a whole chain of directories at once.
    cache: FxHashMap<PathBuf, Option<PathBuf>>,
    #[cfg(test)]
    discover: bool,
}

impl ConfigLookup {
    fn new(explicit: Option<&Path>, cwd: &Path) -> Self {
        let explicit = explicit.map(|path| load::normalize(&cwd.join(path)).into_owned());
        let fallback = if explicit.is_some() {
            None
        } else {
            Config::find(cwd)
        };
        Self {
            explicit,
            fallback,
            cache: FxHashMap::default(),
            #[cfg(test)]
            discover: true,
        }
    }

    fn find(&mut self, directory: &Path) -> Option<PathBuf> {
        if let Some(path) = &self.explicit {
            return Some(path.clone());
        }
        if let Some(hit) = self.cache.get(directory) {
            return hit.clone();
        }
        #[cfg(test)]
        let discovered = if self.discover {
            Config::find(directory)
        } else {
            None
        };
        #[cfg(not(test))]
        let discovered = Config::find(directory);
        let (found, stop) = match discovered {
            Some(path) => {
                let stop = path.parent().map(Path::to_path_buf);
                (Some(path), stop)
            }
            None => (self.fallback.clone(), None),
        };
        // No config sits between `directory` and the config's own directory, so every
        // directory in that chain resolves to the same file.
        for dir in directory.ancestors() {
            self.cache.insert(dir.to_path_buf(), found.clone());
            if stop.as_deref() == Some(dir) {
                break;
            }
        }
        found
    }
}

/// Every distinct config of a run, loaded once and addressed by index.
#[derive(Debug)]
pub struct ConfigPool {
    lookup: ConfigLookup,
    patch: LintPatch,
    cwd: PathBuf,
    config_basedir: Option<PathBuf>,
    configs: Vec<LoadedConfig>,
    index_of: FxHashMap<PathBuf, usize>,
    default_indices: FxHashMap<&'static str, usize>,
}

impl ConfigPool {
    #[must_use]
    pub fn new(explicit: Option<&Path>, cwd: &Path, patch: LintPatch) -> Self {
        Self::with_config_basedir(explicit, cwd, patch, None)
    }

    #[cfg(test)]
    pub(crate) fn without_config_discovery(cwd: &Path, patch: LintPatch) -> Self {
        let mut pool = Self::new(None, cwd, patch);
        pool.lookup.discover = false;
        pool
    }

    pub fn with_config_basedir(
        explicit: Option<&Path>,
        cwd: &Path,
        patch: LintPatch,
        config_basedir: Option<&Path>,
    ) -> Self {
        Self {
            lookup: ConfigLookup::new(explicit, cwd),
            patch,
            cwd: cwd.to_path_buf(),
            config_basedir: config_basedir.map(Path::to_path_buf),
            configs: Vec::new(),
            index_of: FxHashMap::default(),
            default_indices: FxHashMap::default(),
        }
    }

    /// The index of the config that applies to files in `directory`, loading it on first use.
    ///
    /// `subject` is the file being linted (or the working directory for anonymous
    /// stdin). It names the culprit in errors and selects the default preset's syntax.
    ///
    /// # Errors
    ///
    /// Returns a [`ResolveError`] when the discovered config cannot be loaded.
    pub fn config_index(
        &mut self,
        directory: &Path,
        subject: &Path,
    ) -> Result<usize, ResolveError> {
        self.maybe_config_index(directory, subject)?
            .ok_or_else(|| ResolveError::NoConfig {
                subject: subject.to_path_buf(),
            })
    }

    /// Like [`Self::config_index`], but returns `None` when no config is found.
    ///
    /// Discovery currently always yields either a discovered config or the built-in default,
    /// so this returns `Some` for every valid path. The `Option` is kept for API callers.
    ///
    /// # Errors
    ///
    /// Returns a [`ResolveError`] when the discovered or default config cannot be loaded.
    pub fn maybe_config_index(
        &mut self,
        directory: &Path,
        subject: &Path,
    ) -> Result<Option<usize>, ResolveError> {
        let Some(path) = self.lookup.find(directory) else {
            return self.default_config_index(subject).map(Some);
        };
        if let Some(&index) = self.index_of.get(&path) {
            return Ok(Some(index));
        }
        let loaded = LoadedConfig::from_file_with_context(
            &path,
            self.config_basedir.as_deref(),
            &self.cwd,
            self.patch.clone(),
        )?;
        self.configs.push(loaded);
        let index = self.configs.len() - 1;
        self.index_of.insert(path, index);
        Ok(Some(index))
    }

    fn default_config_index(&mut self, subject: &Path) -> Result<usize, ResolveError> {
        let preset = default_preset(subject);
        if let Some(&index) = self.default_indices.get(preset) {
            return Ok(index);
        }
        let loaded = LoadedConfig::from_json_with_cwd(
            json!({ "extends": preset }),
            &self.cwd,
            &self.cwd,
            self.patch.clone(),
        )?;
        debug_assert!(
            loaded.issues().is_empty(),
            "built-in default config produced issues: {:?}",
            loaded.issues()
        );
        self.configs.push(loaded);
        let index = self.configs.len() - 1;
        self.default_indices.insert(preset, index);
        Ok(index)
    }

    #[must_use]
    pub fn configs(&self) -> &[LoadedConfig] {
        &self.configs
    }
}

fn default_preset(subject: &Path) -> &'static str {
    let extension = subject.extension().and_then(|ext| ext.to_str());
    let is = |name: &str| extension.is_some_and(|ext| ext.eq_ignore_ascii_case(name));
    if is("scss") || is("sass") || is("sss") || is("sugarss") {
        "stylelint-config-recommended-scss"
    } else if is("less") {
        "stylelint-config-recommended-less"
    } else {
        "oxstyle:recommended"
    }
}

#[cfg(test)]
mod tests {
    use std::{env, fs, path::PathBuf};

    use serde_json::json;

    use super::*;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let path =
                env::temp_dir().join(format!("oxstyle-resolver-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).expect("create temp dir");
            Self(path)
        }

        fn write(&self, name: &str, text: &str) -> PathBuf {
            let path = self.0.join(name);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).expect("create parent");
            }
            fs::write(&path, text).expect("write file");
            path
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn explicit_config_beats_discovery_and_is_relative_to_cwd() {
        let dir = TempDir::new("explicit");
        dir.write(
            ".oxstylerc.json",
            r#"{ "rules": { "block-no-empty": true } }"#,
        );
        dir.write(
            "custom.json",
            r#"{ "rules": { "length-zero-no-unit": true } }"#,
        );
        let file = dir.0.join("style.css");
        let mut pool =
            ConfigPool::new(Some(Path::new("custom.json")), &dir.0, LintPatch::default());
        let index = pool.config_index(&dir.0, &file).expect("config");
        let config = pool.configs()[index].config();
        assert!(config.rules.contains_key("length-zero-no-unit"));
        assert!(!config.rules.contains_key("block-no-empty"));
    }

    #[test]
    fn lookup_cache_resolves_a_parent_chain_at_once() {
        let dir = TempDir::new("lookup");
        let nested = dir.0.join("a").join("b");
        fs::create_dir_all(&nested).expect("nested");
        let config = dir.write(".oxstylerc.json", "{}");
        let mut lookup = ConfigLookup::new(None, &dir.0);
        assert_eq!(lookup.find(&nested), Some(config.clone()));
        assert!(lookup.cache.contains_key(&dir.0.join("a")));
        assert!(lookup.cache.contains_key(&dir.0));
        assert_eq!(lookup.find(&dir.0.join("a")), Some(config));
    }

    #[test]
    fn default_configs_are_syntax_specific_and_cached() {
        let dir = TempDir::new("default-syntax");
        let mut pool = ConfigPool::new(None, &dir.0, LintPatch::default());
        let css = dir.0.join("a.css");
        let scss = dir.0.join("a.scss");
        let less = dir.0.join("a.less");

        let css_index = pool.config_index(&dir.0, &css).unwrap();
        let scss_index = pool.config_index(&dir.0, &scss).unwrap();
        let less_index = pool.config_index(&dir.0, &less).unwrap();
        assert_ne!(css_index, scss_index);
        assert_ne!(css_index, less_index);
        assert_eq!(pool.config_index(&dir.0, &css).unwrap(), css_index);
        assert_eq!(pool.configs().len(), 3);

        let css_config = pool.configs()[css_index].config();
        assert!(css_config.rules.contains_key("block-no-empty"));
        assert!(!css_config.rules.contains_key("color-hex-length"));
        assert!(!css_config.rules.contains_key("color-no-hex"));
        let scss_config = pool.configs()[scss_index].config();
        assert!(scss_config.rules.contains_key("scss/at-rule-no-unknown"));
        assert!(!scss_config.rules.contains_key("color-no-hex"));
        let less_config = pool.configs()[less_index].config();
        assert!(less_config.rules.contains_key("less/color-no-invalid-hex"));
        assert!(!less_config.rules.contains_key("color-no-hex"));
    }

    #[test]
    fn inline_config_resolves_package_extends_from_cwd() {
        let dir = TempDir::new("inline-cwd");
        dir.write(
            "node_modules/stylelint-config-cwd/package.json",
            r#"{ "name": "stylelint-config-cwd", "main": "index.json" }"#,
        );
        dir.write(
            "node_modules/stylelint-config-cwd/index.json",
            r#"{ "rules": { "block-no-empty": true } }"#,
        );
        let config_dir = dir.0.join("project").join("styles");
        fs::create_dir_all(&config_dir).expect("config dir");
        let loaded = LoadedConfig::from_json_with_cwd(
            json!({ "extends": "stylelint-config-cwd" }),
            &config_dir,
            &dir.0,
            LintPatch::default(),
        )
        .expect("loads");
        assert!(loaded.config().rules.contains_key("block-no-empty"));
    }

    #[test]
    fn config_file_package_extends_falls_back_to_pool_cwd() {
        let dir = TempDir::new("pool-cwd");
        dir.write(
            "node_modules/stylelint-config-cwd/package.json",
            r#"{ "name": "stylelint-config-cwd", "main": "index.json" }"#,
        );
        dir.write(
            "node_modules/stylelint-config-cwd/index.json",
            r#"{ "rules": { "block-no-empty": true } }"#,
        );
        let project = dir.0.join("project");
        fs::create_dir_all(&project).expect("project dir");
        dir.write(
            "project/.oxstylerc.json",
            r#"{ "extends": "stylelint-config-cwd" }"#,
        );
        let file = project.join("a.css");
        let mut pool = ConfigPool::new(None, &dir.0, LintPatch::default());
        let index = pool.config_index(&project, &file).expect("config");
        assert!(
            pool.configs()[index]
                .config()
                .rules
                .contains_key("block-no-empty")
        );
    }
}
