# Oxstyle

Node.js bindings for [Oxstyle](https://github.com/outslept/oxstyle), a CSS, SCSS, Sass and
Less linter written in Rust with a Stylelint-compatible API.

## Install

```sh
npm install --save-dev oxstyle
```

The package is ESM-only, matching Stylelint 18.

## Quick start

```js
import stylelint from "oxstyle";

const result = await stylelint.lint({
  code: "a { color: #FFFFFF; }",
  config: { rules: { "color-hex-length": "short" } },
  fix: true,
});

console.log(result.code); // "a { color: #FFF; }"
console.log(result.errored); // false
```

## TypeScript

The package includes declarations for the public API and all built-in rules.
`StylelintConfig`, `LinterOptions`, `LinterResult`, `LintResult` and `Warning` match
Stylelint's shapes. `Rules` lists the standard, `stylelint-scss`, `stylelint-less`,
`stylelint-order` and stylelint-stylistic rules, with typed primary and secondary options for
standard rules. Plugin rules use the generic `RuleSetting` shape.

```ts
import { lint, type StylelintConfig } from "oxstyle";

const config: StylelintConfig = {
  extends: ["stylelint-config-standard"],
  rules: {
    "block-no-empty": [true, { ignore: ["comments"], severity: "warning" }],
    "color-hex-length": "short",
  },
};

const result = await lint({
  code: "a { color: #FFFFFF; }",
  codeFilename: "a.css",
  config,
});
```

## Configuration

Configuration uses Stylelint's shapes in `.oxstylerc.json`, `.oxstylerc.jsonc`,
`oxstyle.config.ts`, `oxstyle.config.mts` and explicit `configFile` modules, including
`extends`, `overrides`, `ignoreFiles`, `defaultSeverity`, `languageOptions` and linter
options. When no config file is found, the built-in `stylelint-config-recommended` preset
applies (`stylelint-config-recommended-scss` or `stylelint-config-recommended-less` for SCSS
and Less); an explicit or discovered config replaces those defaults completely. JSON/JSONC
files support comments and trailing commas; JavaScript and TypeScript
modules are evaluated through Node, and `defineConfig` from `oxstyle` preserves inferred types.
JavaScript plugins and custom syntax modules are not executed. `configuration_schema.json`
ships with the package for editor completion and validation; set
`"$schema": "./node_modules/oxstyle/configuration_schema.json"` in a JSON config.

## CLI

The package installs the `oxstyle` binary alongside the Node API:

```sh
npx oxstyle "src/**/*.css" --fix
npx oxstyle src/styles --formatter json
npx oxstyle --help
```

## Documentation

Full CLI, configuration, rule, API and compatibility documentation is at
[oxstyle.vercel.app](https://oxstyle.vercel.app/). See
[`CONTRIBUTING.md`](https://github.com/outslept/oxstyle/blob/dev/CONTRIBUTING.md) for
development setup, tests and releases.

## License

MIT.
