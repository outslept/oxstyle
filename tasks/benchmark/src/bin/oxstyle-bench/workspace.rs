//! Deterministic synthetic workspace generation for system benchmarks.

use cow_utils::CowUtils;

use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

use oxstyle::{ConfigPool, LintPatch};
use serde_json::{Map, Value, json};

use super::config::{
    AVAILABLE_RULES, CSS_TEMPLATES, REFERENCE_FILE_TEMPLATE, WorkspaceMetrics, WorkspaceSizeConfig,
    size_config,
};

const DEFAULT_SEED: u32 = 0x6c69_6e74; // "lint"
const DIR_NAMES: [&str; 7] = [
    "components",
    "features",
    "layouts",
    "pages",
    "shared",
    "styles",
    "utils",
];
const PREFIXES: [&str; 9] = [
    "app", "common", "core", "feature", "layout", "page", "shared", "ui", "widget",
];
const SUFFIXES: [&str; 20] = [
    "alert",
    "badge",
    "banner",
    "button",
    "card",
    "container",
    "footer",
    "form",
    "header",
    "hero",
    "list",
    "menu",
    "modal",
    "nav",
    "panel",
    "section",
    "sidebar",
    "table",
    "tag",
    "wrapper",
];

pub struct Workspace {
    pub path: PathBuf,
    pub config_path: PathBuf,
    pub size: String,
    pub config: WorkspaceSizeConfig,
    pub metrics: WorkspaceMetrics,
}

/// Small deterministic PRNG matching the reference generator's mulberry32 stream.
pub struct SeededRandom {
    state: u32,
}

impl SeededRandom {
    #[must_use]
    pub const fn new(seed: u32) -> Self {
        Self { state: seed }
    }

    pub fn next(&mut self) -> f64 {
        self.state = self.state.wrapping_add(0x6d2b_79f5);
        let mut t = self.state;
        t = (t ^ (t >> 15)).wrapping_mul(t | 1);
        t ^= t.wrapping_add((t ^ (t >> 7)).wrapping_mul(t | 61));
        f64::from(t ^ (t >> 14)) / 4_294_967_296.0
    }

    fn index(&mut self, len: usize) -> usize {
        (self.next() * len as f64) as usize % len
    }
}

fn generate_directory_tree(
    base: &Path,
    depth: usize,
    max_depth: usize,
    dirs_per_level: usize,
    dirs: &mut Vec<PathBuf>,
) -> Result<(), String> {
    if depth >= max_depth {
        return Ok(());
    }
    for name in DIR_NAMES.iter().take(dirs_per_level.min(DIR_NAMES.len())) {
        let path = base.join(name);
        fs::create_dir_all(&path)
            .map_err(|error| format!("failed to create {}: {error}", path.display()))?;
        dirs.push(path.clone());
        generate_directory_tree(
            &path,
            depth + 1,
            max_depth,
            dirs_per_level.saturating_sub(1),
            dirs,
        )?;
    }
    Ok(())
}

pub(crate) fn extensions_for(syntaxes: usize) -> &'static [&'static str] {
    match syntaxes {
        0 => &[".css"],
        1 => &[".css", ".scss"],
        2 => &[".css", ".scss", ".less"],
        _ => &[".css", ".scss", ".less", ".pcss"],
    }
}

fn rule_setting(rule: &str) -> Value {
    if rule == "font-family-name-quotes" {
        json!("always-unless-keyword")
    } else if rule == "color-hex-length" {
        json!("short")
    } else if rule == "declaration-property-max-values" {
        json!({ "margin": 2 })
    } else if rule == "selector-max-specificity" {
        json!("0,1,0")
    } else if matches!(rule, "value-keyword-case" | "function-name-case") {
        json!("lower")
    } else if matches!(rule, "color-hex-alpha" | "color-named") || rule.contains("-quotes") {
        json!("never")
    } else if rule.contains("-before") {
        json!("always")
    } else if rule.contains("max-") || rule.contains("min-") {
        json!(3)
    } else if rule.contains("-list") || rule.contains("-notation") {
        Value::Null
    } else {
        Value::Bool(true)
    }
}

fn preset_names(count: usize) -> Vec<Value> {
    let names = [
        "stylelint-config-standard",
        "stylelint-config-recommended",
        "stylelint-config-standard-scss",
    ];
    names
        .iter()
        .take(count.min(names.len()))
        .map(|name| Value::String((*name).to_owned()))
        .collect()
}

fn override_patterns(config: &WorkspaceSizeConfig, extensions: &[&str]) -> Vec<String> {
    let directories: Vec<&str> = DIR_NAMES
        .iter()
        .take(config.dirs_per_level.min(DIR_NAMES.len()))
        .copied()
        .collect();
    let mut patterns = Vec::new();
    for &extension in extensions {
        patterns.push(format!("**/*{extension}"));
    }
    for directory in &directories {
        for &extension in extensions {
            patterns.push(format!("**/{directory}/**/*{extension}"));
        }
    }
    for directory in &directories {
        for prefix in PREFIXES {
            for &extension in extensions {
                patterns.push(format!("**/{directory}/{prefix}-*{extension}"));
            }
        }
    }
    for prefix in PREFIXES {
        for &extension in extensions {
            patterns.push(format!("**/{prefix}-*{extension}"));
        }
    }
    for outer in &directories {
        for inner in &directories {
            if outer == inner {
                continue;
            }
            for &extension in extensions {
                patterns.push(format!("**/{outer}/{inner}/**/*{extension}"));
            }
        }
    }
    let mut seen = BTreeSet::new();
    patterns
        .into_iter()
        .filter(|p| seen.insert(p.clone()))
        .collect()
}

fn generate_config(config: &WorkspaceSizeConfig, files: &[PathBuf], extensions: &[&str]) -> Value {
    let selected = &AVAILABLE_RULES[..config.rules.min(AVAILABLE_RULES.len())];
    let mut rules = Map::new();
    for &rule in selected {
        rules.insert(rule.to_owned(), rule_setting(rule));
    }

    let togglable: Vec<&str> = selected
        .iter()
        .copied()
        .filter(|rule| match rules.get(*rule) {
            Some(Value::Bool(true)) => true,
            Some(Value::Null) if rule.contains("no-") => true,
            _ => false,
        })
        .collect();
    let overrides = if config.overrides > 0
        && !files.is_empty()
        && !togglable.is_empty()
        && !selected.is_empty()
    {
        let patterns = override_patterns(config, extensions);
        let entries: Vec<Value> = patterns
            .into_iter()
            .take(config.overrides)
            .enumerate()
            .map(|(index, pattern)| {
                let mut override_rules = Map::new();
                for offset in 0..togglable.len().min(3) {
                    let rule = togglable[(index + offset) % togglable.len()];
                    let value = match rules.get(rule) {
                        Some(Value::Bool(true)) => Value::Null,
                        _ => Value::Bool(true),
                    };
                    override_rules.insert(rule.to_owned(), value);
                }
                json!({
                    "files": [pattern],
                    "rules": Value::Object(override_rules),
                })
            })
            .collect();
        Some(Value::Array(entries))
    } else {
        None
    };

    let mut root = Map::new();
    if config.extends > 0 {
        root.insert(
            "extends".to_owned(),
            Value::Array(preset_names(config.extends)),
        );
    }
    root.insert("rules".to_owned(), Value::Object(rules));

    if config.reference_files > 0 {
        let mut unique_extensions: Vec<&str> = Vec::new();
        for &extension in extensions {
            if !unique_extensions.contains(&extension) {
                unique_extensions.push(extension);
            }
        }
        let patterns: Vec<Value> = unique_extensions
            .iter()
            .map(|extension| Value::String(format!("src/tokens/*{extension}")))
            .collect();
        root.insert("referenceFiles".to_owned(), Value::Array(patterns));
    }

    if let Some(overrides) = overrides {
        root.insert("overrides".to_owned(), overrides);
    }

    Value::Object(root)
}

fn collect_files_recursive(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    if !dir.exists() {
        return Ok(());
    }
    for entry in
        fs::read_dir(dir).map_err(|error| format!("failed to read {}: {error}", dir.display()))?
    {
        let entry = entry
            .map_err(|error| format!("failed to read an entry in {}: {error}", dir.display()))?;
        let path = entry.path();
        if path.is_dir() {
            collect_files_recursive(&path, out)?;
        } else if path.is_file() {
            out.push(path);
        }
    }
    Ok(())
}

fn workspace_metrics(
    workspace_path: &Path,
    config_path: &Path,
    config: &WorkspaceSizeConfig,
    files: &[PathBuf],
) -> Result<WorkspaceMetrics, String> {
    let config_value: Value = serde_json::from_str(
        &fs::read_to_string(config_path)
            .map_err(|error| format!("failed to read {}: {error}", config_path.display()))?,
    )
    .map_err(|error| format!("failed to parse {}: {error}", config_path.display()))?;
    let root_rules = config_value
        .get("rules")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let configured_rule_entries = root_rules.len();
    let explicitly_enabled_rules = root_rules.values().filter(|value| !value.is_null()).count();
    let explicitly_disabled_rules = configured_rule_entries - explicitly_enabled_rules;
    let generated_overrides = config_value
        .get("overrides")
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    let non_empty_overrides = config_value
        .get("overrides")
        .and_then(Value::as_array)
        .map_or(0, |overrides| {
            overrides
                .iter()
                .filter(|entry| {
                    entry
                        .get("rules")
                        .and_then(Value::as_object)
                        .is_some_and(|rules| !rules.is_empty())
                })
                .count()
        });
    let extensions = extensions_for(config.syntaxes);
    let lint_files: Vec<&PathBuf> = files
        .iter()
        .filter(|path| {
            let path_text = path.to_string_lossy();
            extensions
                .iter()
                .any(|extension| path_text.ends_with(extension))
        })
        .collect();
    let mut pool = ConfigPool::with_config_basedir(
        Some(config_path),
        workspace_path,
        LintPatch::default(),
        None,
    );
    let mut active_counts = Vec::with_capacity(lint_files.len());
    let mut unique_configs = BTreeSet::new();
    for path in &lint_files {
        let index = pool
            .config_index(path.parent().unwrap_or(workspace_path), path)
            .map_err(|error| format!("failed to resolve config for {}: {error}", path.display()))?;
        let value = pool.configs()[index].config().print_value(path);
        let active = value
            .get("rules")
            .and_then(Value::as_object)
            .map_or(0, |rules| {
                rules.values().filter(|value| !value.is_null()).count()
            });
        active_counts.push(active);
        let serialized = serde_json::to_string(&value)
            .map_err(|error| format!("failed to serialize resolved config: {error}"))?;
        unique_configs.insert(serialized);
    }
    let active_rules_min = active_counts.iter().copied().min().unwrap_or(0);
    let active_rules_max = active_counts.iter().copied().max().unwrap_or(0);
    let active_rules_average = if active_counts.is_empty() {
        0.0
    } else {
        active_counts.iter().sum::<usize>() as f64 / active_counts.len() as f64
    };
    Ok(WorkspaceMetrics {
        generated_files: files.len(),
        expected_lint_files: lint_files.len(),
        configured_rule_entries,
        explicitly_enabled_rules,
        explicitly_disabled_rules,
        declared_overrides: config.overrides,
        generated_overrides,
        non_empty_overrides,
        unique_resolved_configs: unique_configs.len(),
        active_rules_min,
        active_rules_max,
        active_rules_average,
    })
}

pub fn generate_workspace(
    workspace_path: &Path,
    size: &str,
    logger: &dyn Fn(&str),
) -> Result<Workspace, String> {
    let config = size_config(size).ok_or_else(|| format!("unknown workspace size: {size}"))?;
    logger(&format!("  Generating {} workspace...", config.name));

    if workspace_path.exists() {
        fs::remove_dir_all(workspace_path).map_err(|error| {
            format!(
                "failed to remove old workspace {}: {error}",
                workspace_path.display()
            )
        })?;
    }
    fs::create_dir_all(workspace_path).map_err(|error| {
        format!(
            "failed to create workspace {}: {error}",
            workspace_path.display()
        )
    })?;

    let src_dir = workspace_path.join("src");
    fs::create_dir_all(&src_dir)
        .map_err(|error| format!("failed to create {}: {error}", src_dir.display()))?;
    let mut directories = vec![src_dir.clone()];
    generate_directory_tree(
        &src_dir,
        0,
        config.max_depth,
        config.dirs_per_level,
        &mut directories,
    )?;
    let extensions = extensions_for(config.syntaxes);

    let mut random = SeededRandom::new(DEFAULT_SEED);
    let mut files = Vec::with_capacity(config.files.max(config.reference_files));
    if config.reference_files > 0 {
        let tokens_dir = src_dir.join("tokens");
        fs::create_dir_all(&tokens_dir)
            .map_err(|error| format!("failed to create {}: {error}", tokens_dir.display()))?;
        for index in 0..config.reference_files {
            let extension = extensions[index % extensions.len()];
            let name = format!("tokens-{index}");
            let path = tokens_dir.join(format!("{name}{extension}"));
            let content = REFERENCE_FILE_TEMPLATE.cow_replace("{{name}}", &name);
            fs::write(&path, content.as_ref())
                .map_err(|error| format!("failed to write {}: {error}", path.display()))?;
            files.push(path);
        }
    }

    let files_per_dir = config.files.div_ceil(directories.len().max(1));
    for directory in &directories {
        let remaining = config.files.saturating_sub(files.len());
        if remaining == 0 {
            break;
        }
        let count = files_per_dir.min(remaining);
        for _ in 0..count {
            let name = format!(
                "{}-{}-{}",
                PREFIXES[random.index(PREFIXES.len())],
                SUFFIXES[random.index(SUFFIXES.len())],
                random.index(1000)
            );
            let extension = extensions[random.index(extensions.len())];
            let template = CSS_TEMPLATES[random.index(CSS_TEMPLATES.len())];
            let path = directory.join(format!("{name}{extension}"));
            fs::write(&path, template.cow_replace("{{name}}", &name).as_ref())
                .map_err(|error| format!("failed to write {}: {error}", path.display()))?;
            files.push(path);
        }
    }

    let root_config = generate_config(&config, &files, extensions);
    let config_path = workspace_path.join("stylelint.config.json");
    let mut config_text = serde_json::to_string_pretty(&root_config)
        .map_err(|error| format!("failed to serialize config: {error}"))?;
    config_text.push('\n');
    fs::write(&config_path, config_text)
        .map_err(|error| format!("failed to write {}: {error}", config_path.display()))?;
    let metrics = workspace_metrics(workspace_path, &config_path, &config, &files)?;
    if metrics.generated_files != config.files {
        return Err(format!(
            "workspace {} generated {} files, expected {}",
            config.name, metrics.generated_files, config.files
        ));
    }

    logger(&format!(
        "    Created {} files in {} directories ({} configured rules, {} enabled, {} overrides, {} reference files)",
        files.len(),
        directories.len(),
        metrics.configured_rule_entries,
        metrics.explicitly_enabled_rules,
        metrics.overrides_summary(),
        config.reference_files
    ));

    Ok(Workspace {
        path: workspace_path.to_path_buf(),
        config_path,
        size: size.to_owned(),
        config,
        metrics,
    })
}

pub fn existing_workspace(workspace_path: &Path, size: &str) -> Result<Workspace, String> {
    let config = size_config(size).ok_or_else(|| format!("unknown workspace size: {size}"))?;
    let config_path = workspace_path.join("stylelint.config.json");
    if !config_path.exists() {
        return Err(format!(
            "workspace {} is missing; run without --benchmark-only first",
            workspace_path.display()
        ));
    }
    let mut files = Vec::new();
    collect_files_recursive(&workspace_path.join("src"), &mut files)?;
    files.sort();
    let metrics = workspace_metrics(workspace_path, &config_path, &config, &files)?;
    Ok(Workspace {
        path: workspace_path.to_path_buf(),
        config_path,
        size: size.to_owned(),
        config,
        metrics,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_generator_is_deterministic() {
        let mut first = SeededRandom::new(DEFAULT_SEED);
        let mut second = SeededRandom::new(DEFAULT_SEED);
        for _ in 0..100 {
            assert_eq!(first.next().to_bits(), second.next().to_bits());
        }
    }

    #[test]
    fn the_generator_matches_the_reference_mulberry32_vector() {
        let mut random = SeededRandom::new(DEFAULT_SEED);
        let golden = [
            0x3fb1_ff11_cf00_0000u64,
            0x3f93_2192_1400_0000,
            0x3fed_d3dc_a440_0000,
            0x3fd2_3c27_8280_0000,
            0x3fd9_0d0c_3740_0000,
            0x3fda_933b_7a40_0000,
            0x3fef_5455_70a0_0000,
            0x3fe1_95da_7880_0000,
            0x3fec_1550_d820_0000,
            0x3fe3_84df_c9a0_0000,
        ];
        for expected in golden {
            assert_eq!(random.next().to_bits(), expected);
        }
    }

    #[test]
    fn override_patterns_are_unique_and_fill_the_requested_count() {
        for size in ["medium", "large", "xlarge"] {
            let config = size_config(size).expect("size");
            let extensions = extensions_for(config.syntaxes);
            let patterns = override_patterns(&config, extensions);
            let unique: BTreeSet<&String> = patterns.iter().collect();
            assert_eq!(unique.len(), patterns.len(), "{size}");
            assert!(patterns.len() >= config.overrides, "{size}");
            let generated = generate_config(
                &config,
                &[PathBuf::from("src/components/a.css")],
                extensions,
            );
            let overrides = generated["overrides"].as_array().expect("overrides array");
            assert_eq!(overrides.len(), config.overrides, "{size}");
            assert!(
                overrides.iter().all(|entry| entry["rules"]
                    .as_object()
                    .is_some_and(|rules| !rules.is_empty())),
                "{size}"
            );
        }
    }

    #[test]
    fn generated_extensions_cover_pcss_and_never_require_sass() {
        let extensions = extensions_for(usize::MAX);
        assert!(extensions.contains(&".pcss"));
        assert!(!extensions.contains(&".sass"));
    }

    #[test]
    fn small_workspace_has_the_requested_number_of_files() {
        let dir = std::env::temp_dir().join(format!(
            "oxstyle-bench-workspace-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        let workspace = generate_workspace(&dir, "small", &|_| {}).expect("workspace");
        fn count_files(dir: &Path) -> usize {
            fs::read_dir(dir)
                .expect("read dir")
                .map(|entry| {
                    let path = entry.expect("entry").path();
                    if path.is_dir() { count_files(&path) } else { 1 }
                })
                .sum()
        }
        assert_eq!(count_files(&workspace.path.join("src")), 20);
        let config: Value =
            serde_json::from_str(&fs::read_to_string(&workspace.config_path).expect("config"))
                .expect("json");
        assert!(
            config["rules"]
                .as_object()
                .is_some_and(|rules| rules.len() == 10)
        );
        assert_eq!(workspace.metrics.generated_files, 20);
        assert_eq!(workspace.metrics.expected_lint_files, 20);
        assert_eq!(workspace.metrics.configured_rule_entries, 10);
        assert_eq!(workspace.metrics.explicitly_enabled_rules, 6);
        assert_eq!(workspace.metrics.explicitly_disabled_rules, 4);
        assert_eq!(workspace.metrics.active_rules_min, 6);
        assert_eq!(workspace.metrics.active_rules_max, 6);
        fs::remove_dir_all(&dir).expect("cleanup");
    }
}
