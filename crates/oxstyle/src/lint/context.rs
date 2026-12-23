//! Per-file state shared by every rule: source access, the report sink and disable lookup.

use std::{
    path::Path,
    sync::{Arc, OnceLock},
    time::Duration,
};

use oxc_css_parser::{
    Span, Syntax,
    ast::{Declaration, Stylesheet},
    token::Comment,
};

use super::{
    diagnostic::LineIndex,
    disable::DisableDirectives,
    options::{EmbeddedInfo, LanguageOptions},
    scss_common::{OperatorSite, Tree},
    semantic::{AstNodes, NodeFlags},
};
pub use crate::diagnostic::Fix;
use crate::diagnostic::{Diagnostic, RuleTiming, Severity, StylelintWarning};
use crate::utils::scan::{CustomPropertyStmt, for_each_declaration_and_at_property};

/// One active rule's configured primary option, in effective run order.
#[derive(Debug, Clone)]
pub(crate) struct ConfiguredRuleOption {
    pub(crate) name: &'static str,
    pub(crate) option: Option<Arc<str>>,
    pub(crate) fix_disabled: bool,
}

pub struct LintContext<'a> {
    pub source: &'a str,
    pub has_bom: bool,
    pub syntax: Syntax,
    pub stylesheet: &'a Stylesheet<'a>,
    pub comments: &'a [Comment<'a>],
    pub line_index: &'a LineIndex,
    pub disables: &'a DisableDirectives,
    pub current_severity: Severity,
    current_custom_message: Option<Arc<str>>,
    current_rule_name: Option<&'static str>,
    /// The current rule's `disableFix` secondary option.
    current_fix_disabled: bool,
    /// Stylelint's `quiet`: warning-severity reports are dropped at the source.
    quiet: bool,
    /// Stylelint's `computeEditInfo`, exposed to rules that must mirror how the
    /// reporter applies a fix while computing edit info.
    compute_edit_info: bool,
    language: Option<&'a LanguageOptions>,
    reference_roots: Option<&'a crate::lint::ReferenceRoots>,
    embedded: Option<&'a EmbeddedInfo>,
    path: Option<&'a Path>,
    nodes: Option<&'a AstNodes<'a>>,
    current_flags: NodeFlags,
    configured_rules: Option<Arc<[ConfiguredRuleOption]>>,
    scss_tree: Option<Tree<'a>>,
    scss_operator_sites: Option<Arc<[OperatorSite<'a>]>>,
    custom_property_stmts: Option<Arc<[CustomPropertyStmt<'a>]>>,
    decl_value_cache: Option<(u32, Option<Span>)>,
    diagnostics: Vec<Diagnostic>,
    collect_timings: bool,
    rule_timings: Vec<RuleTiming>,
}

impl<'a> LintContext<'a> {
    pub fn new(
        source: &'a str,
        stylesheet: &'a Stylesheet<'a>,
        comments: &'a [Comment<'a>],
        line_index: &'a LineIndex,
        disables: &'a DisableDirectives,
        has_bom: bool,
        syntax: Syntax,
    ) -> Self {
        Self {
            source,
            has_bom,
            syntax,
            stylesheet,
            comments,
            line_index,
            disables,
            current_severity: Severity::Error,
            current_custom_message: None,
            current_rule_name: None,
            current_fix_disabled: false,
            quiet: false,
            compute_edit_info: false,
            language: None,
            reference_roots: None,
            embedded: None,
            path: None,
            nodes: None,
            current_flags: NodeFlags::EMPTY,
            configured_rules: None,
            scss_tree: None,
            scss_operator_sites: None,
            custom_property_stmts: None,
            decl_value_cache: None,
            diagnostics: Vec::new(),
            collect_timings: false,
            rule_timings: Vec::new(),
        }
    }

    /// Returns the declaration value span, caching the result for the last declaration.
    #[inline]
    pub fn decl_value_span(&mut self, decl: &Declaration<'_>) -> Option<Span> {
        let key = decl.span.start;
        if let Some((cached_key, cached)) = self.decl_value_cache
            && cached_key == key
        {
            return cached;
        }
        let span = crate::utils::decl_value_span(self.source, decl);
        self.decl_value_cache = Some((key, span));
        span
    }

    /// Returns the declaration value text and span, caching the span for the last declaration.
    #[inline]
    pub fn decl_value_raw(&mut self, decl: &Declaration<'_>) -> Option<(&'a str, Span)> {
        let span = self.decl_value_span(decl)?;
        let raw = self.source.get(span.start as usize..span.end as usize)?;
        Some((raw, span))
    }

    /// The PostCSS-like SCSS/Less/stylistic node tree, built once per pass on first use.
    #[inline]
    pub(crate) fn scss_tree(&mut self) -> Tree<'a> {
        if let Some(tree) = &self.scss_tree {
            return tree.clone();
        }
        let tree = super::scss_common::build_tree_inner(self);
        self.scss_tree = Some(tree.clone());
        tree
    }

    /// The Sass operator sites, built once per pass on first use by the operator rules.
    #[inline]
    pub(crate) fn cached_operator_sites(
        &mut self,
        build: impl FnOnce() -> Arc<[OperatorSite<'a>]>,
    ) -> Arc<[OperatorSite<'a>]> {
        if let Some(sites) = &self.scss_operator_sites {
            return Arc::clone(sites);
        }
        let sites = build();
        self.scss_operator_sites = Some(Arc::clone(&sites));
        sites
    }

    /// The source-scanned custom-property statements, cached once per pass.
    #[inline]
    pub(crate) fn custom_property_statements(&mut self) -> Arc<[CustomPropertyStmt<'a>]> {
        if let Some(statements) = &self.custom_property_stmts {
            return Arc::clone(statements);
        }
        let mut statements = Vec::new();
        for_each_declaration_and_at_property(self.source, |statement| {
            let relevant = match &statement {
                CustomPropertyStmt::AtProperty { .. } => true,
                CustomPropertyStmt::Declaration { prop, value, .. } => {
                    prop.starts_with("--")
                        || memchr::memmem::find(value.as_bytes(), b"--").is_some()
                }
            };
            if relevant {
                statements.push(statement);
            }
        });
        let statements = Arc::from(statements);
        self.custom_property_stmts = Some(Arc::clone(&statements));
        statements
    }

    /// Records the flags of the node currently dispatched to rules.
    #[inline]
    pub(crate) fn set_node_flags(&mut self, flags: NodeFlags) {
        self.current_flags = flags;
    }

    /// Attaches the flat node list so rules can walk parents and read flags.
    #[must_use]
    pub fn with_nodes(mut self, nodes: &'a AstNodes<'a>) -> Self {
        self.nodes = Some(nodes);
        self
    }

    /// Attaches `languageOptions`.
    #[must_use]
    pub fn with_language(mut self, language: &'a LanguageOptions) -> Self {
        self.language = Some(language);
        self
    }

    /// Attaches parsed reference roots for rules that resolve names across files.
    #[must_use]
    pub(crate) fn with_reference_roots(
        mut self,
        reference_roots: Option<&'a crate::lint::ReferenceRoots>,
    ) -> Self {
        self.reference_roots = reference_roots;
        self
    }

    /// Attaches host placement metadata for an embedded-markup section.
    #[must_use]
    pub(crate) fn with_embedded(mut self, embedded: Option<&'a EmbeddedInfo>) -> Self {
        self.embedded = embedded;
        self
    }

    /// Host placement when this stylesheet belongs to embedded markup.
    #[inline]
    #[must_use]
    pub(crate) fn embedded(&self) -> Option<&EmbeddedInfo> {
        self.embedded
    }

    /// Whether this stylesheet is the root of an inline `style` attribute.
    #[inline]
    #[must_use]
    pub(crate) fn inline_style_root(&self) -> bool {
        self.embedded.is_some_and(|info| info.inline)
    }

    /// Attaches the active rules' configured primary options, for neighbor-aware fixes.
    #[must_use]
    pub(crate) fn with_configured_rules(
        mut self,
        configured_rules: Arc<[ConfiguredRuleOption]>,
    ) -> Self {
        self.configured_rules = Some(configured_rules);
        self
    }

    /// The active rules' configured primary options, in effective run order.
    #[must_use]
    pub(crate) fn configured_rules(&self) -> &[ConfiguredRuleOption] {
        self.configured_rules.as_deref().unwrap_or(&[])
    }

    /// Attaches the file path being linted, when there is one.
    #[must_use]
    pub fn with_path(mut self, path: Option<&'a Path>) -> Self {
        self.path = path;
        self
    }

    /// The file path being linted, or `None` for inline text without a file.
    #[must_use]
    pub fn path(&self) -> Option<&'a Path> {
        self.path
    }

    /// Drops warning-severity reports at the source, like Stylelint's `quiet`.
    #[must_use]
    pub fn with_quiet(mut self, quiet: bool) -> Self {
        self.quiet = quiet;
        self
    }

    /// Enables collection of per-rule execution timings for this pass.
    #[must_use]
    pub(crate) fn with_timings(mut self, collect: bool) -> Self {
        self.collect_timings = collect;
        self
    }

    /// Whether per-rule timings are collected.
    #[inline]
    pub(crate) fn collects_timings(&self) -> bool {
        self.collect_timings
    }

    /// Adds one rule callback duration to this pass's timings.
    #[inline]
    pub(crate) fn record_rule_timing(&mut self, rule: &'static str, duration: Duration) {
        if let Some(entry) = self
            .rule_timings
            .iter_mut()
            .find(|entry| entry.rule == rule)
        {
            entry.duration += duration;
            entry.calls += 1;
        } else {
            self.rule_timings.push(RuleTiming {
                rule: rule.to_owned(),
                duration,
                calls: 1,
            });
        }
    }

    /// Moves the collected rule timings out of the context.
    pub(crate) fn take_rule_timings(&mut self) -> Vec<RuleTiming> {
        std::mem::take(&mut self.rule_timings)
    }

    /// Attaches whether `computeEditInfo` is active for this run.
    #[must_use]
    pub(crate) fn with_compute_edit_info(mut self, compute_edit_info: bool) -> Self {
        self.compute_edit_info = compute_edit_info;
        self
    }

    /// Whether `computeEditInfo` is active for this run.
    ///
    /// When set, Stylelint's reporter applies the first fix per node while
    /// computing edit info, so rules that inspect mutated nodes must mirror
    /// that mutation.
    #[inline]
    #[must_use]
    pub fn compute_edit_info(&self) -> bool {
        self.compute_edit_info
    }

    /// Whether the current rule's `disableFix` secondary option suppresses fixes.
    #[inline]
    #[must_use]
    pub(crate) fn fix_disabled(&self) -> bool {
        self.current_fix_disabled
    }

    /// Whether `content` (the text inside a comment) is a configuration comment,
    /// honouring the `configurationComment` prefix of the current config.
    #[must_use]
    pub(crate) fn is_configuration_comment(&self, content: &str) -> bool {
        self.disables.is_configuration_comment(content)
    }

    /// The flat node list of the current pass.
    ///
    /// # Panics
    /// Panics if the context was built without [`LintContext::with_nodes`].
    /// Every context created by the engine has nodes attached.
    #[inline]
    pub fn nodes(&self) -> &'a AstNodes<'a> {
        self.nodes
            .expect("LintContext was created without AstNodes (missing `with_nodes`)")
    }

    /// `languageOptions` of the resolved config (empty when none were attached).
    #[inline]
    pub fn language(&self) -> &LanguageOptions {
        static NONE: OnceLock<LanguageOptions> = OnceLock::new();
        self.language
            .unwrap_or_else(|| NONE.get_or_init(LanguageOptions::default))
    }

    /// `referenceFiles` roots of the resolved config (empty when none were attached).
    #[inline]
    pub(crate) fn reference_roots(&self) -> &'a crate::lint::ReferenceRoots {
        static NONE: OnceLock<crate::lint::ReferenceRoots> = OnceLock::new();
        self.reference_roots
            .unwrap_or_else(|| NONE.get_or_init(crate::lint::ReferenceRoots::default))
    }

    /// Upstream `isStandardSyntaxDeclaration`, including its parent checks.
    pub fn is_standard_declaration(&self, decl: &Declaration<'_>) -> bool {
        !self.current_flags.in_less_detached() && crate::utils::is_standard_syntax_declaration(decl)
    }

    /// Source text under `span`.
    ///
    /// The end is clamped to the source length. The result is empty if the start is
    /// past the end of the source or either side is not on a char boundary.
    #[inline]
    pub fn slice(&self, span: Span) -> &'a str {
        let len = self.source.len();
        let start = (span.start as usize).min(len);
        let end = (span.end as usize).min(len);
        self.source.get(start..end).unwrap_or("")
    }

    #[inline]
    pub fn slice_range(&self, start: u32, end: u32) -> &'a str {
        self.slice(Span { start, end })
    }

    /// Comments that lie entirely inside `[start, end]`, in source order.
    #[inline]
    pub fn comments_in_range(&self, start: u32, end: u32) -> &'a [Comment<'a>] {
        if self.comments.is_empty() || start > end {
            return &[];
        }
        let count = self.comments.len();
        let start_idx = if self.comments[0].span.start >= start {
            0
        } else {
            self.comments.partition_point(|c| c.span.start < start)
        };
        if start_idx == count || self.comments[start_idx].span.start > end {
            return &[];
        }
        let end_idx = if self.comments[count - 1].span.end <= end {
            count
        } else {
            start_idx + self.comments[start_idx..].partition_point(|c| c.span.end <= end)
        };
        if start_idx < end_idx {
            &self.comments[start_idx..end_idx]
        } else {
            &[]
        }
    }

    /// Selects the severity and custom message used by subsequent reports.
    ///
    /// The `Arc` is cloned only when the message actually changes, so rules
    /// without a custom message never touch the atomic reference count.
    #[inline]
    pub fn set_rule_meta(&mut self, severity: Severity, custom_message: Option<&Arc<str>>) {
        self.current_severity = severity;
        match (&self.current_custom_message, custom_message) {
            (None, None) => {}
            (Some(current), Some(next)) if Arc::ptr_eq(current, next) => {}
            _ => self.current_custom_message = custom_message.cloned(),
        }
    }

    /// Sets the configured rule name used in diagnostics for the next reports.
    #[inline]
    pub(crate) fn set_rule_name(&mut self, name: &'static str) {
        self.current_rule_name = Some(name);
    }

    /// Selects whether the current rule's `disableFix` secondary option suppresses fixes.
    #[inline]
    pub(crate) fn set_fix_disabled(&mut self, disabled: bool) {
        self.current_fix_disabled = disabled;
    }

    /// Records a diagnostic at `span` if `rule` is not suppressed on its starting line.
    #[inline]
    pub fn report(&mut self, rule: &'static str, span: Span, message: impl Into<String>) {
        self.report_with_fix(rule, span, message, None::<Fix>);
    }

    pub fn report_with_fix(
        &mut self,
        rule: &'static str,
        span: Span,
        message: impl Into<String>,
        fix: impl Into<Option<Fix>>,
    ) {
        self.push_report(rule, span, message, fix.into(), None);
    }

    /// Records a diagnostic with explicit `(line, column, end_line, end_column)`
    /// coordinates. `span` is still used for disable-comment suppression.
    ///
    /// Stylelint reports indented Sass empty blocks ending one column past the
    /// line, which a byte span in `source` cannot express.
    pub(crate) fn report_with_positions(
        &mut self,
        rule: &'static str,
        span: Span,
        position: (usize, usize, usize, usize),
        message: impl Into<String>,
    ) {
        self.push_report(rule, span, message, None, Some(position));
    }

    fn push_report(
        &mut self,
        rule: &'static str,
        span: Span,
        message: impl Into<String>,
        fix: Option<Fix>,
        position: Option<(usize, usize, usize, usize)>,
    ) {
        let rule = self.current_rule_name.unwrap_or(rule);
        let fix = if self.current_fix_disabled { None } else { fix };
        // Stylelint returns for a warning in `quiet` mode before it looks at disable
        // comments or applies fixes, so such a report is neither recorded as a disabled
        // warning nor fixed.
        if self.quiet && self.current_severity == Severity::Warning {
            return;
        }
        // The lookup must also run under `ignoreDisables`: it records the disabled
        // warning. Files without directives (the common case) skip the line lookup.
        if self.disables.has_directives()
            && self
                .disables
                .is_suppressed(rule, self.line_index.line_of(span.start))
        {
            return;
        }
        self.diagnostics.push(Diagnostic {
            rule,
            message: self
                .current_custom_message
                .as_deref()
                .map_or_else(|| message.into(), str::to_owned),
            span,
            severity: self.current_severity,
            fix,
            position,
        });
    }

    /// Fixes attached to the recorded diagnostics, in report order.
    pub fn fixes(&self) -> Vec<Fix> {
        self.diagnostics
            .iter()
            .filter_map(|d| d.fix.clone())
            .collect()
    }

    /// Number of fixable diagnostics per rule, in first-report order.
    pub fn fixer_counts(&self) -> Vec<(&'static str, usize)> {
        let mut counts: Vec<(&'static str, usize)> = Vec::new();
        for diagnostic in &self.diagnostics {
            if diagnostic.fix.is_none() {
                continue;
            }
            match counts.iter_mut().find(|(rule, _)| *rule == diagnostic.rule) {
                Some((_, count)) => *count += 1,
                None => counts.push((diagnostic.rule, 1)),
            }
        }
        counts
    }

    pub fn into_warnings(self, quiet: bool) -> Vec<StylelintWarning> {
        let mut warnings = Vec::with_capacity(self.diagnostics.len());
        for d in self.diagnostics {
            if quiet && d.severity == Severity::Warning {
                continue;
            }
            let (line, column, end_line, end_column) = d
                .position
                .unwrap_or_else(|| self.line_index.span_line_col(self.source, d.span));
            let rule_str = d.rule;
            let message = d.message;
            let has_suffix = message
                .strip_suffix(')')
                .and_then(|s| s.strip_suffix(rule_str))
                .is_some_and(|s| s.ends_with('('));
            let text = if has_suffix {
                message
            } else {
                let mut text = String::with_capacity(message.len() + rule_str.len() + " ()".len());
                text.push_str(&message);
                text.push_str(" (");
                text.push_str(rule_str);
                text.push(')');
                text
            };
            warnings.push(StylelintWarning {
                line,
                column,
                end_line,
                end_column,
                rule: rule_str,
                severity: d.severity.as_str(),
                text,
                fix: d.fix,
            });
        }
        warnings
    }

    /// A context over the same file with no diagnostics and default rule metadata.
    /// Used by the debug cross-check.
    #[cfg(debug_assertions)]
    pub(crate) fn fresh(&self) -> Self {
        Self {
            source: self.source,
            has_bom: self.has_bom,
            syntax: self.syntax,
            stylesheet: self.stylesheet,
            comments: self.comments,
            line_index: self.line_index,
            disables: self.disables,
            current_severity: Severity::Error,
            current_custom_message: None,
            current_rule_name: None,
            current_fix_disabled: false,
            quiet: self.quiet,
            compute_edit_info: self.compute_edit_info,
            language: self.language,
            reference_roots: self.reference_roots,
            embedded: self.embedded,
            path: self.path,
            nodes: self.nodes,
            current_flags: NodeFlags::EMPTY,
            configured_rules: self.configured_rules.clone(),
            scss_tree: None,
            scss_operator_sites: None,
            custom_property_stmts: None,
            decl_value_cache: None,
            diagnostics: Vec::new(),
            collect_timings: false,
            rule_timings: Vec::new(),
        }
    }

    /// Diagnostics recorded so far.
    #[cfg(debug_assertions)]
    pub(crate) fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use oxc_css_parser::{Allocator, ParserBuilder};
    use serde_json::json;

    use super::*;
    use crate::lint::{DisableReportSetting, DisableScope, LintOptions};

    /// Parses `$source`, builds a context over it and runs `$body` with it bound to `$ctx`.
    ///
    /// A macro instead of a closure helper: the context borrows locals of the expansion,
    /// which a closure signature cannot express.
    macro_rules! with_context {
        ($source:expr, |$ctx:ident| $body:expr) => {
            with_context!($source, Syntax::Css, LintOptions::default(), |$ctx| $body)
        };
        ($source:expr, $syntax:expr, $options:expr, |$ctx:ident| $body:expr) => {{
            let source: &str = $source;
            let syntax: Syntax = $syntax;
            let options: &LintOptions = &$options;
            let allocator = Allocator::default();
            let mut parser = ParserBuilder::new(&allocator, source)
                .syntax(syntax)
                .comments()
                .build();
            let Ok(stylesheet) = parser.parse::<Stylesheet>() else {
                panic!("the fixture must parse: {source:?}");
            };
            let line_index = LineIndex::new(source);
            let disables =
                DisableDirectives::try_parse(parser.comments(), source, &line_index, options)
                    .unwrap_or_else(|error| {
                        panic!(
                            "the fixture's disable comments must be in order: {source:?}: {error}"
                        )
                    });
            #[allow(unused_mut)]
            let mut $ctx = LintContext::new(
                source,
                &stylesheet,
                parser.comments(),
                &line_index,
                &disables,
                false,
                syntax,
            );
            $body
        }};
    }

    /// Span of the first occurrence of `needle` in `source`.
    fn span_of(source: &str, needle: &str) -> Span {
        let start = source.find(needle).expect("needle is in the source") as u32;
        Span {
            start,
            end: start + needle.len() as u32,
        }
    }

    fn enabled() -> Option<DisableReportSetting> {
        Some(DisableReportSetting {
            enabled: true,
            ..DisableReportSetting::default()
        })
    }

    // ---- slicing ---------------------------------------------------------------------

    #[test]
    fn slice_returns_the_text_under_a_span() {
        with_context!("a { color: red; }", |ctx| {
            assert_eq!(ctx.slice(Span { start: 4, end: 9 }), "color");
            assert_eq!(ctx.slice_range(11, 14), "red");
            assert_eq!(ctx.slice(Span { start: 3, end: 3 }), "");
        });
    }

    #[test]
    fn slice_clamps_the_end_and_rejects_bad_starts() {
        with_context!("a {}", |ctx| {
            assert_eq!(ctx.slice(Span { start: 2, end: 999 }), "{}");
            assert_eq!(
                ctx.slice(Span {
                    start: 999,
                    end: 1000
                }),
                ""
            );
            assert_eq!(ctx.slice(Span { start: 3, end: 2 }), "");
        });
    }

    #[test]
    fn slice_is_empty_when_a_boundary_splits_a_character() {
        // `é` is two bytes: offsets 1..3.
        with_context!("aéb {}", |ctx| {
            assert_eq!(ctx.slice(Span { start: 1, end: 3 }), "é");
            assert_eq!(ctx.slice(Span { start: 1, end: 2 }), "");
            assert_eq!(ctx.slice(Span { start: 2, end: 4 }), "");
        });
    }

    #[test]
    fn comments_in_range_selects_only_comments_inside_the_range() {
        // Comments: `/*a*/` at 0..5, `/*b*/` at 10..15, `/*c*/` at 18..23.
        const SOURCE: &str = "/*a*/ a { /*b*/ } /*c*/";
        with_context!(SOURCE, |ctx| {
            let letters = |start, end| -> String {
                ctx.comments_in_range(start, end)
                    .iter()
                    .filter_map(|c| ctx.slice(c.span).chars().find(char::is_ascii_alphabetic))
                    .collect()
            };
            assert_eq!(letters(0, 23), "abc");
            assert_eq!(letters(6, 17), "b");
            assert_eq!(letters(0, 5), "a");
            // A comment that only partly overlaps the range is excluded.
            assert_eq!(letters(11, 23), "c");
            assert_eq!(letters(5, 10), "");
            // An inverted range is empty, not a panic.
            assert_eq!(letters(20, 3), "");
        });
    }

    // ---- reporting -------------------------------------------------------------------

    #[test]
    fn reports_become_warnings_with_positions_and_the_rule_suffix() {
        const SOURCE: &str = "a {\n  b {}\n}";
        let warnings = with_context!(SOURCE, |ctx| {
            ctx.report("some-rule", span_of(SOURCE, "b {}"), "Unexpected thing");
            ctx.into_warnings(false)
        });
        assert_eq!(warnings.len(), 1);
        let w = &warnings[0];
        assert_eq!((w.line, w.column, w.end_line, w.end_column), (2, 3, 2, 7));
        assert_eq!(w.rule, "some-rule");
        assert_eq!(w.severity, "error");
        assert_eq!(w.text, "Unexpected thing (some-rule)");
    }

    #[test]
    fn the_rule_suffix_is_not_added_twice() {
        let texts = with_context!("a {}", |ctx| {
            let span = Span { start: 0, end: 1 };
            ctx.report("r", span, "already named (r)");
            ctx.report("r", span, "mentions (other)");
            ctx.into_warnings(false)
                .into_iter()
                .map(|w| w.text)
                .collect::<Vec<_>>()
        });
        assert_eq!(texts, ["already named (r)", "mentions (other) (r)"]);
    }

    #[test]
    fn quiet_drops_warnings_but_keeps_errors() {
        let kept = with_context!("a {}", |ctx| {
            let span = Span { start: 0, end: 1 };
            ctx.set_rule_meta(Severity::Warning, None);
            ctx.report("soft", span, "warning");
            ctx.set_rule_meta(Severity::Error, None);
            ctx.report("hard", span, "error");
            ctx.into_warnings(true)
                .into_iter()
                .map(|w| w.rule)
                .collect::<Vec<_>>()
        });
        assert_eq!(kept, ["hard"]);
    }

    #[test]
    fn rule_meta_controls_severity_and_custom_message() {
        let (first, second) = (Arc::<str>::from("First"), Arc::<str>::from("Second"));
        let seen = with_context!("a {}", |ctx| {
            let span = Span { start: 0, end: 1 };
            ctx.set_rule_meta(Severity::Warning, Some(&first));
            ctx.report("r", span, "original");
            // A different message replaces the previous one.
            ctx.set_rule_meta(Severity::Warning, Some(&second));
            ctx.report("r", span, "original");
            // Clearing the message restores the rule's own text.
            ctx.set_rule_meta(Severity::Error, None);
            ctx.report("r", span, "original");
            ctx.into_warnings(false)
                .into_iter()
                .map(|w| (w.severity, w.text))
                .collect::<Vec<_>>()
        });
        assert_eq!(
            seen,
            [
                ("warning", "First (r)".to_owned()),
                ("warning", "Second (r)".to_owned()),
                ("error", "original (r)".to_owned()),
            ]
        );
    }

    #[test]
    fn fixes_follow_report_order_and_skip_reports_without_one() {
        const SOURCE: &str = "a { color: red; }";
        let replacements = with_context!(SOURCE, |ctx| {
            let (color, red) = (span_of(SOURCE, "color"), span_of(SOURCE, "red"));
            ctx.report_with_fix("r", color, "m", Fix::single(color, "x"));
            ctx.report("r", span_of(SOURCE, "a"), "no fix");
            ctx.report_with_fix("r", red, "m", Fix::single(red, "y"));
            ctx.fixes()
                .iter()
                .map(|fix| fix.normalize_to_single_edit(SOURCE).unwrap().replacement)
                .collect::<Vec<_>>()
        });
        assert_eq!(replacements, ["x", "y"]);
    }

    // ---- disable directives ----------------------------------------------------------

    const DISABLED_NEXT_LINE: &str = "/* stylelint-disable-next-line r */\na {}\nb {}\n";

    #[test]
    fn a_suppressed_report_leaves_neither_a_warning_nor_a_fix() {
        let (lines, fixes) = with_context!(DISABLED_NEXT_LINE, |ctx| {
            for needle in ["a {}", "b {}"] {
                let span = span_of(DISABLED_NEXT_LINE, needle);
                ctx.report_with_fix("r", span, "m", Fix::single(span, "x"));
            }
            let fixes = ctx.fixes().len();
            let lines: Vec<_> = ctx.into_warnings(false).iter().map(|w| w.line).collect();
            (lines, fixes)
        });
        assert_eq!(lines, [3]);
        assert_eq!(fixes, 1);
    }

    #[test]
    fn other_rules_are_not_suppressed_by_a_scoped_directive() {
        let count = with_context!(DISABLED_NEXT_LINE, |ctx| {
            ctx.report("other", span_of(DISABLED_NEXT_LINE, "a {}"), "m");
            ctx.into_warnings(false).len()
        });
        assert_eq!(count, 1);
    }

    #[test]
    fn ignore_disables_reports_inside_disabled_ranges() {
        let options = LintOptions {
            ignore_disables: true,
            ..LintOptions::default()
        };
        let count = with_context!(DISABLED_NEXT_LINE, Syntax::Css, options, |ctx| {
            ctx.report("r", span_of(DISABLED_NEXT_LINE, "a {}"), "m");
            ctx.into_warnings(false).len()
        });
        assert_eq!(count, 1);
    }

    #[test]
    fn ignore_disables_still_records_the_disabled_warning() {
        let options = LintOptions {
            ignore_disables: true,
            ..LintOptions::default()
        };
        let recorded = with_context!(DISABLED_NEXT_LINE, Syntax::Css, options, |ctx| {
            ctx.report("r", span_of(DISABLED_NEXT_LINE, "a {}"), "m");
            ctx.disables.disabled_warnings().len()
        });
        assert_eq!(recorded, 1);
    }

    #[test]
    fn a_quiet_warning_never_reaches_the_disable_lookup() {
        let recorded = with_context!(DISABLED_NEXT_LINE, |ctx| {
            let mut ctx = ctx.with_quiet(true);
            let span = span_of(DISABLED_NEXT_LINE, "a {}");
            ctx.set_rule_meta(Severity::Warning, None);
            ctx.report("r", span, "m");
            let soft = ctx.disables.disabled_warnings().len();
            ctx.set_rule_meta(Severity::Error, None);
            ctx.report("r", span, "m");
            let hard = ctx.disables.disabled_warnings().len();
            (soft, hard)
        });
        assert_eq!(recorded, (0, 1));
    }

    #[test]
    fn a_suppressing_report_marks_the_directive_as_used() {
        let options = LintOptions {
            report_needless_disables: enabled(),
            ..LintOptions::default()
        };
        let scope = DisableScope::default();
        let (before, after) = with_context!(DISABLED_NEXT_LINE, Syntax::Css, options, |ctx| {
            let before = ctx
                .disables
                .collect_disable_diagnostics(&options, &scope)
                .len();
            ctx.report("r", span_of(DISABLED_NEXT_LINE, "a {}"), "m");
            let after = ctx
                .disables
                .collect_disable_diagnostics(&options, &scope)
                .len();
            (before, after)
        });
        assert_eq!((before, after), (1, 0));
    }

    // ---- language, nodes, fresh ------------------------------------------------------

    #[test]
    fn language_is_empty_until_attached() {
        let lang: LanguageOptions =
            serde_json::from_value(json!({"syntax": {"units": {"length": ["rpx"]}}})).unwrap();
        with_context!("a {}", |ctx| {
            assert!(!ctx.language().is_custom_unit("rpx"));
            let ctx = ctx.with_language(&lang);
            assert!(ctx.language().is_custom_unit("rpx"));
        });
    }

    #[test]
    #[should_panic(expected = "without AstNodes")]
    fn nodes_panics_when_none_were_attached() {
        with_context!("a {}", |ctx| {
            let _ = ctx.nodes();
        });
    }

    #[cfg(debug_assertions)]
    #[test]
    fn a_fresh_context_shares_the_file_but_not_the_diagnostics() {
        with_context!("a {}", |ctx| {
            ctx.set_rule_meta(Severity::Warning, None);
            ctx.report("r", Span { start: 0, end: 1 }, "m");
            assert_eq!(ctx.diagnostics().len(), 1);
            let fresh = ctx.fresh();
            assert!(fresh.diagnostics().is_empty());
            assert_eq!(fresh.source, ctx.source);
            assert_eq!(fresh.current_severity, Severity::Error);
        });
    }
}
