---
title: CI & other setup
description: Run Oxstyle in CI, git hooks and task runners
outline: deep
---

# CI & other setup

Oxstyle writes reports to stderr and uses distinct exit codes for lint problems, usage errors and configuration errors, so it can run directly in CI, git hooks and editor tasks.

## Install in CI

Use the npm package:

```sh
npm ci
npx oxstyle "**/*.{css,scss,sass,less}"
```

If the project uses JSON/JSONC configuration or no configuration, you can also download a standalone release binary. The npm package includes prebuilt native bindings for Linux, macOS and Windows on x86_64 and aarch64.

## GitHub Actions

```yaml
name: lint-styles

on:
  push:
  pull_request:

jobs:
  oxstyle:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
      - uses: actions/setup-node@v4
        with:
          node-version: 24
          cache: npm
      - run: npm ci
      - run: npx oxstyle "**/*.{css,scss,less}" --formatter json --output-file oxstyle-report.json
```

`--output-file` writes the same report without color to a file, so you can upload it as a build artifact. The report is still printed to stderr.

Use `--formatter github` for GitHub Actions annotations, `--formatter gitlab --output-file gl-code-quality-report.json` for GitLab Code Quality, or `--formatter agent` for compact one-line diagnostics.

### Exit gates

| Command | Behavior |
| --- | --- |
| `npx oxstyle "**/*.css"` | Exit `2` when an error-severity problem is found. Warning-only runs exit `0`. |
| `npx oxstyle "**/*.css" --quiet` | Report and fail only on error-severity problems; warning-severity problems are omitted. |
| `npx oxstyle "**/*.css" --max-warnings 0` | Exit `2` when warning-severity problems are found. |
| `npx oxstyle "**/*.css" --allow-empty-input` | Exit `0` when the glob matches no files. |

Exit codes:

- `0`: success: no error-severity problems (warning-only runs exit `0` unless `--max-warnings` is set), help/version printed, or empty input allowed
- `1`: runtime failure, or no files matched without `--allow-empty-input`
- `2`: error-severity lint problems, or `--max-warnings` exceeded
- `64`: invalid command line usage
- `78`: configuration error

### Cache between runs

```sh
npx oxstyle "**/*.css" --cache --cache-location .cache/oxstyle
```

Persist `.cache/oxstyle` between CI runs to reuse clean results. Cache entries are invalidated when the cached config/settings hash or file metadata/content changes; see [Caching](/guide/caching) for details, including nested-config caveats. Use `--cache-strategy content` when mtimes are unreliable.

### Thresholds and baselines

Combine `--formatter json` with your own baseline comparison, or use `--max-warnings` for a simple threshold. `--quiet` ignores warning-severity problems completely. JSON warnings include rule, severity, positions and optional fix edit info with `--compute-edit-info`.

## Pre-commit hooks

Use `lint-staged` in `package.json`:

```json
{
  "lint-staged": {
    "*.{css,scss,sass,less}": "npx oxstyle --fix"
  }
}
```

A plain git hook works too:

```sh
#!/bin/sh
npx oxstyle "**/*.{css,scss,less}" --max-warnings 0
```

For markup files, include the extensions Oxstyle extracts styles from:

```json
{
  "lint-staged": {
    "*.{css,scss,sass,less,vue,svelte,astro,html}": "npx oxstyle --fix"
  }
}
```

## Other setup

- Add `"lint"` and `"lint:fix"` scripts to `package.json`: `"lint": "oxstyle \"**/*.{css,scss,less}\""` and `"lint:fix": "oxstyle \"**/*.{css,scss,less}\" --fix"`.
- VS Code tasks can parse output with the extension's `$oxstyle-compact` or `$oxstyle-unix` problem matchers.
- In a monorepo, keep a root config and add nested configs where a package needs different rules. See [Nested configs](/guide/nested-configs).
- Skip generated CSS with `.oxstyleignore` or `ignoreFiles`. See [Ignore files](/guide/ignore-files).
