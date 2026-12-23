//! Typed domain errors shared by the CLI, Node API and LSP.
//!
//! Frontends switch on [`ErrorKind`] (or on the structured error variants) instead of
//! matching message text to choose an exit code, API status or diagnostic severity.

use std::{
    error::Error,
    fmt, io,
    path::{Path, PathBuf},
};

use crate::config::{ConfigError, ResolveError};

/// The message reported when `--formatter` names nothing known.
pub(crate) const INVALID_FORMATTER_OPTION_MESSAGE: &str = "You must use a valid formatter option: \"agent\", \"checkstyle\", \"compact\", \"github\", \"gitlab\", \"json\", \"junit\", \"sarif\", \"string\", \"tap\", \"unix\", \"verbose\" or a function";

/// The coarse domain of a failure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorKind {
    /// Invalid invocation or option shape.
    Usage,
    /// Configuration discovery, loading or validation.
    Config,
    /// Filesystem or environment I/O.
    Io,
    /// A lint-run failure that is not usage, config or I/O.
    Lint,
}

impl ErrorKind {
    /// Stable lower-case name for tests and diagnostics.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Usage => "usage",
            Self::Config => "config",
            Self::Io => "io",
            Self::Lint => "lint",
        }
    }
}

impl fmt::Display for ErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Invalid arguments or option values supplied to a run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UsageError {
    ConfigNotObject,
    ConflictingInput,
    MissingInput,
    InvalidResults,
    UnsupportedCustomSyntax(String),
    InvalidFixMode(String),
    /// A malformed path or glob; the message comes from the walker/glob parser.
    InvalidGlob(String),
    SuppressionFileNotFound,
}

impl fmt::Display for UsageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ConfigNotObject => f.write_str("config must be an object"),
            Self::ConflictingInput => f.write_str("Cannot use both `code` and `files` options"),
            Self::MissingInput => {
                f.write_str("You must pass stylelint a `files` glob or a `code` string")
            }
            Self::InvalidResults => f.write_str("results must be an array"),
            Self::UnsupportedCustomSyntax(name) => {
                write!(f, "Unsupported customSyntax: {name}")
            }
            Self::InvalidFixMode(mode) => write!(f, "Invalid fix mode: {mode}"),
            Self::InvalidGlob(message) => f.write_str(message),
            Self::SuppressionFileNotFound => f.write_str(
                "The suppressions file does not exist. Please run the command with \"--suppress\" or \"--suppress=<rule>\" to create it.",
            ),
        }
    }
}

/// Failures while discovering or loading configuration.
#[derive(Debug)]
pub enum ConfigFailure {
    /// Loading a file failed; the outer path is kept separately to preserve the
    /// `path: <ConfigError>` wording.
    Load {
        path: PathBuf,
        error: ConfigError,
    },
    /// An inline configuration could not be parsed.
    Inline(ConfigError),
    /// Ignore patterns from a config's `ignoreFiles` could not be compiled.
    IgnoreFiles(String),
    /// Reference files could not be resolved or parsed.
    ReferenceFiles(String),
    NoConfig {
        subject: PathBuf,
    },
}

impl fmt::Display for ConfigFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Load { path, error } => write!(f, "{}: {error}", path.display()),
            Self::Inline(error) => error.fmt(f),
            Self::IgnoreFiles(message) => f.write_str(message),
            Self::ReferenceFiles(message) => f.write_str(message),
            Self::NoConfig { subject } => {
                write!(f, "No configuration provided for {}", subject.display())
            }
        }
    }
}

impl From<ResolveError> for ConfigFailure {
    fn from(error: ResolveError) -> Self {
        match error {
            ResolveError::Load { path, error } => Self::Load { path, error },
            ResolveError::Inline(error) => Self::Inline(error),
            ResolveError::IgnoreFiles(message) => Self::IgnoreFiles(message),
            ResolveError::NoConfig { subject } => Self::NoConfig { subject },
        }
    }
}

impl From<ResolveError> for ProjectError {
    fn from(error: ResolveError) -> Self {
        Self::Config(error.into())
    }
}

/// Filesystem or environment I/O failures.
#[derive(Debug)]
pub enum IoError {
    File {
        path: PathBuf,
        source: io::Error,
    },
    Source {
        source: io::Error,
    },
    Message {
        path: Option<PathBuf>,
        message: String,
    },
}

impl IoError {
    #[must_use]
    pub fn from_io(path: &Path, source: io::Error) -> Self {
        Self::File {
            path: path.to_path_buf(),
            source,
        }
    }

    #[must_use]
    pub fn from_source(source: io::Error) -> Self {
        Self::Source { source }
    }

    #[must_use]
    pub fn message(path: Option<PathBuf>, message: impl Into<String>) -> Self {
        Self::Message {
            path,
            message: message.into(),
        }
    }
}

impl fmt::Display for IoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::File { path, source } => write!(f, "{}: {source}", path.display()),
            Self::Source { source } => source.fmt(f),
            Self::Message {
                path: Some(path),
                message,
            } => write!(f, "{}: {message}", path.display()),
            Self::Message {
                path: None,
                message,
            } => f.write_str(message),
        }
    }
}

impl Error for IoError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::File { source, .. } | Self::Source { source } => Some(source),
            Self::Message { .. } => None,
        }
    }
}

/// A bad `cacheStrategy` value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CacheError {
    UnsupportedStrategy(String),
}

impl fmt::Display for CacheError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedStrategy(other) => write!(
                f,
                "\"{other}\" cache strategy is unsupported. Specify either \"metadata\" or \"content\""
            ),
        }
    }
}

impl Error for CacheError {}

/// Failures of the lint run that are not usage, config or I/O failures.
#[derive(Debug)]
pub enum LintError {
    NoFilesMatched,
    InvalidCacheStrategy(CacheError),
    IgnoreMatcher(String),
    UnknownFormatter,
    Serialization(String),
    Suppressions(String),
}

impl fmt::Display for LintError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoFilesMatched => {
                f.write_str("No files matching the given paths or globs were found")
            }
            Self::InvalidCacheStrategy(error) => error.fmt(f),
            Self::IgnoreMatcher(message)
            | Self::Serialization(message)
            | Self::Suppressions(message) => f.write_str(message),
            Self::UnknownFormatter => f.write_str(INVALID_FORMATTER_OPTION_MESSAGE),
        }
    }
}

/// A failure that ends a run; frontends choose their presentation from [`Self::kind`].
#[derive(Debug)]
pub enum ProjectError {
    Usage(UsageError),
    Config(ConfigFailure),
    Io(IoError),
    Lint(LintError),
}

impl ProjectError {
    /// The domain family of this error.
    #[must_use]
    pub const fn kind(&self) -> ErrorKind {
        match self {
            Self::Usage(_) => ErrorKind::Usage,
            Self::Config(_) => ErrorKind::Config,
            Self::Io(_) => ErrorKind::Io,
            Self::Lint(_) => ErrorKind::Lint,
        }
    }

    #[must_use]
    pub fn io(path: &Path, error: io::Error) -> Self {
        Self::Io(IoError::from_io(path, error))
    }

    #[must_use]
    pub fn io_source(error: io::Error) -> Self {
        Self::Io(IoError::from_source(error))
    }

    #[must_use]
    pub fn no_config(subject: &Path) -> Self {
        Self::Config(ConfigFailure::NoConfig {
            subject: subject.to_path_buf(),
        })
    }
}

impl fmt::Display for ProjectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Usage(error) => error.fmt(f),
            Self::Config(error) => error.fmt(f),
            Self::Io(error) => error.fmt(f),
            Self::Lint(error) => error.fmt(f),
        }
    }
}

impl Error for ProjectError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Config(ConfigFailure::Load { error, .. }) => Some(error),
            Self::Config(ConfigFailure::Inline(error)) => Some(error),
            Self::Io(error) => Some(error),
            Self::Config(
                ConfigFailure::IgnoreFiles(_)
                | ConfigFailure::ReferenceFiles(_)
                | ConfigFailure::NoConfig { .. },
            )
            | Self::Usage(_)
            | Self::Lint(_) => None,
        }
    }
}

impl From<CacheError> for ProjectError {
    fn from(error: CacheError) -> Self {
        Self::Lint(LintError::InvalidCacheStrategy(error))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{ConfigError, ResolveError};

    #[test]
    fn kinds_cover_the_domain_taxonomy() {
        assert_eq!(ErrorKind::Usage.as_str(), "usage");
        assert_eq!(ErrorKind::Config.to_string(), "config");
        assert_eq!(ErrorKind::Io.as_str(), "io");
        assert_eq!(ErrorKind::Lint.to_string(), "lint");
        assert_eq!(
            ProjectError::Usage(UsageError::ConfigNotObject).kind(),
            ErrorKind::Usage
        );
        assert_eq!(
            ProjectError::Config(ConfigFailure::NoConfig {
                subject: PathBuf::from("a.css"),
            })
            .kind(),
            ErrorKind::Config
        );
        assert_eq!(
            ProjectError::io(Path::new("a.css"), io::Error::other("boom")).kind(),
            ErrorKind::Io
        );
        assert_eq!(
            ProjectError::Lint(LintError::NoFilesMatched).kind(),
            ErrorKind::Lint
        );
    }

    #[test]
    fn messages_and_sources_survive_the_typed_variants() {
        let config = ProjectError::Config(ConfigFailure::Load {
            path: PathBuf::from("a.json"),
            error: ConfigError::InlineNotAnObject,
        });
        assert_eq!(
            config.to_string(),
            "a.json: The inline configuration must be a JSON object"
        );
        assert!(config.source().is_some());

        let io_error = ProjectError::io(Path::new("a.css"), io::Error::other("boom"));
        assert_eq!(io_error.to_string(), "a.css: boom");
        assert!(io_error.source().is_some());

        let usage = ProjectError::Usage(UsageError::UnsupportedCustomSyntax("postcss-scss".into()));
        assert_eq!(usage.to_string(), "Unsupported customSyntax: postcss-scss");
        assert!(usage.source().is_none());

        let lint = ProjectError::Lint(LintError::InvalidCacheStrategy(
            CacheError::UnsupportedStrategy("foo".into()),
        ));
        assert_eq!(
            lint.to_string(),
            "\"foo\" cache strategy is unsupported. Specify either \"metadata\" or \"content\""
        );
        assert!(lint.source().is_none());
    }

    #[test]
    fn usage_error_display_covers_every_variant() {
        let cases = [
            (UsageError::ConfigNotObject, "config must be an object"),
            (
                UsageError::ConflictingInput,
                "Cannot use both `code` and `files` options",
            ),
            (
                UsageError::MissingInput,
                "You must pass stylelint a `files` glob or a `code` string",
            ),
            (UsageError::InvalidResults, "results must be an array"),
            (
                UsageError::UnsupportedCustomSyntax("x".into()),
                "Unsupported customSyntax: x",
            ),
            (
                UsageError::InvalidFixMode("y".into()),
                "Invalid fix mode: y",
            ),
            (UsageError::InvalidGlob("bad glob".into()), "bad glob"),
        ];
        for (error, expected) in cases {
            assert_eq!(error.to_string(), expected, "error: {error:?}");
        }
    }

    #[test]
    fn config_failure_display_and_resolve_error_conversion() {
        let inline = ConfigFailure::Inline(ConfigError::InlineNotAnObject);
        assert_eq!(
            inline.to_string(),
            "The inline configuration must be a JSON object"
        );
        let ignore = ConfigFailure::IgnoreFiles("bad ignore".into());
        assert_eq!(ignore.to_string(), "bad ignore");
        let no_config = ConfigFailure::NoConfig {
            subject: PathBuf::from("a.css"),
        };
        assert_eq!(no_config.to_string(), "No configuration provided for a.css");

        let resolve = ResolveError::IgnoreFiles("bad resolve ignore".into());
        let converted = ConfigFailure::from(resolve);
        assert!(
            matches!(converted, ConfigFailure::IgnoreFiles(ref msg) if msg == "bad resolve ignore")
        );
        assert_eq!(converted.to_string(), "bad resolve ignore");

        let resolve_load = ResolveError::Load {
            path: PathBuf::from("a.json"),
            error: ConfigError::InlineNotAnObject,
        };
        let project = ProjectError::from(resolve_load);
        assert_eq!(project.kind(), ErrorKind::Config);
        assert_eq!(
            project.to_string(),
            "a.json: The inline configuration must be a JSON object"
        );
        assert!(project.source().is_some());

        let resolve_no_config = ResolveError::NoConfig {
            subject: PathBuf::from("b.css"),
        };
        let project = ProjectError::from(resolve_no_config);
        assert_eq!(project.to_string(), "No configuration provided for b.css");
        assert!(project.source().is_none());
    }

    #[test]
    fn io_error_variants_and_sources() {
        let file = IoError::from_io(Path::new("a.css"), io::Error::other("boom"));
        assert_eq!(file.to_string(), "a.css: boom");
        assert!(file.source().is_some());

        let source_error = IoError::from_source(io::Error::other("env failed"));
        assert_eq!(source_error.to_string(), "env failed");
        assert!(source_error.source().is_some());

        let with_path = IoError::message(Some(PathBuf::from("dir")), "custom");
        assert_eq!(with_path.to_string(), "dir: custom");
        assert!(with_path.source().is_none());

        let without_path = IoError::message(None, "custom");
        assert_eq!(without_path.to_string(), "custom");
        assert!(without_path.source().is_none());
    }

    #[test]
    fn lint_error_display_and_project_helpers() {
        let cases = [
            (
                LintError::NoFilesMatched,
                "No files matching the given paths or globs were found",
            ),
            (
                LintError::UnknownFormatter,
                INVALID_FORMATTER_OPTION_MESSAGE,
            ),
            (
                LintError::IgnoreMatcher("bad matcher".into()),
                "bad matcher",
            ),
            (LintError::Serialization("bad json".into()), "bad json"),
            (
                LintError::InvalidCacheStrategy(CacheError::UnsupportedStrategy("z".into())),
                "\"z\" cache strategy is unsupported. Specify either \"metadata\" or \"content\"",
            ),
        ];
        for (error, expected) in cases {
            assert_eq!(error.to_string(), expected, "error: {error:?}");
        }

        let io_source = ProjectError::io_source(io::Error::other("os"));
        assert_eq!(io_source.kind(), ErrorKind::Io);
        assert_eq!(io_source.to_string(), "os");
        assert!(io_source.source().is_some());

        let no_config = ProjectError::no_config(Path::new("file.scss"));
        assert_eq!(no_config.kind(), ErrorKind::Config);
        assert_eq!(
            no_config.to_string(),
            "No configuration provided for file.scss"
        );
        assert!(no_config.source().is_none());

        let cache: ProjectError = CacheError::UnsupportedStrategy("legacy".into()).into();
        assert_eq!(cache.kind(), ErrorKind::Lint);
        assert!(cache.to_string().contains("legacy"));
        assert!(cache.source().is_none());

        let usage = ProjectError::Usage(UsageError::MissingInput);
        assert_eq!(
            usage.to_string(),
            "You must pass stylelint a `files` glob or a `code` string"
        );
    }
}
