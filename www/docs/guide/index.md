---
title: Overview
description: CSS, SCSS, Sass and Less linting in Rust with Stylelint compatibility
outline: deep
---

# Overview

Oxstyle is a CSS, SCSS, Sass and Less linter written in Rust. It is built as a drop-in replacement for Stylelint: same rule names, configuration shapes, diagnostics, fixes, formatters and exit codes.

The standalone binary does not require Node.js for JSON/JSONC configs or when no config is used. JavaScript and TypeScript config modules invoke Node.js in either distribution; the npm package also adds a Stylelint-compatible Node API.

## Stylelint compatibility

Oxstyle implements 320 built-in rules across the standard Stylelint rule set and the plugins teams commonly install separately:

- 153 standard Stylelint rules
- 71 `stylelint-scss` rules
- 86 `@stylistic/stylelint-plugin` rules
- 6 `stylelint-less` rules
- 4 `stylelint-order` rules

Rule behaviour follows Stylelint, including option handling, warning text, source positions and fixes. The conformance suite runs pinned upstream tests against Oxstyle; 22,253 evaluated cases pass in strict mode with no failures or panics. The remaining 34 upstream cases need syntax features outside the built-in parser set and 19 are skipped upstream.

JavaScript plugins, custom syntax modules and processors are not executed. The rules from the built-in plugin packages are compiled into Oxstyle, and other plugin entries are reported as warnings.

## What is included

- Configuration uses Stylelint's shapes in `.oxstylerc.json`, `.oxstylerc.jsonc`, `oxstyle.config.ts` and `oxstyle.config.mts`, with `extends`, `overrides`, `ignoreFiles` and `languageOptions`.
- Built-in presets, `extends` packages, JSON/JSONC imports and JavaScript or TypeScript config modules resolve through the same paths as Stylelint.
- File discovery, ignore files, disable comments, caching, formatters and the language server ship in the same binary.
- `oxstyle --lsp` powers the VS Code, Zed and Neovim integrations, with diagnostics, quick fixes, fix-all actions, formatting and disable-comment completions.

## Getting started

Install the package and lint a stylesheet:

```sh
npm install --save-dev oxstyle
npx oxstyle styles.css
```

With no configuration file, Oxstyle uses the built-in `recommended` preset. Run `npx oxstyle styles.css --fix` to apply safe fixes in place.

Next steps:

- [Quickstart](/guide/quickstart) for a complete first run
- [Configuration](/guide/configuration) for presets, rules and file formats
- [Editor setup](/guide/editors) for VS Code, Zed and Neovim
- [CI & other setup](/guide/ci) for hooks, pipelines and output formats

## Choosing an adoption path

- **Replace Stylelint directly.** Move your rules and overrides to an `oxstyle` config, keep the same plugin rule names and point CI and editors at `oxstyle`. See [From Stylelint](/guide/migration-from-stylelint).
- **Run both for a while.** Use Oxstyle for fast local and CI checks while Stylelint remains for anything that needs a JavaScript plugin or custom syntax module. Turn overlapping Stylelint rules off as you go.
- **Adopt rules incrementally.** Start from `stylelint-config-recommended`, then add `stylelint-config-standard`, `stylelint-config-modern` or your own rule set.

## Features

- [Built-in plugins](/guide/plugins) for Stylelint standard, SCSS, Less, order and stylistic rules without extra rule packages.
- [Automatic fixes](/guide/automatic-fixes) with strict and lax modes, fix passes and rollback on broken syntax.
- [Ignore files](/guide/ignore-files) for `.oxstyleignore`, `.stylelintignore`, `ignoreFiles` and command-line patterns.
- [Inline ignore comments](/guide/ignore-comments) compatible with `oxstyle-disable*` and `stylelint-disable*`.
- [Output formats](/guide/output-formats) for terminal, JSON, TAP, Unix, agent, GitHub and GitLab reports.
- [Caching](/guide/caching) for repeated runs over large trees.
- [Syntaxes & embedded styles](/guide/syntaxes) for CSS, PostCSS, SCSS, Sass, Less, Vue, Svelte, Astro and HTML.

## References

- [Rules reference](/rules/)
- [CLI reference](/guide/cli)
- [Config file reference](/guide/config-reference)
- [LSP config reference](/guide/lsp-config)
- [Versioning](/guide/versioning)
