//! Rule reference and runtime registration.
//!
//! Each rule type documents its settings and examples. Search for the rule's
//! kebab-case configuration key to go directly to its type. A rule is only active
//! when selected by the configuration or a preset.

use std::sync::Arc;

mod executable;
mod rule;
mod rule_set;
mod setting;
#[cfg(test)]
pub(crate) mod tester;
mod validate;

#[cfg(test)]
pub(crate) use executable::CssRuleRunner;
pub(crate) use executable::ExecutableRule;
// `RuleMeta`, `RuleCategory` and `RuleFixMeta` are referenced by the rule macros.
pub(crate) use rule::RuleEnum;
pub use rule::{
    CssRule, RuleCategory, RuleFixMeta, RuleInfo, RuleMeta, RuleRunFunctionsImplemented, RuleRunner,
};
pub(crate) use rule_set::RuleSet;
use setting::RuleCustomMessage;
pub(crate) use setting::parse_severity;
pub(crate) use setting::{RuleSetting, RuleSettings, parse_rule_setting};
pub(crate) use validate::validate_setting;

use rule_set::ActiveRule;

pub(crate) mod less;
pub(crate) mod order;
pub(crate) mod scss;
pub(crate) mod standard;
pub(crate) mod stylistic;
pub(crate) use standard::*;

/// Static metadata for every built-in rule, in declaration order.
#[must_use]
pub fn all_rules() -> &'static [RuleInfo] {
    RuleEnum::all_rules()
}

/// Builds the active rules for a configuration in Stylelint's run order.
///
/// Undeferred rules keep configuration order. Stylelint-stylistic's lineness-conditioned
/// rules defer behind them and are ordered by the plugin's `linenessRank`; rules that read
/// every line (`indentation`, `max-line-length`,
/// `declaration-block-single-line-max-declarations`) form the final tier. A rule whose
/// options disable it (or are invalid) is dropped.
pub(crate) fn build_rule_set(settings: &RuleSettings) -> RuleSet {
    use std::cmp::Ordering;

    use crate::lint::context::ConfiguredRuleOption;

    const FINAL_RULES: [&str; 3] = [
        "indentation",
        "max-line-length",
        "declaration-block-single-line-max-declarations",
    ];

    fn lineness_rank_of(short: &str, namespace: &str, primary: &str) -> String {
        // [text index, whether the rule speaks of a line break].
        let (text, speaks_of_break) = match short {
            "at-rule-name-newline-after" => (2, true),
            "at-rule-name-space-after" => (2, false),
            "block-closing-brace-empty-line-before" => (2, true),
            "block-closing-brace-newline-after" => (2, true),
            "block-closing-brace-newline-before" => (2, true),
            "block-closing-brace-space-after" => (2, false),
            "block-closing-brace-space-before" => (2, false),
            "block-opening-brace-newline-after" => (2, true),
            "block-opening-brace-newline-before" => (2, true),
            "block-opening-brace-space-after" => (2, false),
            "block-opening-brace-space-before" => (2, false),
            "declaration-block-semicolon-newline-after" => (2, true),
            "declaration-block-semicolon-newline-before" => (2, true),
            "declaration-block-semicolon-space-after" => (2, false),
            "declaration-block-semicolon-space-before" => (2, false),
            "declaration-colon-newline-after" => (1, true),
            "declaration-colon-space-after" => (1, false),
            "function-comma-newline-after" => (0, true),
            "function-comma-newline-before" => (0, true),
            "function-comma-space-after" => (0, false),
            "function-comma-space-before" => (0, false),
            "function-parentheses-newline-inside" => (0, true),
            "function-parentheses-space-inside" => (0, false),
            "media-feature-parentheses-space-inside" => (0, false),
            "media-query-list-comma-newline-after" => (2, true),
            "media-query-list-comma-newline-before" => (2, true),
            "media-query-list-comma-space-after" => (2, false),
            "media-query-list-comma-space-before" => (2, false),
            "selector-list-comma-newline-after" => (2, true),
            "selector-list-comma-newline-before" => (2, true),
            "selector-list-comma-space-after" => (2, false),
            "selector-list-comma-space-before" => (2, false),
            "value-list-comma-newline-after" => (1, true),
            "value-list-comma-newline-before" => (1, true),
            "value-list-comma-space-after" => (1, false),
            "value-list-comma-space-before" => (1, false),
            "value-slash-newline-after" => (1, true),
            "value-slash-newline-before" => (1, true),
            "value-slash-space-after" => (1, false),
            "value-slash-space-before" => (1, false),
            _ => (2, false),
        };
        let single_line = usize::from(!primary.ends_with("-single-line"));
        format!(
            "{text}{}{single_line}{short} {namespace}",
            usize::from(!speaks_of_break)
        )
    }

    let mut entries: Vec<(u8, String, ActiveRule, ConfiguredRuleOption)> = Vec::new();
    for (name, setting) in settings {
        let (canonical, configured) = match stylistic::resolve_rule_name(name) {
            Some((canonical, configured)) => (canonical, Some(configured)),
            None => (name.as_str(), None),
        };
        if !RuleEnum::is_registered(canonical) {
            continue;
        }
        let secondary = setting.secondary.clone().map(serde_json::Value::Object);
        if let Some(rule) =
            RuleEnum::from_rule_name(canonical, setting.primary.as_ref(), secondary.as_ref())
        {
            let active_rule = ActiveRule::new(
                rule,
                setting.severity.unwrap_or_default(),
                custom_message(setting),
            )
            .with_fix_disabled(setting.meta.disable_fix);
            let canonical_name = active_rule.rule.name();
            let active_rule = match configured {
                Some(configured) => active_rule.with_name(configured),
                None => active_rule,
            };
            let option = match setting.primary.as_ref() {
                Some(serde_json::Value::String(text)) => Some(Arc::from(text.as_str())),
                Some(serde_json::Value::Bool(true)) => Some(Arc::from("true")),
                Some(serde_json::Value::Number(number)) => Some(Arc::from(number.to_string())),
                _ => None,
            };
            let configured_entry = ConfiguredRuleOption {
                name: canonical_name,
                option,
                fix_disabled: setting.meta.disable_fix,
            };
            let mut tier = 0u8;
            let mut rank = String::new();
            if canonical_name.starts_with("@stylistic/") {
                let short = canonical_name
                    .strip_prefix("@stylistic/")
                    .unwrap_or(canonical_name);
                let configured_name = active_rule.name();
                let namespace = if configured_name.starts_with("@stylistic/scss/") {
                    "scss"
                } else if configured_name.starts_with("@stylistic/less/") {
                    "less"
                } else {
                    ""
                };
                let primary = setting
                    .primary
                    .as_ref()
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("");
                if FINAL_RULES.contains(&short) {
                    tier = 2;
                    rank = lineness_rank_of(short, namespace, primary);
                } else if primary.ends_with("-single-line") || primary.ends_with("-multi-line") {
                    tier = 1;
                    rank = lineness_rank_of(short, namespace, primary);
                }
            }
            entries.push((tier, rank, active_rule, configured_entry));
        }
    }
    entries.sort_by(|one, other| {
        one.0.cmp(&other.0).then_with(|| {
            if one.0 == 0 {
                Ordering::Equal
            } else {
                one.1.cmp(&other.1)
            }
        })
    });
    let mut active = Vec::with_capacity(entries.len());
    let mut configured_rules = Vec::with_capacity(entries.len());
    for (_, _, rule, configured) in entries {
        active.push(rule);
        configured_rules.push(configured);
    }
    RuleSet::from_parts(active, configured_rules)
}

/// The single-string `message` option. Keyed messages are not applied yet.
fn custom_message(setting: &RuleSetting) -> Option<Arc<str>> {
    match &setting.meta.message {
        Some(RuleCustomMessage::Single(message)) => Some(Arc::clone(message)),
        _ => None,
    }
}

/// Whether `name` is a rule this build knows.
pub fn is_known_rule(name: &str) -> bool {
    if RuleEnum::is_registered(name) {
        return true;
    }
    stylistic::resolve_rule_name(name)
        .is_some_and(|(canonical, _)| RuleEnum::is_registered(canonical))
}

/// The canonical rule name for aliases such as `@stylistic/scss/<rule>`.
pub(crate) fn canonical_rule_name(name: &str) -> &str {
    stylistic::resolve_rule_name(name).map_or(name, |(canonical, _)| canonical)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_rules_are_found_by_name() {
        assert!(is_known_rule("block-no-empty"));
        assert!(is_known_rule("comment-no-empty"));
        assert!(!is_known_rule("block-no-emptyy"));
    }

    #[test]
    fn all_rules_lists_unique_builtin_metadata() {
        let rules = all_rules();
        assert!(rules.len() > 300, "unexpected rule count: {}", rules.len());
        let mut names: Vec<_> = rules.iter().map(|rule| rule.name).collect();
        let total = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), total, "duplicate rule names");

        let rule = rules
            .iter()
            .find(|rule| rule.name == "color-no-invalid-hex")
            .expect("color-no-invalid-hex is registered");
        assert_eq!(rule.category, RuleCategory::Correctness);
        assert_eq!(rule.fix, RuleFixMeta::None);
        assert!(rule.recommended);
    }
}
