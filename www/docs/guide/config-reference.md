---
title: Config file reference
description: Every supported configuration key, option shape and compatibility behavior
outline: deep
---

# Config file reference

Oxstyle accepts Stylelint-shaped configuration in JSON, JSONC, JavaScript and TypeScript files. This page lists the supported keys, value shapes, defaults and compatibility behavior.

For discovery rules and examples, see [Configuration](/guide/configuration) and [Nested configs](/guide/nested-configs).

## Config file formats

| Format | Discovered name | Loaded by |
| --- | --- | --- |
| JSON | `.oxstylerc.json` | Native parser |
| JSONC | `.oxstylerc.jsonc` | Native parser with comments and trailing commas |
| TypeScript | `oxstyle.config.ts`, `oxstyle.config.mts` | Node.js with native type stripping |
| JavaScript / TypeScript (`--config`) | `--config` accepts `.js`, `.cjs`, `.mjs`, `.ts`, `.cts`, `.mts` | Node.js |

Discovered names are checked in that order within each directory, walking up from the linted file. Empty and `null` JSON files are skipped; an invalid non-empty file stops discovery so the error is reported.

JavaScript and TypeScript configs must export the config object as their default export (ESM) or `module.exports` (CommonJS). They require a Node.js runtime and are evaluated by invoking `node` from `PATH`.

## Top-level keys

| Key | Type | Default | Description |
| --- | --- | --- | --- |
| `extends` | string, object, or array | none | Configurations to apply before this config. |
| `plugins` | string or string[] | none | Plugin entries. Built-in plugins are accepted; other entries warn and are ignored. |
| `ignoreFiles` | string or string[] | none | Glob patterns relative to the config directory; matched files are skipped. |
| `rules` | object | none | Rule settings keyed by rule name. |
| `defaultSeverity` | `"error"` or `"warning"` | `"error"` | Severity for rules without their own `severity`. |
| `overrides` | array | none | File-specific configuration overrides. |
| `customSyntax` | built-in syntax name | extension detection | Syntax used to parse every file: `css`, `postcss`, `postcss-safe-parser`, `scss`, `postcss-scss`, `sass`, `sugarss`, `postcss-sass`, `less` or `postcss-less`. CLI/API `customSyntax` takes precedence. |
| `languageOptions` | object | none | Custom syntax definitions and directionality. |
| `referenceFiles` | string, string[], object, or array of those | none | Files whose declarations and values rules read as reference information, resolved relative to the config directory. |
| `$import` | string or string[] | none | Additional config files to merge before this config. |
| `$schema` | string | none | Editor schema URL; ignored at runtime. |
| `validate` | boolean | `true` | Validate rule names and rule options while resolving config. |

### Linter options in config

| Key | Type | Default | Description |
| --- | --- | --- | --- |
| `ignoreDisables` | boolean | `false` | Ignore disable comments and report suppressed problems. |
| `reportNeedlessDisables` | `DisableSettings` | off | Report disable comments that suppress nothing. |
| `reportInvalidScopeDisables` | `DisableSettings` | off | Report disable comments for rules not listed in the config. |
| `reportDescriptionlessDisables` | `DisableSettings` | off | Report disable comments without a `-- description`. |
| `reportUnscopedDisables` | `DisableSettings` | off | Report disable comments not scoped to a rule. |
| `configurationComment` | string | `oxstyle` and `stylelint` | Prefix for configuration comments. Custom values replace the built-in `oxstyle` and `stylelint` pair. |
| `quiet` | boolean | `false` | Report only problems with `error` severity. |
| `fix` | boolean | `false` | Apply safe fixes in strict mode. |
| `computeEditInfo` | boolean | `false` | Attach edit info to fixable warnings when not fixing. |
| `formatter` | string | CLI: `"string"`; Node API: `"json"` | Built-in formatter name. |
| `maxWarnings` | non-negative integer | none | Warning limit recorded by the Node API and run result. The CLI's exit gate is controlled by `--max-warnings`. |
| `allowEmptyInput` | boolean | `false` | Succeed when the input matches no files. |
| `cache` | boolean | `false` | Reuse results from the cache file. |

The `report*Disables` options accept these shapes:

```ts
type DisableSettings =
  | boolean
  | { except?: string | Array<string | RegExp>; severity?: "error" | "warning" }
  | [enabled: boolean]
  | [enabled: boolean, options: { except?: string | Array<string | RegExp>; severity?: "error" | "warning" }];
```

With reporting enabled, `except` excludes matching rules from the report. With the tuple form `[false, { except }]`, reporting is enabled only for the rules matched by `except`.

## Rule settings

Each entry in `rules` maps a rule name to its setting:

| Shape | Meaning |
| --- | --- |
| `null` (or `[null, ...]`) | Turn the rule off. The key stays configured for disable-comment scope checks. |
| `true` | Enable the rule with its default primary option. |
| primary value | Enable the rule with that primary option. |
| `[primary, secondary]` | Enable the rule with a primary option and a secondary options object. |

`false` is not a way to disable a rule; it is rejected with an error pointing to `null`.

Primary options are rule-specific and documented on every page in the [rules reference](/rules/). The secondary object accepts:

| Option | Type | Description |
| --- | --- | --- |
| `severity` | `"error"` or `"warning"` | Overrides `defaultSeverity` for this rule. |
| `message` | string or object | Custom diagnostic message, either one string or a map of message keys. |
| `url` | string | Documentation URL attached to warnings from this rule. |
| `reportDisables` | boolean | Report disable comments that suppress this rule. |
| `disableFix` | boolean | Report problems but skip fixes for this rule. |

Rule-specific secondary options are listed on the rule page and can be combined with the universal options above.

```json
{
  "rules": {
    "block-no-empty": true,
    "color-hex-length": ["short", { "severity": "warning", "message": "Use short hex colors" }],
    "color-named": null
  }
}
```

Rule names and options are validated by default. Set `validate: false` in the config to skip rule validation, or pass `--no-validate` on the CLI to print config issues and continue. Unknown config properties are still reported.

## `extends`

`extends` applies one or more configurations before the current config. Accepted entries:

- A built-in preset name.
- A relative path to a JSON, JSONC, JavaScript or TypeScript config file. Path-like values start with `./` or `../` (or are absolute), resolve against the config directory (or `--config-basedir`), and must include the filename and extension.
- A package name resolved from `node_modules` directories above the config file or the working directory.
- An inline config object.

The value can be a string, an object or an array of those. Entries merge in order; later entries and the containing config win, and rules merge per rule name.

Built-in presets:

| Preset | Shorthand aliases |
| --- | --- |
| `stylelint-config-recommended` | `oxstyle:recommended`, `stylelint:recommended` |
| `stylelint-config-standard` | `oxstyle:standard`, `stylelint:standard` |
| `stylelint-config-modern` | `oxstyle:modern`, `stylelint:modern` |
| `stylelint-config-recommended-scss` | none |
| `stylelint-config-standard-scss` | none |
| `stylelint-config-recommended-less` | none |
| `stylelint-config-standard-less` | none |

Missing packages and circular `extends` chains are configuration errors.

## `overrides`

`overrides` applies extra settings to files matching a glob:

```json
{
  "overrides": [
    {
      "name": "scss variables",
      "files": ["**/*.scss"],
      "rules": {
        "scss/dollar-variable-pattern": "^[a-z][a-zA-Z0-9]+$"
      }
    }
  ]
}
```

| Property | Required | Description |
| --- | --- | --- |
| `files` | yes | Glob or array of globs relative to the config directory. At least one non-negated glob is required. Overrides inherited through `extends` are matched against the root config's directory. |
| `name` | no | Label for tooling; has no lint effect. |
| `rules` | no | Rules merged over the base config for matching files. |
| `extends` | no | Configurations applied before this override's own fields. |
| `customSyntax` | no | Replaces the syntax used to parse matching files. |
| `ignoreFiles` | no | Replaces the base `ignoreFiles` for matching files. |
| `languageOptions` | no | Replaces the base `languageOptions` for matching files instead of merging. |
| `referenceFiles` | no | Replaces reference files for matching files. |
| `plugins` | no | Built-in plugin entries accepted as in the base config. |
| `defaultSeverity` | no | Severity override for matching files. |
| linter options | no | Per-file options such as `quiet`, `fix`, `ignoreDisables` and `report*Disables`. |

An override requires at least one non-negated glob in `files`, and at most 64 overrides are supported per config. Report-level options such as `formatter`, `maxWarnings`, `allowEmptyInput` and `cache` are ignored inside overrides.

## `ignoreFiles`

A string or array of gitignore-style patterns. Relative patterns resolve against the config directory (or `--config-basedir`). Files matching the effective config's `ignoreFiles` are skipped. See [Ignore files](/guide/ignore-files).

## `customSyntax`

A built-in syntax name used instead of extension detection for every linted file: `css`, `postcss`, `postcss-safe-parser`, `scss`, `postcss-scss`, `sass`, `sugarss`, `postcss-sass`, `less` or `postcss-less`. It can be set at the root, inside an override, or through the `customSyntax` linter option; the linter option wins over the config. JavaScript custom syntax modules are not supported (D2).

## `languageOptions`

```json
{
  "languageOptions": {
    "syntax": {
      "atRules": {
        "custom-at-rule": {
          "comment": "Custom at-rule",
          "prelude": "<custom-syntax>",
          "descriptors": {
            "name": "<custom-ident>"
          }
        }
      },
      "cssWideKeywords": ["custom-keyword"],
      "properties": {
        "custom-property": "<length>"
      },
      "types": {
        "custom-type": "<length>"
      },
      "units": {
        "length": ["rpx"]
      }
    },
    "directionality": {
      "block": "top-to-bottom",
      "inline": "left-to-right"
    }
  }
}
```

- `syntax.atRules` defines custom at-rules. Each entry accepts `comment` (documentation only), `prelude` grammar and a `descriptors` map of descriptor names to grammars. Keys are matched case-insensitively with a leading `@` stripped.
- `syntax.cssWideKeywords` adds CSS-wide keywords.
- `syntax.properties` defines property names and grammars. A grammar starting with `|` extends the default grammar.
- `syntax.types` accepts custom value type definitions.
- `syntax.units` maps unit categories to one or more custom units.
- `directionality.block` accepts `"top-to-bottom"`, `"bottom-to-top"`, `"left-to-right"` or `"right-to-left"`.
- `directionality.inline` accepts `"left-to-right"` or `"right-to-left"`.

Keys of `atRules`, `cssWideKeywords`, `properties` and `units` are lower-cased on load; `types` are kept as written. Unknown keys are errors. In an override, `languageOptions` replaces the base value entirely.

Built-in rules consume custom at-rule names, CSS-wide keywords, custom property grammars, custom units, types, at-rule preludes, descriptors and directionality through `languageOptions`.

## `referenceFiles`

Reference files whose declarations and values rules read as reference information. The value can be a path, an array of paths, an object with a `files` property, or an array mixing paths and objects. Each object accepts `files`, an optional built-in `customSyntax` (including `postcss-html`), and an optional `loader` (`postcss-import`).

```json
{
  "referenceFiles": "tokens.scss"
}
```

```json
{
  "referenceFiles": {
    "files": ["tokens.scss", "theme.scss"],
    "customSyntax": "postcss-scss",
    "loader": "postcss-import"
  }
}
```

```json
{
  "referenceFiles": [
    "tokens.css",
    { "files": ["templates/**/*.html"], "customSyntax": "postcss-html" }
  ]
}
```

Relative paths resolve against the config directory (or `--config-basedir`). The rules `no-unknown-animations`, `no-unknown-custom-media`, `no-unknown-custom-properties`, `custom-property-no-missing-var-function`, `declaration-property-value-no-unknown` and `value-type-custom-property-required-list` read declarations from these files.

## `$import`

`$import` loads additional config files before the containing file:

```json
{
  "$import": ["./base.json", "./rules.jsonc"],
  "rules": {
    "color-hex-length": "short"
  }
}
```

Paths resolve relative to the containing config file. Imported objects merge deeply, arrays concatenate, and the containing file is applied last. Imported files are evaluated with the same JSON/JSONC/JS/TS loaders and must be config objects; empty or `null` imported files are errors. Cycles are configuration errors.

## `plugins`

`plugins` accepts the built-in plugin package names in their common forms:

- `stylelint-order`
- `stylelint-scss`
- `stylelint-less`
- `@stylistic/stylelint-plugin`

Names with `node_modules/` path prefixes, Windows separators or an `index.js` suffix are also accepted. The plugin rules are already built into Oxstyle, so these entries only validate compatibility.

Any other entry in `plugins` produces a warning and is ignored because JavaScript plugins are not executed. See [Built-in plugins](/guide/plugins).

## Stylelint keys

Some Stylelint configuration properties are accepted for compatibility but do not affect results in Oxstyle.

| Keys | Behavior |
| --- | --- |
| `$schema`, `cacheLocation`, `cacheStrategy`, `color`, `quietDeprecationWarnings` | Accepted silently. `$schema` is an editor hint; the others are linter options and are ignored in a config file. Use the CLI or Node API options for `cacheLocation` and `cacheStrategy`. |
| `codeFilename`, `configBasedir`, `disableDefaultIgnores`, `globbyOptions`, `ignorePath`, `pluginFunctions`, `processors` | Accepted with a config warning and ignored. Use the corresponding CLI flag, Node API option or editor setting where available. |
| Any other unknown key | Configuration error: `Unknown config property`. |

## Error reporting

Configuration files produce issues with a path such as `rules.color-hex-length` or `overrides[0].files`. With validation enabled, an error issue aborts the CLI run with exit code `78` and prints a message like:

```text
oxstyle: .oxstylerc.json: config error: rules.color-hex-length: ...
```

Warnings do not stop the run. Pass `--no-validate` to print config issues to stderr and continue linting instead of aborting; configuration loading and parse failures still exit with code `78`. Setting `validate: false` in the config file skips rule-name and rule-option validation only; other config errors still abort with validation enabled.

## Schema

The npm package ships `configuration_schema.json`. Point JSON configs at it for editor completion and validation:

```json
{
  "$schema": "./node_modules/oxstyle/configuration_schema.json",
  "extends": ["stylelint-config-standard"],
  "rules": {
    "color-hex-length": "short"
  }
}
```

`defineConfig` from `oxstyle` preserves inferred types in TypeScript config files:

```ts
import { defineConfig } from "oxstyle";

export default defineConfig({
  extends: ["stylelint-config-standard"],
  rules: {
    "color-hex-length": "short",
  },
});
```
