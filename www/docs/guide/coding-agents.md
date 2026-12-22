---
title: Coding agents
description: Use Oxstyle from coding agents and automated edit loops
outline: deep
---

# Coding agents

Oxstyle is a command-line linter, so coding agents can run it without a custom plugin. Use the CLI for checks and fixes, or start the language server for editors that speak LSP.

There is no separate agent SDK or MCP server. Agents should call the CLI or connect to `oxstyle --lsp`.

## Machine-readable results

Use `--formatter agent` for a compact one-line-per-problem report, or `--formatter json` when an agent needs the full structured diagnostics:

```sh
npx oxstyle "src/**/*.{css,scss,less}" --formatter agent
npx oxstyle "src/**/*.{css,scss,less}" --formatter json
```

The report is written to stderr as an array of Stylelint-shaped file results. Each warning includes:

- `line`, `column`, and optional `endLine`, `endColumn` (one-based)
- `rule` and `severity`
- `text` with the full diagnostic message
- optional `url` when the rule configures a documentation URL

Add `--compute-edit-info` to include a `fix` object with a zero-based UTF-16 code-unit `range` and replacement `text` for fixable warnings. The JSON field names and ordering match Stylelint. Parse failures are reported in `warnings` with rule `CssSyntaxError`.

Exit codes are stable for scripting:

- `0`: no error-severity problems (warning-only runs exit `0` unless `--max-warnings` is exceeded)
- `1`: runtime failure, or no files matched without `--allow-empty-input`
- `2`: error-severity lint problems, or `--max-warnings` exceeded
- `64`: invalid command line
- `78`: configuration error

## Lint before and after editing

The usual agent loop is:

1. Run Oxstyle on the changed files with `--formatter json`.
2. Read the reported rule names and messages.
3. Apply the fix with `--fix` or edit the file manually.
4. Run Oxstyle again and require exit code `0`.

```sh
npx oxstyle "src/**/*.css" --fix
npx oxstyle "src/**/*.css" --formatter json
```

`--fix` applies safe fixes in place. `--fix=strict` is the default and leaves files with syntax errors untouched. `--fix=lax` repairs files with recoverable parse errors but still skips fatal parse errors. See [Automatic fixes](/guide/automatic-fixes).

## In-memory input

Agents that keep file contents in memory can lint through stdin:

```sh
cat styles.css | npx oxstyle --stdin --stdin-filename styles.css --formatter json
```

With `--stdin --fix`, stdout contains only the fixed stylesheet while the report remains on stderr:

```sh
npx oxstyle --stdin --stdin-filename styles.css --fix < styles.css > styles.fixed.css
```

`--stdin-filename` sets the virtual path used for syntax detection, configuration lookup and overrides. With no paths and piped input, stdin is read automatically; `--stdin` makes stdin input explicit and fails when no input is piped. If `--stdin-filename` is omitted, JSON results use `<input css 1>` as the source label.

## Inspect configuration before changing code

```sh
npx oxstyle --print-config src/styles.css
```

`--print-config` resolves the nearest config, presets, overrides and relative paths for one file. It is useful when an agent needs to know which rules are actually active before proposing edits.

## Prefer JSON configs in isolated environments

The CLI is a native binary and does not need Node.js when using JSON/JSONC configuration or no configuration. JSON and JSONC configuration files are read natively. JavaScript and TypeScript configuration files are evaluated through Node.js and therefore need a supported Node.js runtime.

If an agent runs in a sandbox without Node.js, use `.oxstylerc.json` or `.oxstylerc.jsonc` and avoid JavaScript or TypeScript `extends` modules. Built-in presets and JSON/JSONC config files do not need Node.js.

## Editor-backed agents

Editors and agent surfaces with LSP support can launch `oxstyle --lsp` over stdio. The server publishes diagnostics, quick fixes, disable-comment completions, formatting and workspace lint commands. See [Editor setup](/guide/editors) and the [LSP config reference](/guide/lsp-config).

## Keep runs fast and repeatable

- Pass explicit file globs instead of scanning the whole repository when possible.
- Use `--cache` between repeated runs over unchanged files. Files with warnings are re-linted; clean files are reused until the metadata/content or cached config/settings hash changes. See [Caching](/guide/caching).
- Use `--max-warnings 0` or `--quiet` in CI gates.
- Use `.oxstyleignore` or `ignoreFiles` to skip generated output such as `dist/` and minified CSS.
