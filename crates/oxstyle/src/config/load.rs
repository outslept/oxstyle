//! Locating and reading config files.

use cow_utils::CowUtils;

use std::{
    borrow::Cow,
    env, fs,
    path::{Component, Path, PathBuf},
    process::Command,
};

use serde_json::{Map, Value};

use super::{
    model::{Config, ConfigError},
    presets::{self, Preset},
    raw,
};
use crate::{diagnostic::Issue, rules::RuleSettings};

const PACKAGE_JSON: &str = "package.json";

/// Search places in priority order, mirroring oxlint: JSON/JSONC oxstylerc files and
/// TypeScript oxstyle config modules. Stylelint config names and `package.json` fields
/// are intentionally not discovered.
const SEARCH_PLACES: &[&str] = &[
    ".oxstylerc.json",
    ".oxstylerc.jsonc",
    "oxstyle.config.ts",
    "oxstyle.config.mts",
];

#[derive(Clone, Copy)]
enum Format {
    Json,
    Module,
    Unsupported,
}

/// Loader selection: `.json`/`.jsonc` use JSON with comments and trailing commas;
/// JavaScript/TypeScript modules are executed through Node.
fn format_of(path: &Path) -> Format {
    match path.extension().and_then(|extension| extension.to_str()) {
        Some(extension)
            if extension.eq_ignore_ascii_case("json")
                || extension.eq_ignore_ascii_case("jsonc") =>
        {
            Format::Json
        }
        Some(extension)
            if extension.eq_ignore_ascii_case("js")
                || extension.eq_ignore_ascii_case("cjs")
                || extension.eq_ignore_ascii_case("mjs")
                || extension.eq_ignore_ascii_case("ts")
                || extension.eq_ignore_ascii_case("cts")
                || extension.eq_ignore_ascii_case("mts") =>
        {
            Format::Module
        }
        _ => Format::Unsupported,
    }
}

/// The working directory, or `.` if it cannot be determined.
pub(super) fn current_dir() -> PathBuf {
    env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

/// Makes `path` absolute (against the working directory) and resolves `.`/`..` segments.
pub(super) fn absolute(path: &Path) -> PathBuf {
    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    normalize(&absolute).into_owned()
}

/// Resolves `.` and `..` segments lexically, like Node's `path.resolve`: symlinks are not
/// followed. Borrows `path` back when it is already in normal form.
///
/// `..` above the root of an absolute path is dropped; in a relative path it is kept.
pub(super) fn normalize(path: &Path) -> Cow<'_, Path> {
    if path.as_os_str().is_empty() {
        return Cow::Borrowed(path);
    }

    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                let after_name = matches!(out.components().next_back(), Some(Component::Normal(_)));
                let at_root = matches!(
                    out.components().next_back(),
                    Some(Component::RootDir | Component::Prefix(_))
                );
                if after_name {
                    out.pop();
                } else if !at_root {
                    out.push(Component::ParentDir);
                }
            }
            other => out.push(other),
        }
    }
    if out.as_os_str().is_empty() {
        out.push(".");
    }
    // `Path::components` hides interior `.` segments and repeated/trailing separators,
    // so the borrowing decision has to compare against the original spelling.
    if out.as_os_str() == path.as_os_str() {
        Cow::Borrowed(path)
    } else {
        Cow::Owned(out)
    }
}

pub(super) fn parent_of(path: &Path) -> PathBuf {
    path.parent().map_or_else(current_dir, Path::to_path_buf)
}

fn io_error(path: &Path, source: std::io::Error) -> ConfigError {
    ConfigError::Io {
        path: path.to_path_buf(),
        source,
    }
}

fn parse_error(path: &Path, message: impl Into<String>) -> ConfigError {
    ConfigError::Parse {
        path: path.to_path_buf(),
        message: message.into(),
    }
}

fn is_path_lookup(lookup: &str) -> bool {
    lookup.starts_with("./") || lookup.starts_with("../") || Path::new(lookup).is_absolute()
}

fn append_extension(path: &Path, extension: &str) -> PathBuf {
    let mut text = path.as_os_str().to_os_string();
    text.push(".");
    text.push(extension);
    PathBuf::from(text)
}

fn resolve_existing_target(path: &Path) -> Option<PathBuf> {
    if path.is_file() {
        return Some(absolute(path));
    }
    for extension in ["json", "jsonc"] {
        let candidate = append_extension(path, extension);
        if candidate.is_file() {
            return Some(absolute(&candidate));
        }
    }
    None
}

fn exports_target(value: &Value) -> Option<&str> {
    match value {
        Value::String(target) => Some(target),
        Value::Object(map) => {
            if let Some(dot) = map.get(".") {
                return exports_target(dot);
            }
            for key in ["import", "default", "node", "require"] {
                if let Some(target) = map.get(key).and_then(exports_target) {
                    return Some(target);
                }
            }
            map.values().find_map(exports_target)
        }
        _ => None,
    }
}

fn package_manifest(package_dir: &Path) -> Option<Value> {
    let text = fs::read_to_string(package_dir.join(PACKAGE_JSON)).ok()?;
    serde_json::from_str(&text).ok()
}

fn resolve_package_target(package_dir: &Path, subpath: Option<&str>) -> Option<PathBuf> {
    let manifest = package_manifest(package_dir);
    if let Some(subpath) = subpath.filter(|subpath| !subpath.is_empty()) {
        if let Some(exports) = manifest
            .as_ref()
            .and_then(|manifest| manifest.get("exports"))
        {
            let key = format!("./{subpath}");
            if let Some(target) = exports.get(key).and_then(exports_target)
                && let Some(path) = resolve_existing_target(&package_dir.join(target))
            {
                return Some(path);
            }
        }
        return resolve_existing_target(&package_dir.join(subpath));
    }

    if let Some(manifest) = &manifest {
        if let Some(target) = manifest.get("exports").and_then(exports_target)
            && let Some(path) = resolve_existing_target(&package_dir.join(target))
        {
            return Some(path);
        }
        if let Some(target) = manifest.get("main").and_then(Value::as_str)
            && let Some(path) = resolve_existing_target(&package_dir.join(target))
        {
            return Some(path);
        }
    }
    for name in [
        "index.json",
        "index.jsonc",
        "index.js",
        "index.cjs",
        "index.mjs",
    ] {
        let candidate = package_dir.join(name);
        if candidate.is_file() {
            return Some(absolute(&candidate));
        }
    }
    None
}

fn resolve_package(lookup: &str, config_dir: &Path, cwd: &Path) -> Option<PathBuf> {
    let normalized = lookup.cow_replace('\\', "/");
    let (package, subpath) = if let Some(rest) = normalized.strip_prefix('@') {
        let mut parts = rest.splitn(3, '/');
        let scope = parts.next()?;
        let name = parts.next()?;
        (format!("@{scope}/{name}"), parts.next())
    } else {
        let mut parts = normalized.splitn(2, '/');
        let name = parts.next()?;
        (name.to_owned(), parts.next())
    };

    for start in [config_dir, cwd] {
        for directory in start.ancestors() {
            let package_dir = directory.join("node_modules").join(&package);
            if package_dir.is_dir()
                && let Some(path) = resolve_package_target(&package_dir, subpath)
            {
                return Some(path);
            }
        }
    }
    None
}

/// Resolves an `extends` lookup against `config_dir`, falling back to `cwd` for
/// package modules. Path-like values resolve to a JSON file; bare names resolve
/// through `node_modules` using `exports`, `main`, or an index JSON file.
pub(super) fn resolve_extend_target(
    lookup: &str,
    config_dir: &Path,
    cwd: &Path,
) -> Result<PathBuf, ConfigError> {
    let path = if is_path_lookup(lookup) {
        // Stylelint resolves path-like lookups through Node's module resolver, which
        // requires the filename and extension to be present.
        let joined = config_dir.join(lookup);
        joined.is_file().then(|| absolute(&joined))
    } else {
        resolve_package(lookup, config_dir, cwd)
    };
    path.ok_or_else(|| ConfigError::NotFound {
        lookup: lookup.to_owned(),
    })
}

fn decode_utf16(bytes: &[u8], big_endian: bool) -> String {
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| {
            if big_endian {
                u16::from_be_bytes([pair[0], pair[1]])
            } else {
                u16::from_le_bytes([pair[0], pair[1]])
            }
        })
        .collect();
    String::from_utf16_lossy(&units)
}

/// UTF-16LE/BE with a BOM, as written by PowerShell redirection on Windows, and UTF-8
/// with an optional BOM. A UTF-8 BOM is removed here so every parser sees clean text.
fn decode_text(path: &Path, bytes: Vec<u8>) -> Result<String, ConfigError> {
    let mut text = if bytes.starts_with(&[0xff, 0xfe]) {
        decode_utf16(&bytes[2..], false)
    } else if bytes.starts_with(&[0xfe, 0xff]) {
        decode_utf16(&bytes[2..], true)
    } else {
        String::from_utf8(bytes).map_err(|error| {
            io_error(
                path,
                std::io::Error::new(std::io::ErrorKind::InvalidData, error),
            )
        })?
    };
    if let Some(rest) = text.strip_prefix('\u{feff}') {
        text = rest.to_owned();
    }
    Ok(text)
}

fn parse_json(text: &str) -> Result<Value, String> {
    let stripped = strip_jsonc(text)?;
    serde_json::from_str::<Value>(&stripped).map_err(|error| error.to_string())
}

/// Removes `//` and `/* */` comments and trailing commas outside JSON strings while
/// preserving line breaks and byte positions for serde error messages.
fn strip_jsonc(text: &str) -> Result<String, String> {
    let bytes = text.as_bytes();
    let mut out = bytes.to_vec();
    let mut index = 0;
    let mut in_string = false;
    let mut escaped = false;
    while index < bytes.len() {
        let byte = bytes[index];
        if in_string {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                in_string = false;
            }
            index += 1;
            continue;
        }
        match byte {
            b'"' => {
                in_string = true;
                index += 1;
            }
            b'/' if index + 1 < bytes.len() && bytes[index + 1] == b'/' => {
                out[index] = b' ';
                out[index + 1] = b' ';
                index += 2;
                while index < bytes.len() && bytes[index] != b'\n' && bytes[index] != b'\r' {
                    out[index] = b' ';
                    index += 1;
                }
            }
            b'/' if index + 1 < bytes.len() && bytes[index + 1] == b'*' => {
                out[index] = b' ';
                out[index + 1] = b' ';
                index += 2;
                let mut closed = false;
                while index < bytes.len() {
                    if bytes[index] == b'*' && index + 1 < bytes.len() && bytes[index + 1] == b'/' {
                        out[index] = b' ';
                        out[index + 1] = b' ';
                        index += 2;
                        closed = true;
                        break;
                    }
                    if bytes[index] != b'\n' && bytes[index] != b'\r' {
                        out[index] = b' ';
                    }
                    index += 1;
                }
                if !closed {
                    return Err("unterminated block comment".to_owned());
                }
            }
            _ => index += 1,
        }
    }

    index = 0;
    in_string = false;
    escaped = false;
    while index < out.len() {
        let byte = out[index];
        if in_string {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                in_string = false;
            }
            index += 1;
            continue;
        }
        if byte == b'"' {
            in_string = true;
        } else if byte == b',' {
            let mut lookahead = index + 1;
            while lookahead < out.len() && matches!(out[lookahead], b' ' | b'\t' | b'\n' | b'\r') {
                lookahead += 1;
            }
            if lookahead < out.len() && matches!(out[lookahead], b'}' | b']') {
                out[index] = b' ';
            }
        }
        index += 1;
    }
    String::from_utf8(out).map_err(|error| error.to_string())
}

const MODULE_MARKER: &str = "__OXSTYLE_CONFIG_JSON__:";
const NODE_LOADER: &str = r#"
import { pathToFileURL } from "node:url";
const file = process.argv[1];
const loaded = await import(pathToFileURL(file).href);
const value = loaded.default;
if (value === undefined) {
  throw new Error("The configuration file must have a default export");
}
const json = JSON.stringify(value, (_key, item) =>
  item instanceof RegExp ? item.toString() : item
);
if (json === undefined) {
  throw new Error("The configuration file default export must be an object");
}
process.stdout.write("\n" + "__OXSTYLE_CONFIG_JSON__:" + json + "\n");
"#;

fn load_module(path: &Path, cwd: &Path) -> Result<Value, ConfigError> {
    let mut command = Command::new("node");
    command
        .arg("--input-type=module")
        .arg("--eval")
        .arg(NODE_LOADER)
        .arg(path);
    if cwd.is_dir() {
        command.current_dir(cwd);
    }
    let output = command.output().map_err(|error| {
        parse_error(
            path,
            format!("Cannot start Node.js to load the configuration: {error}"),
        )
    })?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        let message = if stderr.is_empty() { stdout } else { stderr };
        return Err(parse_error(
            path,
            if message.is_empty() {
                "Node.js failed to load the configuration".to_owned()
            } else {
                message
            },
        ));
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let Some(marker) = stdout.rfind(MODULE_MARKER) else {
        return Err(parse_error(
            path,
            "Node.js did not return a configuration value",
        ));
    };
    let rest = &stdout[marker + MODULE_MARKER.len()..];
    let payload = rest.lines().next().unwrap_or(rest);
    serde_json::from_str(payload).map_err(|error| parse_error(path, error.to_string()))
}

fn import_shape_error(containing: &Path) -> ConfigError {
    parse_error(
        containing,
        "Key $import must contain a string or a list of strings",
    )
}

/// Validates and resolves import paths against `containing`, checking for self-imports
/// and cycles in `stack`. `stack` contains `containing` as its last element.
fn validate_imports(
    containing: &Path,
    imports: Value,
    stack: &[PathBuf],
) -> Result<Vec<PathBuf>, ConfigError> {
    let names = match imports {
        Value::String(name) => vec![name],
        Value::Array(items) => {
            let mut names = Vec::with_capacity(items.len());
            for item in items {
                let Value::String(name) = item else {
                    return Err(import_shape_error(containing));
                };
                names.push(name);
            }
            names
        }
        _ => return Err(import_shape_error(containing)),
    };

    let directory = parent_of(containing);
    let mut resolved_paths = Vec::with_capacity(names.len());
    for name in names {
        let resolved = absolute(&directory.join(name));
        if resolved.as_path() == containing {
            return Err(parse_error(
                containing,
                format!("Self-import detected in {}", containing.display()),
            ));
        }
        if let Some(index) = stack.iter().position(|entry| entry == &resolved) {
            let mut chain: Vec<String> = stack[index..]
                .iter()
                .map(|entry| entry.display().to_string())
                .collect();
            chain.push(resolved.display().to_string());
            let numbered = chain
                .iter()
                .enumerate()
                .map(|(number, entry)| format!("{}. {entry}", number + 1))
                .collect::<Vec<_>>()
                .join("\n");
            return Err(parse_error(
                containing,
                format!(
                    "Circular import detected:\n{numbered} (same as {})",
                    index + 1
                ),
            ));
        }
        resolved_paths.push(resolved);
    }
    Ok(resolved_paths)
}

fn merge_into(target: &mut Map<String, Value>, source: Map<String, Value>) {
    for (key, value) in source {
        // Same guard as cosmiconfig's merge: `constructor`/`__proto__` are never copied.
        if key == "__proto__" || key == "constructor" {
            continue;
        }
        match target.get_mut(&key) {
            Some(existing) => merge_value(existing, value),
            None => {
                target.insert(key, value);
            }
        }
    }
}

fn merge_value(target: &mut Value, source: Value) {
    match (target, source) {
        (Value::Array(target), Value::Array(source)) => target.extend(source),
        (Value::Object(target), Value::Object(source)) => merge_into(target, source),
        (target, source) => *target = source,
    }
}

fn resolve_imports(
    path: &Path,
    value: Value,
    cwd: &Path,
    stack: &mut Vec<PathBuf>,
) -> Result<Option<Value>, ConfigError> {
    let Value::Object(mut own) = value else {
        return Ok(Some(value));
    };
    let Some(imports) = own.remove("$import") else {
        return Ok(Some(Value::Object(own)));
    };

    let import_paths = validate_imports(path, imports, stack)?;
    let mut merged = Map::new();
    for import_path in import_paths {
        stack.push(import_path.clone());
        let loaded = load_value(&import_path, cwd, stack);
        stack.pop();
        let loaded = loaded?;
        let Some(imported) = loaded else {
            return Err(parse_error(&import_path, "imported configuration is empty"));
        };
        let Value::Object(imported) = imported else {
            return Err(ConfigError::NotAnObject { path: import_path });
        };
        // cosmiconfig's `mergeImportArrays` defaults to true: arrays concatenate,
        // plain objects merge recursively, later imports and own keys win for scalars.
        merge_into(&mut merged, imported);
    }
    merge_into(&mut merged, own);
    Ok(Some(Value::Object(merged)))
}

/// Reads and parses one config file, applying `$import`. `Ok(None)` means an empty file
/// or `null`.
pub(super) fn load_value(
    path: &Path,
    cwd: &Path,
    stack: &mut Vec<PathBuf>,
) -> Result<Option<Value>, ConfigError> {
    let value = match format_of(path) {
        Format::Json => {
            let bytes = fs::read(path).map_err(|source| io_error(path, source))?;
            let text = decode_text(path, bytes)?;
            if text.trim().is_empty() {
                return Ok(None);
            }
            parse_json(&text).map_err(|message| parse_error(path, message))?
        }
        Format::Module => {
            fs::metadata(path).map_err(|source| io_error(path, source))?;
            let value = load_module(path, cwd)?;
            if value.is_null() {
                return Ok(None);
            }
            value
        }
        Format::Unsupported => {
            return Err(ConfigError::Unsupported {
                path: path.to_path_buf(),
            });
        }
    };
    resolve_imports(path, value, cwd, stack)
}

/// True when the search should stop at `path`: it holds a non-empty config. Empty and
/// `null` JSON configs are skipped.
fn stops_search(path: &Path) -> bool {
    let Ok(bytes) = fs::read(path) else {
        return false;
    };
    let Ok(text) = decode_text(path, bytes) else {
        return false;
    };
    if text.trim().is_empty() {
        return false;
    }
    match format_of(path) {
        Format::Unsupported => true,
        Format::Json => match parse_json(&text) {
            Ok(value) => !value.is_null(),
            // Invalid but non-empty: return it so `from_file` reports the error.
            Err(_) => true,
        },
        Format::Module => true,
    }
}

impl Config {
    /// Reads and validates the config file at `path`.
    ///
    /// `.json` and `.jsonc` files use JSON with comments and trailing commas; JavaScript
    /// and TypeScript modules (`.js`, `.cjs`, `.mjs`, `.ts`, `.cts`, `.mts`) are loaded
    /// through Node. The module's default export must be a configuration object.
    ///
    /// `$import` is resolved first: its value is a path or a list of paths relative to
    /// the containing file. Imports are resolved recursively, plain objects are
    /// deep-merged and arrays concatenated in order, with the file's own keys applied
    /// last. Self-imports and cycles are errors.
    ///
    /// The second element of the result holds the problems found in the content;
    /// callers decide what to do with them.
    ///
    /// # Errors
    ///
    /// [`ConfigError::Unsupported`] for YAML or unknown extensions (checked before
    /// reading), [`ConfigError::Io`] if the file or an imported file cannot be read,
    /// [`ConfigError::Parse`] for invalid JSON, a failing Node module, or malformed
    /// `$import`, and [`ConfigError::NotAnObject`] if the top level (or an imported
    /// config) is not an object.
    pub fn from_file(path: &Path) -> Result<(Config, Vec<Issue>), ConfigError> {
        Self::from_file_with_basedir(path, None)
    }

    /// Like [`Config::from_file`], but resolves relative paths (`overrides[].files`,
    /// `referenceFiles`) against `basedir` instead of the config file's directory,
    /// mirroring Stylelint's `configBasedir`.
    ///
    /// # Errors
    ///
    /// Same as [`Config::from_file`].
    pub fn from_file_with_basedir(
        path: &Path,
        basedir: Option<&Path>,
    ) -> Result<(Config, Vec<Issue>), ConfigError> {
        Self::from_file_with_context(path, basedir, &current_dir())
    }

    pub(crate) fn from_file_with_context(
        path: &Path,
        basedir: Option<&Path>,
        cwd: &Path,
    ) -> Result<(Config, Vec<Issue>), ConfigError> {
        let path = absolute(path);
        if matches!(format_of(&path), Format::Unsupported) {
            return Err(ConfigError::Unsupported { path });
        }
        let mut stack = vec![path.clone()];
        let Some(value) = load_value(&path, cwd, &mut stack)? else {
            return Err(ConfigError::NotAnObject { path });
        };
        let Value::Object(table) = value else {
            return Err(ConfigError::NotAnObject { path });
        };
        let base_dir = basedir.map_or_else(|| parent_of(&path), Path::to_path_buf);
        let mut extend_stack = vec![path];
        let (node, extend_issues) =
            super::extend::resolve_root(table, &base_dir, cwd, &mut extend_stack)?;
        let (config, raw_issues) = raw::build_node(node, base_dir);
        let mut issues = extend_issues;
        issues.extend(raw_issues);
        Ok((config, issues))
    }

    /// The standard preset on its own.
    ///
    /// Config discovery uses the recommended preset when no config file exists; see
    /// [`super::ConfigPool`].
    #[must_use]
    pub fn standard() -> Config {
        let mut rules = RuleSettings::new();
        let mut issues = Vec::new();
        presets::apply(Preset::Standard, &mut rules, &mut issues);
        debug_assert!(
            issues.is_empty(),
            "built-in preset produced issues: {issues:?}"
        );
        Config {
            rules,
            ..Config::default()
        }
    }

    /// Finds the nearest config file, walking up from `start`. Within a directory it
    /// checks `.oxstylerc.json`, `.oxstylerc.jsonc`, `oxstyle.config.ts` and
    /// `oxstyle.config.mts` in that order.
    ///
    /// Empty and `null` JSON config files are skipped. Invalid non-empty JSON files are
    /// returned so `from_file` reports the parse error.
    ///
    /// `start` is made absolute and its `.`/`..` segments are resolved first, so the
    /// walk goes through the directories the path actually denotes.
    #[must_use]
    pub fn find(start: &Path) -> Option<PathBuf> {
        let start = absolute(start);
        for dir in start.ancestors() {
            for name in SEARCH_PLACES {
                let candidate = dir.join(name);
                if stops_search(&candidate) {
                    return Some(candidate);
                }
            }
        }
        None
    }

    /// Builds a config from an already-parsed JSON object (inline configuration).
    /// Relative paths inside it resolve against `base_dir`.
    ///
    /// # Errors
    ///
    /// [`ConfigError::InlineNotAnObject`] if `value` is not an object.
    #[cfg(test)]
    pub(crate) fn from_json(
        value: Value,
        base_dir: &Path,
    ) -> Result<(Config, Vec<Issue>), ConfigError> {
        Self::from_json_with_cwd(value, base_dir, &current_dir())
    }

    pub(crate) fn from_json_with_cwd(
        value: Value,
        base_dir: &Path,
        cwd: &Path,
    ) -> Result<(Config, Vec<Issue>), ConfigError> {
        match value {
            Value::Object(table) => {
                let mut stack = Vec::new();
                let (node, extend_issues) =
                    super::extend::resolve_root(table, base_dir, cwd, &mut stack)?;
                let (config, raw_issues) = raw::build_node(node, base_dir.to_path_buf());
                let mut issues = extend_issues;
                issues.extend(raw_issues);
                Ok((config, issues))
            }
            _ => Err(ConfigError::InlineNotAnObject),
        }
    }

    /// Test-only: a config from a JSON object, with the working directory as base.
    #[cfg(test)]
    pub(crate) fn from_json_for_tests(value: Value) -> (Config, Vec<Issue>) {
        Self::from_json(value, &current_dir()).expect("test config must be an object")
    }
}

/// The search itself, over an explicit list of directories (nearest first). Split out
/// so that tests can bound the walk instead of depending on what lies above `%TEMP%`.
#[cfg(test)]
fn find_in<'a>(dirs: impl IntoIterator<Item = &'a Path>) -> Option<PathBuf> {
    for dir in dirs {
        for name in SEARCH_PLACES {
            let candidate = dir.join(name);
            if stops_search(&candidate) {
                return Some(candidate);
            }
        }
    }
    None
}

#[cfg(test)]
impl Config {
    /// Parses `json` for rule tests. Content errors (unknown rule, invalid option) panic:
    /// a test config that silently loses its rule would make the test pass vacuously.
    pub(crate) fn from_json_str(json: &str) -> Result<Config, serde_json::Error> {
        let value: serde_json::Value = serde_json::from_str(json)?;
        let (config, issues) = Self::from_json_for_tests(value);
        let errors: Vec<String> = issues
            .iter()
            .filter(|issue| issue.is_error())
            .map(ToString::to_string)
            .collect();
        assert!(errors.is_empty(), "invalid test config: {errors:?}");
        Ok(config)
    }
}

#[cfg(test)]
mod tests {
    use std::iter::once;

    use serde_json::json;

    use super::*;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let dir = env::temp_dir().join(format!("oxstyle-config-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).expect("create temp dir");
            Self(dir)
        }

        /// Writes a file (creating parent directories) and returns its path.
        fn write(&self, name: &str, text: &str) -> PathBuf {
            self.write_bytes(name, text.as_bytes())
        }

        fn write_bytes(&self, name: &str, bytes: &[u8]) -> PathBuf {
            let path = self.0.join(name);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).expect("create parent dir");
            }
            fs::write(&path, bytes).expect("write file");
            path
        }

        fn dir(&self, name: &str) -> PathBuf {
            let path = self.0.join(name);
            fs::create_dir_all(&path).expect("create dir");
            path
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    const RULES: &str = r#"{ "rules": { "length-zero-no-unit": true } }"#;

    fn load_error(path: &Path) -> ConfigError {
        match Config::from_file(path) {
            Err(error) => error,
            Ok(_) => panic!("loading {} must fail", path.display()),
        }
    }

    #[test]
    fn normalize_borrows_paths_without_dot_segments() {
        let path = env::temp_dir().join("a").join("b");
        assert!(matches!(normalize(&path), Cow::Borrowed(_)));
    }

    #[test]
    fn normalize_resolves_dot_segments_lexically() {
        let root = env::temp_dir();
        let dotted = root.join("a").join("..").join("b");
        assert_eq!(normalize(&dotted), root.join("b"));
        assert_eq!(normalize(Path::new("./a/b")), Path::new("a/b"));
        assert_eq!(normalize(Path::new("a/../../b")), Path::new("../b"));
        assert_eq!(normalize(Path::new("a/..")), Path::new("."));
        assert_eq!(normalize(Path::new("../..")), Path::new("../.."));
    }

    #[test]
    fn normalize_resolves_interior_dot_segments_and_redundant_separators() {
        assert_eq!(normalize(Path::new("a/./b")), Path::new("a/b"));
        assert_eq!(normalize(Path::new("a//b/")), Path::new("a/b"));
        assert_eq!(normalize(Path::new("./")), Path::new("."));
    }

    #[cfg(unix)]
    #[test]
    fn normalize_does_not_go_above_the_root() {
        assert_eq!(normalize(Path::new("/a/../../b")), Path::new("/b"));
        assert_eq!(normalize(Path::new("/..")), Path::new("/"));
    }

    #[test]
    fn from_file_reads_json_and_sets_base_dir() {
        let dir = TempDir::new("from-file");
        let path = dir.write(".oxstylerc.json", RULES);
        let (config, issues) = Config::from_file(&path).expect("loads");
        assert!(issues.is_empty());
        assert!(config.rules.contains_key("length-zero-no-unit"));
        assert_eq!(config.base_dir(), dir.0);
    }

    #[test]
    fn from_file_resolves_dot_segments_in_the_path() {
        let dir = TempDir::new("from-file-dots");
        dir.write("a/.oxstylerc.json", RULES);
        let path = dir.0.join("a").join("..").join("a").join(".oxstylerc.json");
        let (config, _) = Config::from_file(&path).expect("loads");
        assert_eq!(config.base_dir(), dir.0.join("a"));
    }

    #[test]
    fn from_file_returns_content_issues_next_to_the_config() {
        let dir = TempDir::new("issues");
        let path = dir.write(".oxstylerc.json", r#"{ "bogus": 1 }"#);
        let (_, issues) = Config::from_file(&path).expect("loads");
        assert!(
            issues
                .iter()
                .any(|issue| issue.is_error() && issue.to_string().contains("bogus"))
        );
    }

    #[test]
    fn utf8_bom_is_accepted() {
        let dir = TempDir::new("bom");
        let path = dir.write(".oxstylerc.json", &format!("\u{feff}{RULES}"));
        assert!(Config::from_file(&path).is_ok());
    }

    #[test]
    fn utf16_boms_are_accepted() {
        let dir = TempDir::new("utf16");
        let mut little_endian = vec![0xff, 0xfe];
        for unit in RULES.encode_utf16() {
            little_endian.extend(unit.to_le_bytes());
        }
        let path = dir.write_bytes("le.json", &little_endian);
        assert!(Config::from_file(&path).is_ok());

        let mut big_endian = vec![0xfe, 0xff];
        for unit in RULES.encode_utf16() {
            big_endian.extend(unit.to_be_bytes());
        }
        let path = dir.write_bytes("be.json", &big_endian);
        assert!(Config::from_file(&path).is_ok());
    }

    #[test]
    fn jsonc_configs_allow_comments_and_trailing_commas() {
        let dir = TempDir::new("jsonc");
        for name in [".oxstylerc.json", ".oxstylerc.jsonc"] {
            let path = dir.write(
                name,
                r#"{
                    // line comment
                    "rules": {
                        /* block comment */
                        "length-zero-no-unit": true, // "block-no-empty": true
                    },
                    "ignoreFiles": ["https://example.com/*"],
                }"#,
            );
            let (config, issues) = Config::from_file(&path).expect("loads JSONC");
            assert!(issues.is_empty(), "{name}: {issues:?}");
            assert!(config.rules.contains_key("length-zero-no-unit"), "{name}");
            assert_eq!(config.ignore_files, ["https://example.com/*"]);
        }
    }

    #[test]
    fn invalid_jsonc_is_a_parse_error_and_unterminated_comments_fail() {
        let dir = TempDir::new("bad-jsonc");
        let path = dir.write(".oxstylerc.jsonc", "{ nope");
        assert!(matches!(load_error(&path), ConfigError::Parse { .. }));
        let path = dir.write("comment.jsonc", "{ /* never closed\n\"rules\": {} }");
        let error = load_error(&path);
        assert!(matches!(error, ConfigError::Parse { .. }));
        assert!(
            error.to_string().contains("unterminated block comment"),
            "{error}"
        );
    }

    #[test]
    fn yaml_and_extensionless_configs_are_unsupported_and_not_discovered() {
        let dir = TempDir::new("unsupported-discovery");
        for name in [
            ".oxstylerc.yaml",
            ".stylelintrc.yml",
            ".oxstylerc",
            "config.yaml",
        ] {
            let path = dir.write(name, "rules:\n  length-zero-no-unit: true\n");
            let error = load_error(&path);
            assert!(matches!(error, ConfigError::Unsupported { .. }), "{name}");
            assert!(error.to_string().contains("use JSON"), "{name}");
        }
        assert_eq!(find_in(once(dir.0.as_path())), None);
    }

    #[test]
    fn unknown_extensions_are_unsupported() {
        let dir = TempDir::new("unknown-extension");
        let path = dir.write("oxstyle.config.toml", RULES);
        assert!(matches!(load_error(&path), ConfigError::Unsupported { .. }));
    }

    #[test]
    fn unsupported_extension_is_reported_before_reading_and_ignoring_case() {
        // The file does not exist: the extension check must come first.
        let path = env::temp_dir().join("oxstyle-config-never-created.TOML");
        assert!(matches!(load_error(&path), ConfigError::Unsupported { .. }));
    }

    #[test]
    fn javascript_configs_are_loaded_through_node() {
        let dir = TempDir::new("js-config");
        let path = dir.write(
            "oxstyle.config.mjs",
            "export default { rules: { 'length-zero-no-unit': true } };",
        );
        let (config, issues) = Config::from_file(&path).expect("loads ESM");
        assert!(issues.is_empty(), "{issues:?}");
        assert!(config.rules.contains_key("length-zero-no-unit"));

        let path = dir.write(
            "config.cjs",
            "module.exports = { rules: { 'block-no-empty': true } };",
        );
        let (config, issues) = Config::from_file(&path).expect("loads CJS");
        assert!(issues.is_empty(), "{issues:?}");
        assert!(config.rules.contains_key("block-no-empty"));

        let path = dir.write(
            "split.mjs",
            "export default { rules: { 'color-named': /never/ } };",
        );
        let (config, _) = Config::from_file(&path).expect("loads RegExp");
        assert_eq!(
            config.print_value(&dir.0.join("a.css"))["rules"]["color-named"],
            json!(["/never/"])
        );
    }

    #[test]
    fn broken_and_non_object_json_are_errors() {
        let dir = TempDir::new("broken");
        let broken = dir.write("a.json", "{ nope");
        let error = load_error(&broken);
        assert!(matches!(error, ConfigError::Parse { .. }));
        assert!(error.to_string().contains("a.json"));
        let array = dir.write("b.json", "[]");
        assert!(matches!(
            load_error(&array),
            ConfigError::NotAnObject { .. }
        ));
        let missing = dir.0.join("missing.json");
        assert!(matches!(load_error(&missing), ConfigError::Io { .. }));
    }

    #[test]
    fn imports_merge_in_order_and_concatenate_arrays() {
        let dir = TempDir::new("imports-order");
        dir.write(
            "base1.json",
            r#"{ "ignoreFiles": ["a/**"], "rules": { "block-no-empty": true, "number-max-precision": 2 } }"#,
        );
        dir.write(
            "base2.json",
            r#"{ "ignoreFiles": ["b/**"], "rules": { "length-zero-no-unit": true } }"#,
        );
        let path = dir.write(
            ".oxstylerc.json",
            r#"{
                "$import": ["./base1.json", "./base2.json"],
                "ignoreFiles": ["c/**"],
                "rules": { "number-max-precision": 3 }
            }"#,
        );
        let (config, issues) = Config::from_file(&path).expect("loads");
        assert!(issues.is_empty(), "{issues:?}");
        assert_eq!(config.ignore_files, ["a/**", "b/**", "c/**"]);
        assert!(config.rules.contains_key("block-no-empty"));
        assert!(config.rules.contains_key("length-zero-no-unit"));
        assert_eq!(config.rules["number-max-precision"].primary, Some(json!(3)));
    }

    #[test]
    fn single_import_resolves_relative_to_the_importing_file() {
        let dir = TempDir::new("import-relative");
        dir.write("shared.json", r#"{ "rules": { "block-no-empty": true } }"#);
        let path = dir.write(
            "configs/.oxstylerc.json",
            r#"{ "$import": "../shared.json", "rules": { "length-zero-no-unit": true } }"#,
        );
        let (config, issues) = Config::from_file(&path).expect("loads");
        assert!(issues.is_empty(), "{issues:?}");
        assert!(config.rules.contains_key("block-no-empty"));
        assert!(config.rules.contains_key("length-zero-no-unit"));
        assert_eq!(config.base_dir(), dir.0.join("configs"));
    }

    #[test]
    fn nested_imports_are_resolved() {
        let dir = TempDir::new("import-nested");
        dir.write("c.json", r#"{ "rules": { "block-no-empty": true } }"#);
        dir.write(
            "b.json",
            r#"{ "$import": "./c.json", "rules": { "length-zero-no-unit": true } }"#,
        );
        let path = dir.write(
            "a.json",
            r#"{ "$import": "./b.json", "rules": { "number-max-precision": 2 } }"#,
        );
        let (config, issues) = Config::from_file(&path).expect("loads");
        assert!(issues.is_empty(), "{issues:?}");
        assert!(config.rules.contains_key("block-no-empty"));
        assert!(config.rules.contains_key("length-zero-no-unit"));
        assert!(config.rules.contains_key("number-max-precision"));
    }

    #[test]
    fn self_import_is_an_error() {
        let dir = TempDir::new("import-self");
        let path = dir.write("self.json", r#"{ "$import": "./self.json" }"#);
        let error = load_error(&path);
        assert!(matches!(error, ConfigError::Parse { .. }));
        assert!(error.to_string().contains("Self-import"), "{error}");
    }

    #[test]
    fn circular_imports_are_an_error() {
        let dir = TempDir::new("import-cycle");
        dir.write("b.json", r#"{ "$import": "./a.json" }"#);
        let path = dir.write("a.json", r#"{ "$import": "./b.json" }"#);
        let error = load_error(&path);
        assert!(matches!(error, ConfigError::Parse { .. }));
        let text = error.to_string();
        assert!(text.contains("Circular import"), "{text}");
        assert!(text.contains("same as 1"), "{text}");
    }

    #[test]
    fn bad_import_shapes_are_errors() {
        let dir = TempDir::new("import-shapes");
        for (name, contents) in [
            ("one.json", r#"{ "$import": 1 }"#),
            ("list.json", r#"{ "$import": [1] }"#),
            ("null.json", r#"{ "$import": null }"#),
        ] {
            let path = dir.write(name, contents);
            let error = load_error(&path);
            assert!(matches!(error, ConfigError::Parse { .. }), "{name}");
            assert!(error.to_string().contains("$import"), "{name}: {error}");
        }
    }

    #[test]
    fn missing_import_is_an_io_error() {
        let dir = TempDir::new("import-missing");
        let path = dir.write(".oxstylerc.json", r#"{ "$import": "./nope.json" }"#);
        assert!(matches!(load_error(&path), ConfigError::Io { .. }));
    }

    #[test]
    fn imported_config_must_be_non_empty_object() {
        let dir = TempDir::new("import-empty");
        dir.write("empty.json", "  \n");
        let path = dir.write("uses-empty.json", r#"{ "$import": "./empty.json" }"#);
        let error = load_error(&path);
        assert!(matches!(error, ConfigError::Parse { .. }));
        assert!(error.to_string().contains("empty"), "{error}");

        dir.write("array.json", "[]");
        let path = dir.write("uses-array.json", r#"{ "$import": "./array.json" }"#);
        assert!(matches!(load_error(&path), ConfigError::NotAnObject { .. }));
    }

    #[test]
    fn inline_config_resolves_against_the_given_base_dir() {
        let base = env::temp_dir().join("oxstyle-inline");
        let (config, issues) =
            Config::from_json(Value::Object(serde_json::Map::new()), &base).expect("object");
        assert!(issues.is_empty());
        assert_eq!(config.base_dir(), base);
    }

    #[test]
    fn inline_config_must_be_an_object() {
        let result = Config::from_json(Value::Array(Vec::new()), &env::temp_dir());
        assert!(matches!(result, Err(ConfigError::InlineNotAnObject)));
    }

    #[test]
    fn find_walks_up_and_returns_the_nearest_config() {
        let dir = TempDir::new("find");
        dir.write(".oxstylerc.json", RULES);
        let nested = dir.dir("a/b");
        let found = Config::find(&nested).expect("found");
        let (config, _) = Config::from_file(&found).expect("loads");
        assert!(config.rules.contains_key("length-zero-no-unit"));
        assert_eq!(config.base_dir(), dir.0);
    }

    #[test]
    fn find_prefers_the_nearest_directory() {
        let dir = TempDir::new("find-nearest");
        dir.write(".oxstylerc.json", RULES);
        let inner = dir.write("a/.oxstylerc.json", RULES);
        let nested = dir.dir("a/b");
        assert_eq!(Config::find(&nested), Some(inner));
    }

    #[test]
    fn find_resolves_parent_segments_in_the_start_path() {
        let dir = TempDir::new("find-dotdot");
        let root_config = dir.write(".oxstylerc.json", RULES);
        dir.write("x/.oxstylerc.json", RULES);
        let y = dir.dir("x/y");
        // `x/y/../..` denotes the root; walking its lexical ancestors would hit `x` first.
        let start = y.join("..").join("..");
        assert_eq!(Config::find(&start), Some(root_config));
    }

    #[test]
    fn find_accepts_a_file_as_the_starting_point() {
        let dir = TempDir::new("find-from-file");
        let config = dir.write(".oxstylerc.json", RULES);
        let file = dir.write("src/a.css", "");
        assert_eq!(Config::find(&file), Some(config));
    }

    #[test]
    fn find_in_returns_none_when_nothing_is_there() {
        let dir = TempDir::new("find-none");
        let nested = dir.dir("a/b");
        // Bounded to the three directories we created: what lies above is irrelevant.
        assert_eq!(find_in(nested.ancestors().take(3)), None);
    }

    #[test]
    fn find_recognises_every_listed_config_name() {
        for name in SEARCH_PLACES {
            let safe = name
                .cow_replace('.', "-")
                .cow_replace('/', "-")
                .into_owned();
            let dir = TempDir::new(&format!("name-{safe}"));
            let content = if name.ends_with(".ts") || name.ends_with(".mts") {
                "export default {};"
            } else {
                "{}"
            };
            let expected = dir.write(name, content);
            assert_eq!(find_in(once(dir.0.as_path())), Some(expected), "{name}");
        }
    }

    #[test]
    fn dedicated_config_files_are_ordered_by_priority() {
        let dir = TempDir::new("priority");
        dir.write("oxstyle.config.mts", "export default {};");
        dir.write("oxstyle.config.ts", "export default {};");
        let jsonc = dir.write(".oxstylerc.jsonc", "{}");
        let first = dir.write(".oxstylerc.json", "{}");
        assert_eq!(find_in(once(dir.0.as_path())), Some(first.clone()));
        fs::remove_file(&first).expect("remove json");
        assert_eq!(find_in(once(dir.0.as_path())), Some(jsonc.clone()));
        fs::remove_file(&jsonc).expect("remove jsonc");
        let ts = dir.write("oxstyle.config.ts", "export default {};");
        assert_eq!(find_in(once(dir.0.as_path())), Some(ts));
    }

    #[test]
    fn stylelint_and_legacy_config_names_are_not_discovered() {
        let dir = TempDir::new("ignored-names");
        for name in [
            ".stylelintrc",
            ".stylelintrc.json",
            "stylelint.config.js",
            "oxstyle.config.json",
            "oxstyle.config.js",
            ".oxstylerc",
            ".oxstylerc.js",
            ".config/oxstylerc.json",
            "package.json",
        ] {
            dir.write(name, RULES);
        }
        assert_eq!(find_in(once(dir.0.as_path())), None);
    }

    #[test]
    fn empty_and_null_json_configs_are_skipped() {
        let dir = TempDir::new("find-skip-empty");
        let root = dir.write(".oxstylerc.json", RULES);
        let inner = dir.dir("inner");
        dir.write("inner/.oxstylerc.json", "  \n");
        assert_eq!(Config::find(&inner), Some(root));

        let null_dir = TempDir::new("find-skip-null");
        let root = null_dir.write(".oxstylerc.json", RULES);
        let inner = null_dir.dir("inner");
        null_dir.write("inner/.oxstylerc.jsonc", "/* empty */ null");
        assert_eq!(Config::find(&inner), Some(root));
    }

    #[test]
    fn invalid_jsonc_configs_stop_search_so_load_can_report_the_error() {
        let dir = TempDir::new("find-invalid-jsonc");
        let config = dir.write(".oxstylerc.jsonc", "{ nope");
        assert_eq!(Config::find(&dir.0), Some(config));
    }

    #[test]
    fn config_basedir_overrides_the_config_directory() {
        let dir = TempDir::new("basedir");
        let path = dir.write(
            ".oxstylerc.json",
            r#"{ "referenceFiles": "tokens.scss",
                 "overrides": [{ "files": "*.scss", "rules": { "block-no-empty": true } }] }"#,
        );
        let base = dir.dir("shared/base");
        let (config, issues) = Config::from_file_with_basedir(&path, Some(&base)).expect("loads");
        assert!(issues.is_empty(), "{issues:?}");
        assert_eq!(config.base_dir(), base);
        assert_eq!(config.reference_files, [base.join("tokens.scss")]);
    }

    #[test]
    fn relative_extends_resolve_recursively_and_later_extends_win() {
        let dir = TempDir::new("extends-relative");
        dir.write(
            "nested/base.json",
            r#"{ "rules": {
                "block-no-empty": true,
                "length-zero-no-unit": true,
                "color-named": "always-where-possible",
                "number-max-precision": 2
            } }"#,
        );
        dir.write(
            "middle.json",
            r#"{ "extends": "./nested/base.json",
                 "rules": { "number-max-precision": 3 } }"#,
        );
        dir.write(
            "last.json",
            r#"{ "rules": {
                "block-no-empty": null,
                "number-max-precision": 4
            } }"#,
        );
        let path = dir.write(
            ".oxstylerc.json",
            r#"{ "extends": ["./middle.json", "./last.json"],
                 "rules": { "color-named": "never" } }"#,
        );
        let (config, issues) = Config::from_file(&path).expect("loads");
        assert!(issues.is_empty(), "{issues:?}");
        assert!(!config.rules.contains_key("block-no-empty"));
        assert!(config.null_rules.contains("block-no-empty"));
        assert!(config.rules.contains_key("length-zero-no-unit"));
        assert_eq!(
            config.rules["number-max-precision"].primary,
            Some(serde_json::json!(4))
        );
        assert_eq!(
            config.rules["color-named"].primary,
            Some(serde_json::json!("never"))
        );
    }

    #[test]
    fn extends_are_relative_to_config_basedir_and_rebase_ignore_files() {
        let dir = TempDir::new("extends-basedir");
        dir.write(
            "shared/base.json",
            r#"{ "ignoreFiles": "vendor/**",
                 "rules": { "block-no-empty": true } }"#,
        );
        let path = dir.write(
            "configs/.oxstylerc.json",
            r#"{ "extends": "../shared/base.json" }"#,
        );
        let (config, issues) = Config::from_file(&path).expect("loads");
        assert!(issues.is_empty(), "{issues:?}");
        assert!(config.rules.contains_key("block-no-empty"));
        assert_eq!(config.ignore_files, ["../shared/vendor/**"]);

        let other = dir.write(
            "other/.oxstylerc.json",
            r#"{ "extends": "./base-in-shared.json" }"#,
        );
        dir.write(
            "shared/base-in-shared.json",
            r#"{ "rules": { "length-zero-no-unit": true } }"#,
        );
        let (config, issues) =
            Config::from_file_with_basedir(&other, Some(&dir.0.join("shared"))).expect("loads");
        assert!(issues.is_empty(), "{issues:?}");
        assert!(config.rules.contains_key("length-zero-no-unit"));
        assert_eq!(config.base_dir(), dir.0.join("shared"));
    }

    #[test]
    fn extends_accepts_an_inline_object() {
        let dir = TempDir::new("extends-inline-object");
        let value = serde_json::json!({
            "extends": { "rules": { "block-no-empty": true } }
        });
        let (config, issues) = Config::from_json(value, &dir.0).expect("loads");
        assert!(issues.is_empty(), "{issues:?}");
        assert!(config.rules.contains_key("block-no-empty"));
    }

    #[test]
    fn extends_resolves_json_packages_from_node_modules_ancestors() {
        let dir = TempDir::new("extends-packages");
        dir.write(
            "node_modules/stylelint-config-json/package.json",
            r#"{ "name": "stylelint-config-json", "main": "index.json" }"#,
        );
        dir.write(
            "node_modules/stylelint-config-json/index.json",
            r#"{ "rules": { "block-no-empty": true } }"#,
        );
        dir.write(
            "node_modules/stylelint-config-field/package.json",
            r#"{ "name": "stylelint-config-field", "exports": "./config.json" }"#,
        );
        dir.write(
            "node_modules/stylelint-config-field/config.json",
            r#"{ "rules": { "length-zero-no-unit": true } }"#,
        );
        dir.write(
            "node_modules/@scope/stylelint-config/package.json",
            r#"{ "name": "@scope/stylelint-config", "exports": "./index.json" }"#,
        );
        dir.write(
            "node_modules/@scope/stylelint-config/index.json",
            r#"{ "rules": { "color-named": "never" } }"#,
        );
        let path = dir.write(
            "project/configs/.oxstylerc.json",
            r#"{ "extends": [
                "stylelint-config-json",
                "stylelint-config-field",
                "@scope/stylelint-config"
            ] }"#,
        );
        let (config, issues) = Config::from_file(&path).expect("loads");
        assert!(issues.is_empty(), "{issues:?}");
        assert!(config.rules.contains_key("block-no-empty"));
        assert!(config.rules.contains_key("length-zero-no-unit"));
        assert!(config.rules.contains_key("color-named"));
    }

    #[test]
    fn missing_package_extends_error_matches_stylelint() {
        let dir = TempDir::new("extends-missing-package");
        let path = dir.write(
            ".oxstylerc.json",
            r#"{ "extends": "stylelint-config-missing" }"#,
        );
        let error = load_error(&path);
        assert!(matches!(error, ConfigError::NotFound { .. }));
        assert_eq!(
            error.to_string(),
            "Could not find \"stylelint-config-missing\". Do you need to install the package, use the \"configBasedir\" option or add the filename and extension to the path?"
        );
    }

    #[test]
    fn validate_false_in_an_extended_config_skips_rule_validation() {
        let dir = TempDir::new("extends-validate");
        dir.write(
            "base.json",
            r#"{ "validate": false, "rules": { "no-such-rule": true } }"#,
        );
        let path = dir.write(".oxstylerc.json", r#"{ "extends": "./base.json" }"#);
        let (config, issues) = Config::from_file(&path).expect("loads");
        assert!(issues.is_empty(), "{issues:?}");
        assert!(config.rules.contains_key("no-such-rule"));
        assert_eq!(config.validate, Some(false));
    }

    #[test]
    fn js_extends_resolve_through_node_modules_and_relative_paths() {
        let dir = TempDir::new("extends-js");
        dir.write(
            "base.mjs",
            "export default { rules: { 'block-no-empty': true } };",
        );
        let path = dir.write(".oxstylerc.json", r#"{ "extends": "./base.mjs" }"#);
        let (config, issues) = Config::from_file(&path).expect("loads JS extends");
        assert!(issues.is_empty(), "{issues:?}");
        assert!(config.rules.contains_key("block-no-empty"));

        dir.write(
            "node_modules/stylelint-config-js/package.json",
            r#"{ "name": "stylelint-config-js", "main": "index.cjs" }"#,
        );
        dir.write(
            "node_modules/stylelint-config-js/index.cjs",
            "module.exports = { rules: { 'length-zero-no-unit': true } };",
        );
        let path = dir.write(
            "extends-package.json",
            r#"{ "extends": "stylelint-config-js" }"#,
        );
        let (config, issues) = Config::from_file(&path).expect("loads JS package");
        assert!(issues.is_empty(), "{issues:?}");
        assert!(config.rules.contains_key("length-zero-no-unit"));
    }

    #[test]
    fn path_extends_requires_the_filename_and_extension() {
        let dir = TempDir::new("extends-extension");
        dir.write("base.json", r#"{ "rules": { "block-no-empty": true } }"#);
        let path = dir.write(".oxstylerc.json", r#"{ "extends": "./base" }"#);
        assert!(matches!(load_error(&path), ConfigError::NotFound { .. }));
    }

    #[test]
    fn circular_extends_is_an_error() {
        let dir = TempDir::new("extends-cycle");
        dir.write("b.json", r#"{ "extends": "./a.json" }"#);
        let path = dir.write("a.json", r#"{ "extends": "./b.json" }"#);
        let error = load_error(&path);
        assert!(matches!(error, ConfigError::CircularExtends { .. }));
    }

    fn primary(config: &Config, path: &Path, rule: &str) -> Value {
        let printed = config.print_value(path);
        printed["rules"][rule].clone()
    }

    #[test]
    fn matching_override_extends_apply_after_root_extends() {
        let dir = TempDir::new("extends-override-priority");
        dir.write(
            "precision-4.json",
            r#"{ "rules": { "number-max-precision": 4 } }"#,
        );
        dir.write(
            "precision-8.json",
            r#"{ "rules": { "number-max-precision": 8 } }"#,
        );
        let base = dir.0.clone();
        let file = base.join("style.css");

        let from_override = serde_json::json!({
            "extends": [base.join("precision-4.json")],
            "overrides": [{ "files": ["*.css"], "extends": [base.join("precision-8.json")] }]
        });
        let (config, issues) = Config::from_json(from_override, &base).expect("loads");
        assert!(issues.is_empty(), "{issues:?}");
        assert_eq!(
            primary(&config, &file, "number-max-precision"),
            serde_json::json!([8])
        );

        let own_rule_wins = serde_json::json!({
            "extends": [base.join("precision-4.json")],
            "rules": { "number-max-precision": 1 },
            "overrides": [{ "files": ["*.css"], "extends": [base.join("precision-8.json")] }]
        });
        let (config, _) = Config::from_json(own_rule_wins, &base).expect("loads");
        assert_eq!(
            primary(&config, &file, "number-max-precision"),
            serde_json::json!([1])
        );

        let override_rule_wins = serde_json::json!({
            "extends": [base.join("precision-4.json")],
            "rules": { "number-max-precision": 1 },
            "overrides": [{
                "files": ["*.css"],
                "extends": [base.join("precision-8.json")],
                "rules": { "number-max-precision": 2 }
            }]
        });
        let (config, _) = Config::from_json(override_rule_wins, &base).expect("loads");
        assert_eq!(
            primary(&config, &file, "number-max-precision"),
            serde_json::json!([2])
        );
    }

    #[test]
    fn override_extends_can_reference_a_config_with_its_own_overrides() {
        let dir = TempDir::new("extends-override-nested");
        dir.write(
            "simple-rule.json",
            r#"{ "rules": { "color-named": "always-where-possible" } }"#,
        );
        dir.write(
            "extending-simple-rule.json",
            r#"{ "extends": "./simple-rule.json",
                 "rules": { "block-no-empty": true },
                 "overrides": [{ "files": ["*.css"], "rules": { "color-named": "never" } }] }"#,
        );
        let path = dir.write(
            "extends-in-overrides.json",
            r#"{ "rules": {},
                 "overrides": [{
                     "files": ["*.css"],
                     "extends": "./extending-simple-rule.json"
                 }] }"#,
        );
        let (config, issues) = Config::from_file(&path).expect("loads");
        assert!(issues.is_empty(), "{issues:?}");
        let file = dir.0.join("style.css");
        assert_eq!(
            primary(&config, &file, "block-no-empty"),
            serde_json::json!([true])
        );
        assert_eq!(
            primary(&config, &file, "color-named"),
            serde_json::json!(["never"])
        );
    }

    #[test]
    fn root_own_rules_beat_overrides_from_extended_configs() {
        let dir = TempDir::new("extends-child-override");
        dir.write(
            "base.json",
            r#"{ "rules": { "length-zero-no-unit": true },
                 "overrides": [{ "files": ["*.css"], "rules": { "block-no-empty": null } }] }"#,
        );
        let path = dir.write(
            ".oxstylerc.json",
            r#"{ "extends": "./base.json",
                 "rules": { "block-no-empty": true } }"#,
        );
        let (config, issues) = Config::from_file(&path).expect("loads");
        assert!(issues.is_empty(), "{issues:?}");
        assert_eq!(
            primary(&config, &dir.0.join("style.css"), "block-no-empty"),
            serde_json::json!([true])
        );
    }

    #[test]
    fn standard_config_enables_the_standard_preset() {
        let config = Config::standard();
        assert!(config.rules.len() > 40);
        assert!(config.overrides.is_empty());
        assert!(config.ignore_files.is_empty());
    }

    #[test]
    fn from_json_str_reports_malformed_json_as_an_error() {
        assert!(Config::from_json_str("{").is_err());
    }

    #[test]
    #[should_panic(expected = "invalid test config")]
    fn from_json_str_panics_on_invalid_rule_configuration() {
        let _ = Config::from_json_str(r#"{ "rules": { "no-such-rule": true } }"#);
    }
}
