//! Byte-compatible ports of the Stylelint formatters.
//!
//! The module implements `agent`, `checkstyle`, `compact`, `github`, `gitlab`, `json`,
//! `junit`, `sarif`, `string`, `tap`, `unix` and `verbose`. The Stylelint formatters are
//! byte-compatible with Stylelint's output; `checkstyle`, `junit` and `sarif` are
//! oxlint-style CI formats built on the same result model.
//!
//! Terminal probes follow Stylelint's TTY and environment behavior.
//!
//! # Documented deviations
//!
//! - A TTY with unknown columns yields `NaN` widths in JavaScript; this port
//!   assumes `ASSUMED_COLUMNS`.
//! - `Severity::Info`, `Severity::Success` and `Severity::Unknown` panic where
//!   JavaScript throws; the first two are not reachable from real Stylelint rule
//!   output and an unknown value comes only from arbitrary formatter input.
//! - Windows `path.relative` (drive letters, case folding) is not modelled;
//!   POSIX paths are exact.
//! - The JavaScript location comparator is inconsistent for an `undefined`
//!   column; this port orders totally. The two differ only on inputs Stylelint
//!   never produces.
use rustc_hash::FxHashMap;
use std::path::Path;

use crate::Formatter;
use crate::formatters::{
    Style, agent_report, checkstyle_report, compact_report, github_report, gitlab_report,
    json_report, junit_report, sarif_report, string_report, tap_report, unix_report,
    verbose_report,
};
use crate::presentation::use_color;
use crate::presentation::{ColorChoice, Terminal};
use crate::result::{LintResult, RuleMetadata};

/// Everything the formatters read from their environment.
///
/// `cwd` is `returnValue.cwd`; an empty path stands for "absent" and falls back
/// to `process_cwd`, as `(returnValue && returnValue.cwd) || process.cwd()`
/// does. `process_cwd` stands in for `process.cwd()`, which `path.relative()`
/// resolves non-absolute paths against.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Context<'a> {
    pub(crate) cwd: &'a Path,
    pub(crate) process_cwd: &'a Path,
    pub(crate) color: ColorChoice,
    pub(crate) terminal: Terminal,
    pub(crate) rule_metadata: &'a FxHashMap<String, RuleMetadata>,
}

/// Whether colour is enabled for a terminal, honouring an explicit CLI choice.
#[must_use]
pub fn color_enabled(choice: ColorChoice, terminal: &Terminal) -> bool {
    use_color(choice, terminal.stdout_is_tty)
}

impl<'a> Context<'a> {
    /// Builds a context that lets colour be auto-detected.
    #[must_use]
    pub(crate) fn new(
        cwd: &'a Path,
        process_cwd: &'a Path,
        terminal: Terminal,
        rule_metadata: &'a FxHashMap<String, RuleMetadata>,
    ) -> Self {
        Self {
            cwd,
            process_cwd,
            color: ColorChoice::Auto,
            terminal,
            rule_metadata,
        }
    }

    pub(crate) fn style(&self) -> Style {
        Style {
            color: use_color(self.color, self.terminal.stdout_is_tty),
        }
    }
}

/// Renders lint results with the selected formatter.
///
/// # Panics
///
/// Panics for a [`Severity`](crate::Severity) other than `error` or `warning`
/// in the `string` and `verbose` formatters, as Stylelint throws for it.
#[must_use]
pub(crate) fn render(formatter: Formatter, entries: &[LintResult], ctx: &Context<'_>) -> String {
    match formatter {
        Formatter::Agent => agent_report(entries, ctx),
        Formatter::Checkstyle => checkstyle_report(entries, ctx),
        Formatter::Compact => compact_report(entries),
        Formatter::Github => github_report(entries, ctx),
        Formatter::Gitlab => gitlab_report(entries, ctx),
        Formatter::Json => json_report(entries),
        Formatter::Junit => junit_report(entries, ctx),
        Formatter::Sarif => sarif_report(entries, ctx),
        Formatter::String => string_report(entries, ctx),
        Formatter::Tap => tap_report(entries),
        Formatter::Unix => unix_report(entries),
        Formatter::Verbose => verbose_report(entries, ctx),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::formatters::*;
    use crate::presentation::{self, ASSUMED_COLUMNS, wrap_text};
    use crate::result::{
        Deprecation, Fixable, FixedRule, InvalidOptionWarning, ParseError, Severity, Warning,
        WarningFix,
    };

    fn terminal() -> Terminal {
        Terminal {
            stdout_is_tty: false,
            columns: ASSUMED_COLUMNS,
            hyperlinks: false,
            unicode: true,
        }
    }

    fn warning(
        line: Option<usize>,
        column: Option<usize>,
        rule: &str,
        severity: Severity,
        text: &str,
    ) -> Warning {
        Warning {
            line,
            column,
            rule: Some(rule.to_owned()),
            severity: Some(severity),
            text: text.to_owned(),
            ..Warning::default()
        }
    }

    fn entry(source: &str, warnings: Vec<Warning>) -> LintResult {
        LintResult {
            source: Some(source.to_owned()),
            errored: !warnings.is_empty(),
            warnings,
            ..LintResult::default()
        }
    }

    fn context<'a>(
        terminal: Terminal,
        rule_metadata: &'a FxHashMap<String, RuleMetadata>,
    ) -> Context<'a> {
        Context {
            cwd: Path::new("."),
            process_cwd: Path::new("."),
            color: ColorChoice::Never,
            terminal,
            rule_metadata,
        }
    }

    #[test]
    fn formatter_names_match_stylelint() {
        assert_eq!(Formatter::from_name("compact"), Some(Formatter::Compact));
        assert_eq!(Formatter::from_name("json"), Some(Formatter::Json));
        assert_eq!(Formatter::from_name("verbose"), Some(Formatter::Verbose));
        assert_eq!(
            "tap".parse::<Formatter>(),
            Ok(Formatter::Tap),
            "`FromStr` and `from_name` must agree",
        );
    }

    #[test]
    fn extra_formatters_are_accepted_differs_from_stylelint() {
        assert_eq!(Formatter::from_name("agent"), Some(Formatter::Agent));
        assert_eq!(
            Formatter::from_name("checkstyle"),
            Some(Formatter::Checkstyle)
        );
        assert_eq!(Formatter::from_name("github"), Some(Formatter::Github));
        assert_eq!(Formatter::from_name("gitlab"), Some(Formatter::Gitlab));
        assert_eq!(Formatter::from_name("junit"), Some(Formatter::Junit));
        assert_eq!(Formatter::from_name("sarif"), Some(Formatter::Sarif));
        assert_eq!(Formatter::from_name("nope"), None);
        assert_eq!(
            Formatter::invalid_option_message(),
            "You must use a valid formatter option: \"agent\", \"checkstyle\", \"compact\", \"github\", \"gitlab\", \"json\", \"junit\", \"sarif\", \"string\", \"tap\", \"unix\", \"verbose\" or a function"
        );
    }

    #[test]
    fn agent_report_prints_one_compact_line_per_warning() {
        let mut error = warning(
            Some(1),
            Some(13),
            "color-hex-length",
            Severity::Error,
            "Expected \"#ffffff\" to be \"#fff\" (color-hex-length)",
        );
        error.end_line = Some(1);
        error.end_column = Some(20);
        let warning = warning(
            Some(2),
            Some(3),
            "block-no-empty",
            Severity::Warning,
            "Unexpected  empty\nblock (block-no-empty)",
        );
        let data = entry("/work/src/app.css", vec![error, warning]);
        let metadata = FxHashMap::default();
        let ctx = Context {
            cwd: Path::new("/work"),
            process_cwd: Path::new("/"),
            color: ColorChoice::Never,
            terminal: terminal(),
            rule_metadata: &metadata,
        };
        assert_eq!(
            agent_report(&[data], &ctx),
            concat!(
                "src/app.css:1:13: error color-hex-length: Expected \"#ffffff\" to be \"#fff\"\n",
                "src/app.css:2:3: warning block-no-empty: Unexpected empty block\n",
            )
        );
    }

    #[test]
    fn agent_report_handles_missing_rules_positions_and_empty_input() {
        let metadata = FxHashMap::default();
        let ctx = context(terminal(), &metadata);
        assert_eq!(agent_report(&[], &ctx), "");
        assert_eq!(agent_report(&[entry("clean.css", Vec::new())], &ctx), "");
        let mut warning = warning(None, None, "r", Severity::Error, "Bad\tmessage");
        warning.rule = None;
        let data = entry("<input css 1>", vec![warning]);
        assert_eq!(
            agent_report(&[data], &ctx),
            "<input css 1>: error: Bad message\n"
        );
    }

    #[test]
    fn agent_report_folds_parse_errors_into_warnings() {
        let metadata = FxHashMap::default();
        let ctx = context(terminal(), &metadata);
        let mut data = entry("a.css", Vec::new());
        data.parse_errors.push(ParseError {
            line: Some(1),
            column: Some(2),
            stylelint_type: "CssSyntaxError".to_owned(),
            text: "Unknown word".to_owned(),
        });
        assert_eq!(
            agent_report(&[data], &ctx),
            "a.css:1:2: error CssSyntaxError: Unknown word\n"
        );
    }

    #[test]
    fn github_report_prints_annotations_and_summary() {
        let metadata = FxHashMap::default();
        let ctx = Context {
            cwd: Path::new("/work"),
            process_cwd: Path::new("/"),
            color: ColorChoice::Never,
            terminal: terminal(),
            rule_metadata: &metadata,
        };
        let mut error = warning(
            Some(1),
            Some(2),
            "r",
            Severity::Error,
            "Unexpected \"foo\"\nnext (r)",
        );
        error.end_line = Some(1);
        error.end_column = Some(4);
        let data = entry("/work/a,b%c.css", vec![error]);
        assert_eq!(
            github_report(&[data], &ctx),
            concat!(
                "::error file=a%2Cb%25c.css,line=1,endLine=1,col=2,endColumn=4,title=r::a,b%25c.css:1:2: Unexpected \"foo\"%0Anext\n",
                "\nFound 0 warnings and 1 error.\n",
            )
        );
    }

    #[test]
    fn github_report_handles_fileless_warnings_and_empty_results() {
        let metadata = FxHashMap::default();
        let ctx = context(terminal(), &metadata);
        assert_eq!(github_report(&[], &ctx), "Found 0 warnings and 0 errors.\n");
        let fileless = warning(
            None,
            None,
            "scope/rule",
            Severity::Warning,
            "warning message",
        );
        let mut data = entry("clean.css", Vec::new());
        data.source = None;
        data.warnings.push(fileless);
        assert_eq!(
            github_report(&[data], &ctx),
            concat!(
                "::warning title=scope/rule::warning message\n",
                "\nFound 1 warning and 0 errors.\n",
            )
        );
        let mut fallback = entry("clean.css", Vec::new());
        fallback
            .warnings
            .push(warning(Some(1), Some(1), "", Severity::Error, "Oops"));
        fallback.warnings[0].rule = None;
        assert_eq!(
            github_report(&[fallback], &ctx),
            concat!(
                "::error file=clean.css,line=1,endLine=1,col=1,endColumn=1,title=oxstyle::clean.css:1:1: Oops\n",
                "\nFound 0 warnings and 1 error.\n",
            )
        );
    }

    #[test]
    fn gitlab_report_prints_code_quality_json() {
        let metadata = FxHashMap::default();
        let ctx = context(terminal(), &metadata);
        assert_eq!(gitlab_report(&[], &ctx), "[]");
        let mut error = warning(
            Some(1),
            Some(2),
            "color-no-invalid-hex",
            Severity::Error,
            "Unexpected invalid hex color \"#00\" (color-no-invalid-hex)",
        );
        error.end_line = Some(1);
        error.end_column = Some(5);
        let data = entry("a.css", vec![error]);
        let text = gitlab_report(&[data], &ctx);
        assert!(text.starts_with("[\n  {\n    \"description\":"), "{text}");
        assert!(
            text.contains("\"check_name\": \"color-no-invalid-hex\""),
            "{text}"
        );
        assert!(text.contains("\"severity\": \"critical\""), "{text}");
        assert!(text.contains("\"path\": \"a.css\""), "{text}");
        assert!(text.contains("\"begin\": 1"), "{text}");
        assert!(text.ends_with("\n  }\n]"), "{text}");
        let value: serde_json::Value = serde_json::from_str(&text).expect("valid JSON");
        assert_eq!(
            value[0]["description"],
            "Unexpected invalid hex color \"#00\""
        );
        assert!(
            value[0]["fingerprint"]
                .as_str()
                .expect("fingerprint")
                .chars()
                .all(|character| character.is_ascii_hexdigit())
        );
    }

    #[test]
    fn gitlab_report_maps_severities_and_keeps_distinct_fingerprints() {
        let metadata = FxHashMap::default();
        let ctx = context(terminal(), &metadata);
        let data = entry(
            "a.css",
            vec![
                warning(Some(1), Some(1), "warning-rule", Severity::Warning, "Warn"),
                warning(Some(1), Some(1), "info-rule", Severity::Info, "Info"),
                warning(Some(1), Some(1), "success-rule", Severity::Success, "Ok"),
            ],
        );
        let value: serde_json::Value =
            serde_json::from_str(&gitlab_report(&[data], &ctx)).expect("valid JSON");
        assert_eq!(value[0]["severity"], "major");
        assert_eq!(value[1]["severity"], "minor");
        assert_eq!(value[2]["severity"], "info");
        let fingerprints: std::collections::BTreeSet<&str> = value
            .as_array()
            .expect("array")
            .iter()
            .map(|issue| issue["fingerprint"].as_str().expect("fingerprint"))
            .collect();
        assert_eq!(fingerprints.len(), 3);
    }

    #[test]
    fn checkstyle_report_groups_files_and_escapes_xml() {
        let metadata = FxHashMap::default();
        let ctx = Context {
            cwd: Path::new("/work"),
            process_cwd: Path::new("/"),
            color: ColorChoice::Never,
            terminal: terminal(),
            rule_metadata: &metadata,
        };
        assert_eq!(
            checkstyle_report(&[], &ctx),
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<checkstyle version=\"4.3\">\n</checkstyle>\n"
        );
        let data = entry(
            "/work/a&b.css",
            vec![
                warning(
                    Some(1),
                    Some(2),
                    "color-no-invalid-hex",
                    Severity::Error,
                    "Expected <hex> & \"quoted\"",
                ),
                warning(
                    Some(2),
                    Some(1),
                    "block-no-empty",
                    Severity::Warning,
                    "Unexpected empty block",
                ),
            ],
        );
        let text = checkstyle_report(&[data], &ctx);
        assert!(text.contains("<file name=\"a&amp;b.css\">"), "{text}");
        assert!(
            text.contains(
                "<error line=\"1\" column=\"2\" severity=\"error\" message=\"Expected &lt;hex&gt; &amp; &quot;quoted&quot;\" source=\"color-no-invalid-hex\" />"
            ),
            "{text}"
        );
        assert!(
            text.contains(
                "<error line=\"2\" column=\"1\" severity=\"warning\" message=\"Unexpected empty block\" source=\"block-no-empty\" />"
            ),
            "{text}"
        );
        assert!(text.starts_with("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n"));
        assert!(text.ends_with("</checkstyle>\n"));
    }

    #[test]
    fn junit_report_groups_files_and_folds_parse_errors() {
        let metadata = FxHashMap::default();
        let ctx = Context {
            cwd: Path::new("/work"),
            process_cwd: Path::new("/"),
            color: ColorChoice::Never,
            terminal: terminal(),
            rule_metadata: &metadata,
        };
        let mut data = entry(
            "/work/a.css",
            vec![
                warning(
                    Some(1),
                    Some(2),
                    "color-no-invalid-hex",
                    Severity::Error,
                    "Unexpected <hex> & \"quoted\"",
                ),
                warning(
                    Some(2),
                    Some(1),
                    "block-no-empty",
                    Severity::Warning,
                    "Empty block",
                ),
            ],
        );
        data.parse_errors.push(ParseError {
            line: Some(3),
            column: Some(1),
            stylelint_type: "CssSyntaxError".into(),
            text: "Unclosed block".into(),
        });
        let text = junit_report(&[data], &ctx);
        assert!(
            text.contains("<testsuites name=\"Oxstyle\" tests=\"3\" failures=\"1\" errors=\"2\">"),
            "{text}"
        );
        assert!(
            text.contains(
                "<testsuite name=\"a.css\" tests=\"3\" disabled=\"0\" errors=\"2\" failures=\"1\">"
            ),
            "{text}"
        );
        assert!(
            text.contains(
                "<testcase name=\"color-no-invalid-hex\">\n      <error message=\"Unexpected &lt;hex&gt; &amp; &quot;quoted&quot;\">line 1, column 2, Unexpected &lt;hex&gt; &amp; &quot;quoted&quot;</error>\n    </testcase>"
            ),
            "{text}"
        );
        assert!(
            text.contains(
                "<testcase name=\"CssSyntaxError\">\n      <error message=\"Unclosed block\">line 3, column 1, Unclosed block</error>\n    </testcase>"
            ),
            "{text}"
        );
        assert!(
            text.contains(
                "<testcase name=\"block-no-empty\">\n      <failure message=\"Empty block\">line 2, column 1, Empty block</failure>\n    </testcase>"
            ),
            "{text}"
        );
    }

    #[test]
    fn sarif_report_includes_tool_rules_artifacts_and_utf16_locations() {
        let metadata = FxHashMap::default();
        let ctx = Context {
            cwd: Path::new("/work"),
            process_cwd: Path::new("/"),
            color: ColorChoice::Never,
            terminal: terminal(),
            rule_metadata: &metadata,
        };
        let mut error = warning(
            Some(1),
            Some(2),
            "color-no-invalid-hex",
            Severity::Error,
            "Unexpected invalid hex color",
        );
        error.end_line = Some(1);
        error.end_column = Some(5);
        let data = entry(
            "/work/a.css",
            vec![
                error,
                warning(
                    Some(2),
                    Some(3),
                    "block-no-empty",
                    Severity::Warning,
                    "Unexpected empty block",
                ),
            ],
        );
        let text = sarif_report(&[data], &ctx);
        let value: serde_json::Value = serde_json::from_str(&text).expect("valid SARIF JSON");
        assert_eq!(value["version"], "2.1.0");
        assert_eq!(
            value["$schema"],
            "https://docs.oasis-open.org/sarif/sarif/v2.1.0/errata01/os/schemas/sarif-schema-2.1.0.json"
        );
        let run = &value["runs"][0];
        assert_eq!(run["tool"]["driver"]["name"], "oxstyle");
        assert_eq!(run["tool"]["driver"]["rules"].as_array().unwrap().len(), 2);
        assert_eq!(run["artifacts"].as_array().unwrap().len(), 1);
        assert_eq!(run["columnKind"], "utf16CodeUnits");
        let results = run["results"].as_array().unwrap();
        assert_eq!(results.len(), 2);
        assert_eq!(results[0]["ruleId"], "color-no-invalid-hex");
        assert_eq!(results[0]["ruleIndex"], 0);
        assert_eq!(results[0]["level"], "error");
        assert_eq!(
            results[0]["message"]["text"],
            "Unexpected invalid hex color"
        );
        let location = &results[0]["locations"][0]["physicalLocation"];
        assert_eq!(location["artifactLocation"]["uri"], "a.css");
        assert_eq!(location["artifactLocation"]["index"], 0);
        assert_eq!(location["region"]["startLine"], 1);
        assert_eq!(location["region"]["startColumn"], 2);
        assert_eq!(location["region"]["endLine"], 1);
        assert_eq!(location["region"]["endColumn"], 5);
        assert_eq!(results[1]["ruleId"], "block-no-empty");
        assert_eq!(results[1]["level"], "warning");
        let rule = &run["tool"]["driver"]["rules"][0];
        assert_eq!(rule["id"], "color-no-invalid-hex");
        assert_eq!(rule["properties"]["category"], "correctness");
        assert_eq!(rule["properties"]["fix"], "none");
        let empty: serde_json::Value =
            serde_json::from_str(&sarif_report(&[], &ctx)).expect("valid SARIF JSON");
        assert!(empty["runs"][0].get("columnKind").is_none());
        assert!(empty["runs"][0]["results"].as_array().unwrap().is_empty());
    }

    #[test]
    fn gitlab_report_paths_are_relative_to_the_git_root() {
        let dir =
            std::env::temp_dir().join(format!("oxstyle-report-gitlab-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let repo = dir.join("repo");
        let subdir = repo.join("packages").join("foo");
        std::fs::create_dir_all(&subdir).expect("create temp dirs");
        std::fs::create_dir_all(repo.join(".git")).expect("create fake git dir");
        let metadata = FxHashMap::default();
        let ctx = Context {
            cwd: &subdir,
            process_cwd: Path::new("/"),
            color: ColorChoice::Never,
            terminal: terminal(),
            rule_metadata: &metadata,
        };
        let source = subdir.join("a.css").display().to_string();
        let data = entry(
            &source,
            vec![warning(Some(1), Some(1), "r", Severity::Error, "Oops")],
        );
        let value: serde_json::Value =
            serde_json::from_str(&gitlab_report(&[data], &ctx)).expect("valid JSON");
        assert_eq!(value[0]["location"]["path"], "packages/foo/a.css");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn json_report_keeps_stylelint_key_order() {
        let report = json_report(&[entry(
            "a.css",
            vec![warning(
                Some(1),
                Some(2),
                "color-no-invalid-hex",
                Severity::Error,
                "Unexpected invalid hex color",
            )],
        )]);
        assert_eq!(
            report,
            concat!(
                r#"[{"source":"a.css","deprecations":[],"invalidOptionWarnings":[],"parseErrors":[],"errored":true,"#,
                r#""warnings":[{"line":1,"column":2,"rule":"color-no-invalid-hex","severity":"error","text":"Unexpected invalid hex color"}]}]"#,
            ),
        );
    }

    #[test]
    fn json_report_nests_invalid_option_warnings_in_an_object() {
        let mut entry = entry("a.css", Vec::new());
        entry.errored = false;
        entry.invalid_option_warnings.push(InvalidOptionWarning {
            text: "oops".into(),
        });
        assert!(
            json_report(&[entry]).contains(r#""invalidOptionWarnings":[{"text":"oops"}]"#),
            "`LintResult.invalidOptionWarnings` holds `{{ text }}` objects, not strings",
        );
    }

    #[test]
    fn compact_report_is_empty_without_warnings() {
        let mut ignored = entry("a.css", Vec::new());
        ignored.errored = false;
        ignored.ignored = true;
        assert_eq!(compact_report(&[entry("a.css", Vec::new())]), "");
        assert_eq!(compact_report(&[ignored]), "");
    }

    #[test]
    fn compact_report_folds_parse_errors_with_undefined_positions() {
        let entry = LintResult {
            source: Some("a.css".into()),
            errored: true,
            parse_errors: vec![ParseError {
                line: None,
                column: None,
                stylelint_type: "CssSyntaxError".into(),
                text: "Unknown word".into(),
            }],
            ..LintResult::default()
        };
        assert_eq!(
            compact_report(&[entry]),
            "a.css: line undefined, col undefined, error - Unknown word (CssSyntaxError)\n",
        );
    }

    #[test]
    fn compact_report_sorts_parse_errors_before_later_warnings() {
        let entry = LintResult {
            source: Some("a.css".into()),
            errored: true,
            warnings: vec![warning(
                Some(3),
                Some(2),
                "bar",
                Severity::Error,
                "Unexpected foo",
            )],
            parse_errors: vec![ParseError {
                line: Some(1),
                column: Some(1),
                stylelint_type: "parseError".into(),
                text: "Cannot parse selector".into(),
            }],
            ..LintResult::default()
        };
        assert_eq!(
            compact_report(&[entry]),
            concat!(
                "a.css: line 1, col 1, error - Cannot parse selector (parseError)\n",
                "a.css: line 3, col 2, error - Unexpected foo\n",
            ),
        );
    }

    #[test]
    fn unix_report_matches_stylelint_counts() {
        let entry = entry(
            "a.css",
            vec![
                warning(
                    Some(1),
                    Some(1),
                    "b",
                    Severity::Error,
                    "Unexpected invalid hex color",
                ),
                warning(
                    Some(2),
                    Some(3),
                    "c",
                    Severity::Warning,
                    "Unexpected empty block",
                ),
            ],
        );
        assert_eq!(
            unix_report(&[entry]),
            concat!(
                "a.css:1:1: Unexpected invalid hex color [error]\n",
                "a.css:2:3: Unexpected empty block [warning]\n",
                "\n",
                "2 problems (1 error, 1 warning)\n",
            ),
        );
    }

    #[test]
    fn unix_report_is_empty_without_warnings() {
        assert_eq!(unix_report(&[entry("a.css", Vec::new())]), "");
    }

    #[test]
    fn tap_report_writes_yaml_bullets_not_a_json_object() {
        let report = tap_report(&[entry(
            "a.css",
            vec![warning(
                Some(1),
                Some(2),
                "baz",
                Severity::Error,
                "Unexpected bar",
            )],
        )]);
        assert_eq!(
            report,
            concat!(
                "TAP version 14\n",
                "1..1\n",
                "not ok 1 - a.css\n",
                "  ---\n",
                "  baz:\n",
                "    - message: \"Unexpected bar\"\n",
                "      severity: error\n",
                "      line: 1\n",
                "      column: 2\n",
                "  ...\n",
            ),
        );
    }

    #[test]
    fn tap_report_json_escapes_messages_like_serde_json() {
        let text = "quote \" slash \\ backspace \u{8} tab \t lf \n ff \u{c} cr \r nul \0 unit \u{1f} unicode 中";
        let expected = serde_json::to_string(text).expect("serialisable");
        let report = tap_report(&[entry(
            "a.css",
            vec![warning(None, None, "rule", Severity::Error, text)],
        )]);
        assert!(
            report.contains(&format!("    - message: {expected}\n")),
            "{report}",
        );
    }

    #[test]
    fn tap_report_emits_end_line_and_end_column_only_when_present() {
        let mut with_end = warning(Some(2), Some(1), "baz", Severity::Error, "Unexpected bar");
        with_end.end_line = Some(3);
        with_end.end_column = Some(3);
        let report = tap_report(&[entry("a.css", vec![with_end])]);
        assert_eq!(
            report,
            concat!(
                "TAP version 14\n",
                "1..1\n",
                "not ok 1 - a.css\n",
                "  ---\n",
                "  baz:\n",
                "    - message: \"Unexpected bar\"\n",
                "      severity: error\n",
                "      line: 2\n",
                "      column: 1\n",
                "      endLine: 3\n",
                "      endColumn: 3\n",
                "  ...\n",
            ),
        );
    }

    #[test]
    fn tap_report_marks_ignored_sources_and_escapes_the_name() {
        let mut skipped = entry("octothorp/%23/file2.css#qux", Vec::new());
        skipped.errored = false;
        skipped.ignored = true;
        let report = tap_report(&[skipped]);
        assert!(
            report.contains("ok 1 - octothorp/%23/file2.css\\#qux # SKIP ignored\n"),
            "{report}",
        );
    }

    #[test]
    fn tap_report_writes_parse_errors_under_the_stylelint_type() {
        let entry = LintResult {
            source: Some("a.css".into()),
            errored: true,
            warnings: vec![Warning {
                line: Some(2),
                column: Some(1),
                text: "Unexpected foo".into(),
                ..Warning::default()
            }],
            parse_errors: vec![ParseError {
                line: Some(1),
                column: Some(1),
                stylelint_type: "parseError".into(),
                text: "Cannot parse selector".into(),
            }],
            ..LintResult::default()
        };
        assert_eq!(
            tap_report(&[entry]),
            concat!(
                "TAP version 14\n",
                "1..1\n",
                "not ok 1 - a.css\n",
                "  ---\n",
                "  parseError:\n",
                "    - message: \"Cannot parse selector (parseError)\"\n",
                "      severity: error\n",
                "      line: 1\n",
                "      column: 1\n",
                "  unknown:\n",
                "    - message: \"Unexpected foo\"\n",
                "      severity: error\n",
                "      line: 2\n",
                "      column: 1\n",
                "  ...\n",
            ),
        );
    }

    #[test]
    fn string_report_shares_one_summary_and_pads_the_message_column() {
        let metadata = FxHashMap::default();
        let ctx = context(terminal(), &metadata);
        let report = string_report(
            &[
                entry(
                    "a.css",
                    vec![warning(
                        Some(1),
                        Some(1),
                        "bar",
                        Severity::Error,
                        "Unexpected foo",
                    )],
                ),
                entry(
                    "b.css",
                    vec![warning(
                        Some(1),
                        Some(2),
                        "baz",
                        Severity::Warning,
                        "Unexpected bar",
                    )],
                ),
            ],
            &ctx,
        );
        assert_eq!(
            report,
            concat!(
                "\na.css\n",
                "  1:1  ✖  Unexpected foo  bar\n",
                "\n",
                "b.css\n",
                "  1:2  ⚠  Unexpected bar  baz\n",
                "\n",
                "✖ 2 problems (1 error, 1 warning)\n\n",
            ),
        );
    }

    #[test]
    fn string_report_pads_shorter_messages_to_the_widest_text() {
        let metadata = FxHashMap::default();
        let ctx = context(terminal(), &metadata);
        let report = string_report(
            &[entry(
                "a.css",
                vec![
                    warning(
                        Some(1),
                        Some(1),
                        "parseError",
                        Severity::Error,
                        "Cannot parse selector",
                    ),
                    warning(Some(2), Some(1), "no-bar", Severity::Error, "Disallow bar"),
                ],
            )],
            &ctx,
        );
        // "Cannot parse selector" is 21 columns wide, "Disallow bar" is 12, so
        // the text cell is padded by 9 and the rule follows after a separator.
        assert!(
            report.contains("  2:1  ✖  Disallow bar           no-bar\n"),
            "{report}",
        );
    }

    #[test]
    fn string_report_prints_invalid_options_and_deprecations() {
        let metadata = FxHashMap::default();
        let ctx = context(terminal(), &metadata);
        let mut entry = entry("a.css", Vec::new());
        entry.errored = false;
        entry.invalid_option_warnings.push(InvalidOptionWarning {
            text: "Unexpected option for baz".into(),
        });
        entry.deprecations.push(Deprecation {
            text: "Deprecated foo.".into(),
            reference: Some("bar".into()),
        });
        assert_eq!(
            string_report(&[entry], &ctx),
            "\nInvalid Option: Unexpected option for baz\n\nDeprecation warnings:\n - Deprecated foo. See: bar\n\n\n",
        );
    }

    #[test]
    fn string_report_counts_only_strict_fixable_rules() {
        let mut metadata = FxHashMap::default();
        metadata.insert(
            "no-foo".to_owned(),
            RuleMetadata::new("no-foo", Fixable::Yes),
        );
        metadata.insert(
            "no-bar".to_owned(),
            RuleMetadata {
                url: None,
                deprecated: false,
                fixable: Fixable::TruthyOnly,
            },
        );
        let ctx = context(terminal(), &metadata);
        let report = string_report(
            &[entry(
                "a.css",
                vec![
                    warning(
                        Some(1),
                        Some(1),
                        "no-foo",
                        Severity::Error,
                        "Unexpected foo",
                    ),
                    warning(
                        Some(1),
                        Some(1),
                        "no-bar",
                        Severity::Warning,
                        "Unexpected bar",
                    ),
                ],
            )],
            &ctx,
        );
        assert!(
            report.ends_with("\n  1 error potentially fixable with the \"--fix\" option.\n\n"),
            "`fixable: 900` must not reach the `--fix` summary: {report}",
        );
    }

    #[test]
    fn string_report_omits_the_fixable_line_without_rule_metadata() {
        let metadata = FxHashMap::default();
        let ctx = context(terminal(), &metadata);
        let report = string_report(
            &[entry(
                "a.css",
                vec![warning(
                    Some(1),
                    Some(2),
                    "no-foo",
                    Severity::Error,
                    "Unexpected foo",
                )],
            )],
            &ctx,
        );
        assert!(
            report.ends_with("(1 error, 0 warnings)\n\n"),
            "no metadata means no fixable line: {report}",
        );
    }

    #[test]
    fn string_report_removes_the_rule_name_from_the_message() {
        let metadata = FxHashMap::default();
        let ctx = context(terminal(), &metadata);
        let report = string_report(
            &[entry(
                "a.css",
                vec![warning(
                    Some(1),
                    Some(1),
                    "rule-name",
                    Severity::Warning,
                    "Unexpected foo (rule-name)",
                )],
            )],
            &ctx,
        );
        assert!(
            report.contains("  1:1  ⚠  Unexpected foo  rule-name\n"),
            "{report}",
        );
        assert!(
            !report.contains("Unexpected foo (rule-name)"),
            "the suffix is stripped once the row is built: {report}",
        );
    }

    #[test]
    fn string_report_uses_ascii_symbols_without_unicode() {
        let metadata = FxHashMap::default();
        let mut plain = terminal();
        plain.unicode = false;
        let ctx = context(plain, &metadata);
        let report = string_report(
            &[entry(
                "a.css",
                vec![warning(
                    Some(1),
                    Some(1),
                    "baz",
                    Severity::Warning,
                    "Unexpected bar",
                )],
            )],
            &ctx,
        );
        assert!(
            report.contains("  1:1  ‼  Unexpected bar  baz\n"),
            "{report}"
        );
    }

    #[test]
    fn string_report_keeps_non_ascii_text_unwrapped_when_it_fits() {
        let metadata = FxHashMap::default();
        let ctx = context(terminal(), &metadata);
        let report = string_report(
            &[entry(
                "a.css",
                vec![warning(
                    Some(1),
                    Some(1),
                    "bar",
                    Severity::Error,
                    "简体中文こんにちは안녕하세요",
                )],
            )],
            &ctx,
        );
        assert!(
            report.contains("  1:1  ✖  简体中文こんにちは안녕하세요  bar\n"),
            "a non-TTY run never wraps: {report}",
        );
    }

    #[test]
    fn verbose_report_groups_by_severity_then_by_rule() {
        let metadata = FxHashMap::default();
        let ctx = context(terminal(), &metadata);
        let report = verbose_report(
            &[
                entry(
                    "a.css",
                    vec![
                        warning(Some(1), Some(1), "bar", Severity::Error, "Unexpected foo"),
                        warning(Some(2), Some(1), "bar", Severity::Error, "Unexpected foo"),
                    ],
                ),
                entry(
                    "b.css",
                    vec![warning(
                        Some(3),
                        Some(1),
                        "baz",
                        Severity::Warning,
                        "Expected cat",
                    )],
                ),
            ],
            &ctx,
        );
        assert!(report.contains("2 errors found\n  bar: 2\n"), "{report}");
        assert!(report.contains("\n1 warning found\n  baz: 1\n"), "{report}");
        assert!(report.contains("\n2 sources checked\n"), "{report}");
    }

    #[test]
    fn verbose_report_marks_ignored_sources() {
        let metadata = FxHashMap::default();
        let ctx = context(terminal(), &metadata);
        let mut ignored = entry("b.css", Vec::new());
        ignored.errored = false;
        ignored.ignored = true;
        let report = verbose_report(&[ignored], &ctx);
        assert!(report.contains("\n0 of 1 source checked\n"), "{report}");
        assert!(report.contains("  b.css (ignored)\n"), "{report}");
        assert!(report.contains("\n0 problems found\n"), "{report}");
    }

    #[test]
    fn verbose_report_skips_zero_fixed_counts() {
        let metadata = FxHashMap::default();
        let ctx = context(terminal(), &metadata);
        let report = verbose_report(
            &[LintResult {
                source: Some("a.css".into()),
                fixed_rules: vec![
                    FixedRule {
                        rule: "block-no-empty".into(),
                        count: 0,
                    },
                    FixedRule {
                        rule: "color-hex-length".into(),
                        count: 1,
                    },
                ],
                ..LintResult::default()
            }],
            &ctx,
        );
        assert!(
            report.contains("1 problem fixed\n  color-hex-length: 1\n"),
            "{report}",
        );
        assert!(!report.contains("block-no-empty"), "{report}");
    }

    #[test]
    fn verbose_report_annotates_truthy_fixable_rules() {
        let mut metadata = FxHashMap::default();
        metadata.insert(
            "no-foo".to_owned(),
            RuleMetadata {
                url: None,
                deprecated: true,
                fixable: Fixable::TruthyOnly,
            },
        );
        let ctx = context(terminal(), &metadata);
        let report = verbose_report(
            &[entry(
                "a.css",
                vec![warning(
                    Some(1),
                    Some(2),
                    "no-foo",
                    Severity::Error,
                    "Unexpected foo",
                )],
            )],
            &ctx,
        );
        assert!(
            report.contains("  no-foo: 1 (maybe fixable, deprecated)\n"),
            "{report}",
        );
    }

    #[test]
    fn verbose_report_sums_fixed_counts_across_sources() {
        let metadata = FxHashMap::default();
        let ctx = context(terminal(), &metadata);
        let report = verbose_report(
            &[
                LintResult {
                    source: Some("a.css".into()),
                    fixed_rules: vec![FixedRule {
                        rule: "color-hex-length".into(),
                        count: 2,
                    }],
                    ..LintResult::default()
                },
                LintResult {
                    source: Some("b.css".into()),
                    fixed_rules: vec![FixedRule {
                        rule: "function-name-case".into(),
                        count: 1,
                    }],
                    ..LintResult::default()
                },
            ],
            &ctx,
        );
        assert!(
            report.contains("3 problems fixed\n  color-hex-length: 2\n  function-name-case: 1\n"),
            "{report}",
        );
    }

    #[test]
    fn fixed_rules_keeps_the_first_position_and_the_last_count() {
        let entries = [
            LintResult {
                source: Some("a.css".into()),
                fixed_rules: vec![
                    FixedRule {
                        rule: "color-hex-length".into(),
                        count: 1,
                    },
                    FixedRule {
                        rule: "function-name-case".into(),
                        count: 1,
                    },
                ],
                ..LintResult::default()
            },
            LintResult {
                source: Some("b.css".into()),
                fixed_rules: vec![FixedRule {
                    rule: "color-hex-length".into(),
                    count: 5,
                }],
                ..LintResult::default()
            },
        ];
        let rules = fixed_rules(&entries);
        assert_eq!(rules.len(), 2, "rules are deduplicated");
        assert_eq!(rules[0].0, "color-hex-length", "first position wins");
        assert_eq!(rules[0].1, 5, "the last count wins");
        assert_eq!(rules[1].0, "function-name-case");
    }

    #[test]
    fn group_by_rule_treats_an_empty_rule_as_unknown() {
        let mut anonymous = warning(None, None, "ignored", Severity::Error, "a");
        let mut named = warning(None, None, "bar", Severity::Error, "b");
        anonymous.rule = Some(String::new());
        named.rule = None;
        let entry = entry("a.css", vec![anonymous, named]);
        let warnings = preprocess_warnings(&entry);
        let groups = group_by_rule(&warnings);
        assert_eq!(groups.len(), 1, "`''` and `None` collapse into one group");
        assert_eq!(groups[0].0, "unknown");
    }

    #[test]
    fn group_by_rule_hoists_integer_like_names_as_object_entries_does() {
        let entry = entry(
            "a.css",
            vec![
                warning(None, None, "b", Severity::Error, "1"),
                warning(None, None, "10", Severity::Error, "2"),
                warning(None, None, "2", Severity::Error, "3"),
                warning(None, None, "a", Severity::Error, "4"),
                warning(None, None, "02", Severity::Error, "5"),
            ],
        );
        let warnings = preprocess_warnings(&entry);
        let names: Vec<String> = group_by_rule(&warnings)
            .into_iter()
            .map(|(name, _)| name.to_owned())
            .collect();
        // Canonical indices ascend first; "02" is not canonical, so it keeps its
        // insertion slot after "a".
        assert_eq!(names, ["2", "10", "b", "a", "02"]);
    }

    #[test]
    fn array_index_accepts_only_canonical_indices() {
        assert_eq!(array_index("0"), Some(0));
        assert_eq!(array_index("42"), Some(42));
        assert_eq!(array_index("4294967294"), Some(4_294_967_294));
        assert_eq!(array_index("4294967295"), None, "2^32 - 1 is not an index");
        assert_eq!(array_index("01"), None);
        assert_eq!(array_index(""), None);
        assert_eq!(array_index("-1"), None);
        assert_eq!(array_index("1.5"), None);
    }

    #[test]
    fn preprocess_places_positionless_warnings_first() {
        let entry = entry(
            "a.css",
            vec![
                warning(Some(2), Some(1), "b", Severity::Error, "second line"),
                warning(None, None, "c", Severity::Error, "no position"),
                warning(Some(1), Some(5), "a", Severity::Error, "first line"),
            ],
        );
        let texts: Vec<String> = preprocess_warnings(&entry)
            .into_iter()
            .map(|warning| warning.text.into_owned())
            .collect();
        assert_eq!(texts, ["no position", "first line", "second line"]);
    }

    #[test]
    fn preprocess_treats_line_zero_as_positionless() {
        let entry = entry(
            "a.css",
            vec![
                warning(Some(1), Some(1), "a", Severity::Error, "first line"),
                warning(Some(0), Some(1), "b", Severity::Error, "line zero"),
            ],
        );
        let texts: Vec<String> = preprocess_warnings(&entry)
            .into_iter()
            .map(|warning| warning.text.into_owned())
            .collect();
        assert_eq!(texts, ["line zero", "first line"]);
    }

    #[test]
    fn preprocess_defaults_a_missing_severity_to_error() {
        let entry = entry(
            "a.css",
            vec![Warning {
                text: "Anonymous error".into(),
                ..Warning::default()
            }],
        );
        let warnings = preprocess_warnings(&entry);
        assert_eq!(warnings[0].severity, &Severity::Error);
    }

    #[test]
    fn message_width_respects_the_terminal_and_is_never_below_one() {
        let widths = Widths {
            line: 1,
            column: 1,
            symbol: 1,
            text: 50,
            rule: 5,
        };
        let metadata = FxHashMap::default();
        let ctx = context(terminal(), &metadata);
        assert_eq!(message_width(&widths, &ctx), 50, "a non-TTY never wraps");

        let mut tty_ctx = context(terminal(), &metadata);
        tty_ctx.terminal.stdout_is_tty = true;
        tty_ctx.terminal.columns = 200;
        assert_eq!(
            message_width(&widths, &tty_ctx),
            50,
            "a wide terminal leaves the text alone",
        );

        // `80 > 403 + 9` is false, so the clamp applies: 80 - 112 < 1.
        let clamped = Widths {
            line: 1,
            column: 1,
            symbol: 1,
            text: 300,
            rule: 100,
        };
        tty_ctx.terminal.columns = 0;
        assert_eq!(
            message_width(&clamped, &tty_ctx),
            1,
            "the message column never shrinks below one",
        );

        // 80 - (308 - 300 + 9) = 63.
        let long = Widths {
            line: 1,
            column: 1,
            symbol: 1,
            text: 300,
            rule: 5,
        };
        assert_eq!(message_width(&long, &tty_ctx), 63);
    }

    #[test]
    fn format_message_text_collapses_control_characters_and_suffixes() {
        let item = Warning {
            rule: Some("bar".into()),
            text: "Unexpected\u{1}\u{1}foo (bar).".into(),
            ..Warning::default()
        };
        assert_eq!(format_message_text(&item), "Unexpected foo");
        let dotted = Warning {
            rule: Some("bar".into()),
            text: "Unexpected foo.".into(),
            ..Warning::default()
        };
        assert_eq!(format_message_text(&dotted), "Unexpected foo");
    }

    #[test]
    fn trim_report_excludes_next_line_and_includes_the_byte_order_mark() {
        assert_eq!(trim_report("\u{feff}\n x \n"), "x");
        assert_eq!(trim_report("\u{85}x\u{85}"), "\u{85}x\u{85}");
    }

    #[test]
    fn log_from_falls_back_to_the_process_directory_for_an_empty_cwd() {
        let metadata = FxHashMap::default();
        let mut ctx = context(terminal(), &metadata);
        ctx.cwd = Path::new("");
        ctx.process_cwd = Path::new("/work");
        let style = Style { color: false };
        assert_eq!(log_from("/work/a/b.css", &ctx, style), "a/b.css");
        assert_eq!(log_from("<input css 1>", &ctx, style), "<input css 1>");
    }

    #[test]
    fn relative_path_strips_the_common_prefix() {
        assert_eq!(
            relative_path(
                Path::new("/work"),
                Path::new("/work/a/b.css"),
                Path::new("/work"),
            ),
            "a/b.css",
        );
        assert_eq!(
            relative_path(
                Path::new("/work/a"),
                Path::new("/work/b.css"),
                Path::new("/")
            ),
            "../b.css",
        );
    }

    #[test]
    fn relative_path_resolves_both_sides_against_the_process_cwd() {
        assert_eq!(
            relative_path(Path::new("."), Path::new("a.css"), Path::new("/work")),
            "a.css",
        );
        assert_eq!(
            relative_path(
                Path::new("/work"),
                Path::new("/work/./a.css"),
                Path::new("/")
            ),
            "a.css",
            "`.` components are resolved away",
        );
    }

    #[test]
    fn the_formatters_match_the_output_of_stylelint_for_every_case() {
        use std::collections::BTreeMap;

        use serde_json::Value;

        // Expected outputs rendered by Stylelint for fixed inputs.
        const FORMATTERS: &str =
            include_str!("../../../tasks/conformance/snapshots/formatters.snap");

        struct Prepared {
            entries: Vec<LintResult>,
            metadata: FxHashMap<String, RuleMetadata>,
        }

        fn optional_number(value: &Value, key: &str) -> Option<usize> {
            value
                .get(key)
                .and_then(Value::as_u64)
                .and_then(|number| usize::try_from(number).ok())
        }

        fn clip(text: &str) -> String {
            format!("{:?}", text.chars().take(400).collect::<String>())
        }

        fn js_truthy(value: &Value) -> bool {
            match value {
                Value::Null => false,
                Value::Bool(value) => *value,
                Value::Number(number) => number.as_f64().is_some_and(|number| number != 0.0),
                Value::String(text) => !text.is_empty(),
                Value::Array(_) | Value::Object(_) => true,
            }
        }

        fn prepare(case: &Value) -> Prepared {
            let mut prepared = Prepared {
                entries: Vec::new(),
                metadata: FxHashMap::default(),
            };
            for result in case["results"].as_array().expect("results") {
                let warnings = result["warnings"]
                    .as_array()
                    .expect("warnings")
                    .iter()
                    .map(|warning| Warning {
                        line: optional_number(warning, "line"),
                        column: optional_number(warning, "column"),
                        end_line: optional_number(warning, "endLine"),
                        end_column: optional_number(warning, "endColumn"),
                        fix: warning.get("fix").and_then(|fix| {
                            let range = fix.get("range")?.as_array()?;
                            Some(WarningFix {
                                range: [
                                    u32::try_from(range.first()?.as_u64()?).ok()?,
                                    u32::try_from(range.get(1)?.as_u64()?).ok()?,
                                ],
                                text: fix.get("text")?.as_str()?.to_owned(),
                            })
                        }),
                        rule: warning
                            .get("rule")
                            .and_then(Value::as_str)
                            .map(str::to_owned),
                        severity: warning
                            .get("severity")
                            .and_then(Value::as_str)
                            .map(Severity::from_name),
                        text: warning
                            .get("text")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_owned(),
                        url: warning
                            .get("url")
                            .and_then(Value::as_str)
                            .map(str::to_owned),
                    })
                    .collect();
                let deprecations = result["deprecations"]
                    .as_array()
                    .expect("deprecations")
                    .iter()
                    .map(|deprecation| Deprecation {
                        text: deprecation["text"].as_str().expect("text").to_owned(),
                        reference: deprecation["reference"].as_str().map(str::to_owned),
                    })
                    .collect();
                let parse_errors = result["parseErrors"]
                    .as_array()
                    .expect("parseErrors")
                    .iter()
                    .map(|error| ParseError {
                        line: optional_number(error, "line"),
                        column: optional_number(error, "column"),
                        stylelint_type: error["stylelintType"]
                            .as_str()
                            .expect("stylelintType")
                            .to_owned(),
                        text: error["text"].as_str().expect("text").to_owned(),
                    })
                    .collect();
                let invalid_option_warnings = result["invalidOptionWarnings"]
                    .as_array()
                    .expect("invalidOptionWarnings")
                    .iter()
                    .map(|warning| InvalidOptionWarning {
                        text: warning["text"].as_str().expect("text").to_owned(),
                    })
                    .collect();
                prepared.entries.push(LintResult {
                    source: result["source"].as_str().map(str::to_owned),
                    errored: result["errored"].as_bool().expect("errored"),
                    warnings,
                    parse_errors,
                    deprecations,
                    invalid_option_warnings,
                    ignored: result["ignored"].as_bool().unwrap_or(false),
                    autofixed: result["autofixed"].as_bool().unwrap_or(false),
                    ..LintResult::default()
                });
            }
            for (name, meta) in case["ruleMetadata"].as_object().expect("ruleMetadata") {
                let fixable = if meta["fixable"] == Value::Bool(true) {
                    Fixable::Yes
                } else if js_truthy(&meta["fixable"]) {
                    Fixable::TruthyOnly
                } else {
                    Fixable::No
                };
                prepared.metadata.insert(
                    name.clone(),
                    RuleMetadata {
                        url: meta["url"].as_str().map(str::to_owned),
                        deprecated: js_truthy(&meta["deprecated"]),
                        fixable,
                    },
                );
            }
            prepared
        }

        let recorded: Value = serde_json::from_str(FORMATTERS).expect("valid formatters JSON");
        let cwd = Path::new(recorded["cwd"].as_str().expect("cwd"));
        let cases = recorded["cases"].as_array().expect("cases");
        let variants = recorded["variants"].as_array().expect("variants");
        let outputs = recorded["outputs"].as_array().expect("outputs");
        assert_eq!(outputs.len(), cases.len() * variants.len() * 6);

        let prepared: FxHashMap<&str, Prepared> = cases
            .iter()
            .map(|case| (case["name"].as_str().expect("case name"), prepare(case)))
            .collect();

        let mut mismatches = Vec::new();
        let mut tally: BTreeMap<&str, usize> = BTreeMap::new();
        for output in outputs {
            let case = output["case"].as_str().expect("case");
            let name = output["formatter"].as_str().expect("formatter");
            let variant = &output["variant"];
            let platform = variant["platform"].as_str().expect("platform");
            let env: FxHashMap<&str, &str> = variant["env"]
                .as_object()
                .expect("env")
                .iter()
                .map(|(key, value)| (key.as_str(), value.as_str().expect("env value")))
                .collect();
            let lookup = |key: &str| env.get(key).map(|value| (*value).to_owned());
            let is_windows = platform == "win32";
            let unicode = presentation::unicode_supported_with(is_windows, &lookup);
            let data = &prepared[case];
            let color = presentation::use_color_with(ColorChoice::Auto, false, is_windows, &lookup);
            let hyperlinks = presentation::hyperlink_supported_with(false, is_windows, &lookup);
            let ctx = Context {
                cwd,
                process_cwd: Path::new("/"),
                color: ColorChoice::from(color),
                terminal: Terminal {
                    stdout_is_tty: false,
                    columns: ASSUMED_COLUMNS,
                    hyperlinks,
                    unicode,
                },
                rule_metadata: &data.metadata,
            };
            let formatter = Formatter::from_name(name).expect("known formatter");
            let actual = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                render(formatter, &data.entries, &ctx)
            }));
            let expected = output.get("expected").and_then(Value::as_str);
            let thrown = output.get("thrown").and_then(Value::as_str);
            let mismatch = match (expected, thrown, actual) {
                (Some(expected), None, Ok(actual)) => (actual != expected).then(|| {
                    format!(
                        "{case} / {name} / {platform} {}\n  expected {}\n  actual   {}",
                        variant["env"],
                        clip(expected),
                        clip(&actual),
                    )
                }),
                (None, Some(thrown), Err(payload)) => {
                    let message = payload
                        .downcast_ref::<String>()
                        .map(String::as_str)
                        .or_else(|| payload.downcast_ref::<&str>().copied())
                        .unwrap_or_default();
                    (message != thrown).then(|| {
                        format!(
                            "{case} / {name} / {platform} {}\n  expected throw {}\n  actual throw   {}",
                            variant["env"],
                            clip(thrown),
                            clip(message),
                        )
                    })
                }
                (Some(expected), None, Err(payload)) => {
                    let message = payload
                        .downcast_ref::<String>()
                        .map(String::as_str)
                        .or_else(|| payload.downcast_ref::<&str>().copied())
                        .unwrap_or_default();
                    Some(format!(
                        "{case} / {name} / {platform} {} panicked unexpectedly (expected {expected}): {message}",
                        variant["env"],
                    ))
                }
                (None, Some(thrown), Ok(actual)) => Some(format!(
                    "{case} / {name} / {platform} {} did not panic (Stylelint threw {thrown}): {}",
                    variant["env"],
                    clip(&actual),
                )),
                _ => Some(format!(
                    "{case} / {name} / {platform} {} has no expected output or thrown error",
                    variant["env"],
                )),
            };
            if let Some(mismatch) = mismatch {
                *tally.entry(name).or_default() += 1;
                mismatches.push(mismatch);
            }
        }
        assert!(
            mismatches.is_empty(),
            "{} of {} outputs differ, by formatter {tally:?}\n{}",
            mismatches.len(),
            outputs.len(),
            mismatches
                .iter()
                .take(24)
                .cloned()
                .collect::<Vec<_>>()
                .join("\n"),
        );
    }
    #[test]
    fn non_error_warning_severities_panic_differs_from_stylelint_they_throw() {
        let metadata = FxHashMap::default();
        let ctx = context(terminal(), &metadata);
        for severity in [
            Severity::Info,
            Severity::Success,
            Severity::Unknown("fatal".to_owned()),
        ] {
            let label = severity.as_str().to_owned();
            let report = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let _ = string_report(
                    &[entry(
                        "a.css",
                        vec![warning(Some(1), Some(1), "r", severity.clone(), "msg")],
                    )],
                    &ctx,
                );
            }));
            let payload = report.expect_err("string_report must panic");
            let message = payload
                .downcast_ref::<String>()
                .map(String::as_str)
                .or_else(|| payload.downcast_ref::<&str>().copied())
                .unwrap_or_default();
            assert_eq!(message, format!("Unknown severity: \"{label}\""));
        }
    }

    #[test]
    fn unknown_severity_is_preserved_in_json_like_stylelint() {
        let entry = entry(
            "a.css",
            vec![warning(
                Some(1),
                Some(1),
                "r",
                Severity::Unknown("fatal".to_owned()),
                "Unexpected foo",
            )],
        );
        assert!(
            json_report(&[entry]).contains(r#""severity":"fatal""#),
            "unknown severities must survive JSON serialization"
        );
    }

    #[test]
    fn unknown_terminal_columns_use_assumed_width_differs_from_stylelint() {
        let widths = Widths {
            line: 1,
            column: 1,
            symbol: 1,
            text: 100,
            rule: 5,
        };
        let metadata = FxHashMap::default();
        let mut ctx = context(terminal(), &metadata);
        ctx.terminal.stdout_is_tty = true;
        ctx.terminal.columns = 0;
        assert_eq!(message_width(&widths, &ctx), 63);
        ctx.terminal.columns = ASSUMED_COLUMNS;
        assert_eq!(message_width(&widths, &ctx), 63);
    }

    #[test]
    fn warning_order_with_missing_column_differs_from_stylelint() {
        let entry = entry(
            "a.css",
            vec![
                warning(Some(1), Some(2), "two", Severity::Error, "two"),
                warning(Some(1), None, "missing", Severity::Error, "missing"),
            ],
        );
        let texts: Vec<String> = preprocess_warnings(&entry)
            .into_iter()
            .map(|warning| warning.text.into_owned())
            .collect();
        assert_eq!(texts, ["missing", "two"]);
    }

    #[test]
    fn relative_path_handles_root_parent_and_normalization_edges() {
        assert_eq!(
            relative_path(Path::new("/work/a"), Path::new("/work/a"), Path::new("/")),
            "",
        );
        assert_eq!(
            relative_path(Path::new("/work/a/b"), Path::new("/work/a"), Path::new("/")),
            "..",
        );
        assert_eq!(
            relative_path(Path::new("/"), Path::new("/work/a.css"), Path::new("/")),
            "work/a.css",
        );
        assert_eq!(
            relative_path(Path::new("/"), Path::new("/../a.css"), Path::new("/")),
            "a.css",
            "`..` above the root stays at the root",
        );
        assert_eq!(
            relative_path(
                Path::new("/work/a"),
                Path::new("/work/a/../c"),
                Path::new("/")
            ),
            "../c",
        );
        assert_eq!(
            relative_path(
                Path::new("/work/"),
                Path::new("/work/a.css"),
                Path::new("/")
            ),
            "a.css",
            "a trailing separator is ignored",
        );
        assert_eq!(
            relative_path(Path::new(""), Path::new("a.css"), Path::new("/work")),
            "a.css",
            "an empty base resolves against the process cwd",
        );
    }

    #[cfg(unix)]
    #[test]
    fn relative_path_replaces_non_utf8_components() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;

        let target = Path::new("/work").join(OsStr::from_bytes(b"\xFF.css"));
        assert_eq!(
            relative_path(Path::new("/work"), &target, Path::new("/")),
            "\u{FFFD}.css",
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_relative_path_differs_from_stylelint_for_other_drives() {
        assert_eq!(
            relative_path(
                Path::new("C:\\work"),
                Path::new("C:\\work\\a.css"),
                Path::new("C:\\work")
            ),
            "a.css",
        );
        assert_eq!(
            relative_path(
                Path::new("C:\\work"),
                Path::new("D:\\x\\a.css"),
                Path::new("C:\\work")
            ),
            "../../../D:/\\/x/a.css",
        );
        assert_eq!(
            relative_path(
                Path::new("C:\\work"),
                Path::new("C:\\Work\\a.css"),
                Path::new("C:\\work")
            ),
            "../Work/a.css",
            "Windows path.relative folds case; this port compares components literally",
        );
    }
    #[test]
    fn wrap_text_handles_zero_width_break_characters_and_clusters() {
        assert_eq!(wrap_text("", 0), [""]);
        assert_eq!(wrap_text("a", 0), ["a"]);
        assert_eq!(wrap_text("ab", 0), ["a", "b"]);
        assert_eq!(wrap_text("a b", 0), ["a", "b"]);
        for character in ['\\', '/', '_', '.', ',', ';', '-'] {
            let text = format!("aa{character}aa");
            assert_eq!(
                wrap_text(&text, 3),
                [format!("aa{character}"), "aa".to_owned()],
                "break character {character:?}"
            );
        }
        assert_eq!(wrap_text("a//b", 2), ["a/", "/b"]);
        assert_eq!(wrap_text("a--b", 2), ["a-", "-b"]);
        assert_eq!(wrap_text("a\u{200B}b", 1), ["a\u{200B}", "b"]);
        let family = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}";
        assert_eq!(wrap_text(&format!("{family}{family}"), 2), [family, family]);
        let flag = "\u{1F1FA}\u{1F1F8}";
        assert_eq!(wrap_text(&format!("{flag}{flag}"), 2), [flag, flag]);
        let keycap = "1\u{FE0F}\u{20E3}";
        assert_eq!(wrap_text(keycap, 2), [keycap]);
    }

    #[test]
    fn format_message_text_handles_control_boundaries_and_literal_suffixes() {
        let cases = [
            (Some("r"), "\u{0}a\u{1B}b", "\u{0}a\u{1B}b"),
            (Some("r"), "a\u{1A}\u{1A}b", "a b"),
            (Some("r"), "\u{1}", " "),
            (Some("r"), "foo..", "foo."),
            (Some("a.b"), "msg (a.b)", "msg"),
            (Some("a.b"), "msg (a.b) x", "msg (a.b) x"),
            (Some("[x]+"), "msg ([x]+)", "msg"),
            (None, "msg (undefined)", "msg"),
            (Some(""), "msg ()", "msg"),
        ];
        for (rule, text, expected) in cases {
            let warning = Warning {
                rule: rule.map(str::to_owned),
                text: text.to_owned(),
                ..Warning::default()
            };
            assert_eq!(
                format_message_text(&warning),
                expected,
                "rule={rule:?} text={text:?}"
            );
        }
    }

    #[test]
    fn tap_report_escapes_backslashes_and_octothorps_in_sources() {
        let mut skipped = entry("a\\b#c", Vec::new());
        skipped.errored = false;
        skipped.ignored = true;
        let report = tap_report(&[skipped]);
        assert!(
            report.contains("ok 1 - a\\\\b\\#c # SKIP ignored\n"),
            "{report}"
        );
    }
    #[test]
    fn uncommon_severities_behave_consistently_across_formatters() {
        let report_for = |severity: Severity| {
            entry(
                "a.css",
                vec![warning(Some(1), Some(1), "r", severity, "Unexpected foo")],
            )
        };
        let metadata = FxHashMap::default();
        let ctx = context(terminal(), &metadata);
        let panic_text = |result: std::thread::Result<String>| {
            let payload = result.expect_err("expected a panic");
            payload
                .downcast_ref::<String>()
                .map(String::as_str)
                .or_else(|| payload.downcast_ref::<&str>().copied())
                .unwrap_or_default()
                .to_owned()
        };

        for (severity, name) in [
            (Severity::Info, "info"),
            (Severity::Success, "success"),
            (Severity::Unknown("fatal".to_owned()), "fatal"),
        ] {
            let label = severity.as_str().to_owned();
            assert_eq!(label, name);
            assert!(
                compact_report(&[report_for(severity.clone())])
                    .contains(&format!("{name} - Unexpected foo")),
                "compact severity {name}"
            );
            assert!(
                json_report(&[report_for(severity.clone())])
                    .contains(&format!(r#""severity":"{name}""#)),
                "json severity {name}"
            );
            assert!(
                tap_report(&[report_for(severity.clone())]).contains(&format!("severity: {name}")),
                "tap severity {name}"
            );
            assert!(
                agent_report(&[report_for(severity.clone())], &ctx)
                    .contains(&format!("a.css:1:1: {name} r: Unexpected foo")),
                "agent severity {name}"
            );
            assert!(
                github_report(&[report_for(severity.clone())], &ctx)
                    .contains("::warning file=a.css,line=1,endLine=1,col=1,endColumn=1,title=r::"),
                "github severity {name}"
            );
            let gitlab_severity = match name {
                "info" => "minor",
                "success" => "info",
                _ => "major",
            };
            assert!(
                gitlab_report(&[report_for(severity.clone())], &ctx)
                    .contains(&format!(r#""severity": "{gitlab_severity}""#)),
                "gitlab severity {name}"
            );
            assert_eq!(
                panic_text(std::panic::catch_unwind(std::panic::AssertUnwindSafe(
                    || { unix_report(&[report_for(severity.clone())]) }
                ))),
                format!("Unknown severity: \"{name}\""),
                "unix severity {name}"
            );
            assert_eq!(
                panic_text(std::panic::catch_unwind(std::panic::AssertUnwindSafe(
                    || { verbose_report(&[report_for(severity.clone())], &ctx) }
                ))),
                format!("Unknown severity: \"{name}\""),
                "verbose severity {name}"
            );
        }

        let empty = report_for(Severity::Unknown(String::new()));
        assert!(json_report(std::slice::from_ref(&empty)).contains(r#""severity":""#));
        assert!(compact_report(std::slice::from_ref(&empty)).contains("error - Unexpected foo"));
        assert!(tap_report(&[empty]).contains("severity: error"));
        assert!(
            string_report(&[report_for(Severity::Unknown(String::new()))], &ctx)
                .contains("(1 error, 0 warnings)")
        );
        let empty_unknown = report_for(Severity::Unknown(String::new()));
        assert!(
            agent_report(std::slice::from_ref(&empty_unknown), &ctx)
                .contains("a.css:1:1: error r: Unexpected foo")
        );
        assert!(github_report(&[empty_unknown], &ctx).contains("::error "));
    }
    #[test]
    fn json_report_serialises_every_optional_field_and_omits_false_flags() {
        let entry = LintResult {
            source: None,
            errored: true,
            warnings: vec![Warning {
                line: Some(1),
                column: Some(2),
                end_line: Some(1),
                end_column: Some(5),
                fix: Some(WarningFix {
                    range: [0, 3],
                    text: "x".to_owned(),
                }),
                rule: Some("r".to_owned()),
                severity: Some(Severity::Warning),
                text: "t".to_owned(),
                url: Some("u".to_owned()),
            }],
            parse_errors: vec![ParseError {
                line: None,
                column: Some(1),
                stylelint_type: "CssSyntaxError".to_owned(),
                text: "bad".to_owned(),
            }],
            deprecations: vec![Deprecation {
                text: "d".to_owned(),
                reference: Some("ref".to_owned()),
            }],
            invalid_option_warnings: vec![InvalidOptionWarning {
                text: "oops".to_owned(),
            }],
            ignored: true,
            autofixed: false,
            ..LintResult::default()
        };
        assert_eq!(
            json_report(&[entry]),
            concat!(
                r#"[{"deprecations":[{"text":"d","reference":"ref"}],"#,
                r#""invalidOptionWarnings":[{"text":"oops"}],"#,
                r#""parseErrors":[{"column":1,"stylelintType":"CssSyntaxError","text":"bad"}],"#,
                r#""errored":true,"warnings":[{"line":1,"column":2,"endLine":1,"endColumn":5,"#,
                r#""fix":{"range":[0,3],"text":"x"},"rule":"r","severity":"warning","#,
                r#""text":"t","url":"u"}],"ignored":true}]"#,
            ),
        );
    }

    #[test]
    fn string_report_deduplicates_invalid_options_and_deprecations() {
        let metadata = FxHashMap::default();
        let ctx = context(terminal(), &metadata);
        let mut first = entry("a.css", Vec::new());
        first.errored = false;
        first.invalid_option_warnings.push(InvalidOptionWarning {
            text: "oops".to_owned(),
        });
        first.deprecations.push(Deprecation {
            text: "old".to_owned(),
            reference: Some("ref".to_owned()),
        });
        first.deprecations.push(Deprecation {
            text: "no-ref".to_owned(),
            reference: Some(String::new()),
        });
        let mut second = entry("b.css", Vec::new());
        second.errored = false;
        second.invalid_option_warnings.push(InvalidOptionWarning {
            text: "oops".to_owned(),
        });
        second.deprecations.push(Deprecation {
            text: "old".to_owned(),
            reference: Some("ref".to_owned()),
        });

        let report = string_report(&[first, second], &ctx);
        assert_eq!(report.matches("Invalid Option: oops").count(), 1);
        assert_eq!(report.matches("Deprecation warnings:").count(), 1);
        assert_eq!(report.matches(" - old").count(), 1);
        assert!(report.contains(" - no-ref\n"), "{report}");
        assert!(
            !report.contains(" - no-ref See"),
            "an empty reference is omitted: {report}"
        );
    }

    #[test]
    fn verbose_report_colours_an_ignored_file_with_warnings_yellow() {
        let metadata = FxHashMap::default();
        let mut ctx = context(terminal(), &metadata);
        ctx.color = ColorChoice::Always;
        let mut ignored = entry(
            "a.css",
            vec![warning(
                Some(1),
                Some(1),
                "r",
                Severity::Warning,
                "Unexpected foo",
            )],
        );
        ignored.errored = false;
        ignored.ignored = true;
        let report = verbose_report(&[ignored], &ctx);
        assert!(
            report.contains("\u{1b}[33m  a.css (ignored)\n\u{1b}[39m"),
            "{report}"
        );
    }
}
