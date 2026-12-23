---
title: CLI reference
description: Command-line flags, input modes, output behavior and exit codes for Oxstyle
outline: deep
---

# CLI reference

```sh
oxstyle [OPTIONS] [PATH_OR_GLOB]...
```

`oxstyle` accepts files, directories and quoted globs. Prefix a glob with `!` to exclude it. With no paths and no piped input, Oxstyle prints help and exits `0`.

```sh
oxstyle "src/**/*.{css,scss,less}"
oxstyle src/styles --fix
oxstyle --stdin --stdin-filename styles.scss
oxstyle --lsp
```

## Options

### Input and configuration

| Option | Description |
| --- | --- |
| `-c, --config <PATH>` | Use this config file instead of config discovery. Accepts JSON, JSONC, JavaScript and TypeScript files. |
| `--config-basedir <DIR>` | Base directory for relative paths in the config. |
| `--stdin` | Read stylesheet content from stdin. |
| `--stdin-filename <PATH>` | Virtual filename for stdin, used for syntax detection, config lookup and ignore checks. |
| `--custom-syntax <NAME>` | Parse stylesheets with a built-in syntax: `css`, `postcss`, `postcss-safe-parser`, `scss`, `postcss-scss`, `sass`, `sugarss`, `postcss-sass`, `less` or `postcss-less`. |
| `--validate` | Report rule validation errors as config errors and fail the run (default). |
| `--no-validate` | Print config validation issues and continue instead of failing. Config loading and parse errors still fail. |
| `--print-config` | Print the effective configuration for one non-glob file path to stdout without reporting validation issues. |
| `--init` | Create a starter `.oxstylerc.json` in the working directory and exit. |
| `--rules` | List all built-in rules with category, fixability, recommended status and documentation URL, then exit. |

When stdin is piped and no paths are passed, Oxstyle reads stdin automatically; passing paths lints those paths instead. With no piped input and no paths, Oxstyle prints help and exits `0`, and `--stdin` fails with `No piped input for --stdin`. Use `--stdin-filename` to set the virtual path used for syntax detection, configuration lookup and overrides.

With `--stdin --fix`, the fixed stylesheet is written to stdout while the report stays on stderr:

```sh
npx oxstyle --stdin --stdin-filename styles.css --fix < styles.css > styles.fixed.css
```

### Fixing and output

| Option | Description |
| --- | --- |
| `--fix[=strict\|lax]` | Apply safe fixes in place, or write fixed stdin to stdout. Defaults to strict. Use `--fix=lax` for lax mode. |
| `--compute-edit-info` | Attach fix range and replacement text to fixable JSON warnings. Ignored with `--fix`. |
| `-f, --formatter <NAME>` | Report format: `agent`, `compact`, `github`, `gitlab`, `json`, `string`, `tap`, `unix` or `verbose`. Defaults to `string`. `--format <NAME>` is an alias. |
| `--color`, `--no-color` | Force or disable colored output. |
| `-o, --output-file <PATH>` | Also write the uncolored report to a file. Parent directories are created. |
| `-q, --quiet` | Report only problems with `error` severity. |
| `--max-warnings <N>` | Exit with code `2` when the total number of warnings exceeds `N`. |
| `--allow-empty-input` | Succeed with exit code `0` when no files matched. |
| `--quiet-deprecation-warnings` | Accepted for Stylelint CLI compatibility. |

Reports are written to stderr. `--fix` does not suppress the report for remaining problems; if error-severity problems remain, the run still exits with code `2`. Warning-severity problems alone exit `0` unless `--max-warnings` is set. See [Automatic fixes](/guide/automatic-fixes) and [Output formats](/guide/output-formats).

`--fix=lax` recovers files with syntax errors and applies fixes, while strict mode does not fix files with any syntax error.

### Ignore and disable options

| Option | Description |
| --- | --- |
| `-i, --ignore-path <PATH>` | Read ignore patterns from this file instead of `.oxstyleignore`/`.stylelintignore`. Repeatable. |
| `--ignore-pattern <GLOB>` | Add a gitignore-style pattern. Repeatable. |
| `--disable-default-ignores` | Do not skip `node_modules` automatically. `.git` is still skipped. |
| `--ignore-disables` | Ignore disable comments and report the problems they would suppress. |
| `--report-needless-disables` | Report disable comments that suppress nothing. |
| `--report-invalid-scope-disables` | Report disable comments for rules not listed in the config. |
| `--report-descriptionless-disables` | Report disable comments without a `-- description`. |
| `--report-unscoped-disables` | Report disable comments not scoped to at least one rule. |

### Cache options

| Option | Description |
| --- | --- |
| `--cache` | Store clean lint results in the cache file and reuse them on later runs. |
| `--no-cache` | Disable the cache and remove the cache file. |
| `--cache-location <PATH>` | Cache file or directory. Defaults to `./.oxstylecache`. |
| `--cache-strategy <STRATEGY>` | `metadata` (default, uses mtime and size) or `content` (hashes file contents). |

See [Caching](/guide/caching).

### Language server and meta

| Option | Description |
| --- | --- |
| `--debug=files` | Print the files that would be linted after glob, ignore and config `ignoreFiles` filtering, then exit with code `0`. |
| `--lsp` | Start the language server over stdio. Conflicts with path arguments. |
| `-h, --help` | Print help and exit `0`. |
| `-v, --version` | Print the version and exit `0`. |

## Exit codes

| Code | Meaning |
| ---: | --- |
| `0` | Success: no error-severity lint problems (warning-only runs exit `0` unless `--max-warnings` is set), help/version printed, or empty input allowed. |
| `1` | Runtime failure: I/O error, nothing matched without `--allow-empty-input`, `--stdin` with no piped input, invalid formatter or cache strategy, or `--print-config` misuse. |
| `2` | Error-severity lint problems were reported, or `--max-warnings` was exceeded. |
| `64` | Invalid command-line usage, such as an unknown flag, bad argument value, invalid glob or unsupported built-in custom syntax name. |
| `78` | Configuration error: discovery, loading or validation failed. |

## `--max-warnings`

`--max-warnings <N>` compares the number of reported warning entries across all files against `N`. When the count exceeds the limit, Oxstyle prints:

```text
Max warnings exceeded: <found> found. <max> allowed
```

and exits with code `2`. Problems of `error` severity already exit with code `2` on their own; warning-severity problems alone exit with code `0` without this option. Use `--quiet` first if warning-severity problems should not count at all.

## `--print-config`

`--print-config` prints the effective Stylelint-shaped JSON configuration for one file path. It resolves the nearest config, applies matching `overrides`, merges `extends` and removes the `extends` and `overrides` fields from the printed result. Relative `ignoreFiles` and `referenceFiles` paths are printed as absolute paths.

```sh
npx oxstyle --print-config src/styles.scss
```

It requires exactly one path and rejects glob characters. Output goes to stdout. The command prints the resolved configuration but does not report validation issues; lint a file to validate the configuration.

## `--init`

`--init` writes a starter `.oxstylerc.json` in the working directory with the recommended preset enabled:

```json
{
  "$schema": "./node_modules/oxstyle/configuration_schema.json",
  "extends": ["oxstyle:recommended"],
  "rules": {}
}
```

It prints `Configuration file created` and exits `0`. If any discovered config name already exists in the working directory (`.oxstylerc.json`, `.oxstylerc.jsonc`, `oxstyle.config.ts` or `oxstyle.config.mts`, including a directory or symlink), it leaves it untouched and exits `1`. Configs in parent directories do not block creating a config in the current directory.

## `--rules`

`--rules` lists every built-in rule with its category, fixability, recommended status and documentation URL, then exits `0`. By default it prints a Markdown table grouped by category (correctness, suspicious, style and restriction):

```sh
npx oxstyle --rules
```

Pass `--formatter json` (or the `--format` alias) for a sorted JSON array with the fields `name`, `category`, `fix` (`none`, `fixable` or `conditional`), `recommended`, `description` and `docs_url`:

```sh
npx oxstyle --rules --format json
```

## `--debug=files`

`--debug=files` prints the resolved files that would be linted, one path per line, relative to the working directory with forward slashes, then exits `0`. It applies command-line globs and `!` excludes, `.oxstyleignore`/`.stylelintignore`, `--ignore-path`, `--ignore-pattern`, default `node_modules` skipping and config `ignoreFiles`, and exits successfully with no output when nothing matches.

```sh
npx oxstyle "src/**/*.{css,scss}" --debug=files
```

## `--lsp`

`--lsp` starts the language server over stdin/stdout. The config, ignore, quiet, validate and custom-syntax CLI flags are passed to the server. See [LSP config reference](/guide/lsp-config).
