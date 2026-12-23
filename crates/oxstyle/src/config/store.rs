//! Per-file config resolution: select matching overrides, apply default severity,
//! and cache resolved configurations and compiled rule sets.

use std::{
    collections::BTreeSet,
    fmt,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
};

use ignore::gitignore::{Gitignore, GitignoreBuilder};
use rustc_hash::{FxHashMap, FxHashSet};
use serde_json::Value;

use super::{load, model::Config, overrides::OverrideSelector};
use crate::{
    diagnostic::RunRule,
    lint::{DisableScope, LintOptions, LintPatch, RuleOverride, RuleOverrideAction},
    rules::{
        RuleCategory, RuleEnum, RuleSet, RuleSetting, RuleSettings, all_rules, canonical_rule_name,
        is_known_rule,
    },
};

type Slot = Arc<OnceLock<Arc<ResolvedConfig>>>;

/// Resolves the effective configuration for each file and caches the result
/// per combination of matching overrides.
pub struct ConfigStore {
    config: Config,
    cli: LintPatch,
    selector: OverrideSelector,
    base: OnceLock<Arc<ResolvedConfig>>,
    variants: Mutex<FxHashMap<u64, Slot>>,
}

/// The configuration that applies to one file (or to stdin).
pub struct ResolvedConfig {
    rules: RuleSettings,
    /// Engine options, including `language` (custom units, properties, at-rules).
    pub(crate) options: LintOptions,
    pub(crate) reference_files: Vec<crate::config::ReferenceFileEntry>,
    pub(crate) custom_syntax: Option<crate::Syntax>,
    reference_roots: OnceLock<Arc<crate::lint::ReferenceRoots>>,
    pub(crate) ignore_files: Vec<String>,
    base_dir: PathBuf,
    ignore_matcher: OnceLock<Result<Gitignore, String>>,
    pub(crate) disable_scope: DisableScope,
    cache_key: String,
    rule_set: OnceLock<RuleSet>,
    run_rules: OnceLock<Vec<RunRule>>,
}

impl fmt::Debug for ResolvedConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ResolvedConfig")
            .field("rules", &self.rules.keys().collect::<Vec<_>>())
            .field("reference_files", &self.reference_files)
            .finish_non_exhaustive()
    }
}

impl ResolvedConfig {
    /// The `url` secondary option of a rule. It is put on every warning of that rule; an
    /// empty string counts as none, like in JS.
    pub(crate) fn custom_url(&self, rule: &str) -> Option<Arc<str>> {
        self.rules
            .get(rule)
            .and_then(|setting| setting.meta.url.clone())
            .filter(|url| !url.is_empty())
    }

    /// The rule set for these settings. Compiled on first use; every later call, from any
    /// thread, returns the same set.
    pub(crate) fn rule_set(&self) -> &RuleSet {
        self.rule_set
            .get_or_init(|| crate::rules::build_rule_set(&self.rules))
    }

    /// Metadata for the active rules, built once per resolved configuration.
    pub(crate) fn run_rules(&self) -> &[RunRule] {
        self.run_rules.get_or_init(|| {
            self.rule_set()
                .names()
                .map(|name| RunRule {
                    name: name.to_owned(),
                    fixable: RuleSet::fixable_in_stylelint(name),
                    url: self.custom_url(name),
                })
                .collect()
        })
    }

    /// Stable key of the effective configuration for cache invalidation.
    #[must_use]
    pub(crate) fn cache_key(&self) -> &str {
        &self.cache_key
    }

    pub(crate) fn reference_roots(&self) -> Option<Arc<crate::lint::ReferenceRoots>> {
        self.reference_roots.get().cloned()
    }

    pub(crate) fn cache_reference_roots(&self, roots: Arc<crate::lint::ReferenceRoots>) {
        let _ = self.reference_roots.set(roots);
    }

    pub(crate) fn is_ignored(&self, path: &Path) -> bool {
        let matcher = self.ignore_matcher.get_or_init(|| {
            let mut builder = GitignoreBuilder::new(&self.base_dir);
            for pattern in &self.ignore_files {
                builder
                    .add_line(None, pattern)
                    .map_err(|error| error.to_string())?;
            }
            builder.build().map_err(|error| error.to_string())
        });
        match matcher {
            Ok(ignorer) => ignored_by(ignorer, path),
            Err(_) => false,
        }
    }
}

fn ignored_by(ignorer: &Gitignore, path: &Path) -> bool {
    path.strip_prefix(ignorer.path()).is_ok_and(|relative| {
        ignorer
            .matched_path_or_any_parents(relative, false)
            .is_ignore()
    })
}

impl fmt::Debug for ConfigStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ConfigStore")
            .field("config", &self.config)
            .finish_non_exhaustive()
    }
}

impl ConfigStore {
    /// A store that resolves relative file paths against the current working directory.
    /// Use [`ConfigStore::with_cwd`] to choose the directory explicitly.
    #[must_use]
    pub fn new(config: Config, cli: LintPatch) -> Self {
        Self::with_cwd(config, cli, load::current_dir())
    }

    /// A store that resolves relative file paths against `cwd`. Performs no I/O.
    #[must_use]
    pub fn with_cwd(config: Config, cli: LintPatch, cwd: PathBuf) -> Self {
        let selector = OverrideSelector::new(cwd, config.override_matchers());
        Self {
            config,
            cli,
            selector,
            base: OnceLock::new(),
            variants: Mutex::new(FxHashMap::default()),
        }
    }

    /// Returns the root configuration before overrides are resolved.
    pub fn config(&self) -> &Config {
        &self.config
    }

    /// Returns the shared resolution for `path`; `None` means stdin.
    #[must_use]
    pub fn resolve(&self, path: Option<&Path>) -> Arc<ResolvedConfig> {
        let mask = match path {
            Some(path) if !self.selector.is_empty() => self.selector.select(path),
            _ => 0,
        };
        if mask == 0 {
            return Arc::clone(self.base.get_or_init(|| Arc::new(self.build(0))));
        }
        let slot = {
            let mut variants = self.variants.lock().expect("config cache lock poisoned");
            Arc::clone(variants.entry(mask).or_default())
        };
        Arc::clone(slot.get_or_init(|| Arc::new(self.build(mask))))
    }

    fn build(&self, mask: u64) -> ResolvedConfig {
        let config = &self.config;
        // Mask 0 uses the base config directly; nonzero masks select the
        // precomputed fragment for the matching overrides.
        let (
            mut rules,
            mut null_rules,
            reference_files,
            ignore_files,
            custom_syntax,
            mut options,
            default_severity,
        ) = if mask == 0 {
            let mut options = config.lint.clone();
            options.language.clone_from(&config.language_options);
            (
                config.rules.clone(),
                config.null_rules.clone(),
                config.reference_files.clone(),
                config.ignore_files.clone(),
                config.custom_syntax,
                options,
                config.default_severity,
            )
        } else {
            let fragment = config.fragment_for(mask);
            let mut rules = RuleSettings::new();
            let mut null_rules = BTreeSet::new();
            for (name, setting) in fragment.rules {
                match setting {
                    Some(setting) => {
                        rules.insert(name, setting);
                    }
                    None => {
                        rules.shift_remove(&name);
                        null_rules.insert(name);
                    }
                }
            }
            let mut options = LintOptions::default();
            fragment.lint.apply(&mut options);
            options.language = fragment.language_options.unwrap_or_default();
            (
                rules,
                null_rules,
                fragment.reference_files.unwrap_or_default(),
                fragment
                    .ignore_files
                    .unwrap_or_else(|| config.ignore_files.clone()),
                fragment.custom_syntax.or(config.custom_syntax),
                options,
                fragment.default_severity,
            )
        };
        self.cli.apply(&mut options);
        apply_rule_overrides(&mut rules, &mut null_rules, &self.cli.rule_overrides);

        // Stylelint reads defaultSeverity from the merged config of the file; a rule and a
        // disable report without a severity of their own take it.
        let default_severity = default_severity.unwrap_or_default();
        for setting in rules.values_mut() {
            if setting.severity.is_none() {
                setting.severity = Some(default_severity);
            }
        }
        for setting in [
            &mut options.report_needless_disables,
            &mut options.report_invalid_scope_disables,
            &mut options.report_descriptionless_disables,
            &mut options.report_unscoped_disables,
        ]
        .into_iter()
        .flatten()
        {
            if setting.severity.is_none() {
                setting.severity = Some(default_severity);
            }
        }

        let disable_scope = disable_scope(&rules, &null_rules);
        // Include the override mask and post-merge options so files with the same
        // effective settings share one cache key.
        let cache_key = format!(
            "{}|{}|{}|{}|{}|{}|{}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}",
            config.cache_key(),
            config.base_dir().display(),
            mask,
            options.ignore_disables,
            options.quiet,
            options.fix,
            options.compute_edit_info,
            options.configuration_comment,
            options.report_needless_disables,
            options.report_invalid_scope_disables,
            options.report_descriptionless_disables,
            options.report_unscoped_disables,
            self.cli.rule_overrides,
        );
        ResolvedConfig {
            rules,
            options,
            reference_files,
            custom_syntax,
            reference_roots: OnceLock::new(),
            ignore_files,
            base_dir: config.base_dir.clone(),
            ignore_matcher: OnceLock::new(),
            disable_scope,
            cache_key,
            rule_set: OnceLock::new(),
            run_rules: OnceLock::new(),
        }
    }
}

fn category_from_name(name: &str) -> Option<RuleCategory> {
    match name {
        "correctness" => Some(RuleCategory::Correctness),
        "suspicious" => Some(RuleCategory::Suspicious),
        "style" => Some(RuleCategory::Style),
        "restriction" => Some(RuleCategory::Restriction),
        _ => None,
    }
}

fn rule_category(name: &str) -> Option<RuleCategory> {
    let canonical = canonical_rule_name(name);
    all_rules()
        .iter()
        .find(|rule| rule.name == canonical)
        .map(|rule| rule.category)
}

fn target_matches(target: &str, name: &str) -> bool {
    if target == "all" {
        return true;
    }
    if let Some(category) = category_from_name(target) {
        return rule_category(name) == Some(category);
    }
    canonical_rule_name(name) == canonical_rule_name(target)
}

fn enabled_setting(severity: crate::diagnostic::Severity) -> RuleSetting {
    RuleSetting {
        primary: Some(Value::Bool(true)),
        secondary: None,
        severity: Some(severity),
        meta: Default::default(),
    }
}

fn rule_present(rules: &RuleSettings, null_rules: &BTreeSet<String>, canonical: &str) -> bool {
    rules
        .keys()
        .any(|name| canonical_rule_name(name) == canonical)
        || null_rules
            .iter()
            .any(|name| canonical_rule_name(name) == canonical)
}

fn apply_rule_overrides(
    rules: &mut RuleSettings,
    null_rules: &mut BTreeSet<String>,
    overrides: &[RuleOverride],
) {
    for rule_override in overrides {
        let target = rule_override.target.as_str();
        match rule_override.action {
            RuleOverrideAction::Allow => {
                let removed: Vec<String> = rules
                    .keys()
                    .filter(|name| target_matches(target, name))
                    .cloned()
                    .collect();
                for name in removed {
                    rules.shift_remove(&name);
                    null_rules.insert(name);
                }
            }
            RuleOverrideAction::Warn | RuleOverrideAction::Deny => {
                let severity = if rule_override.action == RuleOverrideAction::Deny {
                    crate::diagnostic::Severity::Error
                } else {
                    crate::diagnostic::Severity::Warning
                };
                let mut matched = Vec::new();
                for name in rules.keys() {
                    if target_matches(target, name) {
                        matched.push(name.clone());
                    }
                }
                for name in matched {
                    if let Some(setting) = rules.get_mut(&name) {
                        setting.severity = Some(severity);
                    }
                }
                let disabled: Vec<String> = null_rules
                    .iter()
                    .filter(|name| target_matches(target, name))
                    .cloned()
                    .collect();
                for name in disabled {
                    null_rules.remove(&name);
                    rules.insert(name, enabled_setting(severity));
                }
                let category = category_from_name(target);
                let is_all = target == "all";
                if is_all || category.is_some() {
                    for rule in all_rules() {
                        let matches = if is_all {
                            true
                        } else {
                            Some(rule.category) == category
                        };
                        if matches && !rule_present(rules, null_rules, rule.name) {
                            rules.insert(rule.name.to_owned(), enabled_setting(severity));
                        }
                    }
                } else if is_known_rule(target) {
                    let canonical = canonical_rule_name(target);
                    if !rule_present(rules, null_rules, canonical)
                        && RuleEnum::from_rule_name(canonical, Some(&Value::Bool(true)), None)
                            .is_some()
                    {
                        rules.insert(target.to_owned(), enabled_setting(severity));
                    }
                }
            }
        }
    }
}

/// Stylelint reads `Object.keys(config.rules)`: a rule set to `null` is still a key, so a
/// disable comment for it is in scope even though the rule does not run.
fn disable_scope(rules: &RuleSettings, null_rules: &BTreeSet<String>) -> DisableScope {
    let enabled: FxHashSet<String> = rules.keys().chain(null_rules).cloned().collect();
    let report_disables: FxHashSet<String> = rules
        .iter()
        .filter(|(_, setting)| setting.meta.report_disables)
        .map(|(name, _)| name.clone())
        .collect();
    DisableScope::new(enabled, report_disables)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::diagnostic::Severity;

    fn store(config: serde_json::Value, cli: LintPatch) -> ConfigStore {
        let (config, issues) = Config::from_json_for_tests(config);
        let errors: Vec<String> = issues
            .iter()
            .filter(|i| i.is_error())
            .map(ToString::to_string)
            .collect();
        assert!(errors.is_empty(), "{errors:?}");
        ConfigStore::new(config, cli)
    }

    fn file(name: &str) -> PathBuf {
        load::current_dir().join(name)
    }

    fn scss_override_config() -> serde_json::Value {
        json!({
            "rules": { "length-zero-no-unit": true, "block-no-empty": true },
            "overrides": [{
                "files": ["*.scss"],
                "rules": { "length-zero-no-unit": null, "max-nesting-depth": [2] }
            }]
        })
    }

    // ---- defaultSeverity --------------------------------------------------------------

    fn rule_severity(resolved: &ResolvedConfig, rule: &str) -> Option<Severity> {
        resolved.rules[rule].severity
    }

    #[test]
    fn rules_take_the_default_severity_of_the_config_that_applies_to_the_file() {
        let store = store(
            json!({
                "defaultSeverity": "warning",
                "rules": {
                    "block-no-empty": true,
                    "length-zero-no-unit": [true, { "severity": "warning" }]
                },
                "overrides": [{ "files": ["*.scss"], "defaultSeverity": "error" }]
            }),
            LintPatch::default(),
        );
        let css = store.resolve(Some(&file("a.css")));
        assert_eq!(
            rule_severity(&css, "block-no-empty"),
            Some(Severity::Warning)
        );
        let scss = store.resolve(Some(&file("a.scss")));
        assert_eq!(
            rule_severity(&scss, "block-no-empty"),
            Some(Severity::Error)
        );
        assert_eq!(
            rule_severity(&scss, "length-zero-no-unit"),
            Some(Severity::Warning)
        );
    }

    #[test]
    fn the_last_matching_override_that_sets_a_default_severity_wins() {
        let with_second = |second: serde_json::Value| {
            store(
                json!({
                    "rules": { "block-no-empty": true },
                    "overrides": [
                        { "files": ["*.css"], "defaultSeverity": "warning" },
                        second
                    ]
                }),
                LintPatch::default(),
            )
        };

        // An override that does not set the key leaves the earlier one in place.
        let kept =
            with_second(json!({ "files": ["*.css"], "rules": { "length-zero-no-unit": true } }));
        let resolved = kept.resolve(Some(&file("a.css")));
        assert_eq!(
            rule_severity(&resolved, "block-no-empty"),
            Some(Severity::Warning)
        );
        assert_eq!(
            rule_severity(&resolved, "length-zero-no-unit"),
            Some(Severity::Warning)
        );

        let replaced = with_second(json!({ "files": ["*.css"], "defaultSeverity": "error" }));
        let resolved = replaced.resolve(Some(&file("a.css")));
        assert_eq!(
            rule_severity(&resolved, "block-no-empty"),
            Some(Severity::Error)
        );
    }

    #[test]
    fn without_a_default_severity_rules_are_errors() {
        let store = store(
            json!({ "rules": { "block-no-empty": true } }),
            LintPatch::default(),
        );
        let resolved = store.resolve(None);
        assert_eq!(
            rule_severity(&resolved, "block-no-empty"),
            Some(Severity::Error)
        );
    }

    #[test]
    fn report_disables_take_the_default_severity_of_the_override() {
        let store = store(
            json!({
                "reportNeedlessDisables": true,
                "overrides": [{ "files": ["*.scss"], "defaultSeverity": "warning" }]
            }),
            LintPatch::default(),
        );
        let scss = store.resolve(Some(&file("a.scss")));
        let severity = scss
            .options
            .report_needless_disables
            .as_ref()
            .map(|setting| setting.severity());
        assert_eq!(severity, Some(Severity::Warning));
    }

    // ---- caching ----------------------------------------------------------------------

    #[test]
    fn files_with_the_same_overrides_share_one_resolution() {
        let store = store(scss_override_config(), LintPatch::default());
        let a = store.resolve(Some(&file("a.scss")));
        let b = store.resolve(Some(&file("src/b.scss")));
        assert!(Arc::ptr_eq(&a, &b));

        let css_1 = store.resolve(Some(&file("a.css")));
        let css_2 = store.resolve(Some(&file("b.css")));
        let stdin = store.resolve(None);
        assert!(Arc::ptr_eq(&css_1, &css_2));
        assert!(Arc::ptr_eq(&css_1, &stdin));
        assert!(!Arc::ptr_eq(&a, &css_1));
    }

    #[test]
    fn relative_paths_are_resolved_against_the_current_directory() {
        let store = store(scss_override_config(), LintPatch::default());
        let relative = store.resolve(Some(Path::new("styles/a.scss")));
        let absolute = store.resolve(Some(&file("styles/a.scss")));
        assert!(Arc::ptr_eq(&relative, &absolute));
    }

    #[test]
    fn relative_paths_are_resolved_against_the_given_cwd() {
        let project = load::current_dir().join("project");
        let build = |cwd: PathBuf| {
            let (config, issues) = Config::from_json(
                json!({
                    "rules": { "block-no-empty": true },
                    "overrides": [{
                        "files": "src/**",
                        "rules": { "max-nesting-depth": [2] }
                    }]
                }),
                &project,
            )
            .expect("object");
            assert!(issues.iter().all(|issue| !issue.is_error()));
            ConfigStore::with_cwd(config, LintPatch::default(), cwd)
        };

        let inside = build(project.clone());
        let resolved = inside.resolve(Some(Path::new("src/a.css")));
        assert!(resolved.rules.contains_key("max-nesting-depth"));

        let elsewhere = build(project.join("elsewhere"));
        let resolved = elsewhere.resolve(Some(Path::new("src/a.css")));
        assert!(!resolved.rules.contains_key("max-nesting-depth"));
    }

    #[test]
    fn concurrent_resolves_of_one_combination_share_one_resolution() {
        let store = store(scss_override_config(), LintPatch::default());
        let path = file("a.scss");
        let resolved: Vec<Arc<ResolvedConfig>> = std::thread::scope(|scope| {
            let handles: Vec<_> =
                std::iter::repeat_with(|| scope.spawn(|| store.resolve(Some(&path))))
                    .take(8)
                    .collect();
            handles
                .into_iter()
                .map(|handle| handle.join().expect("worker panicked"))
                .collect()
        });
        assert!(resolved.iter().all(|r| Arc::ptr_eq(r, &resolved[0])));
    }

    #[test]
    #[should_panic(expected = "config cache lock poisoned")]
    fn a_poisoned_cache_lock_fails_resolution() {
        let store = store(scss_override_config(), LintPatch::default());
        let outcome = std::thread::scope(|scope| {
            scope
                .spawn(|| {
                    let _guard = store.variants.lock().unwrap();
                    panic!("poison the cache lock");
                })
                .join()
        });
        assert!(outcome.is_err());
        assert!(store.variants.is_poisoned());
        let _ = store.resolve(Some(&file("a.scss")));
    }

    // ---- merging ----------------------------------------------------------------------

    #[test]
    fn matching_override_gets_its_own_resolution() {
        let store = store(scss_override_config(), LintPatch::default());
        let scss = store.resolve(Some(&file("a.scss")));
        assert!(!scss.rules.contains_key("length-zero-no-unit"));
        assert!(scss.rules.contains_key("max-nesting-depth"));
        assert!(scss.rules.contains_key("block-no-empty"));
        let css = store.resolve(Some(&file("a.css")));
        assert!(css.rules.contains_key("length-zero-no-unit"));
        assert!(!css.rules.contains_key("max-nesting-depth"));
    }

    #[test]
    fn later_overrides_win_and_resolution_is_per_combination() {
        let store = store(
            json!({
                "rules": { "max-nesting-depth": [5] },
                "overrides": [
                    { "files": "*.scss", "rules": { "max-nesting-depth": [3] } },
                    { "files": "legacy/**", "rules": { "max-nesting-depth": [1] } }
                ]
            }),
            LintPatch::default(),
        );
        let depth = |name: &str| {
            store.resolve(Some(&file(name))).rules["max-nesting-depth"]
                .primary
                .clone()
        };
        assert_eq!(depth("a.css").unwrap(), json!(5));
        assert_eq!(depth("a.scss").unwrap(), json!(3));
        assert_eq!(depth("legacy/a.css").unwrap(), json!(1));
        assert_eq!(depth("legacy/a.scss").unwrap(), json!(1));
    }

    #[test]
    fn cli_beats_override_beats_config_beats_default() {
        let default = LintOptions::default().ignore_disables;

        let none = store(json!({}), LintPatch::default());
        assert_eq!(none.resolve(None).options.ignore_disables, default);

        let config = store(json!({ "ignoreDisables": !default }), LintPatch::default());
        assert_eq!(config.resolve(None).options.ignore_disables, !default);

        let with_override = store(
            json!({
                "ignoreDisables": true,
                "overrides": [{ "files": "*.scss", "ignoreDisables": false }]
            }),
            LintPatch::default(),
        );
        assert!(
            with_override
                .resolve(Some(&file("a.css")))
                .options
                .ignore_disables
        );
        assert!(
            !with_override
                .resolve(Some(&file("a.scss")))
                .options
                .ignore_disables
        );

        let cli = LintPatch {
            ignore_disables: Some(true),
            ..LintPatch::default()
        };
        let cli_wins = store(
            json!({ "ignoreDisables": false, "overrides": [{ "files": "*.scss", "ignoreDisables": false }] }),
            cli,
        );
        assert!(
            cli_wins
                .resolve(Some(&file("a.scss")))
                .options
                .ignore_disables
        );
    }

    #[test]
    fn report_settings_come_from_config() {
        let store = store(
            json!({
                "reportNeedlessDisables": true,
                "overrides": [{ "files": "*.scss", "reportNeedlessDisables": false }]
            }),
            LintPatch::default(),
        );
        let css = store.resolve(Some(&file("a.css")));
        assert!(
            css.options
                .report_needless_disables
                .as_ref()
                .is_some_and(|s| s.enabled)
        );
        let scss = store.resolve(Some(&file("a.scss")));
        assert!(
            scss.options
                .report_needless_disables
                .as_ref()
                .is_some_and(|s| !s.enabled)
        );
    }

    // Delete together with `reference_files` if the field is removed.
    #[test]
    fn reference_files_follow_overrides() {
        let store = store(
            json!({
                "referenceFiles": ["base.scss"],
                "overrides": [{ "files": "*.scss", "referenceFiles": "over.scss" }]
            }),
            LintPatch::default(),
        );
        let paths = |entries: &[crate::config::ReferenceFileEntry]| -> Vec<PathBuf> {
            entries
                .iter()
                .flat_map(|entry| entry.files.clone().unwrap_or_default())
                .collect()
        };
        assert_eq!(
            paths(&store.resolve(Some(&file("a.css"))).reference_files),
            vec![file("base.scss")]
        );
        assert_eq!(
            paths(&store.resolve(Some(&file("a.scss"))).reference_files),
            vec![file("over.scss")]
        );
    }

    // ---- ignoreFiles -------------------------------------------------------------------

    #[test]
    fn ignore_files_apply_from_overrides_and_their_extends() {
        let base_store = store(
            json!({
                "ignoreFiles": ["base.css"],
                "overrides": [
                    { "files": ["*.scss"], "ignoreFiles": ["gen.scss"] }
                ]
            }),
            LintPatch::default(),
        );
        assert!(
            base_store
                .resolve(Some(&file("base.css")))
                .is_ignored(&file("base.css"))
        );
        assert!(
            base_store
                .resolve(Some(&file("gen.scss")))
                .is_ignored(&file("gen.scss"))
        );
        assert!(
            !base_store
                .resolve(Some(&file("other.scss")))
                .is_ignored(&file("other.scss"))
        );

        let extended = store(
            json!({
                "overrides": [{
                    "files": ["*.less"],
                    "extends": [{ "ignoreFiles": ["gen.less"] }]
                }]
            }),
            LintPatch::default(),
        );
        let less = extended.resolve(Some(&file("gen.less")));
        assert!(
            less.is_ignored(&file("gen.less")),
            "{:?}",
            less.ignore_files
        );
        assert!(
            !extended
                .resolve(Some(&file("other.less")))
                .is_ignored(&file("other.less"))
        );
    }

    // ---- disable scope ----------------------------------------------------------------

    #[test]
    fn collects_configured_and_report_disables_rules() {
        let store = store(
            json!({ "rules": {
                "length-zero-no-unit": [true, { "reportDisables": true }],
                "block-no-empty": true,
                "no-empty-source": null
            }}),
            LintPatch::default(),
        );
        let resolved = store.resolve(None);
        assert!(resolved.disable_scope.is_enabled("length-zero-no-unit"));
        assert!(resolved.disable_scope.is_enabled("block-no-empty"));
        // A rule set to `null` does not run but is still a key of `config.rules`.
        assert!(resolved.disable_scope.is_enabled("no-empty-source"));
        assert!(
            resolved
                .disable_scope
                .reports_disables("length-zero-no-unit")
        );
        assert!(!resolved.disable_scope.reports_disables("block-no-empty"));
    }

    #[test]
    fn disable_scope_reflects_the_rules_after_overrides() {
        let store = store(scss_override_config(), LintPatch::default());
        let css = store.resolve(Some(&file("a.css")));
        let scss = store.resolve(Some(&file("a.scss")));
        assert!(css.disable_scope.is_enabled("length-zero-no-unit"));
        assert!(!scss.rules.contains_key("length-zero-no-unit"));
        assert!(scss.disable_scope.is_enabled("length-zero-no-unit"));
        assert!(scss.disable_scope.is_enabled("max-nesting-depth"));
        assert!(!css.disable_scope.is_enabled("max-nesting-depth"));
    }

    // ---- rule set ---------------------------------------------------------------------

    #[test]
    fn rule_set_is_shared_by_all_callers() {
        let store = store(
            json!({ "rules": { "block-no-empty": true } }),
            LintPatch::default(),
        );
        let resolved = store.resolve(None);
        let again = store.resolve(None);
        assert!(std::ptr::eq(resolved.rule_set(), again.rule_set()));
    }

    #[test]
    fn rule_set_is_one_instance_even_under_contention() {
        let store = store(
            json!({ "rules": { "block-no-empty": true } }),
            LintPatch::default(),
        );
        let resolved = store.resolve(None);
        let addresses: Vec<usize> = std::thread::scope(|scope| {
            let handles: Vec<_> = std::iter::repeat_with(|| {
                scope.spawn(|| std::ptr::from_ref(resolved.rule_set()) as usize)
            })
            .take(8)
            .collect();
            handles
                .into_iter()
                .map(|handle| handle.join().expect("worker panicked"))
                .collect()
        });
        assert!(addresses.iter().all(|address| *address == addresses[0]));
    }

    // ---- accessors --------------------------------------------------------------------

    #[test]
    fn config_is_reachable_for_callers_that_need_ignore_files() {
        let store = store(json!({ "ignoreFiles": ["dist/**"] }), LintPatch::default());
        assert_eq!(store.config().ignore_files(), ["dist/**"]);
        assert!(store.config().base_dir().is_absolute());
    }

    #[test]
    fn debug_output_does_not_require_debug_on_the_engine_types() {
        let store = store(
            json!({ "rules": { "block-no-empty": true } }),
            LintPatch::default(),
        );
        assert!(format!("{store:?}").starts_with("ConfigStore {"));
        assert!(format!("{:?}", store.resolve(None)).starts_with("ResolvedConfig {"));
    }
}
