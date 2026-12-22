---
title: Automatic fixes
description: Apply safe Stylelint-compatible fixes from the CLI, Node API and editors
outline: deep
---

# Automatic fixes

Oxstyle applies the same safe fixes as Stylelint. Fixes are attached to diagnostics, applied as non-overlapping edits, and repeated up to ten passes when one fix enables another.

## CLI

Fix files in place:

```sh
npx oxstyle "src/**/*.css" --fix
```

`--fix` uses strict mode unless you pass a value:

```sh
npx oxstyle "src/**/*.css" --fix=strict
npx oxstyle "src/**/*.css" --fix=lax
```

- **Strict** (default): only files without syntax errors are fixed, and the result must parse without errors.
- **Lax**: files with syntax errors can be fixed using `postcss-safe-parser` recovery: unclosed blocks and comments are closed, stray closing braces are moved to the end, and safe fixes still apply. The result is rolled back if fixing increases the error count.

When fixing files, Oxstyle writes changed files back to disk and reports any remaining problems. A clean run exits with code `0`; remaining problems of error severity exit with code `2`. Warning-severity problems alone still exit `0` unless `--max-warnings` is set.

### Stdin and stdout

With `--stdin --fix`, fixed stylesheet content is written to stdout while the report stays on stderr:

```sh
npx oxstyle --stdin --stdin-filename styles.css --fix < styles.css > styles.fixed.css
```

Use `--stdin-filename` so syntax detection and config lookup use the file's extension and directory.

### Config files

Set `fix: true` in a config file to apply fixes by default. The CLI `--fix[=strict|lax]` flag overrides the config mode when present. The Node API accepts `fix: true`, `fix: false`, `"strict"` or `"lax"`.

## Fix kinds

- **Safe fixes** are applied by `--fix`. A diagnostic can contain multiple edits; they are normalized so edits from one warning never interleave with another warning's edits.
- **Suggestion fixes** are not applied by `--fix`; edit info and editor quick fixes expose any fix attached to a warning.
- **Conditional fixes**: marked in the [rules explorer](/rules/). The rule provides fixes only under certain conditions or option values.

If a pass introduces a fatal parse error or increases the number of syntax errors, the pass is rolled back and fixing stops. Fixes that are already applied in earlier valid passes remain.

## Disable a fix for one rule

Use the universal `disableFix` secondary option when a rule should report but not rewrite its findings:

```json
{
  "rules": {
    "color-hex-length": ["short", { "disableFix": true }]
  }
}
```

## Inspect fixes without writing

Use `--compute-edit-info` with JSON output to get the UTF-16 range and replacement text for fixable warnings:

```sh
npx oxstyle src/styles.css --formatter json --compute-edit-info
```

Each fixable warning gets a `fix` object like:

```json
{
  "range": [120, 127],
  "text": "#fff"
}
```

Ranges are zero-based UTF-16 code-unit ranges into the linted source. With `--fix`, edit info is ignored because the file is already rewritten. The Node API also accepts `computeEditInfo: true`.

## Editor fixes

The language server exposes the same fixes through:

- **Quick Fix** actions for individual diagnostics with a fix.
- **Fix All** for the whole document using `source.fixAll.oxstyle`, plus per-rule fix-all quick fixes when a rule has multiple non-overlapping fixes.
- **Fix on save** in VS Code, Zed and Neovim (see [Editor setup](/guide/editors)).

The LSP server also formats whitespace separately, using the editor's formatting options.
