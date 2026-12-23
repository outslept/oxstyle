# Change Log

<!-- Generated for the oxstyle_language_server crate from napi/CHANGELOG.md by .github/scripts/sync-cargo-version.mjs. Do not edit manually. -->

## 0.2.0

### Minor Changes

- [`173fd69`](https://github.com/outslept/oxstyle/commit/173fd69be565d3a91946caf9a59a9139adc6811b) Thanks [@outslept](https://github.com/outslept)! - Add `agent`, `github` and `gitlab` output formats. `agent` prints compact one-line-per-problem diagnostics, `github` emits GitHub Actions annotations with a summary, and `gitlab` emits a GitLab Code Quality JSON report. They are available through `--formatter`, configuration files and the Node API.

### Patch Changes

- [`03adde7`](https://github.com/outslept/oxstyle/commit/03adde749593bd4dd379b9461f76f4661cec7d08) Thanks [@outslept](https://github.com/outslept)! - Break the `project::error` / `project::run` module cycle by keeping the unknown-formatter message with the domain errors.

- [`6cfeb13`](https://github.com/outslept/oxstyle/commit/6cfeb13bc833cc0b0d4b1e1bd0d9ca59cf37e4ca) Thanks [@outslept](https://github.com/outslept)! - Publish the `oxstyle_report`, `oxstyle_language_server` and `oxstyle_cli` crates alongside `oxstyle` on crates.io.

- [`2b33306`](https://github.com/outslept/oxstyle/commit/2b33306df06df9bf2dd0a104a36a906171f4d2ef) Thanks [@outslept](https://github.com/outslept)! - Fix `--fix=lax` to recover syntax errors like Stylelint's `postcss-safe-parser`: unclosed blocks and comments are closed, stray closing braces are moved to the end, and safe fixes are applied instead of reporting a fatal parse error.

## 0.1.0

### Minor Changes

- [`f663ce0`](https://github.com/outslept/oxstyle/commit/f663ce0e1cb544b516768debfe9353df7015e297) Thanks [@outslept](https://github.com/outslept)! - Add all 86 rules from `@stylistic/stylelint-plugin` (including their SCSS and Less aliases), bringing the built-in rule set to 320 rules with configuration schema, public types, documentation and conformance coverage.
  
  Add Oxstyle-branded configuration discovery (`.oxstylerc*`, `.config/oxstylerc*`, `oxstyle.config.*` and `"oxstyle"` in `package.json`), `.oxstyleignore`, `oxstyle-disable*` directives and the `oxstyle.*` language-server namespace while keeping Stylelint-compatible fallbacks.
  
  Add native editor integrations for VS Code, Zed and Neovim, automated extension changelogs, VS Code Marketplace/Open VSX publishing and Neovim plugin release archives.
  
  Improve PostCSS-compatible parser fallback handling for malformed selectors, at-rule preludes, declarations and preprocessor literals; fix Stylelint parity across selector, value, SCSS, reporting and fix-edit rules; and preserve warning and fix ordering.
  
  Ship the Node-API configuration JSON schema with enriched public types, documentation and validation, and reduce allocations across the linter, formatter, CLI and language server.

## 0.0.3

### Patch Changes

- Rename the project, workspace crates and published crate to Oxstyle.

## 0.0.2

### Patch Changes

- Release 0.0.2 with platform packages under the `oxstyle-napi` prefix after the bootstrap npm packages were removed.

## 0.0.1

### Patch Changes

- [`88968c9`](https://github.com/outslept/oxstyle/commit/88968c9bc4f81e09fc48fe4914311446957953e7) Thanks [@outslept](https://github.com/outslept)! - Initial public release of Oxstyle, a Stylelint-compatible CSS, SCSS, Sass and Less linter with CLI, Node-API bindings, LSP server and release automation.
