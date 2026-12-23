# Oxstyle - oxidized Stylelint

Oxstyle is a CSS, SCSS, Sass and Less linter written in Rust and a drop-in replacement for
Stylelint.

The built-in rule set contains 320 rules: 153 standard Stylelint rules, 4 rules from
`stylelint-order`, 71 from `stylelint-scss`, 6 from `stylelint-less` and 86 from
`@stylistic/stylelint-plugin` (stylelint-stylistic).

## Install

Install the npm package, which provides the `oxstyle` binary and Node API:

```sh
npm install --save-dev oxstyle
```

From a checkout, install the standalone CLI:

```sh
cargo install --path crates/oxstyle_cli --bin oxstyle
```

## Documentation

Full documentation is at [oxstyle.vercel.app](https://oxstyle.vercel.app/).

- [Quickstart](https://oxstyle.vercel.app/guide/quickstart) walks through linting and fixing one stylesheet.
- [CLI reference](https://oxstyle.vercel.app/guide/cli), [Configuration reference](https://oxstyle.vercel.app/guide/config-reference)
  and [Ignore files](https://oxstyle.vercel.app/guide/ignore-files) cover flags, config keys and syntax handling.
- [Rules reference](https://oxstyle.vercel.app/rules/) lists every built-in rule.
- [Editor setup](https://oxstyle.vercel.app/guide/editors) covers usage outside the CLI.
- [From Stylelint](https://oxstyle.vercel.app/guide/migration-from-stylelint) covers migration.
- [Conformance](#conformance) explains how compatibility is measured. Development setup and
  contribution workflow live in [CONTRIBUTING.md](CONTRIBUTING.md).

## Quick start

This walkthrough takes one stylesheet from a lint error to a fixed file.

1. Install the package:

   ```sh
   npm install --save-dev oxstyle
   ```

2. Create `styles.css`:

   ```css
   a { color: red; color: blue; }
   ```

3. Run `npx oxstyle styles.css`. No config is required: Oxstyle uses the built-in
   `recommended` preset (and its SCSS/Less variants). It reports
   `Duplicate property "color" (declaration-block-no-duplicate-properties)` on stderr and
   exits with code 2.

4. Run `npx oxstyle styles.css --fix`. The file becomes `a { color: blue; }`, and the next
   run exits with code 0.

The report goes to stderr. With `--stdin --fix`, stdout carries only the fixed stylesheet, so
redirecting stdout does not mix in the report. A discovered config replaces the default presets
completely; create `.oxstylerc.json`, `.oxstylerc.jsonc`, `oxstyle.config.ts` or
`oxstyle.config.mts` to customize the rules.

## Command line reference

`oxstyle [OPTIONS] [PATH_OR_GLOB]...`

Paths can be files, directories or quoted globs; prefix a glob with `!` to exclude it. With no
paths and no piped input, Oxstyle prints help and exits 0.

| Option | Meaning |
| --- | --- |
| `-c, --config <PATH>` | Use this config file instead of config discovery |
| `--config-basedir <DIR>` | Base directory for relative paths in the config |
| `--fix[=strict\|lax]` | Apply fixes in place, or write fixed stdin to stdout; defaults to `strict` |
| `--compute-edit-info` | Attach edit info to warnings in JSON output (ignored with `--fix`) |
| `-f, --formatter <NAME>` | Report format: `agent`, `checkstyle`, `compact`, `github`, `gitlab`, `json`, `junit`, `sarif`, `string`, `tap`, `unix` or `verbose` (`--format` is an alias) |
| `--color`, `--no-color` | Force or disable colored output |
| `-q, --quiet` | Report only problems with `error` severity |
| `--validate`, `--no-validate` | Fail or continue on config validation errors |
| `--custom-syntax <NAME>` | Parse every file as a built-in syntax (`css`, `scss`, `sass`/`sugarss`, `less` and their `postcss-*` aliases) |
| `--globby-options=<JSON>` | Control input glob matching (`braceExpansion`, `caseSensitiveMatch`, `dot`, `extglob`, `followSymbolicLinks` and `ignore`) |
| `--stdin`, `--stdin-filename <PATH>` | Read from stdin; the virtual filename selects syntax and config lookup |
| `--allow-empty-input` | Succeed when no files matched |
| `--cache`, `--no-cache`, `--cache-location <PATH>`, `--cache-strategy <STRATEGY>` | Use or remove the lint cache; strategy is `metadata` or `content` |
| `--threads <INT>` | Number of lint worker threads (`0` uses the default) |
| `--print-config` | Print the effective config for one non-glob file path |
| `--init` | Create a starter `.oxstylerc.json` with the recommended preset |
| `--rules` | List built-in rules with category, fixability, recommended status and docs URL; use `--format json` for JSON |
| `--debug=files` | Print the files that would be linted after glob, ignore and config `ignoreFiles` filtering |
| `--debug=timings` | Append per-rule execution timings to stderr |
| `-i, --ignore-path <PATH>`, `--ignore-pattern <GLOB>`, `--disable-default-ignores`, `--no-ignore[=KINDS]` | Ignore file, extra patterns, automatic `node_modules` skipping and ignore-source disabling (`cli`, `config`, `vcs`, `all`) |
| `--max-warnings <N>`, `--deny-warnings`, `--silent` | Warning threshold, non-zero exit on warnings and diagnostic output suppression |
| `-A, --allow <NAME>`, `-W, --warn <NAME>`, `-D, --deny <NAME>` | Ordered rule or category (`correctness`, `suspicious`, `style`, `restriction`, `all`) overrides |
| `--ignore-disables` and `--report-needless-disables`, `--report-invalid-scope-disables`, `--report-descriptionless-disables`, `--report-unscoped-disables` | Ignore disable comments or report suspicious ones |
| `--suppress[=<rule>]`, `--suppress-location <PATH>` | Suppress all problems or the named rules and record them in `oxstyle-suppressions.json` (experimental) |
| `-o, --output-file <PATH>` | Also write the uncolored report to a file |
| `--lsp` | Start the Oxstyle language server over stdio |

Exit codes are 0 for success, 1 for a runtime failure, 2 for lint problems or an exceeded
`--max-warnings` limit, 64 for invalid command-line usage and 78 for a configuration error.

## Configuration reference

Config discovery walks up from each linted file and checks `.oxstylerc.json`,
`.oxstylerc.jsonc`, `oxstyle.config.ts` and `oxstyle.config.mts` in that order. `--config`
selects a file explicitly and also accepts `.js`, `.cjs`, `.mjs`, `.ts`, `.cts` and `.mts`
modules. When no config file is found, the built-in `stylelint-config-recommended` preset
applies (`stylelint-config-recommended-scss` or `stylelint-config-recommended-less` for SCSS
and Less). A discovered or explicit config replaces those defaults completely. `.json` and `.jsonc` files may contain `//` and `/* */` comments and
trailing commas.
JavaScript and TypeScript configs are evaluated through Node and must default-export a config
object; `defineConfig` from `oxstyle` keeps rule and option types inferred in TypeScript.
Stylelint config names (`.stylelintrc*`, `stylelint.config.*`) and `package.json` fields are
not discovered, and unsupported formats such as YAML exit 78 with an error. The npm package
supports the same Node.js ranges as Stylelint 18 (`^22.22.2 || ^24.15.0 || >=26.0.0`), where
TypeScript configs use Node.js native type stripping.

Rules, `extends`, `overrides`, `ignoreFiles`, `defaultSeverity`, `languageOptions`,
`referenceFiles`, `customSyntax`, `$import`, `$schema`, `plugins` and Stylelint's linter
options use Stylelint's shapes. Unknown keys are errors, except the compatibility-only
Stylelint keys accepted with a warning or ignored as documented in the configuration
reference. `plugins` accepts the built-in `stylelint-order`, `stylelint-scss`,
`stylelint-less` and `@stylistic/stylelint-plugin` names; other entries warn and are ignored.

`extends` accepts the built-in `stylelint-config-recommended`, `stylelint-config-standard`,
`stylelint-config-modern` and SCSS/Less presets, relative JSON/JSONC and JS/TS files, packages
installed under `node_modules`, inline objects and arrays. `$import` loads additional
JSON/JSONC and JS/TS configs with deep object merge and array concatenation; cycles are errors.

A TypeScript config can use `defineConfig` for full type inference:

```ts
// oxstyle.config.ts
import { defineConfig } from "oxstyle";

export default defineConfig({
  extends: ["stylelint-config-standard"],
  rules: { "color-hex-length": "short" },
});
```

The npm package ships `configuration_schema.json` for editor completion and validation:

```json
{
  "$schema": "./node_modules/oxstyle/configuration_schema.json",
  "extends": ["stylelint-config-standard"],
  "rules": { "color-hex-length": "short" }
}
```

Disable comments support `oxstyle-disable`, `oxstyle-enable`, `oxstyle-disable-line` and
`oxstyle-disable-next-line`. Stylelint's `stylelint-disable`, `stylelint-enable`,
`stylelint-disable-line` and `stylelint-disable-next-line` spellings are accepted for
compatibility, including rule lists, `--` descriptions and the `report*Disables` options.
`// oxstyle-disable` and `// stylelint-disable` work in SCSS and Less.

### Files and ignores

The stylesheet extensions are `.css`, `.pcss`, `.postcss`, `.scss`, `.sass`, `.sss`,
`.sugarss` and `.less`. `<style>` blocks in `.vue`, `.svelte`, `.astro`, `.html`, `.htm` and
`.xhtml` files are extracted and positions map back to the file. Directory walks skip
`node_modules` (override with `--disable-default-ignores`) and `.git`; `.oxstyleignore` is
read from the working directory (falling back to `.stylelintignore`), `--ignore-path` replaces
it, `--ignore-pattern` adds patterns, `ignoreFiles` applies per config directory and `!glob`
excludes matches on the command line.
Nothing matched exits 1 unless `--allow-empty-input` is set.

## Editor integration

### Visual Studio Code

The extension in [`editors/vscode`](editors/vscode/README.md) turns Oxstyle into a native
VS Code linter: diagnostics, quick fixes, disable-comment actions, fix-all on save,
formatting, disable-comment completions, workspace lint commands and problem matchers.
Settings and commands use the `oxstyle.*` namespace. See the
[extension README](editors/vscode/README.md) for installation, settings and development
instructions.

### Zed

The extension in [`editors/zed`](editors/zed/README.md) provides Oxstyle linting for Zed:
diagnostics, quick fixes, disable-comment actions, fix-all code actions, formatting and
disable-comment completions. The language server settings live under `lsp.oxstyle`. It uses an
explicit `lsp.oxstyle.binary.path`, `oxstyle` on the worktree `PATH`, or downloads the matching
Oxstyle release binary from GitHub. The extension is installed from `editors/zed` as a Zed dev extension (it is not in the Zed
extension marketplace yet). See the [extension README](editors/zed/README.md) for the dev
install steps, settings and development instructions.

### Neovim

The plugin in [`editors/nvim`](editors/nvim/README.md) configures Neovim's built-in LSP client
for Oxstyle: diagnostics, quick fixes, disable-comment actions, formatting, completion snippets
and the `:OxstyleFixAll`, `:OxstyleRestart`, `:OxstyleLintWorkspace` and
`:OxstyleClearProblems` commands. Add the directory to `runtimepath` and call
`require('oxstyle').setup()`; server settings are passed through `setup({ settings = ... })`.
Release archives are attached to GitHub releases as `oxstyle-nvim-v<version>.tar.gz`. See the
[plugin README](editors/nvim/README.md) for installation, settings and development instructions.

### Other editors

Start the language server over stdio:

```sh
oxstyle --lsp
```

The server implements the Stylelint language-server protocol surface and publishes
diagnostics, quick fixes, disable-comment completions and fix-all code actions. It handles
workspace configuration and file-watch events and accepts commands for applying autofixes,
opening rule documentation, linting workspace files and clearing problems.

## Conformance

`tasks/conformance` runs test suites from pinned checkouts of Stylelint, `stylelint-order`,
`stylelint-scss`, `stylelint-less` and `stylelint-stylistic`. Each upstream repository is cloned
shallowly into git-ignored `tasks/conformance/repos/`, and its rule tests are extracted at
runtime with Node; no `npm install` or fixture corpus is needed. Snapshots live in
`tasks/conformance/snapshots/`. See [`tasks/conformance/README.md`](tasks/conformance/README.md)
for suite and snapshot details.

The current extraction covers 457 rule entries across the pinned suites and extracts 22,306
cases. Of those, 22,253 evaluated cases pass in strict mode with 0 failures and 0 panics; 34
need syntaxes outside the built-in set and 19 are skipped upstream. Formatter output is checked
separately against the pinned Stylelint checkout by `tasks/conformance/scripts/formatters.mjs`.

```sh
just conformance                               # run all suites and refresh snapshots
just conformance-check                         # verify snapshots and fail on any panic
just conformance -- --suite stylelint-scss     # run one upstream suite (repeatable)
just conformance -- --suite stylelint-stylistic
just conformance -- --clone                    # clone or update pinned repositories only
just conformance -- --clean                    # remove cloned repositories
```

## License

MIT.
