use std::{
    fs,
    panic::{AssertUnwindSafe, catch_unwind},
    path::{Path, PathBuf},
    sync::Arc,
};

use globset::{GlobBuilder, GlobMatcher};
use ignore::WalkBuilder;
use oxc_css_parser::{Allocator, ParserBuilder, Syntax, ast::Stylesheet};

use super::{
    ConfigFailure, ProjectError,
    file_kind::{FileKind, syntax_from_name},
    runner::embedded_reference_sections,
};
use crate::{
    config::{ReferenceFileEntry, ReferenceLoader, ResolvedConfig},
    lint::ReferenceRoots,
};

const INVALID_ENTRY: &str = "Every entry in the \"referenceFiles\" configuration property must be a string or an object with a \"files\" property, e.g. { \"referenceFiles\": [\"tokens.css\"] }.";

struct ReferenceFailure {
    message: String,
}

impl ReferenceFailure {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

pub(crate) fn load_reference_roots(
    resolved: &ResolvedConfig,
) -> Result<Arc<ReferenceRoots>, ProjectError> {
    if let Some(roots) = resolved.reference_roots() {
        return Ok(roots);
    }
    let mut builder = RootBuilder::default();
    for entry in &resolved.reference_files {
        builder
            .add_entry(entry)
            .map_err(|error| ProjectError::Config(ConfigFailure::ReferenceFiles(error.message)))?;
    }
    let roots = Arc::new(builder.finish());
    resolved.cache_reference_roots(Arc::clone(&roots));
    Ok(roots)
}

#[derive(Default)]
struct RootBuilder {
    sources: Vec<String>,
    files: Vec<PathBuf>,
}

impl RootBuilder {
    fn add_entry(&mut self, entry: &ReferenceFileEntry) -> Result<(), ReferenceFailure> {
        let Some(patterns) = &entry.files else {
            return Err(ReferenceFailure::new(INVALID_ENTRY));
        };
        if patterns.is_empty() {
            return Err(ReferenceFailure::new(INVALID_ENTRY));
        }
        let matched = expand_reference_files(patterns)?;
        let loader = reference_loader(entry.loader.as_ref())?;
        let target = reference_target(entry.custom_syntax.as_deref())?;
        for file in matched {
            let mut text = fs::read_to_string(&file).map_err(|error| {
                ReferenceFailure::new(format!(
                    "Failed to parse reference file \"{}\": {error}",
                    file.display()
                ))
            })?;
            let mut dependency_files = Vec::new();
            if loader == Some(ReferenceLoaderKind::PostcssImport) {
                text = inline_imports(&text, &file, &mut dependency_files, 0)?;
            }
            self.files.push(file.clone());
            self.files.extend(dependency_files);
            match target {
                ReferenceTarget::Root(syntax) => {
                    validate_reference_source(&text, syntax, &file)?;
                    self.sources.push(text);
                }
                ReferenceTarget::Embedded(kind, syntax) => {
                    for (section, section_syntax) in
                        embedded_reference_sections(&text, kind, syntax)
                    {
                        validate_reference_source(section, section_syntax, &file)?;
                        self.sources.push(section.to_owned());
                    }
                }
            }
        }
        Ok(())
    }

    fn finish(self) -> ReferenceRoots {
        ReferenceRoots::new(self.sources, self.files)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ReferenceLoaderKind {
    PostcssImport,
}

enum ReferenceTarget {
    Root(Syntax),
    Embedded(FileKind, Syntax),
}

fn reference_target(custom_syntax: Option<&str>) -> Result<ReferenceTarget, ReferenceFailure> {
    match custom_syntax {
        None => Ok(ReferenceTarget::Root(Syntax::Css)),
        Some("postcss-html") => Ok(ReferenceTarget::Embedded(FileKind::Html, Syntax::Css)),
        Some(name) => syntax_from_name(name)
            .map(ReferenceTarget::Root)
            .ok_or_else(|| ReferenceFailure::new(format!("Could not find \"{name}\""))),
    }
}

fn reference_loader(
    loader: Option<&ReferenceLoader>,
) -> Result<Option<ReferenceLoaderKind>, ReferenceFailure> {
    match loader {
        None => Ok(None),
        Some(ReferenceLoader::Name(name))
            if name == "postcss-import"
                || name.ends_with("/postcss-import")
                || name.ends_with("\\postcss-import") =>
        {
            Ok(Some(ReferenceLoaderKind::PostcssImport))
        }
        Some(ReferenceLoader::Name(name)) => {
            Err(ReferenceFailure::new(format!("Could not find \"{name}\"")))
        }
        Some(ReferenceLoader::Unsupported) => Err(ReferenceFailure::new(
            "Loader must be a string or a PostCSS plugin",
        )),
    }
}

fn validate_reference_source(
    source: &str,
    syntax: Syntax,
    file: &Path,
) -> Result<(), ReferenceFailure> {
    let source = source.strip_prefix('\u{feff}').unwrap_or(source);
    let allocator = Allocator::default();
    let mut parser = ParserBuilder::new(&allocator, source)
        .syntax(syntax)
        .comments()
        .build();
    let parsed = catch_unwind(AssertUnwindSafe(|| parser.parse::<Stylesheet>()));
    let failure = match parsed {
        Ok(Ok(_)) => parser
            .recoverable_errors()
            .iter()
            .find(|error| {
                matches!(
                    error.kind,
                    oxc_css_parser::error::ErrorKind::EofInBlock
                        | oxc_css_parser::error::ErrorKind::UnterminatedString
                        | oxc_css_parser::error::ErrorKind::BadString
                        | oxc_css_parser::error::ErrorKind::UnclosedParen
                )
            })
            .map(|error| error.kind.to_string()),
        Ok(Err(error)) => Some(error.kind.to_string()),
        Err(_) => Some("syntax error".to_owned()),
    };
    match failure {
        None => Ok(()),
        Some(message) => Err(ReferenceFailure::new(format!(
            "Failed to parse reference file \"{}\": {message}",
            file.display()
        ))),
    }
}

struct CompiledPattern {
    matcher: GlobMatcher,
    root: PathBuf,
    pattern: String,
}

fn has_glob_meta(text: &str) -> bool {
    text.bytes()
        .any(|byte| matches!(byte, b'*' | b'?' | b'[' | b']' | b'{' | b'}'))
}

fn to_glob_string(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn compile_pattern(pattern: &Path) -> Result<CompiledPattern, ReferenceFailure> {
    let full = to_glob_string(pattern);
    let matcher = GlobBuilder::new(&full)
        .literal_separator(true)
        .backslash_escape(false)
        .case_insensitive(cfg!(windows))
        .build()
        .map_err(|error| ReferenceFailure::new(format!("Invalid referenceFiles glob: {error}")))?
        .compile_matcher();
    let mut root = PathBuf::new();
    for component in pattern.components() {
        let text = component.as_os_str().to_string_lossy();
        if has_glob_meta(&text) {
            break;
        }
        root.push(component.as_os_str());
    }
    if root.as_os_str().is_empty() {
        root.push(".");
    }
    Ok(CompiledPattern {
        matcher,
        root,
        pattern: full,
    })
}

#[allow(clippy::filetype_is_file)]
fn expand_reference_files(patterns: &[PathBuf]) -> Result<Vec<PathBuf>, ReferenceFailure> {
    let mut positives = Vec::new();
    let mut negatives = Vec::new();
    for pattern in patterns {
        let text = to_glob_string(pattern);
        let (negated, actual) = match text.strip_prefix('!') {
            Some(rest) => (true, rest),
            None => (false, text.as_str()),
        };
        let compiled = compile_pattern(Path::new(actual))?;
        if negated {
            negatives.push(compiled.matcher);
        } else {
            positives.push(compiled);
        }
    }
    let mut matched = Vec::new();
    for compiled in &positives {
        let mut current = Vec::new();
        if has_glob_meta(&compiled.pattern) {
            let walker = WalkBuilder::new(&compiled.root)
                .hidden(false)
                .git_ignore(false)
                .git_global(false)
                .git_exclude(false)
                .ignore(false)
                .parents(false)
                .require_git(false)
                .follow_links(false)
                .build();
            for entry in walker.flatten() {
                if !entry.file_type().is_some_and(|kind| kind.is_file()) {
                    continue;
                }
                let path = entry.path();
                let candidate = to_glob_string(path);
                if compiled.matcher.is_match(&candidate) {
                    current.push(path.to_path_buf());
                }
            }
        } else {
            let path = PathBuf::from(&compiled.pattern);
            if path.is_file() {
                current.push(path);
            }
        }
        current.sort();
        for path in current {
            if !negatives
                .iter()
                .any(|matcher| matcher.is_match(to_glob_string(&path)))
                && !matched.contains(&path)
            {
                matched.push(path);
            }
        }
    }
    if matched.is_empty() {
        let joined = patterns
            .iter()
            .map(|pattern| pattern.to_string_lossy())
            .collect::<Vec<_>>()
            .join(", ");
        return Err(ReferenceFailure::new(format!(
            "No files matching the pattern \"{joined}\" were found."
        )));
    }
    Ok(matched)
}

fn inline_imports(
    source: &str,
    file: &Path,
    files: &mut Vec<PathBuf>,
    depth: usize,
) -> Result<String, ReferenceFailure> {
    if depth > 32 {
        return Err(ReferenceFailure::new(format!(
            "Failed to parse reference file \"{}\": import depth exceeded",
            file.display()
        )));
    }
    let bytes = source.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len);
    let mut i = 0usize;
    while i < len {
        if bytes[i] == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            let end = crate::utils::text::skip_comment(bytes, i);
            out.push_str(&source[i..end]);
            i = end;
            continue;
        }
        if matches!(bytes[i], b'"' | b'\'') {
            let end = crate::utils::text::skip_quoted(bytes, i);
            out.push_str(&source[i..end]);
            i = end;
            continue;
        }
        if bytes[i] == b'@' && is_import_at_word(bytes, i) {
            let end = import_statement_end(bytes, i + 7);
            let params = source[i + 7..end].trim();
            if let Some(spec) = local_import_path(params) {
                let imported = resolve_import_path(file, &spec);
                let nested = fs::read_to_string(&imported).map_err(|error| {
                    ReferenceFailure::new(format!(
                        "Failed to parse reference file \"{}\": {error}",
                        imported.display()
                    ))
                })?;
                files.push(imported.clone());
                let expanded = inline_imports(&nested, &imported, files, depth + 1)?;
                out.push_str(&expanded);
                if !expanded.ends_with('\n') {
                    out.push('\n');
                }
                i = if end < len { end + 1 } else { len };
                continue;
            }
            out.push_str(&source[i..end]);
            i = end;
            continue;
        }
        let ch = source[i..].chars().next().unwrap_or('\0');
        let width = ch.len_utf8();
        out.push_str(&source[i..i + width]);
        i += width;
    }
    Ok(out)
}

fn is_import_at_word(bytes: &[u8], at: usize) -> bool {
    let Some(word) = bytes.get(at + 1..at + 7) else {
        return false;
    };
    if !word.eq_ignore_ascii_case(b"import") {
        return false;
    }
    !bytes
        .get(at + 7)
        .is_some_and(|byte| byte.is_ascii_alphanumeric() || matches!(*byte, b'-' | b'_' | b'\\'))
}

fn import_statement_end(bytes: &[u8], from: usize) -> usize {
    let len = bytes.len();
    let mut i = from;
    let mut parens = 0usize;
    while i < len {
        if bytes[i] == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            i = crate::utils::text::skip_comment(bytes, i);
            continue;
        }
        if matches!(bytes[i], b'"' | b'\'') {
            i = crate::utils::text::skip_quoted(bytes, i);
            continue;
        }
        match bytes[i] {
            b'(' => parens += 1,
            b')' => parens = parens.saturating_sub(1),
            b';' if parens == 0 => return i,
            _ => {}
        }
        i += 1;
    }
    len
}

fn local_import_path(params: &str) -> Option<String> {
    let trimmed = params.trim_start();
    let lower = trimmed.get(..4).unwrap_or("").to_ascii_lowercase();
    let raw = if lower == "url(" {
        let rest = &trimmed[4..];
        let close = rest.find(')')?;
        rest[..close].trim()
    } else if matches!(trimmed.as_bytes().first(), Some(b'"' | b'\'')) {
        let bytes = trimmed.as_bytes();
        let quote = bytes[0];
        let mut end = 1usize;
        while end < bytes.len() && bytes[end] != quote {
            if bytes[end] == b'\\' {
                end += 1;
            }
            end += 1;
        }
        if end >= bytes.len() {
            return None;
        }
        &trimmed[1..end]
    } else {
        trimmed
            .split(|ch: char| ch.is_ascii_whitespace() || ch == ';')
            .next()?
    };
    let raw = raw.trim().trim_matches('"').trim_matches('\'');
    if raw.is_empty()
        || raw.starts_with("http://")
        || raw.starts_with("https://")
        || raw.starts_with("//")
        || raw.starts_with("data:")
    {
        return None;
    }
    Some(raw.to_owned())
}

fn resolve_import_path(file: &Path, spec: &str) -> PathBuf {
    let raw = Path::new(spec);
    if raw.is_absolute() {
        raw.to_path_buf()
    } else {
        file.parent().unwrap_or_else(|| Path::new(".")).join(raw)
    }
}
