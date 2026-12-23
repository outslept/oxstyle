//! The canonical owned result model shared by every reporting frontend.

use rustc_hash::FxHashMap;
use std::{fmt, path::Path};

use oxstyle::{Linted, RunFile, RunRule};
use serde::{Serialize, Serializer};

use crate::format::{Context, render};
use crate::presentation::{ColorChoice, Terminal};

/// A warning severity, matching Stylelint's `Severity` union plus unknown values.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Severity {
    #[default]
    Error,
    Warning,
    Info,
    Success,
    /// A severity outside the known set, preserved as Stylelint receives it.
    Unknown(String),
}

impl Severity {
    /// Stylelint string form; unknown severities are preserved as received.
    #[must_use]
    pub fn as_str(&self) -> &str {
        match self {
            Self::Error => "error",
            Self::Warning => "warning",
            Self::Info => "info",
            Self::Success => "success",
            Self::Unknown(name) => name,
        }
    }

    /// Parses a known severity name, preserving anything else as [`Severity::Unknown`].
    #[must_use]
    pub fn from_name(name: &str) -> Self {
        match name {
            "error" => Self::Error,
            "warning" => Self::Warning,
            "info" => Self::Info,
            "success" => Self::Success,
            _ => Self::Unknown(name.to_owned()),
        }
    }
}

impl fmt::Display for Severity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl Serialize for Severity {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(self.as_str())
    }
}

/// How a rule can be fixed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Fixable {
    #[default]
    No,
    Yes,
    TruthyOnly,
}

impl Fixable {
    /// Strict `fixable === true` check.
    #[must_use]
    pub(crate) const fn is_strict(self) -> bool {
        matches!(self, Self::Yes)
    }

    /// Truthy `fixable` check.
    #[must_use]
    pub(crate) const fn is_truthy(self) -> bool {
        matches!(self, Self::Yes | Self::TruthyOnly)
    }
}

/// `stylelint`'s `RuleMeta`, reduced to the fields the formatters read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RuleMetadata {
    pub url: Option<String>,
    pub deprecated: bool,
    pub fixable: Fixable,
}

impl RuleMetadata {
    /// Builds metadata for a built-in Stylelint, `stylelint-order`, `stylelint-scss`,
    /// `stylelint-less` or stylelint-stylistic rule.
    #[must_use]
    pub fn new(name: &str, fixable: Fixable) -> Self {
        let url = if let Some(rule) = name.strip_prefix("order/") {
            format!(
                "https://github.com/hudochenkov/stylelint-order/blob/master/rules/{rule}/README.md"
            )
        } else if let Some(rule) = name.strip_prefix("scss/") {
            format!("https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/{rule}")
        } else if let Some(rule) = name.strip_prefix("less/") {
            format!(
                "https://github.com/stylelint-less/stylelint-less/blob/main/packages/stylelint-less/src/rules/{rule}"
            )
        } else if let Some(rest) = name.strip_prefix("@stylistic/") {
            let rule = rest
                .strip_prefix("scss/")
                .or_else(|| rest.strip_prefix("less/"))
                .unwrap_or(rest);
            format!("https://stylelint-stylistic.github.io/rules/{rule}")
        } else {
            format!("https://stylelint.io/user-guide/rules/{name}/")
        };
        Self {
            url: Some(url),
            deprecated: false,
            fixable,
        }
    }
}

/// The `fix` field of a warning.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct WarningFix {
    pub range: [u32; 2],
    pub text: String,
}

/// One lint warning, mirroring `stylelint`'s `Warning`.
///
/// Absent optional fields are `None`; `JSON.stringify` omits `undefined`
/// values, which is what `skip_serializing_if` reproduces.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Warning {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub column: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end_line: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end_column: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fix: Option<WarningFix>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rule: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub severity: Option<Severity>,
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

/// One entry of `LintResult.parseErrors`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ParseError {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub column: Option<usize>,
    pub stylelint_type: String,
    pub text: String,
}

/// One entry of `LintResult.deprecations`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Deprecation {
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
}

/// One entry of `LintResult.invalidOptionWarnings`.
///
/// The JSON shape is an object with a `text` field, not a bare string: the report
/// serializes each lint result as-is, so a plain `Vec<&str>` would drop a nesting level.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct InvalidOptionWarning {
    pub text: String,
}

/// A rule that fixed at least one problem, as reported by `verboseFormatter`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FixedRule {
    pub rule: String,
    pub count: usize,
}

/// One lint result, mirroring `stylelint`'s `LintResult`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LintResult {
    pub source: Option<String>,
    pub errored: bool,
    pub warnings: Vec<Warning>,
    pub parse_errors: Vec<ParseError>,
    pub deprecations: Vec<Deprecation>,
    pub invalid_option_warnings: Vec<InvalidOptionWarning>,
    /// Flattened `_postcssResult.stylelint.fixersData`, preserving entry order.
    pub fixed_rules: Vec<FixedRule>,
    pub ignored: bool,
    pub autofixed: bool,
}

/// The results of one run plus the rule metadata their formatters need.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub results: Vec<LintResult>,
    pub rule_metadata: FxHashMap<String, RuleMetadata>,
}

impl Report {
    /// Converts engine results into the canonical model, keeping config issues in
    /// `invalidOptionWarnings`.
    pub fn from_run_files(files: impl IntoIterator<Item = RunFile>) -> Self {
        Self::from_run_files_with_mode(files, true)
    }

    /// Converts engine results for the CLI, which prints config issues separately and
    /// leaves `invalidOptionWarnings` out of formatter results.
    pub fn from_run_files_without_config_issues(files: impl IntoIterator<Item = RunFile>) -> Self {
        Self::from_run_files_with_mode(files, false)
    }

    fn from_run_files_with_mode(
        files: impl IntoIterator<Item = RunFile>,
        include_config_issues: bool,
    ) -> Self {
        let files = files.into_iter();
        let mut results = Vec::with_capacity(files.size_hint().0);
        let mut rule_metadata: FxHashMap<String, RuleMetadata> = FxHashMap::default();
        for file in files {
            let (result, rules) = from_run_file(file, include_config_issues);
            for rule in rules {
                let fixable = if rule.fixable {
                    Fixable::Yes
                } else {
                    Fixable::No
                };
                if let Some(existing) = rule_metadata.get_mut(&rule.name) {
                    existing.fixable = fixable;
                } else {
                    let metadata = RuleMetadata::new(&rule.name, fixable);
                    rule_metadata.insert(rule.name, metadata);
                }
            }
            results.push(result);
        }
        Self {
            results,
            rule_metadata,
        }
    }

    /// Wraps already-converted results with empty rule metadata.
    #[must_use]
    pub fn from_results(results: Vec<LintResult>) -> Self {
        Self {
            results,
            rule_metadata: FxHashMap::default(),
        }
    }

    /// Whether any result is errored.
    #[must_use]
    pub fn errored(&self) -> bool {
        self.results.iter().any(|result| result.errored)
    }

    /// Total number of warnings across all results.
    #[must_use]
    pub fn warning_count(&self) -> usize {
        self.results
            .iter()
            .map(|result| result.warnings.len())
            .sum()
    }

    /// Renders the report with the selected formatter and terminal context.
    ///
    /// Relative paths are resolved against the process working directory; if it cannot be
    /// read, `cwd` is used instead.
    ///
    /// # Panics
    ///
    /// Panics for a severity other than `error` or `warning` in the `string` and
    /// `verbose` formatters, as Stylelint throws for it.
    ///
    /// # Examples
    ///
    /// ```
    /// use std::path::Path;
    ///
    /// use oxstyle_report::{
    ///     ColorChoice, Formatter, LintResult, Report, Severity, Terminal, Warning,
    /// };
    ///
    /// let report = Report::from_results(vec![LintResult {
    ///     source: Some("a.css".into()),
    ///     warnings: vec![Warning {
    ///         line: Some(1),
    ///         column: Some(2),
    ///         rule: Some("color-no-invalid-hex".into()),
    ///         severity: Some(Severity::Error),
    ///         text: "Unexpected invalid hex color".to_owned(),
    ///         ..Warning::default()
    ///     }],
    ///     ..LintResult::default()
    /// }]);
    ///
    /// assert_eq!(
    ///     report.render(
    ///         Formatter::Compact,
    ///         Path::new("."),
    ///         Terminal::default(),
    ///         ColorChoice::Never,
    ///     ),
    ///     "a.css: line 1, col 2, error - Unexpected invalid hex color\n",
    /// );
    /// ```
    #[must_use]
    pub fn render(
        &self,
        formatter: oxstyle::Formatter,
        cwd: &Path,
        terminal: Terminal,
        color: ColorChoice,
    ) -> String {
        let process_cwd = std::env::current_dir().unwrap_or_else(|_| cwd.to_path_buf());
        let mut ctx = Context::new(cwd, &process_cwd, terminal, &self.rule_metadata);
        ctx.color = color;
        render(formatter, &self.results, &ctx)
    }
}

fn from_run_file(file: RunFile, include_config_issues: bool) -> (LintResult, Vec<RunRule>) {
    let Some(linted) = file.linted else {
        return (
            LintResult {
                source: Some(file.source),
                ignored: true,
                ..LintResult::default()
            },
            Vec::new(),
        );
    };
    let Linted {
        warnings,
        edit_infos,
        fixed: _,
        autofixed,
        fixed_rules,
        rules,
        cached,
        rule_timings: _,
    } = linted;
    let invalid_option_warnings = if include_config_issues {
        file.invalid_option_warnings
            .into_iter()
            .map(|text| InvalidOptionWarning { text })
            .collect()
    } else {
        Vec::new()
    };
    let custom_urls: Option<FxHashMap<&str, &str>> = if rules.iter().any(|rule| rule.url.is_some())
    {
        Some(
            rules
                .iter()
                .filter_map(|rule| rule.url.as_deref().map(|url| (rule.name.as_str(), url)))
                .collect(),
        )
    } else {
        None
    };
    let mut infos = edit_infos.into_iter();
    let warnings: Vec<Warning> = warnings
        .into_iter()
        .map(|warning| {
            let fix = infos.next().flatten().map(|info| WarningFix {
                range: info.range,
                text: info.text,
            });
            let url = custom_urls
                .as_ref()
                .and_then(|urls| urls.get(warning.rule))
                .map(|url| (*url).to_owned());
            Warning {
                line: Some(warning.line),
                column: Some(warning.column),
                end_line: Some(warning.end_line),
                end_column: Some(warning.end_column),
                fix,
                rule: Some(warning.rule.to_owned()),
                severity: Some(Severity::from_name(warning.severity)),
                text: warning.text,
                url,
            }
        })
        .collect();
    let fixed_rules = fixed_rules
        .into_iter()
        .map(|(rule, count)| FixedRule { rule, count })
        .collect();
    // Config invalid-option warnings make the result errored in the API shape.
    let errored = !invalid_option_warnings.is_empty()
        || warnings
            .iter()
            .any(|warning| warning.severity == Some(Severity::Error));
    (
        LintResult {
            source: Some(file.source),
            errored,
            warnings,
            parse_errors: Vec::new(),
            deprecations: Vec::new(),
            invalid_option_warnings,
            fixed_rules,
            ignored: cached,
            autofixed,
        },
        rules,
    )
}

#[cfg(test)]
mod tests {
    use oxstyle::{
        Linted, RunFile, RunRule,
        diagnostic::{EditInfo, StylelintWarning},
    };

    use super::*;

    fn file(severity: &'static str) -> RunFile {
        RunFile {
            source: "a.css".into(),
            linted: Some(Linted {
                warnings: vec![StylelintWarning {
                    line: 1,
                    column: 2,
                    end_line: 1,
                    end_column: 5,
                    rule: "color-hex-length",
                    severity,
                    text: "Expected \"#ffffff\" to be \"#fff\" (color-hex-length)".into(),
                    fix: None,
                }],
                edit_infos: vec![Some(EditInfo {
                    range: [0, 3],
                    text: "new".into(),
                })],
                fixed: None,
                autofixed: false,
                fixed_rules: vec![("color-hex-length".into(), 1)],
                rules: vec![RunRule {
                    name: "color-hex-length".into(),
                    fixable: true,
                    url: Some("https://example.com/hex".into()),
                }],
                cached: false,
                rule_timings: Vec::new(),
            }),
            invalid_option_warnings: vec!["config warning".into()],
        }
    }

    #[test]
    fn report_converts_linted_results_and_rule_metadata() {
        let report = Report::from_run_files([file("error")]);
        let result = &report.results[0];
        assert_eq!(result.source.as_deref(), Some("a.css"));
        assert!(result.errored);
        assert!(!result.ignored);
        assert!(!result.autofixed);
        assert_eq!(result.invalid_option_warnings.len(), 1);
        assert_eq!(result.invalid_option_warnings[0].text, "config warning");
        assert_eq!(result.warnings.len(), 1);
        let warning = &result.warnings[0];
        assert_eq!(warning.line, Some(1));
        assert_eq!(warning.column, Some(2));
        assert_eq!(warning.end_line, Some(1));
        assert_eq!(warning.end_column, Some(5));
        assert_eq!(
            warning.text,
            "Expected \"#ffffff\" to be \"#fff\" (color-hex-length)"
        );
        assert_eq!(warning.severity, Some(Severity::Error));
        assert_eq!(warning.rule.as_deref(), Some("color-hex-length"));
        assert_eq!(warning.url.as_deref(), Some("https://example.com/hex"));
        let fix = warning.fix.as_ref().expect("edit info is mapped to a fix");
        assert_eq!(fix.range, [0, 3]);
        assert_eq!(fix.text, "new");
        assert_eq!(result.fixed_rules.len(), 1);
        assert_eq!(result.fixed_rules[0].rule, "color-hex-length");
        assert_eq!(result.fixed_rules[0].count, 1);
        assert_eq!(report.rule_metadata.len(), 1);
        let metadata = &report.rule_metadata["color-hex-length"];
        assert_eq!(metadata.fixable, Fixable::Yes);
        assert_eq!(
            metadata.url.as_deref(),
            Some("https://stylelint.io/user-guide/rules/color-hex-length/")
        );
        assert!(!metadata.deprecated);

        let without_config = Report::from_run_files_without_config_issues([file("error")]);
        assert!(
            without_config.results[0].errored,
            "an error warning errors the result even without config issues"
        );
    }

    #[test]
    fn cli_results_omit_config_issues_and_convert_ignored_files() {
        let report = Report::from_run_files_without_config_issues([file("warning")]);
        assert!(!report.results[0].errored);
        assert!(report.results[0].invalid_option_warnings.is_empty());

        let ignored = Report::from_run_files([RunFile {
            source: "ignored.css".into(),
            linted: None,
            invalid_option_warnings: Vec::new(),
        }]);
        assert!(ignored.results[0].ignored);
        assert_eq!(ignored.results[0].source.as_deref(), Some("ignored.css"));
        assert!(ignored.results[0].warnings.is_empty());
    }
    #[test]
    fn severity_preserves_unknown_values() {
        let fatal = Severity::from_name("fatal");
        assert_eq!(fatal, Severity::Unknown("fatal".to_owned()));
        assert_eq!(fatal.as_str(), "fatal");
        assert_eq!(fatal.to_string(), "fatal");
        assert_eq!(
            serde_json::to_string(&fatal).expect("serialisable"),
            "\"fatal\""
        );
        assert_eq!(Severity::from_name("error"), Severity::Error);
        assert_eq!(Severity::from_name("warning"), Severity::Warning);
        assert_eq!(Severity::from_name("info"), Severity::Info);
        assert_eq!(Severity::from_name("success"), Severity::Success);
        assert_eq!(Severity::Warning.to_string(), "warning");
        assert_eq!(Severity::Info.as_str(), "info");
        assert_eq!(Severity::Success.as_str(), "success");
        assert_eq!(
            serde_json::to_string(&Severity::Warning).expect("serialisable"),
            "\"warning\""
        );
        assert_eq!(
            serde_json::to_string(&Severity::Info).expect("serialisable"),
            "\"info\""
        );
        assert_eq!(
            serde_json::to_string(&Severity::Success).expect("serialisable"),
            "\"success\""
        );
    }

    #[test]
    fn rule_metadata_urls_follow_built_in_plugin_docs() {
        assert_eq!(
            RuleMetadata::new("color-hex-length", Fixable::No)
                .url
                .as_deref(),
            Some("https://stylelint.io/user-guide/rules/color-hex-length/")
        );
        assert_eq!(
            RuleMetadata::new("scss/at-if-no-null", Fixable::No)
                .url
                .as_deref(),
            Some(
                "https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/at-if-no-null"
            )
        );
        assert_eq!(
            RuleMetadata::new("order/properties-order", Fixable::No)
                .url
                .as_deref(),
            Some(
                "https://github.com/hudochenkov/stylelint-order/blob/master/rules/properties-order/README.md"
            )
        );
        assert_eq!(
            RuleMetadata::new("less/color-no-hex", Fixable::No)
                .url
                .as_deref(),
            Some(
                "https://github.com/stylelint-less/stylelint-less/blob/main/packages/stylelint-less/src/rules/color-no-hex"
            )
        );
        assert_eq!(
            RuleMetadata::new("@stylistic/indentation", Fixable::Yes)
                .url
                .as_deref(),
            Some("https://stylelint-stylistic.github.io/rules/indentation")
        );
        assert_eq!(
            RuleMetadata::new("@stylistic/scss/indentation", Fixable::Yes)
                .url
                .as_deref(),
            Some("https://stylelint-stylistic.github.io/rules/indentation")
        );
    }

    #[test]
    fn cached_linted_is_marked_ignored_like_stylelint() {
        let report = Report::from_run_files([RunFile {
            source: "clean.css".into(),
            linted: Some(Linted::cached()),
            invalid_option_warnings: Vec::new(),
        }]);
        let result = &report.results[0];
        assert!(
            result.ignored,
            "Stylelint maps a cached clean file to ignored"
        );
        assert_eq!(result.source.as_deref(), Some("clean.css"));
        assert!(!result.errored);
        assert!(result.warnings.is_empty());
        assert_eq!(report.warning_count(), 0);
        assert!(!report.errored());
    }

    #[test]
    fn report_converts_unknown_severity_and_empty_edit_infos() {
        let report = Report::from_run_files_without_config_issues([file("fatal")]);
        assert_eq!(
            report.results[0].warnings[0].severity,
            Some(Severity::Unknown("fatal".to_owned()))
        );
        assert!(!report.results[0].errored);

        let mut run = file("warning");
        run.linted.as_mut().expect("linted").edit_infos.clear();
        let report = Report::from_run_files_without_config_issues([run]);
        assert!(report.results[0].warnings[0].fix.is_none());
    }

    #[test]
    fn report_helpers_count_warnings_and_errors_across_results() {
        let report = Report::from_run_files_without_config_issues([file("warning"), file("error")]);
        assert_eq!(report.warning_count(), 2);
        assert!(report.errored());

        let empty = Report::from_results(vec![LintResult::default()]);
        assert_eq!(empty.warning_count(), 0);
        assert!(!empty.errored());
    }
    #[test]
    fn report_merges_rule_metadata_from_later_files_and_omits_missing_urls() {
        let first = file("error");
        let mut second = file("warning");
        {
            let linted = second.linted.as_mut().expect("linted");
            linted.rules[0].fixable = false;
            linted.rules[0].url = None;
        }
        let report = Report::from_run_files_without_config_issues([first, second]);
        assert_eq!(report.rule_metadata.len(), 1);
        assert_eq!(
            report.rule_metadata["color-hex-length"].fixable,
            Fixable::No
        );
        assert_eq!(report.results[1].warnings[0].url, None);
        assert_eq!(
            report.rule_metadata["color-hex-length"].url.as_deref(),
            Some("https://stylelint.io/user-guide/rules/color-hex-length/")
        );
    }
}
