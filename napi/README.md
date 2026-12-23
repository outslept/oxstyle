<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://oxstyle.vercel.app/logo-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="https://oxstyle.vercel.app/logo-light.svg">
    <img src="https://oxstyle.vercel.app/logo-light.svg" alt="Oxstyle" width="360">
  </picture>
</p>

# Oxstyle for Node.js

Node.js bindings for [Oxstyle](https://github.com/outslept/oxstyle), a Stylelint-compatible CSS,
SCSS, Sass and Less linter written in Rust.

The package installs the `oxstyle` CLI and an ESM-only Node API matching Stylelint 18.

## Install

```sh
npm install --save-dev oxstyle
```

## Quick start

```js
import oxstyle from "oxstyle";

const result = await oxstyle.lint({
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
`extends`, `overrides`, `ignoreFiles`, `defaultSeverity` and `languageOptions`. When no config
file is found, the built-in `stylelint-config-recommended` preset applies
(`stylelint-config-recommended-scss` or `stylelint-config-recommended-less` for SCSS and Less);
an explicit or discovered config replaces those defaults.

JSON/JSONC files support comments and trailing commas. JavaScript and TypeScript modules are
evaluated through Node, and `defineConfig` from `oxstyle` preserves inferred types. JavaScript
plugins, custom syntax modules and processors are not executed. The package ships
`configuration_schema.json` for editor completion and validation; point `$schema` at
`./node_modules/oxstyle/configuration_schema.json` in a JSON config.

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
[`CONTRIBUTING.md`](https://github.com/outslept/oxstyle/blob/main/CONTRIBUTING.md) for development
setup, tests and releases.

## License

MIT
