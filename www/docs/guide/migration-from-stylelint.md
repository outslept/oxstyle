---
title: From Stylelint
description: Move an existing Stylelint setup to Oxstyle and know what is supported
outline: deep
---

# Migrate from Stylelint

Oxstyle is a drop-in replacement for Stylelint. Rule names, option shapes, warning text, positions, fixes, formatters and exit codes follow Stylelint, and the configuration shape matches Stylelint 18.2.0. Most projects migrate by changing the config filename and the command that runs the linter.

## What carries over

- Rule names and options, including `stylelint-scss`, `stylelint-less`, `stylelint-order` and `@stylistic/stylelint-plugin` namespaces.
- Configuration objects: `rules`, `extends`, `overrides`, `ignoreFiles`, `defaultSeverity`, `languageOptions`, `referenceFiles`, `$import` and the linter options.
- `stylelint-disable*` comments, including rule lists, `--` descriptions and the `report*Disables` checks.
- `.stylelintignore` as a fallback when `.oxstyleignore` is absent.
- Built-in formatters `compact`, `json`, `string`, `tap`, `unix` and `verbose`.
- CLI behavior such as reports on stderr, exit codes and `--stdin --fix` writing fixed code to stdout.

## Migration steps

### 1. Install Oxstyle

```sh
npm install --save-dev oxstyle
```

Keep Stylelint installed while you compare results, then remove it once the switch is complete. The npm package is ESM-only and supports Node.js `^22.22.2 || ^24.15.0 || >=26.0.0`, matching Stylelint 18.

### 2. Move the configuration file

Oxstyle discovers only these names, walking up from each linted file:

1. `.oxstylerc.json`
2. `.oxstylerc.jsonc`
3. `oxstyle.config.ts`
4. `oxstyle.config.mts`

Rename `.stylelintrc.json`/`.stylelintrc.jsonc` to `.oxstylerc.json`/`.oxstylerc.jsonc` (JSONC comments and trailing commas are supported), or move a `stylelint.config.*` module to `oxstyle.config.ts` or `oxstyle.config.mts`. Stylelint config names, `package.json` `stylelint` fields and YAML configs are not discovered.

You can also keep the file where it is and pass it explicitly:

```sh
npx oxstyle "src/**/*.css" --config stylelint.config.mjs
```

`--config` accepts JSON, JSONC, JavaScript (`.js`, `.cjs`, `.mjs`) and TypeScript (`.ts`, `.cts`, `.mts`) files. JS and TS config files export the config object as their default export (ESM) or `module.exports` (CommonJS), and are evaluated through Node.js. TypeScript configs use Node.js native type stripping.

If your project has a preferred `stylelint` script, replace the command:

```json
{
  "scripts": {
    "lint:css": "oxstyle \"**/*.{css,scss,less}\"",
    "lint:css:fix": "oxstyle \"**/*.{css,scss,less}\" --fix"
  }
}
```

### 3. Update plugin entries

The rule packs teams normally install as Stylelint plugins are compiled into Oxstyle:

- `stylelint-scss` (`scss/` rules)
- `stylelint-less` (`less/` rules)
- `stylelint-order` (`order/` rules)
- `@stylistic/stylelint-plugin` (`@stylistic/` rules)

`plugins` entries for those packages are accepted. Third-party JavaScript plugins are not executed: other plugin entries produce a warning and are ignored. If the config also enables rules from such a plugin, those rule names will not exist in Oxstyle, so remove them or keep that part of the setup on Stylelint.

### 4. Move options that are not config properties

Stylelint allows some linter options in config files. In Oxstyle, these keys are accepted with a warning and ignored when written in a config file:

- `customSyntax`
- `ignorePath`
- `disableDefaultIgnores`
- `globbyOptions`
- `processors`
- `codeFilename`
- `configBasedir`
- `pluginFunctions`

Use the equivalent CLI flag, Node API option or LSP setting where one exists. For example:

```sh
npx oxstyle "src/**/*.css" --custom-syntax scss --ignore-path .stylelintignore
```

There is no Oxstyle equivalent for `processors` or `pluginFunctions`; those keys are ignored with a warning when present in a config file. `codeFilename`, `globbyOptions` and `ignorePath` belong on the Node API or CLI instead.

`cacheLocation`, `cacheStrategy`, `color` and `quietDeprecationWarnings` are also accepted in config files for compatibility but only work as CLI/Node API/linter options. See the [Config file reference](/guide/config-reference#stylelint-keys) for the full list.

### 5. Update ignore files and comments (optional)

- Rename `.stylelintignore` to `.oxstyleignore` if you want the Oxstyle name; leaving `.stylelintignore` works as a fallback.
- Keep `stylelint-disable*` comments, or rename them to `oxstyle-disable*`. Both prefixes are accepted at the same time unless `configurationComment` is set.
- Oxstyle writes `.oxstylecache` by default. Pass `--cache-location .stylelintcache` if an existing workflow expects the Stylelint filename.

### 6. Compare output

Run both linters on a representative tree:

```sh
npx oxstyle "src/**/*.css" --formatter json --output-file oxstyle.json
```

Compare rule findings, positions and fixes. For supported rules, behavior follows the pinned Stylelint test suites used by Oxstyle's conformance suite. If a finding differs, check the rule page in the [rules reference](/rules/) for known differences.

### 7. Replace editor and CI integrations

- Point editor extensions at Oxstyle (`oxstyle --lsp`) instead of the Stylelint language server. See [Editor setup](/guide/editors).
- Update CI commands to `npx oxstyle ...` or the standalone binary.
- Update pre-commit/lint-staged commands to run `oxstyle --fix`.

## What is not supported

| Stylelint feature | In Oxstyle |
| --- | --- |
| Third-party JavaScript plugins | Not executed. Built-in plugin namespaces work; other `plugins` entries warn and are ignored. |
| JavaScript custom syntax modules | Not loaded. Built-in syntaxes are available through `--custom-syntax`, `customSyntax` and `lang`. |
| Processors | Ignored with a config warning. |
| `github` formatter | Not built in. Use `json`, `compact` or a custom formatter function through the Node API. |
| Stylelint's `postcss-safe-parser` lax fix behavior | Oxstyle's `--fix=lax` can fix recoverable parse errors but never fixes a file with a fatal parser error. |
| Out-of-order disable directives | All disable directives in the file are currently dropped instead of reporting a syntax error. |

## Node API differences

The `oxstyle` package exposes a Stylelint-compatible ESM API with `lint`, `resolveConfig`, `defineConfig` and `formatters` as named exports and a default export object. Import from `"oxstyle"` instead of `"stylelint"`:

```js
import stylelint from "oxstyle";

const result = await stylelint.lint({
  code: "a { color: #ffffff; }",
  config: { rules: { "color-hex-length": "short" } },
  fix: true,
});
```

The package includes TypeScript declarations and `configuration_schema.json` for JSON editor completion.

## Running both linters

If your setup depends on a JavaScript plugin or custom syntax module, run Oxstyle for the rest of the rules while keeping Stylelint for the unsupported cases. Disable overlapping rules in one of the configs (for example by setting them to `null` in the Oxstyle config) so the same problem is not reported twice, and narrow the file globs for each linter as needed. Once those files no longer depend on plugin-only behavior, switch them over.
