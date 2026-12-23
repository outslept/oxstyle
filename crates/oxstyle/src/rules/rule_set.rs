//! The set of rules active for one resolved configuration.

use std::sync::Arc;

use crate::{
    diagnostic::Severity,
    lint::{
        context::{ConfiguredRuleOption, LintContext},
        semantic::{AstNode, AstTypesBitset},
    },
};

use super::{
    executable::ExecutableRule,
    rule::{RuleEnum, RuleRunFunctionsImplemented},
};

/// An active rule together with the per-configuration data the engine
/// needs: the severity and the optional custom message.
#[derive(Clone)]
pub struct ActiveRule {
    pub rule: RuleEnum,
    /// Name used in diagnostics and disable comments; an alias of `rule.name()` for
    /// namespaced plugins such as `@stylistic/scss/<rule>`.
    name: &'static str,
    pub severity: Severity,
    pub custom_message: Option<Arc<str>>,
    pub fix_disabled: bool,
}

impl ActiveRule {
    #[must_use]
    pub fn new(rule: RuleEnum, severity: Severity, custom_message: Option<Arc<str>>) -> Self {
        let name = rule.name();
        Self {
            rule,
            name,
            severity,
            custom_message,
            fix_disabled: false,
        }
    }

    /// Disables autofix for this rule while still reporting its problems.
    #[must_use]
    pub fn with_fix_disabled(mut self, disabled: bool) -> Self {
        self.fix_disabled = disabled;
        self
    }

    /// Uses a configured alias name in diagnostics instead of the rule's canonical name.
    #[must_use]
    pub fn with_name(mut self, name: &'static str) -> Self {
        self.name = name;
        self
    }

    #[inline]
    #[must_use]
    pub fn name(&self) -> &'static str {
        self.name
    }
}

// Stamp per-rule metadata into the lint context before delegating, so rule
// callbacks only report warnings and never handle severity/message/alias policy.
impl ExecutableRule for ActiveRule {
    #[inline]
    fn name(&self) -> &'static str {
        self.name
    }

    #[inline]
    fn types(&self) -> Option<AstTypesBitset> {
        ExecutableRule::types(&self.rule)
    }

    #[inline]
    fn run_functions(&self) -> RuleRunFunctionsImplemented {
        ExecutableRule::run_functions(&self.rule)
    }

    #[inline]
    fn should_run(&self, ctx: &LintContext<'_>) -> bool {
        ExecutableRule::should_run(&self.rule, ctx)
    }

    #[inline]
    fn run<'a>(&self, node: &AstNode<'a>, ctx: &mut LintContext<'a>) {
        ctx.set_rule_meta(self.severity, self.custom_message.as_ref());
        ctx.set_rule_name(self.name);
        ctx.set_fix_disabled(self.fix_disabled);
        ExecutableRule::run(&self.rule, node, ctx);
    }

    #[inline]
    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        ctx.set_rule_meta(self.severity, self.custom_message.as_ref());
        ctx.set_rule_name(self.name);
        ctx.set_fix_disabled(self.fix_disabled);
        ExecutableRule::run_once(&self.rule, ctx);
    }
}

/// The Stylelint rules that declare `meta.fixable: true`.
///
/// `ruleMetadata` reports this flag, so it comes from Stylelint's rule metadata and not
/// from the fixes oxstyle implements. Sorted, so that a binary search works.
const STYLELINT_FIXABLE: [&str; 43] = [
    "alpha-value-notation",
    "at-rule-empty-line-before",
    "at-rule-no-deprecated",
    "at-rule-no-vendor-prefix",
    "color-function-alias-notation",
    "color-function-notation",
    "color-hex-length",
    "comment-empty-line-before",
    "comment-whitespace-inside",
    "custom-property-empty-line-before",
    "declaration-block-no-duplicate-properties",
    "declaration-block-no-redundant-longhand-properties",
    "declaration-empty-line-before",
    "declaration-property-value-keyword-no-deprecated",
    "display-notation",
    "font-family-name-quotes",
    "font-weight-notation",
    "function-calc-no-unspaced-operator",
    "function-name-case",
    "function-url-quotes",
    "hue-degree-notation",
    "import-notation",
    "keyframe-selector-notation",
    "length-zero-no-unit",
    "lightness-notation",
    "media-feature-name-no-vendor-prefix",
    "media-feature-range-notation",
    "property-layout-mappings",
    "property-no-deprecated",
    "property-no-vendor-prefix",
    "relative-selector-nesting-notation",
    "rule-empty-line-before",
    "selector-attribute-quotes",
    "selector-no-deprecated",
    "selector-no-vendor-prefix",
    "selector-not-notation",
    "selector-pseudo-element-colon-notation",
    "selector-type-case",
    "shorthand-property-no-redundant-values",
    "unit-layout-mappings",
    "value-keyword-case",
    "value-keyword-layout-mappings",
    "value-no-vendor-prefix",
];

/// Rules active for one configuration.
#[derive(Default, Clone)]
pub struct RuleSet {
    pub active: Vec<ActiveRule>,
    configured_rules: Arc<[ConfiguredRuleOption]>,
}

impl RuleSet {
    /// Builds a rule set from the active rules and the full configured-rule list
    /// used for neighbor option lookups.
    #[must_use]
    pub(crate) fn from_parts(
        active: Vec<ActiveRule>,
        configured_rules: Vec<ConfiguredRuleOption>,
    ) -> Self {
        Self {
            active,
            configured_rules: Arc::from(configured_rules),
        }
    }

    /// All rules explicitly present in the config, including inactive neighbors.
    #[must_use]
    pub(crate) fn configured_rules(&self) -> &Arc<[ConfiguredRuleOption]> {
        &self.configured_rules
    }

    /// A one-rule view of this set that keeps the full configuration's neighbor options.
    #[must_use]
    pub(crate) fn with_only(&self, rule: &ActiveRule) -> Self {
        Self {
            active: vec![rule.clone()],
            configured_rules: Arc::clone(&self.configured_rules),
        }
    }

    /// Whether every active rule implements only `run_once`.
    #[must_use]
    pub(crate) fn all_run_once(&self) -> bool {
        self.active
            .iter()
            .all(|rule| rule.run_functions() == RuleRunFunctionsImplemented::RUN_ONCE)
    }

    /// The names of the active rules.
    pub fn names(&self) -> impl Iterator<Item = &str> + '_ {
        self.active.iter().map(|r| r.name())
    }

    /// Whether Stylelint declares the rule `fixable`; this is the flag of `ruleMetadata`.
    #[must_use]
    pub fn fixable_in_stylelint(name: &str) -> bool {
        STYLELINT_FIXABLE
            .binary_search_by(|probe| (*probe).cmp(name))
            .is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fixable_table_is_sorted_and_matches_the_stylelint_rule_count() {
        assert_eq!(STYLELINT_FIXABLE.len(), 43);
        assert!(STYLELINT_FIXABLE.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(RuleSet::fixable_in_stylelint("color-hex-length"));
        assert!(RuleSet::fixable_in_stylelint("value-no-vendor-prefix"));
        assert!(!RuleSet::fixable_in_stylelint("color-no-hex"));
        assert!(!RuleSet::fixable_in_stylelint("no-such-rule"));
    }
}
