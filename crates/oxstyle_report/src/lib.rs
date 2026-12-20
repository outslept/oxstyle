//! Stylelint-compatible result model and report formatters.
//!
//! The frontends build [`Report`] from engine results (or from arbitrary JSON for
//! the Node formatter API) and call [`Report::render`].

mod format;
mod formatters;
mod presentation;
mod result;

pub use format::color_enabled;
pub use oxstyle::Formatter;
pub use presentation::{ColorChoice, Terminal};
pub use result::{
    Deprecation, Fixable, FixedRule, InvalidOptionWarning, LintResult, ParseError, Report,
    RuleMetadata, Severity, Warning, WarningFix,
};
