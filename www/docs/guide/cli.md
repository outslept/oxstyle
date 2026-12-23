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
| `--custom-syntax <NAME>` | Parse stylesheets with a built-in syntax: `css`, `postcss`, `postcss-safe-parser`, `scss`, `postcss-scss`, `sass`, `sugarss`, `postcss-sass`, `less` or `postcss-less`. Overrides config `customSyntax`. |
| `--globby-options=<JSON>` | JSON object controlling input glob matching: `braceExpansion`, `caseSensitiveMatch`, `dot`, `extglob`, `followSymbolicLinks` and `ignore`. Invalid JSON exits `64`; unknown options exit `78`. |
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
| `-f, --formatter <NAME>` | Report format: `agent`, `checkstyle`, `compact`, `github`, `gitlab`, `json`, `junit`, `sarif`, `string`, `tap`, `unix` or `verbose`. Defaults to `string`. `--format <NAME>` is an alias. |
| `--color`, `--no-color` | Force or disable colored output. |
| `-o, --output-file <PATH>` | Also write the uncolored report to a file. Parent directories are created. |
| `-q, --quiet` | Report only problems with `error` severity. |
| `--max-warnings <N>` | Exit with code `2` when the total number of warnings exceeds `N`. |
| `--deny-warnings` | Exit with code `2` when any warning-severity problem is reported. |
| `--silent` | Suppress diagnostic output while preserving the exit code. Fixed stdout content still prints. |
| `--allow-empty-input` | Succeed with exit code `0` when no files matched. |
| `--quiet-deprecation-warnings` | Accepted for Stylelint CLI compatibility. |
| `--suppress[=<rule>]` | Suppress all problems or only those for the named rule (repeatable), and record them in the suppressions file. Not allowed with stdin input. |
| `--suppress-location <PATH>` | Suppressions file or directory (default `oxstyle-suppressions.json`). A missing explicit file exits `64`; a directory uses `oxstyle-suppressions.json` inside it. |

Reports are written to stderr. `--fix` does not suppress the report for remaining problems; if error-severity problems remain, the run still exits with code `2`. Warning-severity problems alone exit `0` unless `--max-warnings` is set. See [Automatic fixes](/guide/automatic-fixes) and [Output formats](/guide/output-formats).

Suppressions are experimental: `--suppress` and `--suppress-location` print the experimental notice to stderr. `--suppress` and `--suppress=<rule>` cannot be combined or used with piped input; both exit `64`. When a suppressions file exists, its counts are applied on every run and unused entries are pruned when recording new suppressions.

`--fix=lax` recovers files with syntax errors and applies fixes, while strict mode does not fix files with any syntax error.

### Ignore and disable options

| Option | Description |
| --- | --- |
| `-i, --ignore-path <PATH>` | Read ignore patterns from this file instead of `.oxstyleignore`/`.stylelintignore`. Repeatable. |
| `--ignore-pattern <GLOB>` | Add a gitignore-style pattern. Repeatable. |
| `--disable-default-ignores` | Do not skip `node_modules` automatically. `.git` is still skipped. |
| `--no-ignore[=KINDS]` | Disable all ignore sources (`all`, default), command-line ignore files and patterns (`cli`), or config `ignoreFiles` (`config`). `vcs` is accepted for compatibility; Oxstyle does not read VCS ignore files. |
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
| `--debug=timings` | Append per-rule execution timings to stderr after the report. |
| `--threads <INT>` | Number of worker threads for file linting. `0` or omitting the flag uses the default. |
| `-A, --allow <NAME>` | Disable a rule, a category (`correctness`, `suspicious`, `style`, `restriction`) or `all`. Repeatable. |
| `-W, --warn <NAME>` | Enable a rule, category or `all` with `warning` severity. Repeatable. |
| `-D, --deny <NAME>` | Enable a rule, category or `all` with `error` severity. Repeatable. |
| `--lsp` | Start the language server over stdio. Conflicts with path arguments. |
| `-h, --help` | Print help and exit `0`. |
| `-v, --version` | Print the version and exit `0`. |

Rule filters (`-A`, `-W`, `-D`) are applied after the configuration and in command-line order, so later filters win. For example, `-A all -D block-no-empty` disables every configured rule and then enables `block-no-empty` as an error, while `-D block-no-empty -A block-no-empty` leaves it disabled. Filters override rule severity and enable unconfigured rules that accept the default `true` option; rules that require an explicit primary option should be configured in the config file.

## Exit codes

| Code | Meaning |
| ---: | --- |
| `0` | Success: no error-severity lint problems (warning-only runs exit `0` unless `--max-warnings` or `--deny-warnings` is set), help/version printed, or empty input allowed. |
| `1` | Runtime failure: I/O error, nothing matched without `--allow-empty-input`, `--stdin` with no piped input, invalid formatter or cache strategy, or `--print-config` misuse. |
| `2` | Error-severity lint problems were reported, `--deny-warnings` saw a warning, or `--max-warnings` was exceeded. |
| `64` | Invalid command-line usage, such as an unknown flag, bad argument value, invalid `--globby-options` JSON, unsupported built-in custom syntax name, suppression flag conflicts or missing suppressions file. |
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

## `--no-ignore`

`--no-ignore` disables all ignore sources. It can also select specific kinds with `=`:

- `--no-ignore=cli`: disable run-wide ignore files (`.oxstyleignore`/`.stylelintignore`), `--ignore-path` and `--ignore-pattern`.
- `--no-ignore=config`: ignore config `ignoreFiles`.
- `--no-ignore=vcs`: accepted for compatibility; Oxstyle does not read VCS ignore files.
- `--no-ignore=all` or bare `--no-ignore`: disable all of the above.

Kinds can be comma-separated, for example `--no-ignore=cli,config`. Default `node_modules` skipping is controlled separately by `--disable-default-ignores`, and `.git` is always skipped during directory walks.

```sh
npx oxstyle "src/**/*.css" --no-ignore=config
```

## `--silent` and `--deny-warnings`

`--silent` suppresses the report and max-warnings notice on stderr while preserving the exit code; fixed stdin output still goes to stdout. `--deny-warnings` makes any warning-severity problem exit with code `2` even when no error-severity problem is present.

## `--debug=files`

`--debug=files` prints the resolved files that would be linted, one path per line, relative to the working directory with forward slashes, then exits `0`. It applies command-line globs and `!` excludes, `.oxstyleignore`/`.stylelintignore`, `--ignore-path`, `--ignore-pattern`, default `node_modules` skipping and config `ignoreFiles` (unless disabled by `--no-ignore`), and exits successfully with no output when nothing matches.

```sh
npx oxstyle "src/**/*.{css,scss}" --debug=files
```

## `--debug=timings`

`--debug=timings` collects execution time per rule and appends a table to stderr after the report:

```text
Rule timings:
Rule             Time (ms)  Relative  Calls
---------------  ---------  --------  -----
block-no-empty      <time>   <rel>%   <n>
```

Rules are sorted by descending duration. Cached files do not contribute timing records.

## `--lsp`

`--lsp` starts the language server over stdin/stdout. The config, ignore, rule-filter, quiet, validate and custom-syntax CLI flags are passed to the server. See [LSP config reference](/guide/lsp-config).
