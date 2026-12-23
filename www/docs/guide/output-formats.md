---
title: Output formats
description: Choose a terminal, JSON, TAP, Unix, agent, GitHub, GitLab, Checkstyle, JUnit or SARIF report format for Oxstyle results
outline: deep
---

# Output formats

Oxstyle writes lint reports to **stderr** by default. This keeps stdout clean for machine consumers, `--print-config` output and fixed stdin content.

Choose a formatter with `-f, --formatter <NAME>` or the `formatter` config option:

```sh
npx oxstyle "src/**/*.css" --formatter json
```

## Built-in formatters

| Name | Output |
| --- | --- |
| `string` | Human-readable report grouped by file with source snippets, a problem summary and fixability hints. **Default on the CLI.** |
| `compact` | One line per problem without a summary. |
| `unix` | One line per problem plus a problem summary. |
| `agent` | One compact line per problem intended for AI agents and tooling. |
| `github` | GitHub Actions annotations with a warning and error summary. |
| `gitlab` | GitLab Code Quality JSON report. |
| `checkstyle` | Checkstyle XML report for CI servers and static-analysis dashboards. |
| `junit` | JUnit XML report with one testsuite per file. |
| `sarif` | SARIF 2.1.0 JSON report with rule metadata and source locations. |
| `json` | A JSON array of file results using Stylelint's field names and ordering. **Default in the Node API** when no formatter is set. |
| `tap` | TAP version 14 output with one test per file. |
| `verbose` | The `string` report plus checked-source totals and per-rule counts. |

An unknown formatter name fails the run with an error.

## `string` (default)

```text
app.css
  1:13  ✖  Expected "#ffffff" to be "#fff"  color-hex-length

✖ 1 problem (1 error, 0 warnings)
  1 error potentially fixable with the "--fix" option.
```

The exact text, symbols, colors and source excerpts depend on the terminal width and color settings. File paths are shown relative to the working directory. When source is available, the report includes a snippet with the problem position. Potentially fixable problems are noted at the bottom.

## `compact`

```text
/project/src/app.css: line 1, col 13, error - Expected "#ffffff" to be "#fff" (color-hex-length)
```

The compact formatter prints `file: line L, col C, severity - message` for each problem. Parse errors use `undefined` for missing positions, matching Stylelint. CLI file runs print the resolved file path; the `string` formatter shows paths relative to the working directory.

## `unix`

```text
/project/src/app.css:1:13: Expected "#ffffff" to be "#fff" (color-hex-length) [error]

1 problem (1 error, 0 warnings)
```

The unix formatter prints `file:line:column: message [severity]` and ends with a summary when there are problems.

## `agent`

```text
src/app.css:1:13: error color-hex-length: Expected "#ffffff" to be "#fff"
```

The agent formatter prints one compact line per problem, without source excerpts or a summary. Messages are collapsed to single-line whitespace, and the trailing `(rule)` suffix is omitted because the rule is already part of the line. Paths are shown relative to the working directory.

## `github`

```text
::error file=src/app.css,line=1,endLine=1,col=13,endColumn=20,title=color-hex-length::src/app.css:1:13: Expected "#ffffff" to be "#fff"

Found 0 warnings and 1 error.
```

The github formatter emits GitHub Actions annotations followed by a warning and error summary. Warning-severity problems and other non-error severities use `::warning`; errors use `::error`. Annotation properties are escaped for GitHub workflow commands, and the message repeats `file:line:column: message` so log viewers show the location too. When a result has no source, the annotation omits the file and position properties. Paths are shown relative to the working directory.

## `gitlab`

```json
[
  {
    "description": "Expected \"#ffffff\" to be \"#fff\"",
    "check_name": "color-hex-length",
    "fingerprint": "2d95f0f0c6e0a34a",
    "severity": "critical",
    "location": {
      "path": "src/app.css",
      "lines": {
        "begin": 1,
        "end": 1
      }
    }
  }
]
```

The gitlab formatter emits a [GitLab Code Quality](https://docs.gitlab.com/ci/testing/code_quality/#code-quality-report-format) JSON array. Errors map to `critical`, warnings to `major`, info problems to `minor`, success to `info`, and unknown severity names to `major`. Paths are relative to the Git repository root when the working directory is inside a repository (with forward slashes), otherwise relative to the working directory. The fingerprint is derived from the position, path, rule, message and severity. An empty report is `[]`.

## `checkstyle`

```xml
<?xml version="1.0" encoding="utf-8"?>
<checkstyle version="4.3">
  <file name="src/app.css">
    <error line="1" column="13" severity="error" message="Expected &quot;#ffffff&quot; to be &quot;#fff&quot;" source="color-hex-length" />
  </file>
</checkstyle>
```

The checkstyle formatter emits [Checkstyle XML](https://checkstyle.org/) with one `<file>` element per file that has problems and one `<error>` element per problem. `line` and `column` are 1-based; missing positions are written as `0`. File names, messages and rule sources are XML-escaped, and paths use forward slashes relative to the working directory. Clean files are omitted, and an empty run emits an empty `<checkstyle>` document.

## `junit`

The junit formatter emits JUnit XML with one `<testsuite>` per file that has problems. Each problem is a `<testcase>` named after its rule: error-severity problems use `<error>` and warnings use `<failure>`, with the message and `line L, column C` in the element body. Parse errors are folded into error entries. The root `<testsuites>` element carries total `tests`, `failures` and `errors` counts.

## `sarif`

```json
{
  "version": "2.1.0",
  "runs": [
    {
      "tool": {
        "driver": {
          "name": "oxstyle",
          "rules": [
            { "id": "color-no-invalid-hex", "helpUri": "https://stylelint.io/user-guide/rules/color-no-invalid-hex/" }
          ]
        }
      },
      "results": [
        {
          "ruleId": "color-no-invalid-hex",
          "level": "error",
          "message": { "text": "Unexpected invalid hex color" },
          "locations": [
            { "physicalLocation": { "artifactLocation": { "uri": "src/app.css" }, "region": { "startLine": 1, "startColumn": 13 } } }
          ]
        }
      ],
      "columnKind": "utf16CodeUnits"
    }
  ]
}
```

The sarif formatter emits [SARIF 2.1.0](https://docs.oasis-open.org/sarif/sarif/v2.1.0/errata01/os/sarif-v2.1.0-errata01-os-complete.html) JSON. Errors map to `error`, warnings to `warning`, and other severities to `note`. Rule descriptors include the rule's category, fixability and documentation URL when available. Locations are relative to the working directory with forward slashes, and columns are UTF-16 code units. A run with no problems still emits a valid SARIF log with an empty `results` array. `checkstyle`, `junit` and `sarif` are extensions beyond Stylelint's built-in formatters.

## `json`

```sh
npx oxstyle "src/**/*.css" --formatter json
```

The report is an array with one object per linted file:

```json
[
  {
    "source": "/project/src/app.css",
    "deprecations": [],
    "invalidOptionWarnings": [],
    "parseErrors": [],
    "errored": true,
    "warnings": [
      {
        "line": 1,
        "column": 13,
        "endLine": 1,
        "endColumn": 20,
        "rule": "color-hex-length",
        "severity": "error",
        "text": "Expected \"#ffffff\" to be \"#fff\" (color-hex-length)"
      }
    ]
  }
]
```

Fields match Stylelint's JSON formatter, including key order, `errored`, `ignored`, and `autofixed` (when true). `source` is the resolved path for CLI file runs, the absolute virtual path for stdin with `--stdin-filename`, or `<input css 1>` for stdin without a filename. Parse failures are reported in `warnings` with rule `CssSyntaxError`, so `parseErrors` is normally empty.

### Fix edit info

Add `--compute-edit-info` to attach a `fix` object to fixable warnings in JSON output:

```sh
npx oxstyle src/app.css --formatter json --compute-edit-info
```

For `.b { color: #ffffff; }`, the warning includes:

```json
{
  "line": 1,
  "column": 13,
  "endLine": 1,
  "endColumn": 20,
  "fix": {
    "range": [16, 19],
    "text": ""
  },
  "rule": "color-hex-length",
  "severity": "error",
  "text": "Expected \"#ffffff\" to be \"#fff\" (color-hex-length)"
}
```

`range` is a zero-based UTF-16 code-unit range in the linted source and `text` is the replacement text (empty for a deletion). Edit info is ignored when `--fix` is active because the returned result already describes fixed text.

## `tap`

```text
TAP version 14
1..1
not ok 1 - /project/src/app.css
  ---
  color-hex-length:
    - message: "Expected \"#ffffff\" to be \"#fff\" (color-hex-length)"
      severity: error
      line: 1
      column: 13
      endLine: 1
      endColumn: 20
  ...
```

Ignored files are emitted as skipped tests.

## `verbose`

The verbose formatter includes the full `string` report and adds:

- The number of sources checked (and how many were ignored).
- The number of error- and warning-severity problems.
- Per-rule counts, with metadata such as whether a rule is possibly fixable or deprecated.
- A summary of fixed problems and rules when fixing ran.

## Reports, colors and output files

Reports go to stderr. Use `--output-file <PATH>` (`-o`) to also write the same report uncolored to a file:

```sh
npx oxstyle "**/*.css" --formatter json --output-file reports/oxstyle.json
```

Parent directories of the output file are created automatically. The report is still printed to stderr.

Color is detected automatically. Force it on or off with `--color` and `--no-color`. The output file is always uncolored.

## Machine-readable runs

- Use `--formatter json` and read stderr.
- Use `--quiet` to suppress warning-severity problems before formatting; only errors remain in the report.
- Use `--output-file` instead of redirecting stderr when the command also prints other diagnostics.
- `--compute-edit-info` exposes fix ranges and replacements without rewriting files.
- With `--stdin --fix`, stdout contains only the fixed stylesheet while the report stays on stderr.
