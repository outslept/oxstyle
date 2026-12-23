//! Rule-facing lint API: the per-file context, options, diagnostics, disable
//! directives, standard-syntax queries and the flat semantic node list.
//!
//! Rule execution and fixing live in `project::pass` / `project::fix`; this module
//! contains the state and helpers that rules use while they run.

pub(crate) mod context;
pub mod diagnostic;
pub(crate) mod disable;
pub(crate) mod options;
pub(crate) mod reference;
pub(crate) mod scss_common;
pub(crate) mod semantic;
pub(crate) mod standard;

pub(crate) use options::EmbeddedInfo;
pub use options::{
    DisableReportSetting, DisableScope, LanguageOptions, LintOptions, LintPatch, RuleOverride,
    RuleOverrideAction,
};
pub(crate) use reference::ReferenceRoots;
