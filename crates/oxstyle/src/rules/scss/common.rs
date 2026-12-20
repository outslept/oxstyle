//! Shared PostCSS-like node tree for the `stylelint-scss`/`stylelint-less` rules.
//!
//! The tree type and builder live in `lint` so [`crate::context::LintContext`] can cache
//! one tree per pass across every rule that reads it.

pub use crate::lint::scss_common::*;
