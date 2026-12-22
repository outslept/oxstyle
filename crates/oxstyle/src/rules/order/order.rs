//! Specifies the order of content within declaration blocks (`order/order`).

use rustc_hash::FxHashMap;

use regex::Regex;
use serde_json::{Map, Value};

use super::common::{Child, ChildKind, Container, compile_pattern, has_children, visit_containers};
use crate::{context::LintContext, rules::CssRule};

const NAME: &str = "order/order";

crate::define_oxstyle_rule! {
    /// Specify the order of content within declaration blocks.
    ///
    /// Reference: <https://github.com/hudochenkov/stylelint-order/blob/master/rules/order/README.md>
    ///
    /// ### What it does
    ///
    /// The primary option is an array of keywords (`custom-properties`,
    /// `dollar-variables`, `at-variables`, `declarations`, `rules`, `at-rules`,
    /// `less-mixins`) and extended rule/at-rule objects. `unspecified` controls
    /// unlisted nodes.
    ///
    /// ### Why is this bad?
    ///
    /// Grouping content in a consistent order makes declaration blocks easier to compare and
    /// review.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a {
    /// 	top: 0;
    /// 	--height: 10px;
    /// 	color: pink;
    /// }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a {
    /// 	--width: 10px;
    /// 	$height: 20px;
    /// 	display: none;
    /// 	span {}
    /// 	@media (min-width: 100px) {}
    /// }
    /// ```
    "order/order", style, fix = fix;
    #[derive(Debug, Clone)]
    pub struct Order {
        config: Config,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Unspecified {
    Top,
    Bottom,
    Ignore,
}

#[derive(Debug, Clone)]
struct RulePattern {
    position: u32,
    selector: Option<(Regex, String)>,
    name: Option<String>,
}

#[derive(Debug, Clone)]
struct AtRulePattern {
    position: u32,
    name: Option<String>,
    parameter: Option<(Regex, String)>,
    has_block: Option<bool>,
}

#[derive(Debug, Clone)]
struct Config {
    keywords: FxHashMap<String, u32>,
    rule_patterns: Vec<RulePattern>,
    at_rule_patterns: Vec<AtRulePattern>,
    unspecified: Unspecified,
}

impl Order {
    fn from_config(primary: &Value, secondary: Option<&Map<String, Value>>) -> Option<Self> {
        let config = parse_config(primary, secondary)?;
        Some(Self { config })
    }
}

impl CssRule for Order {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        Self::from_config(primary?, secondary.and_then(Value::as_object))
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        visit_containers(ctx, |container, ctx| {
            self.check_container(container, ctx);
        });
    }
}

crate::impl_rule_runner!(Order, run_once);

fn parse_config(primary: &Value, secondary: Option<&Map<String, Value>>) -> Option<Config> {
    let items = primary.as_array()?;
    let mut keywords = FxHashMap::default();
    let mut rule_patterns = Vec::new();
    let mut at_rule_patterns = Vec::new();
    let mut position = 0u32;

    for item in items {
        position += 1;
        if let Some(keyword) = item.as_str() {
            if !matches!(
                keyword,
                "custom-properties"
                    | "dollar-variables"
                    | "at-variables"
                    | "declarations"
                    | "rules"
                    | "at-rules"
                    | "less-mixins"
            ) {
                return None;
            }
            match keyword {
                "rules" => rule_patterns.push(RulePattern {
                    position,
                    selector: None,
                    name: None,
                }),
                "at-rules" => at_rule_patterns.push(AtRulePattern {
                    position,
                    name: None,
                    parameter: None,
                    has_block: None,
                }),
                _ => {
                    keywords.insert(keyword.to_owned(), position);
                }
            }
            continue;
        }
        let object = item.as_object()?;
        let item_type = object.get("type")?.as_str()?;
        match item_type {
            "at-rule" => {
                let name = match object.get("name") {
                    None => None,
                    Some(Value::String(name)) if !name.is_empty() => Some(name.clone()),
                    Some(_) => return None,
                };
                let parameter = match object.get("parameter") {
                    None => None,
                    Some(value) => {
                        if name.is_none() {
                            return None;
                        }
                        if let Some(string) = value.as_str() {
                            if string.is_empty() {
                                return None;
                            }
                            Some(compile_pattern(value)?)
                        } else {
                            return None;
                        }
                    }
                };
                let has_block = match object.get("hasBlock") {
                    None => None,
                    Some(Value::Bool(flag)) => Some(*flag),
                    Some(_) => return None,
                };
                at_rule_patterns.push(AtRulePattern {
                    position,
                    name,
                    parameter,
                    has_block,
                });
            }
            "rule" => {
                let selector = match object.get("selector") {
                    None => None,
                    Some(value) => {
                        if let Some(string) = value.as_str() {
                            if string.is_empty() {
                                return None;
                            }
                            Some(compile_pattern(value)?)
                        } else {
                            return None;
                        }
                    }
                };
                let name = match object.get("name") {
                    None => None,
                    Some(Value::String(name)) if !name.is_empty() => Some(name.clone()),
                    Some(_) => return None,
                };
                rule_patterns.push(RulePattern {
                    position,
                    selector,
                    name,
                });
            }
            _ => return None,
        }
    }

    let unspecified = match secondary
        .and_then(|options| options.get("unspecified"))
        .and_then(Value::as_str)
    {
        None | Some("ignore") => Unspecified::Ignore,
        Some("top") => Unspecified::Top,
        Some("bottom") => Unspecified::Bottom,
        Some(_) => return None,
    };

    Some(Config {
        keywords,
        rule_patterns,
        at_rule_patterns,
        unspecified,
    })
}

fn keyword_description(keyword: &str) -> &str {
    match keyword {
        "custom-properties" => "custom property",
        "dollar-variables" => "$-variable",
        "at-variables" => "@-variable",
        "less-mixins" => "Less mixin",
        "declarations" => "declaration",
        _ => keyword,
    }
}

fn rule_pattern_description(pattern: &RulePattern) -> String {
    if let Some(name) = &pattern.name {
        return format!("rule \"{name}\"");
    }
    if let Some((_, raw)) = &pattern.selector {
        return format!("rule with selector matching \"{raw}\"");
    }
    "rule".to_owned()
}

fn at_rule_pattern_description(pattern: &AtRulePattern) -> String {
    let mut text = match &pattern.name {
        Some(name) => format!("@{name}"),
        None => "at-rule".to_owned(),
    };
    if let Some((_, raw)) = &pattern.parameter {
        text.push_str(" \"");
        text.push_str(raw);
        text.push('"');
    }
    if let Some(has_block) = pattern.has_block {
        if has_block {
            text.push_str(" with a block");
        } else {
            text = format!("blockless {text}");
        }
    }
    text
}

fn at_rule_description(name: &str, params: &str, has_block: bool) -> String {
    let mut text = format!("@{name}");
    if !params.is_empty() {
        text.push_str(" \"");
        text.push_str(params);
        text.push('"');
    }
    if has_block {
        text.push_str(" with a block");
    } else {
        text = format!("blockless {text}");
    }
    text
}

impl Order {
    fn keyword_position(&self, keyword: &str) -> Option<u32> {
        self.config.keywords.get(keyword).copied()
    }

    fn rule_pattern(&self, selector: &str) -> Option<&RulePattern> {
        if self.config.rule_patterns.is_empty() {
            return None;
        }
        let mut prioritized: Option<&RulePattern> = None;
        let mut max = 0u32;
        for pattern in &self.config.rule_patterns {
            let priority = match &pattern.selector {
                None => 1,
                Some((regex, _)) => {
                    if regex.is_match(selector) {
                        2
                    } else {
                        0
                    }
                }
            };
            if priority > max {
                max = priority;
                prioritized = Some(pattern);
            }
        }
        prioritized
    }

    fn at_rule_pattern(
        &self,
        name: &str,
        parameter: Option<&str>,
        has_block: bool,
    ) -> Option<&AtRulePattern> {
        if self.config.at_rule_patterns.is_empty() {
            return None;
        }
        let mut prioritized: Option<&AtRulePattern> = None;
        let mut max = 0u32;
        for pattern in &self.config.at_rule_patterns {
            let priority = at_rule_pattern_priority(pattern, name, parameter, has_block);
            if priority > max {
                max = priority;
                prioritized = Some(pattern);
            }
        }
        prioritized
    }

    fn order_position(&self, child: &Child<'_>) -> Option<u32> {
        match child.kind {
            ChildKind::AtVariable => self.keyword_position("at-variables"),
            ChildKind::LessMixin => self.keyword_position("less-mixins"),
            ChildKind::Declaration {
                is_custom,
                is_dollar,
                is_standard,
                ..
            } => {
                let keyword = if is_custom {
                    "custom-properties"
                } else if is_dollar {
                    "dollar-variables"
                } else if is_standard {
                    "declarations"
                } else {
                    return None;
                };
                self.keyword_position(keyword)
            }
            ChildKind::Rule { selector } => {
                self.rule_pattern(selector).map(|pattern| pattern.position)
            }
            ChildKind::AtRule {
                name,
                params,
                has_block,
            } => {
                let parameter = if params.is_empty() {
                    "undefined"
                } else {
                    params
                };
                self.at_rule_pattern(name, Some(parameter), has_block)
                    .map(|pattern| pattern.position)
            }
            ChildKind::Comment | ChildKind::Other => None,
        }
    }

    fn describe(&self, child: &Child<'_>) -> String {
        match child.kind {
            ChildKind::AtVariable => keyword_description("at-variables").to_owned(),
            ChildKind::LessMixin => keyword_description("less-mixins").to_owned(),
            ChildKind::Declaration {
                is_custom,
                is_dollar,
                is_standard,
                ..
            } => {
                if is_custom {
                    keyword_description("custom-properties").to_owned()
                } else if is_dollar {
                    keyword_description("dollar-variables").to_owned()
                } else if is_standard {
                    keyword_description("declarations").to_owned()
                } else {
                    "undefined".to_owned()
                }
            }
            ChildKind::Rule { selector } => {
                if let Some(pattern) = self.rule_pattern(selector) {
                    rule_pattern_description(pattern)
                } else if selector.is_empty() {
                    "rule".to_owned()
                } else {
                    format!("rule with selector matching \"{selector}\"")
                }
            }
            ChildKind::AtRule {
                name,
                params,
                has_block,
            } => {
                let parameter = if params.is_empty() {
                    "undefined"
                } else {
                    params
                };
                if let Some(pattern) = self.at_rule_pattern(name, Some(parameter), has_block) {
                    at_rule_pattern_description(pattern)
                } else {
                    at_rule_description(name, params, has_block)
                }
            }
            ChildKind::Comment | ChildKind::Other => "undefined".to_owned(),
        }
    }

    fn check_container(&self, container: &Container<'_>, ctx: &mut LintContext<'_>) {
        if !has_children(container) {
            return;
        }
        let mut previous: Option<(&Child<'_>, Option<u32>)> = None;
        let mut last_specified: Option<(&Child<'_>, u32)> = None;
        let mut cached_inner: Option<Option<String>> = None;
        let mut fix_available = true;
        for child in &container.children {
            if child.kind.is_comment() {
                continue;
            }
            let position = self.order_position(child);
            if let Some((previous_child, previous_position)) = previous {
                let (prior_child, prior_position) = if previous_position.is_none() {
                    last_specified.map_or((previous_child, None), |(prior, position)| {
                        (prior, Some(position))
                    })
                } else {
                    (previous_child, previous_position)
                };
                if !check_order(prior_position, position, self.config.unspecified) {
                    let fix = if fix_available {
                        let line = ctx
                            .line_index
                            .line_col(ctx.source, child.report_span.start)
                            .0;
                        if ctx.disables.is_suppressed(NAME, line) {
                            None
                        } else {
                            fix_available = false;
                            cached_inner
                                .get_or_insert_with(|| sort_node(container, self))
                                .take()
                                .map(|inner| container.fix_inner(inner))
                        }
                    } else {
                        None
                    };
                    ctx.report_with_fix(
                        NAME,
                        child.report_span,
                        format!(
                            "Expected {} to come before {}",
                            self.describe(child),
                            self.describe(prior_child)
                        ),
                        fix,
                    );
                }
            }
            if let Some(position) = position {
                last_specified = Some((child, position));
            }
            previous = Some((child, position));
        }
    }
}

fn at_rule_pattern_priority(
    pattern: &AtRulePattern,
    name: &str,
    parameter: Option<&str>,
    has_block: bool,
) -> u32 {
    let mut priority = 0u32;
    if let Some(pattern_block) = pattern.has_block
        && pattern_block == has_block
    {
        priority += 10 + 10000;
    }
    if let Some(pattern_name) = &pattern.name
        && pattern_name == name
    {
        priority += 100 + 10000;
    }
    if let Some((regex, _)) = &pattern.parameter
        && let Some(parameter) = parameter
        && regex.is_match(parameter)
    {
        priority += 1100 + 10000;
    }
    if pattern.has_block.is_none() && pattern.name.is_none() && pattern.parameter.is_none() {
        priority = 1;
    }
    if pattern.has_block.is_some() && pattern.name.is_some() && priority < 20000 {
        priority = 0;
    }
    if pattern.name.is_some() && pattern.parameter.is_some() && priority < 21100 {
        priority = 0;
    }
    if pattern.has_block.is_some()
        && pattern.name.is_some()
        && pattern.parameter.is_some()
        && priority < 30000
    {
        priority = 0;
    }
    priority
}

fn check_order(first: Option<u32>, second: Option<u32>, unspecified: Unspecified) -> bool {
    let first_specified = first.is_some();
    let second_specified = second.is_some();
    if first_specified && second_specified {
        return first <= second;
    }
    if !first_specified && !second_specified {
        return true;
    }
    if unspecified == Unspecified::Ignore {
        return true;
    }
    if unspecified == Unspecified::Top && !first_specified {
        return true;
    }
    if unspecified == Unspecified::Top && !second_specified {
        return false;
    }
    if unspecified == Unspecified::Bottom && !second_specified {
        return true;
    }
    if unspecified == Unspecified::Bottom && !first_specified {
        return false;
    }
    true
}

#[derive(Clone, Copy)]
struct SortEntry {
    child_index: usize,
    position: f64,
    initial_index: f64,
}

impl Order {
    fn sort_position(&self, child: &Child<'_>) -> Option<u32> {
        match child.kind {
            ChildKind::AtRule {
                name,
                params,
                has_block,
            } => {
                let parameter = if params.is_empty() {
                    None
                } else {
                    Some(params)
                };
                self.at_rule_pattern(name, parameter, has_block)
                    .map(|pattern| pattern.position)
            }
            // postcss-sorting only understands postcss-less mixin calls as at-rules.
            ChildKind::LessMixin => None,
            _ => self.order_position(child),
        }
    }
}

fn sort_node(container: &Container<'_>, rule: &Order) -> Option<String> {
    if !super::common::is_allowed_to_process(container) {
        return None;
    }
    let length = container.children.len();
    let mut entries: Vec<SortEntry> = Vec::with_capacity(length);
    let mut claimed = vec![false; length];

    for (index, child) in container.children.iter().enumerate() {
        if child.kind.is_comment() {
            continue;
        }
        let position = rule.sort_position(child).map_or(f64::INFINITY, f64::from);
        claimed[index] = true;
        entries.push(SortEntry {
            child_index: index,
            position,
            initial_index: index as f64,
        });

        // beforeNode: comments on preceding lines move with the node.
        let mut initial_index = index as f64;
        let mut before = Vec::new();
        let mut i = index;
        while i > 0 {
            i -= 1;
            let candidate = &container.children[i];
            if !candidate.kind.is_comment() {
                break;
            }
            if candidate.leading.is_empty() || (!candidate.leading.contains('\n') && i > 0) {
                break;
            }
            initial_index -= 0.0001;
            claimed[i] = true;
            before.push(SortEntry {
                child_index: i,
                position,
                initial_index,
            });
        }
        before.reverse();
        entries.extend(before);

        // afterNode: shared-line comments after the node move with it.
        let mut initial_index = index as f64;
        let mut j = index;
        while j + 1 < length {
            j += 1;
            let candidate = &container.children[j];
            if !candidate.kind.is_comment() {
                break;
            }
            if candidate.leading.is_empty() || candidate.leading.contains('\n') {
                break;
            }
            initial_index += 0.0001;
            claimed[j] = true;
            entries.push(SortEntry {
                child_index: j,
                position,
                initial_index,
            });
        }
    }

    // processLastComments: comments not attached to any node go last in source order.
    for (index, child) in container.children.iter().enumerate() {
        if child.kind.is_comment() && !claimed[index] {
            entries.push(SortEntry {
                child_index: index,
                position: f64::INFINITY,
                initial_index: index as f64,
            });
        }
    }

    entries.sort_by(|a, b| {
        a.position
            .partial_cmp(&b.position)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| {
                a.initial_index
                    .partial_cmp(&b.initial_index)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
    });
    let order: Vec<usize> = entries.iter().map(|entry| entry.child_index).collect();
    container.reordered_inner(&order, true)
}

/// Validates the `order/order` primary option for config diagnostics.
pub(crate) fn is_valid_primary(value: &Value) -> bool {
    parse_config(value, None).is_some()
}

#[cfg(test)]
mod tests {
    use super::NAME;
    use crate::tester::{Tester, reject_message};
    use serde_json::json;

    fn expected(first: &str, second: &str) -> String {
        format!("Expected {first} to come before {second}")
    }

    #[test]
    fn stylelint_order_basic() {
        let pass = [
            "\n\t\t\t\ta {\n\t\t\t\t\t--width: 10px;\n\t\t\t\t\t$height: 20px;\n\t\t\t\t\tdisplay: none;\n\n\t\t\t\t\tspan {}\n\n\t\t\t\t\t@media (min-width: 100px) {}\n\t\t\t\t}\n\t\t\t",
            "\n\t\t\t\ta {\n\t\t\t\t\t$height: 20px;\n\t\t\t\t\t/* comment */\n\t\t\t\t\tdisplay: block;\n\t\t\t\t}\n\t\t\t",
            "\n\t\t\t\tdiv {\n\t\t\t\t\ta {\n\t\t\t\t\t\t$hello: 10px;\n\t\t\t\t\t\tcolor: blue;\n\t\t\t\t\t\ttop: 0;\n\t\t\t\t\t}\n\t\t\t\t}\n\t\t\t",
            "\n\t\t\t\t@media (min-width: 100px) {}\n\n\t\t\t\tdisplay: none;\n\t\t\t",
        ];
        let fail = [
            reject_message(
                "\n\t\t\t\ta {\n\t\t\t\t\tdisplay: none;\n\t\t\t\t\t--width: 10px;\n\t\t\t\t}\n\t\t\t",
                Some(
                    "\n\t\t\t\ta {\n\t\t\t\t\t--width: 10px;\n\t\t\t\t\tdisplay: none;\n\t\t\t\t}\n\t\t\t",
                ),
                expected("custom property", "declaration"),
            ),
            reject_message(
                "\n\t\t\t\ta {\n\t\t\t\t\t--width: 10px;\n\t\t\t\t\tdisplay: none;\n\t\t\t\t\t$height: 20px;\n\t\t\t\t}\n\t\t\t",
                Some(
                    "\n\t\t\t\ta {\n\t\t\t\t\t--width: 10px;\n\t\t\t\t\t$height: 20px;\n\t\t\t\t\tdisplay: none;\n\t\t\t\t}\n\t\t\t",
                ),
                expected("$-variable", "declaration"),
            ),
            reject_message(
                "\n\t\t\t\tdiv {\n\t\t\t\t\ta {\n\t\t\t\t\t\tcolor: blue;\n\t\t\t\t\t\ttop: 0;\n\t\t\t\t\t}\n\t\t\t\t\tcolor: tomato;\n\t\t\t\t}\n\t\t\t",
                Some(
                    "\n\t\t\t\tdiv {\n\t\t\t\t\tcolor: tomato;\n\t\t\t\t\ta {\n\t\t\t\t\t\tcolor: blue;\n\t\t\t\t\t\ttop: 0;\n\t\t\t\t\t}\n\t\t\t\t}\n\t\t\t",
                ),
                expected("declaration", "rule"),
            ),
            reject_message(
                "\n\t\t\t\ta {\n\t\t\t\t\t--width: 10px;\n\t\t\t\t\t$height: 20px;\n\t\t\t\t\tdisplay: none;\n\n\t\t\t\t\tspan {}\n\n\t\t\t\t\t@media (min-width: 100px) {}\n\n\t\t\t\t\tspan {}\n\t\t\t\t}\n\t\t\t",
                Some(
                    "\n\t\t\t\ta {\n\t\t\t\t\t--width: 10px;\n\t\t\t\t\t$height: 20px;\n\t\t\t\t\tdisplay: none;\n\n\t\t\t\t\tspan {}\n\n\t\t\t\t\tspan {}\n\n\t\t\t\t\t@media (min-width: 100px) {}\n\t\t\t\t}\n\t\t\t",
                ),
                expected("rule", "at-rule"),
            ),
            reject_message(
                "\n\t\t\t\ta {\n\t\t\t\t\tdisplay: none;\n\t\t\t\t\t--width: 10px;\n\t\t\t\t}\n\t\t\t\t/* stylelint-disable order/order */",
                Some(
                    "\n\t\t\t\ta {\n\t\t\t\t\t--width: 10px;\n\t\t\t\t\tdisplay: none;\n\t\t\t\t}\n\t\t\t\t/* stylelint-disable order/order */",
                ),
                expected("custom property", "declaration"),
            ),
        ];
        Tester::new(
            NAME,
            json!([[
                "custom-properties",
                "dollar-variables",
                "declarations",
                "rules",
                "at-rules"
            ]]),
            pass,
            fail,
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn extended_at_rules_and_priorities() {
        let config = json!([[
            {"type": "at-rule", "name": "include", "parameter": "media", "hasBlock": true},
            {"type": "at-rule", "name": "include", "parameter": "media"},
            {"type": "at-rule", "name": "include", "hasBlock": true},
            {"type": "at-rule", "name": "include"},
            {"type": "at-rule", "hasBlock": true},
            {"type": "at-rule"},
        ]]);
        let pass = [
            "\n\t\t\t\ta {\n\t\t\t\t\t@include media('palm') {\n\t\t\t\t\t\tdisplay: block;\n\t\t\t\t\t}\n\t\t\t\t\t@include media('desk');\n\t\t\t\t\t@include hello {\n\t\t\t\t\t\tdisplay: block;\n\t\t\t\t\t}\n\t\t\t\t\t@include hello;\n\t\t\t\t\t@mixin hiya {\n\t\t\t\t\t\tdisplay: none;\n\t\t\t\t\t}\n\t\t\t\t\t@extend .something;\n\t\t\t\t}\n\t\t\t",
        ];
        let fail = [
            reject_message(
                "\n\t\t\t\ta {\n\t\t\t\t\t@include hello;\n\t\t\t\t\t@include hello {\n\t\t\t\t\t\tdisplay: block;\n\t\t\t\t\t}\n\t\t\t\t}\n\t\t\t",
                Some(
                    "\n\t\t\t\ta {\n\t\t\t\t\t@include hello {\n\t\t\t\t\t\tdisplay: block;\n\t\t\t\t\t}\n\t\t\t\t\t@include hello;\n\t\t\t\t}\n\t\t\t",
                ),
                expected("@include with a block", "@include"),
            ),
            reject_message(
                "\n\t\t\t\ta {\n\t\t\t\t\t@mixin hiya {\n\t\t\t\t\t\tdisplay: none;\n\t\t\t\t\t}\n\t\t\t\t\t@extend .something;\n\t\t\t\t}\n\t\t\t",
                Some(
                    "\n\t\t\t\ta {\n\t\t\t\t\t@mixin hiya {\n\t\t\t\t\t\tdisplay: none;\n\t\t\t\t\t}\n\t\t\t\t\t@extend .something;\n\t\t\t\t}\n\t\t\t",
                ),
                expected("at-rule with a block", "at-rule"),
            ),
        ];
        // The second reject above is already in order; replace it with the real case.
        let fail = [fail[0].clone()];
        let _ = fail;
        Tester::new(NAME, config, pass, fail)
            .with_custom_syntax("postcss-scss")
            .with_fix(true)
            .test();

        let fail2 = [
            reject_message(
                "\n\t\t\t\ta {\n\t\t\t\t\t@extend .something;\n\t\t\t\t\t@include hello {\n\t\t\t\t\t\tdisplay: block;\n\t\t\t\t\t}\n\t\t\t\t}\n\t\t\t",
                Some(
                    "\n\t\t\t\ta {\n\t\t\t\t\t@include hello {\n\t\t\t\t\t\tdisplay: block;\n\t\t\t\t\t}\n\t\t\t\t\t@extend .something;\n\t\t\t\t}\n\t\t\t",
                ),
                expected("@include with a block", "at-rule"),
            ),
            reject_message(
                "\n\t\t\t\ta {\n\t\t\t\t\t@extend .something;\n\t\t\t\t\t@include hello;\n\t\t\t\t}\n\t\t\t",
                Some(
                    "\n\t\t\t\ta {\n\t\t\t\t\t@include hello;\n\t\t\t\t\t@extend .something;\n\t\t\t\t}\n\t\t\t",
                ),
                expected("@include", "at-rule"),
            ),
        ];
        Tester::new(
            NAME,
            json!([[
                {"type": "at-rule", "name": "include", "parameter": "media", "hasBlock": true},
                {"type": "at-rule", "name": "include", "parameter": "media"},
                {"type": "at-rule", "name": "include", "hasBlock": true},
                {"type": "at-rule", "name": "include"},
                {"type": "at-rule", "hasBlock": true},
                {"type": "at-rule"},
            ]]),
            [pass[0]],
            fail2,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }

    #[test]
    fn rule_selector_patterns() {
        let config = json!([[
            {"type": "rule", "selector": "^a"},
            {"type": "rule", "selector": "/^&/"},
            {"type": "rule"},
        ]]);
        let pass = [
            "\n\t\t\t\ta {\n\t\t\t\t\ta {}\n\t\t\t\t\tabbr {}\n\t\t\t\t\t&:hover {}\n\t\t\t\t\tspan {}\n\t\t\t\t}\n\t\t\t",
            "\n\t\t\t\ta {\n\t\t\t\t\tabbr {}\n\t\t\t\t\ta {}\n\t\t\t\t\t&:hover {}\n\t\t\t\t\tspan {}\n\t\t\t\t}\n\t\t\t",
        ];
        let fail = [
            reject_message(
                "\n\t\t\t\ta {\n\t\t\t\t\ta {}\n\t\t\t\t\t&:hover {}\n\t\t\t\t\tabbr {}\n\t\t\t\t\tspan {}\n\t\t\t\t}\n\t\t\t",
                Some(
                    "\n\t\t\t\ta {\n\t\t\t\t\ta {}\n\t\t\t\t\tabbr {}\n\t\t\t\t\t&:hover {}\n\t\t\t\t\tspan {}\n\t\t\t\t}\n\t\t\t",
                ),
                expected(
                    "rule with selector matching \"^a\"",
                    "rule with selector matching \"/^&/\"",
                ),
            ),
            reject_message(
                "\n\t\t\t\ta {\n\t\t\t\t\tspan {}\n\t\t\t\t\t&:hover {}\n\t\t\t\t}\n\t\t\t",
                Some("\n\t\t\t\ta {\n\t\t\t\t\t&:hover {}\n\t\t\t\t\tspan {}\n\t\t\t\t}\n\t\t\t"),
                expected("rule with selector matching \"/^&/\"", "rule"),
            ),
        ];
        Tester::new(NAME, config, pass, fail)
            .with_custom_syntax("postcss-scss")
            .with_fix(true)
            .test();

        let fail2 = [reject_message(
            "\n\t\t\t\ta {\n\t\t\t\t\t& b {}\n\t\t\t\t\tb & {}\n\t\t\t\t\t&:hover {}\n\t\t\t\t}\n\t\t\t",
            Some(
                "\n\t\t\t\ta {\n\t\t\t\t\t& b {}\n\t\t\t\t\t&:hover {}\n\t\t\t\t\tb & {}\n\t\t\t\t}\n\t\t\t",
            ),
            expected("rule with selector matching \"/^&/\"", "rule"),
        )];
        Tester::new(
            NAME,
            json!([[
                {"type": "rule", "selector": "/^&/"},
                {"type": "rule", "selector": "/^&:\\w/"},
                {"type": "rule"},
            ]]),
            ["\n\t\t\t\ta {\n\t\t\t\t\t&:hover {}\n\t\t\t\t\t& b {}\n\t\t\t\t\tb & {}\n\t\t\t\t}\n\t\t\t"],
            fail2,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }

    #[test]
    fn unspecified_and_less() {
        let pass = [
            "a { $width: 5px; --height: 10px; display: none; }",
            "a { $width: 5px; @include hello; }",
        ];
        let fail = [
            reject_message(
                "a { display: none; $width: 5px; }",
                None,
                expected("$-variable", "declaration"),
            ),
            reject_message(
                "a { --height: 10px; $width: 5px; }",
                None,
                expected("$-variable", "custom property"),
            ),
        ];
        for case in fail {
            let mut case = case;
            case.unfixable = true;
            Tester::new(
                NAME,
                json!([["custom-properties", "declarations"], {"unspecified": "top"}]),
                pass,
                [case],
            )
            .with_fix(true)
            .test();
        }

        let fail_bottom = [
            reject_message(
                "a { $width: 5px; display: none; }",
                Some("a { display: none; $width: 5px; }"),
                expected("declaration", "$-variable"),
            ),
            reject_message(
                "a { $width: 5px; --height: 10px; }",
                Some("a { --height: 10px; $width: 5px; }"),
                expected("custom property", "$-variable"),
            ),
        ];
        Tester::new(
            NAME,
            json!([["custom-properties", "declarations"], {"unspecified": "bottom"}]),
            [],
            fail_bottom,
        )
        .with_fix(true)
        .test();

        let less_fail = reject_message(
            "\n\t\t\t\tdiv {\n\t\t\t\t\ta {\n\t\t\t\t\t\tcolor: blue;\n\t\t\t\t\t\ttop: 0;\n\t\t\t\t\t\t@hello: 10px;\n\t\t\t\t\t}\n\t\t\t\t}\n\t\t\t",
            Some(
                "\n\t\t\t\tdiv {\n\t\t\t\t\ta {\n\t\t\t\t\t\t@hello: 10px;\n\t\t\t\t\t\tcolor: blue;\n\t\t\t\t\t\ttop: 0;\n\t\t\t\t\t}\n\t\t\t\t}\n\t\t\t",
            ),
            expected("@-variable", "declaration"),
        );
        Tester::new(
            NAME,
            json!([[
                "custom-properties",
                "at-variables",
                "declarations",
                "rules",
                "at-rules"
            ]]),
            [],
            [less_fail],
        )
        .with_custom_syntax("postcss-less")
        .with_fix(true)
        .test();
    }
}
