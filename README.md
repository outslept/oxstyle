<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="www/docs/public/logo-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="www/docs/public/logo-light.svg">
    <img src="www/docs/public/logo-light.svg" alt="Oxstyle" width="360">
  </picture>
</p>

<p align="center">
  <strong>A fast CSS, SCSS, Sass and Less linter written in Rust.</strong><br>
  Drop-in replacement for Stylelint.
</p>

<p align="center">
  <a href="https://oxstyle.vercel.app/">Website</a> ·
  <a href="https://oxstyle.vercel.app/guide/quickstart">Quickstart</a> ·
  <a href="https://oxstyle.vercel.app/guide/cli">CLI</a> ·
  <a href="https://oxstyle.vercel.app/guide/config-reference">Configuration</a> ·
  <a href="https://oxstyle.vercel.app/rules/">Rules</a>
</p>

Oxstyle lints CSS, SCSS, Sass and Less with Stylelint's rules, configuration files, CLI flags and exit codes. It ships as a single Rust binary, an npm package with a Node API and a native language server.

- **320 built-in rules.** Coverage includes 153 standard Stylelint rules, 71 `stylelint-scss` rules, 86 `@stylistic/stylelint-plugin` rules, 6 `stylelint-less` rules and 4 `stylelint-order` rules.
- **Stylelint-compatible output.** Rule options, warning text, positions, fixes, formatters and exit codes follow Stylelint 18.2.0.
- **No Node.js for JSON configs.** JSON and JSONC configuration files are read natively. JavaScript and TypeScript configs are evaluated through Node.js when present.
- **Fix safely.** `--fix` applies Stylelint-compatible fixes in strict mode. `--fix=lax` recovers and fixes files with syntax errors.
- **Editor support.** The native language server powers the VS Code and Neovim integrations, and the Zed extension installed from `editors/zed`.
- **Checked against upstream.** The conformance suite runs pinned Stylelint rule tests. See [Conformance and development](#conformance-and-development).

## Install

Install the npm package, which provides the `oxstyle` binary and Node API:

```sh
npm install --save-dev oxstyle
```

From a checkout, install the standalone CLI:

```sh
cargo install --path crates/oxstyle_cli --bin oxstyle
```

## Quick start

Create `styles.css`:

```css
a { color: red; color: blue; }
```

Lint and fix it. No config file is required because the built-in recommended preset applies.

```sh
npx oxstyle styles.css
npx oxstyle styles.css --fix
```

`npx oxstyle styles.css` reports `Duplicate property "color" (declaration-block-no-duplicate-properties)` on stderr and exits with code `2`. The `--fix` run rewrites the file to `a { color: blue; }` and exits with code `0`. Reports go to stderr, so stdout stays clean for piped content and fixed stdin output.

## Documentation

Full documentation lives at [oxstyle.vercel.app](https://oxstyle.vercel.app/).

| Page | What it covers |
| --- | --- |
| [Quickstart](https://oxstyle.vercel.app/guide/quickstart) | First lint and fix, common workflows |
| [CLI reference](https://oxstyle.vercel.app/guide/cli) | Flags, exit codes, suppressions, cache and output |
| [Configuration](https://oxstyle.vercel.app/guide/configuration) | Config formats, discovery, presets, overrides and plugins |
| [Config reference](https://oxstyle.vercel.app/guide/config-reference) | Every config key and accepted shape |
| [Ignore files](https://oxstyle.vercel.app/guide/ignore-files) | `.oxstyleignore`, `ignoreFiles` and CLI ignores |
| [Rules reference](https://oxstyle.vercel.app/rules/) | All 320 rules and options |
| [Editor setup](https://oxstyle.vercel.app/guide/editors) | VS Code, Zed, Neovim and other LSP editors |
| [From Stylelint](https://oxstyle.vercel.app/guide/migration-from-stylelint) | Migration and supported differences |

## Editors

- **VS Code:** the extension in [`editors/vscode`](editors/vscode/README.md) provides linting, quick fixes, formatting and workspace commands under `oxstyle.*`.
- **Zed:** the extension in [`editors/zed`](editors/zed/README.md) is installed as a dev extension from that directory. It is not in the Zed extension marketplace yet.
- **Neovim:** the plugin in [`editors/nvim`](editors/nvim/README.md) configures Neovim's LSP client and adds `:OxstyleFixAll`, `:OxstyleRestart`, `:OxstyleLintWorkspace` and `:OxstyleClearProblems`.
- **Other editors:** start the language server over stdio with `oxstyle --lsp`.

## Conformance and development

`tasks/conformance` runs rule tests from pinned checkouts of Stylelint, `stylelint-order`, `stylelint-scss`, `stylelint-less` and `stylelint-stylistic`. The current extraction covers 457 rule entries and 22,306 cases. Of those, 22,253 evaluated cases pass in strict mode with 0 failures and 0 panics. See [`tasks/conformance/README.md`](tasks/conformance/README.md) for details and snapshot commands.

Build from source with Cargo. Run `just check` before opening a pull request, and read [`CONTRIBUTING.md`](CONTRIBUTING.md) for the contributor workflow.

## License

MIT. See [`LICENSE.md`](LICENSE.md).
