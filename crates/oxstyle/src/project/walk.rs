//! File discovery: path/glob resolution, ignore matching, directory walking.

use cow_utils::CowUtils;

use std::{
    collections::BTreeSet,
    fs, io,
    path::{Component, Path, PathBuf},
};

use globset::{GlobBuilder, GlobMatcher};
use ignore::{WalkBuilder, gitignore::GitignoreBuilder};
use regex::Regex;

pub(crate) use ignore::gitignore::Gitignore;

use super::file_kind::FileKind;

/// File-globbing options mirroring Stylelint's `globbyOptions`.
#[derive(Clone, Debug)]
pub struct GlobOptions {
    pub brace_expansion: bool,
    pub case_sensitive_match: bool,
    pub dot: bool,
    pub extglob: bool,
    pub follow_symbolic_links: bool,
    pub ignore: Vec<String>,
}

impl Default for GlobOptions {
    fn default() -> Self {
        Self {
            brace_expansion: true,
            case_sensitive_match: true,
            dot: false,
            extglob: true,
            follow_symbolic_links: true,
            ignore: Vec::new(),
        }
    }
}

/// Why file discovery failed.
#[derive(Debug)]
pub(crate) enum WalkError {
    /// A path or glob from the command line is malformed.
    Usage(String),
    /// Nothing matched the inputs and empty input was not allowed.
    NoFilesMatched,
    Io {
        path: PathBuf,
        source: io::Error,
    },
    IoMessage {
        path: Option<PathBuf>,
        message: String,
    },
}

fn is_lintable(path: &Path) -> bool {
    FileKind::from_path(path).is_some()
}

/// `path` made absolute against `cwd`, with `..` resolved lexically.
pub(crate) fn absolute(cwd: &Path, path: &Path) -> PathBuf {
    let mut result = PathBuf::new();
    for component in cwd.join(path).components() {
        if component == Component::ParentDir {
            result.pop();
        } else {
            result.push(component.as_os_str());
        }
    }
    result
}

/// Builds a Git-ignore matcher rooted at `base` from ignore files (missing ones are
/// skipped) and extra patterns.
pub(crate) fn ignore_matcher(
    base: &Path,
    files: &[PathBuf],
    patterns: &[String],
) -> Result<Gitignore, String> {
    let mut builder = GitignoreBuilder::new(base);
    for path in files {
        let path = base.join(path);
        if path.try_exists().map_err(|error| error.to_string())?
            && let Some(error) = builder.add(&path)
        {
            return Err(error.to_string());
        }
    }
    for pattern in patterns {
        builder
            .add_line(None, pattern)
            .map_err(|error| error.to_string())?;
    }
    builder.build().map_err(|error| error.to_string())
}

// Gitignore patterns are rooted at `ignorer.path()`, so strip the base before
// matching; a match on any parent directory ignores the file too.
pub(crate) fn ignored_by(ignorer: &Gitignore, path: &Path) -> bool {
    path.strip_prefix(ignorer.path()).is_ok_and(|relative| {
        ignorer
            .matched_path_or_any_parents(relative, false)
            .is_ignore()
    })
}

// `node_modules` matches only as a whole path component, not a substring.
pub(crate) fn default_ignored(path: &Path) -> bool {
    path.components()
        .any(|part| part.as_os_str() == "node_modules")
}

/// A compiled input pattern: globset for ordinary patterns and regex for extglobs.
enum PatternMatcher {
    Glob(GlobMatcher),
    Regex(Regex),
}

impl PatternMatcher {
    fn is_match(&self, path: &Path) -> bool {
        match self {
            Self::Glob(matcher) => matcher.is_match(path),
            Self::Regex(regex) => {
                let normalized = path.to_string_lossy().replace('\\', "/");
                regex.is_match(&normalized)
            }
        }
    }
}

/// An input path split into the longest glob-free directory prefix and a glob for the rest.
struct FilePattern {
    root: PathBuf,
    matcher: Option<PatternMatcher>,
    max_depth: Option<usize>,
}

fn has_extglob(pattern: &str) -> bool {
    let bytes = pattern.as_bytes();
    let mut i = 0usize;
    let mut in_class = false;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            b'[' => {
                in_class = true;
                i += 1;
            }
            b']' => {
                in_class = false;
                i += 1;
            }
            b'+' | b'*' | b'?' | b'@' | b'!' if !in_class && bytes.get(i + 1) == Some(&b'(') => {
                return true;
            }
            _ => i += 1,
        }
    }
    false
}

fn has_glob_meta(text: &str, options: &GlobOptions) -> bool {
    text.contains(['*', '?', '['])
        || (options.brace_expansion && text.contains('{'))
        || (options.extglob
            && ["+(", "*(", "?(", "@(", "!("]
                .iter()
                .any(|prefix| text.contains(prefix)))
}

fn escape_disabled_braces(pattern: &str) -> String {
    let mut out = String::with_capacity(pattern.len());
    for ch in pattern.chars() {
        match ch {
            '{' => out.push_str("[{]"),
            '}' => out.push_str("[}]"),
            _ => out.push(ch),
        }
    }
    out
}

fn push_regex_literal(out: &mut String, ch: char) {
    if matches!(
        ch,
        '\\' | '.' | '+' | '*' | '?' | '(' | ')' | '|' | '[' | ']' | '{' | '}' | '^' | '$'
    ) {
        out.push('\\');
    }
    out.push(ch);
}

struct GlobTranslator<'a> {
    chars: Vec<char>,
    pos: usize,
    options: &'a GlobOptions,
}

impl<'a> GlobTranslator<'a> {
    fn new(source: &'a str, options: &'a GlobOptions) -> Self {
        Self {
            chars: source.chars().collect(),
            pos: 0,
            options,
        }
    }

    fn translate(mut self) -> Result<String, String> {
        let mut out = String::new();
        if !self.options.case_sensitive_match {
            out.push_str("(?i)");
        }
        out.push('^');
        self.sequence(&mut out, None)?;
        out.push('$');
        Ok(out)
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn next(&mut self) -> Option<char> {
        let ch = self.peek()?;
        self.pos += 1;
        Some(ch)
    }

    fn sequence(&mut self, out: &mut String, stop: Option<&[char]>) -> Result<(), String> {
        while let Some(ch) = self.peek() {
            if stop.is_some_and(|stop| stop.contains(&ch)) {
                self.pos += 1;
                return Ok(());
            }
            match ch {
                '|' if stop == Some(&[')'][..]) => {
                    self.pos += 1;
                    out.push('|');
                }
                '\\' => {
                    self.pos += 1;
                    if let Some(escaped) = self.next() {
                        push_regex_literal(out, escaped);
                    }
                }
                '*' => {
                    self.pos += 1;
                    if self.peek() == Some('*') {
                        self.pos += 1;
                        if self.peek() == Some('/') {
                            self.pos += 1;
                            out.push_str("(?:.*/)?");
                        } else {
                            out.push_str(".*");
                        }
                    } else if self.peek() == Some('(') && self.options.extglob {
                        self.pos += 1;
                        out.push_str("(?:");
                        self.sequence(out, Some(&[')']))?;
                        out.push_str(")*");
                    } else {
                        out.push_str("[^/]*");
                    }
                }
                '?' => {
                    self.pos += 1;
                    if self.peek() == Some('(') && self.options.extglob {
                        self.pos += 1;
                        out.push_str("(?:");
                        self.sequence(out, Some(&[')']))?;
                        out.push_str(")?");
                    } else {
                        out.push_str("[^/]");
                    }
                }
                '+' | '@' | '!' if self.peek_after() == Some('(') && self.options.extglob => {
                    let op = self.next().unwrap_or_default();
                    self.pos += 1;
                    if op == '!' {
                        out.push_str("(?!(?:");
                        self.sequence(out, Some(&[')']))?;
                        out.push_str(")(?:/|$))[^/]*");
                    } else {
                        out.push_str("(?:");
                        self.sequence(out, Some(&[')']))?;
                        out.push_str(if op == '+' { ")+" } else { ")" });
                    }
                }
                '[' => {
                    self.pos += 1;
                    out.push('[');
                    if self.peek() == Some('!') {
                        self.pos += 1;
                        out.push('^');
                    }
                    while let Some(c) = self.next() {
                        if c == ']' {
                            out.push(']');
                            break;
                        }
                        if c == '\\' {
                            if let Some(escaped) = self.next() {
                                push_regex_literal(out, escaped);
                            }
                        } else {
                            out.push(c);
                        }
                    }
                }
                '{' if self.options.brace_expansion => {
                    self.pos += 1;
                    out.push_str("(?:");
                    loop {
                        self.sequence(out, Some(&[',', '}']))?;
                        match self.chars.get(self.pos.saturating_sub(1)).copied() {
                            Some(',') => out.push('|'),
                            Some('}') => break,
                            _ => return Err("unclosed brace expansion".to_owned()),
                        }
                    }
                    out.push(')');
                }
                _ => {
                    self.pos += 1;
                    push_regex_literal(out, ch);
                }
            }
        }
        if stop.is_some() {
            return Err("unclosed group".to_owned());
        }
        Ok(())
    }

    fn peek_after(&self) -> Option<char> {
        self.chars.get(self.pos + 1).copied()
    }
}

fn compile_extglob_regex(pattern: &str, options: &GlobOptions) -> Result<Regex, String> {
    let translated = GlobTranslator::new(pattern, options)
        .translate()
        .map_err(|error| format!("Invalid glob: {error}"))?;
    Regex::new(&translated).map_err(|error| format!("Invalid glob: {error}"))
}

impl FilePattern {
    /// Splits an input into a literal directory root and a compiled glob suffix.
    ///
    /// Existing paths are treated literally. Otherwise the longest prefix without
    /// glob characters becomes the walk root; a non-`**` suffix also bounds
    /// `max_depth` so the walk does not descend deeper than the pattern can match.
    fn new(path: PathBuf, options: &GlobOptions) -> Result<Self, WalkError> {
        if path.exists() {
            return Ok(Self {
                root: path,
                matcher: None,
                max_depth: None,
            });
        }
        let mut parts = path.components().peekable();
        let mut root = PathBuf::new();
        while let Some(part) = parts.next_if(|part| {
            !part
                .as_os_str()
                .to_str()
                .is_some_and(|s| has_glob_meta(s, options) || (!cfg!(windows) && s.contains('\\')))
        }) {
            root.push(part.as_os_str());
        }
        let depth = parts.clone().count();
        let suffix: PathBuf = parts.collect();
        if depth == 0 {
            return Ok(Self {
                root,
                matcher: None,
                max_depth: None,
            });
        }
        let pattern = suffix
            .to_str()
            .ok_or_else(|| WalkError::Usage(format!("Invalid glob: {}", path.display())))?;
        // Normalize Windows separators before compiling; backslash escapes only
        // apply on POSIX where `\` is not a path separator.
        let pattern = if cfg!(windows) {
            pattern.cow_replace('\\', "/").into_owned()
        } else {
            pattern.to_owned()
        };
        let matcher = if options.extglob && has_extglob(&pattern) {
            PatternMatcher::Regex(
                compile_extglob_regex(&pattern, options).map_err(WalkError::Usage)?,
            )
        } else {
            let compiled_pattern = if options.brace_expansion {
                pattern.clone()
            } else {
                escape_disabled_braces(&pattern)
            };
            let glob = GlobBuilder::new(&compiled_pattern)
                .literal_separator(true)
                .case_insensitive(!options.case_sensitive_match)
                .backslash_escape(!cfg!(windows))
                .build()
                .map_err(|error| WalkError::Usage(error.to_string()))?;
            PatternMatcher::Glob(glob.compile_matcher())
        };
        Ok(Self {
            root,
            matcher: Some(matcher),
            max_depth: (!pattern.contains("**")).then_some(depth),
        })
    }

    fn matches(&self, path: &Path) -> bool {
        path.strip_prefix(&self.root).is_ok_and(|relative| {
            self.matcher
                .as_ref()
                .is_none_or(|matcher| matcher.is_match(relative))
        })
    }
}

/// Expands the command-line inputs (files, directories, globs, `!`-excludes) into the
/// sorted set of files to lint.
///
/// A bare directory is filtered by extension. Explicit files and glob matches are taken
/// as written. Directories named `node_modules` are skipped when `use_default_ignores`
/// is set; `.git` is always skipped.
pub(crate) fn resolve_files(
    paths: &[PathBuf],
    cwd: &Path,
    ignored: &Gitignore,
    use_default_ignores: bool,
    allow_empty_input: bool,
    glob_options: &GlobOptions,
) -> Result<BTreeSet<PathBuf>, WalkError> {
    let mut files = BTreeSet::new();
    let mut excludes = Vec::new();
    let mut glob_ignores = Vec::with_capacity(glob_options.ignore.len());
    for pattern in &glob_options.ignore {
        glob_ignores.push(FilePattern::new(
            absolute(cwd, Path::new(pattern)),
            glob_options,
        )?);
    }

    for input in paths {
        let path = absolute(cwd, input);
        // A `!pattern` excludes matches, but only when it is not an existing
        // path; a file literally named `!foo.css` remains a valid input.
        if let Some(exclude) = input.to_str().and_then(|value| value.strip_prefix('!'))
            && !path.exists()
        {
            excludes.push(FilePattern::new(
                absolute(cwd, Path::new(exclude)),
                glob_options,
            )?);
            continue;
        }
        let pattern = FilePattern::new(path, glob_options)?;
        if use_default_ignores && default_ignored(&pattern.root) {
            continue;
        }
        // Missing paths and paths traversing a file (`NotADirectory`) match
        // nothing; other I/O errors are reported instead of dropping the input.
        let metadata = match fs::metadata(&pattern.root) {
            Ok(metadata) => metadata,
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
                ) =>
            {
                continue;
            }
            Err(error) => {
                return Err(WalkError::Io {
                    path: pattern.root,
                    source: error,
                });
            }
        };
        if metadata.is_file() {
            if pattern.matcher.is_none() {
                files.insert(pattern.root);
            }
        } else if metadata.is_dir() {
            walk_directory(&pattern, use_default_ignores, glob_options, &mut files)?;
        }
    }

    files.retain(|path| {
        !ignored_by(ignored, path)
            && !excludes.iter().any(|exclude| exclude.matches(path))
            && !glob_ignores.iter().any(|pattern| pattern.matches(path))
    });

    if files.is_empty() && !allow_empty_input {
        return Err(WalkError::NoFilesMatched);
    }
    Ok(files)
}

fn walk_directory(
    pattern: &FilePattern,
    use_default_ignores: bool,
    glob_options: &GlobOptions,
    files: &mut BTreeSet<PathBuf>,
) -> Result<(), WalkError> {
    // A bare directory means "every stylesheet below it"; a glob is taken as written.
    let by_extension = pattern.matcher.is_none();
    let walk = WalkBuilder::new(&pattern.root)
        .standard_filters(false)
        .hidden(!glob_options.dot)
        .follow_links(glob_options.follow_symbolic_links)
        .max_depth(pattern.max_depth)
        .filter_entry(move |entry| {
            let name = entry.file_name();
            name != ".git" && !(use_default_ignores && name == "node_modules")
        })
        .build();
    for entry in walk {
        let entry = entry.map_err(|error| WalkError::IoMessage {
            path: None,
            message: error.to_string(),
        })?;
        // The file type comes from the directory listing; only symlinks need a `stat`.
        let is_file = match entry.file_type() {
            Some(kind) if kind.is_symlink() => {
                glob_options.follow_symbolic_links && entry.path().is_file()
            }
            Some(kind) if !kind.is_dir() => true,
            _ => false,
        };
        if is_file && pattern.matches(entry.path()) && (!by_extension || is_lintable(entry.path()))
        {
            files.insert(entry.into_path());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("oxstyle-walk-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).expect("create temp dir");
            Self(dir)
        }

        fn touch(&self, relative: &str) {
            let path = self.0.join(relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "").unwrap();
        }

        /// Resolves `inputs` (relative to the directory) and returns slash-separated
        /// paths relative to it.
        fn resolve(&self, inputs: &[&str]) -> Vec<String> {
            let paths: Vec<PathBuf> = inputs.iter().map(PathBuf::from).collect();
            let files = resolve_files(
                &paths,
                &self.0,
                &Gitignore::empty(),
                true,
                true,
                &GlobOptions::default(),
            )
            .unwrap();
            files
                .iter()
                .map(|path| {
                    path.strip_prefix(&self.0)
                        .unwrap()
                        .to_string_lossy()
                        .cow_replace('\\', "/")
                        .into_owned()
                })
                .collect()
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn node_modules_is_detected_as_a_path_component() {
        assert!(default_ignored(Path::new("a/node_modules/b.css")));
        assert!(!default_ignored(Path::new("a/my_node_modules/b.css")));
    }

    #[test]
    fn absolute_resolves_parent_components() {
        let joined = absolute(Path::new("/p/q"), Path::new("../r/a.css"));
        assert!(joined.ends_with(Path::new("p").join("r").join("a.css")));
    }

    #[test]
    fn directories_are_walked_by_extension_and_honor_dot() {
        let dir = TempDir::new("walk");
        for file in [
            "a.css",
            "b.txt",
            ".hidden/c.scss",
            "node_modules/d.css",
            ".git/e.css",
            "sub/f.less",
        ] {
            dir.touch(file);
        }
        assert_eq!(dir.resolve(&["."]), ["a.css", "sub/f.less"]);
        let hidden = resolve_files(
            &[PathBuf::from(".")],
            &dir.0,
            &Gitignore::empty(),
            true,
            true,
            &GlobOptions {
                dot: true,
                ..GlobOptions::default()
            },
        )
        .unwrap();
        let relative: Vec<String> = hidden
            .iter()
            .map(|path| {
                path.strip_prefix(&dir.0)
                    .unwrap()
                    .to_string_lossy()
                    .cow_replace('\\', "/")
                    .into_owned()
            })
            .collect();
        assert_eq!(relative, [".hidden/c.scss", "a.css", "sub/f.less"]);
    }

    #[test]
    fn explicit_files_are_kept_whatever_their_extension() {
        let dir = TempDir::new("explicit");
        dir.touch("notes.txt");
        assert_eq!(dir.resolve(&["notes.txt"]), ["notes.txt"]);
    }

    #[test]
    fn globs_are_not_filtered_by_extension() {
        let dir = TempDir::new("glob");
        for file in ["a.css", "b.txt", "deep/c.txt"] {
            dir.touch(file);
        }
        assert_eq!(dir.resolve(&["*.txt"]), ["b.txt"]);
    }

    #[test]
    fn exclusion_patterns_remove_matches() {
        let dir = TempDir::new("exclude");
        for file in ["a.css", "b.css"] {
            dir.touch(file);
        }
        assert_eq!(dir.resolve(&[".", "!b.css"]), ["a.css"]);
    }

    #[test]
    fn globby_options_change_pattern_matching() {
        let dir = TempDir::new("globby-options");
        for file in [
            "a.css",
            "b.scss",
            "styles.scss",
            "glob-plus/entry.css",
            "UP.CSS",
        ] {
            dir.touch(file);
        }
        let resolve = |inputs: &[&str], options: &GlobOptions| -> Vec<String> {
            let paths: Vec<PathBuf> = inputs.iter().map(PathBuf::from).collect();
            resolve_files(&paths, &dir.0, &Gitignore::empty(), true, true, options)
                .unwrap()
                .iter()
                .map(|path| {
                    path.strip_prefix(&dir.0)
                        .unwrap()
                        .to_string_lossy()
                        .cow_replace('\\', "/")
                        .into_owned()
                })
                .collect()
        };
        assert_eq!(
            resolve(&["*.{css,scss}"], &GlobOptions::default()),
            ["a.css", "b.scss", "styles.scss"]
        );
        assert_eq!(
            resolve(
                &["*.{css,scss}"],
                &GlobOptions {
                    brace_expansion: false,
                    ..GlobOptions::default()
                }
            ),
            Vec::<String>::new()
        );
        assert_eq!(
            resolve(&["*.+(s|c)ss"], &GlobOptions::default()),
            ["a.css", "b.scss", "styles.scss"]
        );
        assert_eq!(
            resolve(
                &["*.+(s|c)ss"],
                &GlobOptions {
                    extglob: false,
                    ..GlobOptions::default()
                }
            ),
            Vec::<String>::new()
        );
        assert_eq!(
            resolve(&["+(g)lob-plus/*.css"], &GlobOptions::default()),
            ["glob-plus/entry.css"]
        );
        assert_eq!(
            resolve(
                &["*.css"],
                &GlobOptions {
                    case_sensitive_match: false,
                    ..GlobOptions::default()
                }
            ),
            ["UP.CSS", "a.css"]
        );
        assert_eq!(
            resolve(
                &["*.css"],
                &GlobOptions {
                    ignore: vec!["UP.CSS".into()],
                    ..GlobOptions::default()
                }
            ),
            ["a.css"]
        );
        assert_eq!(
            resolve(
                &["*.*"],
                &GlobOptions {
                    ignore: vec!["*.css".into()],
                    ..GlobOptions::default()
                }
            ),
            ["UP.CSS", "b.scss", "styles.scss"]
        );
    }

    #[test]
    fn nothing_matched_is_an_error_unless_allowed() {
        let dir = TempDir::new("empty");
        let paths = [PathBuf::from("none")];
        let options = GlobOptions::default();
        let strict = resolve_files(&paths, &dir.0, &Gitignore::empty(), true, false, &options);
        assert!(matches!(strict, Err(WalkError::NoFilesMatched)));
        let lenient = resolve_files(&paths, &dir.0, &Gitignore::empty(), true, true, &options);
        assert!(lenient.unwrap().is_empty());
    }
}
