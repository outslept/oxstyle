---
title: Configuration
description: Configure Oxstyle with JSON, JSONC, JavaScript or TypeScript config files
outline: deep
---

# Configuration

Oxstyle uses Stylelint configuration shapes. Rules, presets, overrides, ignore patterns and linter options are read from JSON, JSONC or JavaScript/TypeScript modules.

## Config discovery

For each linted file, discovery walks up from the file's directory and checks these names in order:

1. `.oxstylerc.json`
2. `.oxstylerc.jsonc`
3. `oxstyle.config.ts`
4. `oxstyle.config.mts`

The nearest config wins. Empty and `null` JSON files are skipped, while an invalid non-empty config stops discovery so the error can be reported. A `--config` path wins over discovery and applies to every file in the run.

Stylelint config names such as `.stylelintrc*`, `stylelint.config.*` and the `stylelint` field in `package.json` are not discovered. Unsupported formats such as YAML are not discovered either; passing one with `--config` exits with code `78`.

When no config is found, Oxstyle applies a built-in recommended preset (`stylelint-config-recommended-scss` for SCSS/Sass and `stylelint-config-recommended-less` for Less). A discovered or explicit config replaces that default completely; use `extends` to build on it. Run `oxstyle --init` to create a starter `.oxstylerc.json` that extends `oxstyle:recommended`.

## File formats

- `.oxstylerc.json` and `.oxstylerc.jsonc` accept comments and trailing commas.
- JavaScript and TypeScript configs are evaluated through Node and export the config object as their default export (ESM) or `module.exports` (CommonJS). Explicit `--config` also accepts `.js`, `.cjs`, `.mjs`, `.ts`, `.cts` and `.mts`.
- TypeScript configs use Node.js native type stripping. The npm package supports the same Node.js ranges as Stylelint 18: `^22.22.2 || ^24.15.0 || >=26.0.0`.
- `defineConfig` from `oxstyle` preserves inferred rule names and option types.
- Standalone binaries still need Node when a JavaScript or TypeScript config is loaded. JSON and JSONC configs need no Node.

```ts
// oxstyle.config.ts
import { defineConfig } from "oxstyle";

export default defineConfig({
  extends: ["stylelint-config-standard"],
  defaultSeverity: "error",
  rules: {
    "block-no-empty": [true, { severity: "warning" }],
    "color-hex-length": "short",
  },
});
```

## Configuration shape

```json
{
  "$schema": "./node_modules/oxstyle/configuration_schema.json",
  "extends": ["stylelint-config-standard"],
  "defaultSeverity": "error",
  "ignoreFiles": ["dist/**", "**/*.min.css"],
  "overrides": [
    {
      "files": ["*.scss"],
      "rules": {
        "color-hex-length": "long"
      }
    }
  ],
  "rules": {
    "block-no-empty": null,
    "color-hex-length": "short"
  }
}
```

Unknown keys are errors. A rule set to `null` is still kept as a configured key for disable-comment scope checks, but the rule does not report.

### `extends`

`extends` accepts built-in presets, relative JSON/JSONC or JavaScript/TypeScript files, packages installed under `node_modules`, inline config objects and arrays of those entries. Later entries and the containing config win; rules merge by rule name.

Built-in presets include:

- `stylelint-config-recommended`
- `stylelint-config-standard`
- `stylelint-config-modern`
- `stylelint-config-recommended-scss` and `stylelint-config-standard-scss`
- `stylelint-config-recommended-less` and `stylelint-config-standard-less`

Relative paths resolve against the config's directory or `--config-basedir`. Missing packages and cycles are errors.

### `overrides`

`overrides` applies extra config to files matching `files` (a glob or list of globs). At least one non-negated glob is required. `name` is optional metadata. Rules merge over the base config, while `languageOptions`, `referenceFiles`, `customSyntax` and `ignoreFiles` replace the base value for matching files.

```json
{
  "rules": { "color-hex-length": "short" },
  "overrides": [
    {
      "files": ["legacy/**/*.css"],
      "rules": { "color-hex-length": "long" }
    }
  ]
}
```

### `ignoreFiles`

A glob or list of globs relative to the config directory. Files matching these patterns are skipped by that config. See [Ignore files](/guide/ignore-files).

### `$import`

`$import` loads additional JSON/JSONC or JavaScript/TypeScript config files. Paths resolve relative to the containing config. Imported objects merge deeply and arrays concatenate, with the containing file applied last. Cycles are errors.

### `$schema`

The npm package ships `configuration_schema.json` with rule option types and metadata for editor completion and validation. Point `$schema` at it in JSON configs.

### Plugins and custom syntax

The `plugins` field accepts the built-in `stylelint-order`, `stylelint-scss`, `stylelint-less` and `@stylistic/stylelint-plugin` entries (including path and `index.js` forms). Other plugin entries produce a warning and are ignored because JavaScript plugins are not executed.

For custom syntaxes, set `customSyntax` in the config file, pass `--custom-syntax` on the CLI, use the `customSyntax` Node API option or set the editor `customSyntax` setting with a built-in syntax name (`css`, `postcss`, `postcss-safe-parser`, `scss`, `postcss-scss`, `sass`, `sugarss`, `postcss-sass`, `less`, `postcss-less`). The CLI and Node API option take precedence over the config value. JavaScript custom syntax modules are not supported. See [Config file reference](/guide/config-reference#customsyntax).

## Rules

Rule values use Stylelint's shapes: `null` to disable, `true` for defaults, a primary option, or a tuple with secondary options:

```json
{
  "rules": {
    "color-hex-length": ["short", { "severity": "warning" }],
    "declaration-block-no-duplicate-properties": true,
    "selector-class-pattern": null
  }
}
```

Universal secondary options include `severity`, `message`, `url`, `reportDisables` and `disableFix`. Rule-specific options are listed on each rule page in the [rules reference](/rules/).

Rule option validation runs by default. Set `validate: false` in the config to skip rule validation, or pass `--no-validate` on the CLI to print config issues and continue. Unknown config keys are still reported.

## Options

These options can be set in a config file. Many also have CLI flags, Node API options or LSP settings.

| Option | Default | Purpose |
| --- | --- | --- |
| `defaultSeverity` | `"error"` | Severity for rules without their own `severity`. |
| `ignoreDisables` | `false` | Ignore disable comments and report suppressed problems. |
| `reportNeedlessDisables` | off | Report disable comments that suppress nothing. |
| `reportInvalidScopeDisables` | off | Report disable comments for rules not in the config. |
| `reportDescriptionlessDisables` | off | Report disable comments without a `-- description`. |
| `reportUnscopedDisables` | off | Report disable comments not scoped to a rule. |
| `configurationComment` | `oxstyle` and `stylelint` | Prefixes accepted for disable directives. A custom value replaces both defaults. |
| `quiet` | `false` | Suppress warning-severity reports. |
| `fix` | `false` | Apply safe fixes in strict mode. |
| `computeEditInfo` | `false` | Include fix edit info in JSON warnings. |
| `validate` | `true` | Validate rule names and rule options. |
| `allowEmptyInput` | `false` | Succeed when no files match. |
| `formatter` | CLI: `"string"`; Node API: `"json"` | Built-in report formatter. |
| `maxWarnings` | none | Warning limit reported by the Node API in `maxWarningsExceeded`. The CLI exit gate uses `--max-warnings`. |
| `cache` | `false` | Reuse clean results from the cache file. |

The `report*Disables` options accept `true`, `false`, `{ except, severity }` or `[enabled, options]`. With reporting enabled, `except` excludes matching rules from the report; the tuple `[false, { except }]` enables reporting only for the matching rules.

`referenceFiles` (string, string[], object, or array of those; resolved relative to the config directory) supplies reference declarations and values to rules that resolve symbols across files, and `languageOptions` adds custom syntax data and directionality. Both are described in the [Config file reference](/guide/config-reference#languageoptions).

## Nested configs

Each file resolves to the nearest config, so monorepos can keep different rules in different packages. See [Nested configs](/guide/nested-configs) for resolution order and examples.

## Migrating from Stylelint

Existing Stylelint JSON configs can usually be reused by renaming the file and updating any JavaScript plugin entries. See [From Stylelint](/guide/migration-from-stylelint), [Config file reference](/guide/config-reference) and the [rules reference](/rules/) for the full surface.
