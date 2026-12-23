use std::collections::BTreeMap;

use oxstyle::Syntax;
use serde::Deserialize;
use serde_json::Value;

pub(crate) const JS_FN_MARKER: &str = "__oxstyle_JS_FUNCTION__";

const MAX_CODE_PREVIEW_CHARS: usize = 100;

#[derive(Debug, Default, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ExtractionStats {
    #[serde(default)]
    pub(crate) files_discovered: usize,
    #[serde(default)]
    pub(crate) files_processed: usize,
    #[serde(default)]
    pub(crate) files_failed: usize,
    #[serde(default)]
    pub(crate) empty_files: usize,
    #[serde(default)]
    pub(crate) rules_discovered: usize,
    #[serde(default)]
    pub(crate) rules_with_tests: usize,
    #[serde(default)]
    pub(crate) groups_extracted: usize,
    #[serde(default)]
    pub(crate) accept_cases: usize,
    #[serde(default)]
    pub(crate) reject_cases: usize,
}

impl ExtractionStats {
    fn add(&mut self, other: &Self) {
        self.files_discovered += other.files_discovered;
        self.files_processed += other.files_processed;
        self.files_failed += other.files_failed;
        self.empty_files += other.empty_files;
        self.rules_discovered += other.rules_discovered;
        self.rules_with_tests += other.rules_with_tests;
        self.groups_extracted += other.groups_extracted;
        self.accept_cases += other.accept_cases;
        self.reject_cases += other.reject_cases;
    }

    fn validate(&self, context: &str) -> Result<(), String> {
        if self.files_discovered != self.files_processed + self.files_failed {
            return Err(format!(
                "extraction file accounting mismatch in {context}: \
                 discovered={} processed={} failed={}",
                self.files_discovered, self.files_processed, self.files_failed
            ));
        }
        if self.files_failed != 0 {
            return Err(format!(
                "extraction failed for {} file(s) in {context}",
                self.files_failed
            ));
        }
        if self.empty_files > self.files_processed {
            return Err(format!(
                "extraction empty-file count exceeds processed files in {context}: \
                 empty={} processed={}",
                self.empty_files, self.files_processed
            ));
        }
        if self.rules_with_tests > self.rules_discovered {
            return Err(format!(
                "extraction rule accounting mismatch in {context}: \
                 with_tests={} discovered={}",
                self.rules_with_tests, self.rules_discovered
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Default, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ExtractionLimitations {
    #[serde(default)]
    pub(crate) test_rule_configs: usize,
    #[serde(default)]
    pub(crate) unsupported_test_generators: usize,
    #[serde(default)]
    pub(crate) describe_skip_blocks: usize,
    #[serde(default)]
    pub(crate) stub_operations: BTreeMap<String, BTreeMap<String, usize>>,
}

impl ExtractionLimitations {
    #[must_use]
    pub(crate) fn stub_operation_total(&self) -> usize {
        self.stub_operations
            .values()
            .flat_map(BTreeMap::values)
            .sum()
    }
}

#[derive(Debug, Default, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ExtractionMetadata {
    #[serde(default)]
    pub(crate) schema_version: u32,
    #[serde(flatten)]
    pub(crate) totals: ExtractionStats,
    #[serde(default)]
    pub(crate) limitations: ExtractionLimitations,
    #[serde(default)]
    pub(crate) empty_test_files: Vec<String>,
    #[serde(default)]
    pub(crate) rules_without_tests: Vec<String>,
    #[serde(default)]
    pub(crate) suites: BTreeMap<String, ExtractionStats>,
}

impl ExtractionMetadata {
    pub(crate) fn validate(&self, rules: &BTreeMap<String, Vec<TestGroup>>) -> Result<(), String> {
        if self.schema_version != 1 {
            return Err(format!(
                "unsupported extraction metadata schema version {}",
                self.schema_version
            ));
        }
        self.totals.validate("total")?;

        let mut suites_total = ExtractionStats::default();
        for (suite, stats) in &self.suites {
            stats.validate(suite)?;
            suites_total.add(stats);
        }
        if suites_total != self.totals {
            return Err(format!(
                "extraction suite totals do not match global totals: \
                 suites={suites_total:?} totals={:?}",
                self.totals
            ));
        }

        let mut groups = 0usize;
        let mut accept = 0usize;
        let mut reject = 0usize;
        for rule_groups in rules.values() {
            groups += rule_groups.len();
            for group in rule_groups {
                accept += group.accept.len();
                reject += group.reject.len();
            }
        }
        if self.totals.groups_extracted != groups {
            return Err(format!(
                "extraction group count mismatch: metadata={} corpus={groups}",
                self.totals.groups_extracted
            ));
        }
        if self.totals.accept_cases != accept || self.totals.reject_cases != reject {
            return Err(format!(
                "extraction case count mismatch: metadata accept={} reject={}, \
                 corpus accept={accept} reject={reject}",
                self.totals.accept_cases, self.totals.reject_cases
            ));
        }
        if self.totals.rules_with_tests != rules.len() {
            return Err(format!(
                "extraction rule count mismatch: metadata={} corpus={}",
                self.totals.rules_with_tests,
                rules.len()
            ));
        }
        if self.empty_test_files.len() != self.totals.empty_files {
            return Err(format!(
                "extraction empty-file label count mismatch: labels={} count={}",
                self.empty_test_files.len(),
                self.totals.empty_files
            ));
        }
        let missing_rules = self.totals.rules_discovered - self.totals.rules_with_tests;
        if self.rules_without_tests.len() != missing_rules {
            return Err(format!(
                "extraction missing-rule label count mismatch: labels={} count={missing_rules}",
                self.rules_without_tests.len()
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Deserialize)]
pub(crate) struct ExtractedCorpus {
    pub(crate) metadata: ExtractionMetadata,
    pub(crate) rules: BTreeMap<String, Vec<TestGroup>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TestGroup {
    pub(crate) rule_name: String,
    pub(crate) config: Value,
    #[serde(default)]
    pub(crate) language_options: Option<Value>,
    pub(crate) custom_syntax: Option<String>,
    #[serde(default)]
    pub(crate) fix: bool,
    #[serde(default)]
    pub(crate) compute_edit_info: bool,
    #[serde(default)]
    pub(crate) extra_rules: Option<Value>,
    #[serde(default)]
    pub(crate) accept: Vec<AcceptCase>,
    #[serde(default)]
    pub(crate) reject: Vec<RejectCase>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AcceptCase {
    pub(crate) code: String,
    #[serde(default)]
    pub(crate) code_filename: Option<String>,
    #[serde(default)]
    pub(crate) skip: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RejectCase {
    pub(crate) code: String,
    #[serde(default)]
    pub(crate) code_filename: Option<String>,
    #[serde(default)]
    pub(crate) skip: bool,
    pub(crate) fixed: Option<String>,
    #[serde(default)]
    pub(crate) unfixable: bool,
    pub(crate) warnings: Vec<ExpectedWarning>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ExpectedWarning {
    /// Whether the test object has an explicit `fix` property. Stylelint's test
    /// harness only compares edit info when the expected warning declares `fix`
    /// (including `fix: undefined`).
    #[serde(default)]
    pub(crate) has_fix: bool,
    #[serde(default)]
    pub(crate) rule: Option<String>,
    pub(crate) message: Option<String>,
    pub(crate) line: Option<usize>,
    pub(crate) column: Option<usize>,
    pub(crate) end_line: Option<usize>,
    pub(crate) end_column: Option<usize>,
    pub(crate) edit_info: Option<ExpectedEditInfo>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct ExpectedEditInfo {
    pub(crate) range: [u32; 2],
    pub(crate) text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum FailureKind {
    Panic,
    UnsupportedConfig,
    UnsupportedJsConfig,
    ParseErrorOnAccept,
    ParseErrorOnReject,
    UnexpectedWarning,
    WarningCount,
    Rule,
    Message,
    Span,
    Fix,
    EditInfo,
}

impl FailureKind {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Panic => "Panic",
            Self::UnsupportedConfig => "UnsupportedConfig",
            Self::UnsupportedJsConfig => "UnsupportedJsConfig",
            Self::ParseErrorOnAccept => "ParseErrorOnAccept",
            Self::ParseErrorOnReject => "ParseErrorOnReject",
            Self::UnexpectedWarning => "UnexpectedWarning",
            Self::WarningCount => "WarningCount",
            Self::Rule => "Rule",
            Self::Message => "Message",
            Self::Span => "Span",
            Self::Fix => "Fix",
            Self::EditInfo => "EditInfo",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SyntaxSlot {
    Supported(Syntax),
    Html,
    CssInJs,
    HeadWithoutARun,
    DeclarationsWithoutARun,
    Unsupported,
}

impl SyntaxSlot {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Supported(Syntax::Css)
            | Self::HeadWithoutARun
            | Self::DeclarationsWithoutARun => "css",
            Self::Supported(Syntax::Scss) => "scss",
            Self::Supported(Syntax::Sass) => "sass",
            Self::Supported(Syntax::Less) => "less",
            Self::Html => "html",
            Self::CssInJs => "css-in-js",
            Self::Unsupported => "other",
        }
    }
}

#[derive(Default, Debug, Clone, PartialEq, Eq)]
pub(crate) struct Tally {
    pub(crate) extracted: usize,
    pub(crate) strict: usize,
    pub(crate) perr: usize,
    pub(crate) failed: usize,
    pub(crate) panic: usize,
    pub(crate) skip_syntax: usize,
    pub(crate) skip_flag: usize,
}

impl Tally {
    pub(crate) fn evaluated(&self) -> usize {
        self.strict + self.perr + self.failed + self.panic
    }

    pub(crate) fn skipped(&self) -> usize {
        self.skip_syntax + self.skip_flag
    }

    pub(crate) fn accounted(&self) -> usize {
        self.evaluated() + self.skipped()
    }

    pub(crate) fn strict_pct(&self) -> f64 {
        let eval = self.evaluated();
        if eval == 0 {
            0.0
        } else {
            (self.strict as f64 / eval as f64) * 100.0
        }
    }

    pub(crate) fn lenient_pct(&self) -> f64 {
        let eval = self.evaluated();
        if eval == 0 {
            0.0
        } else {
            ((self.strict + self.perr) as f64 / eval as f64) * 100.0
        }
    }

    pub(crate) fn add(&mut self, other: &Self) {
        self.extracted += other.extracted;
        self.strict += other.strict;
        self.perr += other.perr;
        self.failed += other.failed;
        self.panic += other.panic;
        self.skip_syntax += other.skip_syntax;
        self.skip_flag += other.skip_flag;
    }

    pub(crate) fn assert_balanced(&self, context: &str) {
        assert_eq!(
            self.extracted,
            self.accounted(),
            "case accounting mismatch in {context}: extracted={}, accounted={} \
             (strict={}, perr={}, failed={}, panic={}, skip_syntax={}, skip_flag={})",
            self.extracted,
            self.accounted(),
            self.strict,
            self.perr,
            self.failed,
            self.panic,
            self.skip_syntax,
            self.skip_flag,
        );
    }
}

#[derive(Default, Debug, Clone)]
pub(crate) struct BySyntax {
    pub(crate) css: Tally,
    pub(crate) scss: Tally,
    pub(crate) sass: Tally,
    pub(crate) less: Tally,
    pub(crate) html: Tally,
    pub(crate) css_in_js: Tally,
    pub(crate) unsupported: Tally,
}

impl BySyntax {
    pub(crate) fn slot_mut(&mut self, slot: SyntaxSlot) -> &mut Tally {
        match slot {
            SyntaxSlot::Supported(Syntax::Css)
            | SyntaxSlot::HeadWithoutARun
            | SyntaxSlot::DeclarationsWithoutARun => &mut self.css,
            SyntaxSlot::Supported(Syntax::Scss) => &mut self.scss,
            SyntaxSlot::Supported(Syntax::Sass) => &mut self.sass,
            SyntaxSlot::Supported(Syntax::Less) => &mut self.less,
            SyntaxSlot::Html => &mut self.html,
            SyntaxSlot::CssInJs => &mut self.css_in_js,
            SyntaxSlot::Unsupported => &mut self.unsupported,
        }
    }

    pub(crate) fn add(&mut self, other: &Self) {
        self.css.add(&other.css);
        self.scss.add(&other.scss);
        self.sass.add(&other.sass);
        self.less.add(&other.less);
        self.html.add(&other.html);
        self.css_in_js.add(&other.css_in_js);
        self.unsupported.add(&other.unsupported);
    }

    pub(crate) fn total(&self) -> Tally {
        let mut sum = Tally::default();
        sum.add(&self.css);
        sum.add(&self.scss);
        sum.add(&self.sass);
        sum.add(&self.less);
        sum.add(&self.html);
        sum.add(&self.css_in_js);
        sum.add(&self.unsupported);
        sum
    }
}

#[derive(Debug, Clone)]
pub(crate) struct FailureRecord {
    pub(crate) kind: FailureKind,
    pub(crate) coord: String,
    pub(crate) syntax: &'static str,
    pub(crate) detail: String,
    pub(crate) code_preview: String,
}

#[derive(Default)]
pub(crate) struct RuleReport {
    pub(crate) rule_name: String,
    pub(crate) tally: Tally,
    pub(crate) by_syntax: BySyntax,
    pub(crate) failures_by_kind: BTreeMap<FailureKind, usize>,
    pub(crate) failures: Vec<FailureRecord>,
}

impl RuleReport {
    pub(crate) fn new(rule_name: String) -> Self {
        Self {
            rule_name,
            ..Self::default()
        }
    }

    pub(crate) fn status_tag(&self) -> &'static str {
        if self.tally.panic > 0 {
            "PANIC"
        } else if self.tally.evaluated() == 0 {
            "SKIP "
        } else if self.tally.failed == 0 && self.tally.perr == 0 {
            "PASS "
        } else if self.tally.failed == 0 {
            "PERR "
        } else {
            "FAIL "
        }
    }

    pub(crate) fn record_skip_flag(&mut self, slot: SyntaxSlot) {
        self.tally.skip_flag += 1;
        self.by_syntax.slot_mut(slot).skip_flag += 1;
    }

    pub(crate) fn record_skip_syntax(&mut self, slot: SyntaxSlot) {
        self.tally.skip_syntax += 1;
        self.by_syntax.slot_mut(slot).skip_syntax += 1;
    }

    pub(crate) fn record_strict_pass(&mut self, slot: SyntaxSlot) {
        self.tally.strict += 1;
        self.by_syntax.slot_mut(slot).strict += 1;
    }

    pub(crate) fn record_perr_pass(&mut self, slot: SyntaxSlot) {
        self.tally.perr += 1;
        self.by_syntax.slot_mut(slot).perr += 1;
    }

    pub(crate) fn record_failure(
        &mut self,
        slot: SyntaxSlot,
        kind: FailureKind,
        coord: String,
        code: &str,
        detail: String,
    ) {
        if kind == FailureKind::Panic {
            self.tally.panic += 1;
            self.by_syntax.slot_mut(slot).panic += 1;
        } else {
            self.tally.failed += 1;
            self.by_syntax.slot_mut(slot).failed += 1;
        }
        *self.failures_by_kind.entry(kind).or_insert(0) += 1;
        self.failures.push(FailureRecord {
            kind,
            coord,
            syntax: slot.as_str(),
            detail,
            code_preview: sanitize_code_preview(code),
        });
    }
}

pub(crate) fn sanitize_code_preview(code: &str) -> String {
    let mut out = String::with_capacity(code.len().min(MAX_CODE_PREVIEW_CHARS + 16));
    for (idx, ch) in code.chars().enumerate() {
        if idx >= MAX_CODE_PREVIEW_CHARS {
            out.push_str("...");
            break;
        }
        match ch {
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\\' => out.push_str("\\\\"),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::FailureKind;

    #[test]
    fn failure_kind_order_matches_snapshot_output() {
        let expected = [
            FailureKind::Panic,
            FailureKind::UnsupportedConfig,
            FailureKind::UnsupportedJsConfig,
            FailureKind::ParseErrorOnAccept,
            FailureKind::ParseErrorOnReject,
            FailureKind::UnexpectedWarning,
            FailureKind::WarningCount,
            FailureKind::Rule,
            FailureKind::Message,
            FailureKind::Span,
            FailureKind::Fix,
            FailureKind::EditInfo,
        ];
        let mut actual = expected;
        actual.sort();
        assert_eq!(actual, expected);
    }
}
