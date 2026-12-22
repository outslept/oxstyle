---
title: Output formats
description: Choose a terminal, JSON, TAP or Unix report format for Oxstyle results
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
| `json` | A JSON array of file results using Stylelint's field names and ordering. |
| `tap` | TAP version 14 output with one test per file. |
| `verbose` | The `string` report plus checked-source totals and per-rule counts. **Default in the Node API** when no formatter is set. |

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
