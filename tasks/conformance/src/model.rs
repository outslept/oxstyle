use std::collections::BTreeMap;

use oxstyle::Syntax;
use serde::Deserialize;
use serde_json::Value;

/// Marker emitted by `scripts/extract-tests.mjs` when a test configuration
/// or message expectation is a dynamic JavaScript function.
pub(crate) const JS_FN_MARKER: &str = "__oxstyle_JS_FUNCTION__";

/// Maximum character length for single-line CSS previews in `failures.snap`.
const MAX_CODE_PREVIEW_CHARS: usize = 100;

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
    #[allow(dead_code)]
    pub(crate) description: Option<String>,
    #[serde(default)]
    pub(crate) skip: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RejectCase {
    pub(crate) code: String,
    #[serde(default)]
    pub(crate) code_filename: Option<String>,
    #[allow(dead_code)]
    pub(crate) description: Option<String>,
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
            Self::Message => "Message",
            Self::Span => "Span",
            Self::Fix => "Fix",
            Self::EditInfo => "EditInfo",
        }
    }
}

/// Syntax bucket used for per-syntax accounting. Includes `Unsupported` so the
/// sum across syntax buckets always equals the global total.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SyntaxSlot {
    Supported(Syntax),
    Unsupported,
}

impl SyntaxSlot {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Supported(Syntax::Css) => "css",
            Self::Supported(Syntax::Scss) => "scss",
            Self::Supported(Syntax::Sass) => "sass",
            Self::Supported(Syntax::Less) => "less",
            Self::Unsupported => "other",
        }
    }
}

/// Case accounting counters.
///
/// Mathematical invariant:
/// `extracted == strict + perr + failed + panic + skip_syntax + skip_flag`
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
    pub(crate) unsupported: Tally,
}

impl BySyntax {
    pub(crate) fn slot_mut(&mut self, slot: SyntaxSlot) -> &mut Tally {
        match slot {
            SyntaxSlot::Supported(Syntax::Css) => &mut self.css,
            SyntaxSlot::Supported(Syntax::Scss) => &mut self.scss,
            SyntaxSlot::Supported(Syntax::Sass) => &mut self.sass,
            SyntaxSlot::Supported(Syntax::Less) => &mut self.less,
            SyntaxSlot::Unsupported => &mut self.unsupported,
        }
    }

    pub(crate) fn add(&mut self, other: &Self) {
        self.css.add(&other.css);
        self.scss.add(&other.scss);
        self.sass.add(&other.sass);
        self.less.add(&other.less);
        self.unsupported.add(&other.unsupported);
    }

    pub(crate) fn total(&self) -> Tally {
        let mut sum = Tally::default();
        sum.add(&self.css);
        sum.add(&self.scss);
        sum.add(&self.sass);
        sum.add(&self.less);
        sum.add(&self.unsupported);
        sum
    }
}

/// A single failing or panicking test case with canonical coordinates.
#[derive(Debug, Clone)]
pub(crate) struct FailureRecord {
    pub(crate) kind: FailureKind,
    /// Canonical coordinate: `<rule>[g<group_idx>.<accept|reject>#<case_idx>]`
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
