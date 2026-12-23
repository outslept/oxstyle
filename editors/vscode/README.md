<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://oxstyle.vercel.app/logo-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="https://oxstyle.vercel.app/logo-light.svg">
    <img src="https://oxstyle.vercel.app/logo-light.svg" alt="Oxstyle" width="360">
  </picture>
</p>

# Oxstyle for Visual Studio Code

CSS, SCSS, Sass and Less linting for VS Code, powered by the native Oxstyle language server. See [Editor setup](https://oxstyle.vercel.app/guide/editors) for shared settings and other integrations.

## Features

- Inline diagnostics with rule codes and documentation links.
- Quick fixes for fixable problems and actions that insert `oxstyle-disable` comments.
- Fix all auto-fixable problems on save with `source.fixAll.oxstyle`.
- Document formatting.
- Completion snippets for `oxstyle-disable*` comments.
- Workspace commands for linting, clearing diagnostics, restarting the server and showing the output channel.
- Problem matchers for tasks.
- Configuration discovery using `.oxstylerc.json`, `.oxstylerc.jsonc`, `oxstyle.config.ts`, `oxstyle.config.mts` and `.oxstyleignore`. Without a config, the built-in recommended preset applies.

## Install

Install the extension from the VS Code Marketplace or Open VSX.

The extension starts a server in this order:

1. `oxstyle.serverPath`, with `${workspaceFolder}` expanded.
2. A workspace-installed `oxstyle` package at `node_modules/oxstyle/src-js/cli.js`.
3. A bundled binary at `bin/<platform>-<arch>/oxstyle`.
4. A checkout build at `target/release/oxstyle` or `target/debug/oxstyle`.
5. `oxstyle` on `PATH`.

For the workspace package, `oxstyle.runtime` selects the Node.js binary and `oxstyle.execArgv` adds Node.js arguments. Native executables do not need Node.js.

## Configure

Settings use the `oxstyle.*` namespace. For example, enable SCSS and lint both extensions:

```json
{
  "oxstyle.validate": ["css", "postcss", "scss"],
  "oxstyle.lintFiles.glob": "**/*.{css,scss}"
}
```

Fix all auto-fixable problems on save:

```json
{
  "editor.codeActionsOnSave": {
    "source.fixAll.oxstyle": "explicit"
  }
}
```

All language server settings are available under `oxstyle.*`, including `oxstyle.config`, `oxstyle.configFile`, `oxstyle.customSyntax`, `oxstyle.ignorePath`, `oxstyle.ignoreDisables`, `oxstyle.reportNeedlessDisables`, `oxstyle.reportInvalidScopeDisables`, `oxstyle.reportDescriptionlessDisables` and `oxstyle.rules.customizations`. See [Editor setup](https://oxstyle.vercel.app/guide/editors) and [LSP config](https://oxstyle.vercel.app/guide/lsp-config) for the full reference.

Configuration files use `.oxstylerc.json`, `.oxstylerc.jsonc`, `oxstyle.config.ts` and `oxstyle.config.mts`. Directive comments use `oxstyle-disable*`; `stylelint-disable*` is also recognized.

## Commands

- `oxstyle.executeAutofix`: Fix all auto-fixable problems.
- `oxstyle.lintAllFiles`: Lint files matched by `oxstyle.lintFiles.glob`.
- `oxstyle.lintWorkspaceFolder`: Lint one workspace folder.
- `oxstyle.clearAllProblems`: Clear published diagnostics.
- `oxstyle.restart`: Restart the server.
- `oxstyle.showOutputChannel`: Show the Oxstyle output channel.

## Development

```sh
pnpm install --frozen-lockfile --ignore-scripts
pnpm --dir editors/vscode run typecheck
pnpm --dir editors/vscode test
pnpm --dir editors/vscode run build
```

For local testing, build and stage the Rust server, then press `F5` in VS Code:

```sh
cargo build --release --bin oxstyle
pnpm --dir editors/vscode run stage-server
```

You can also point `oxstyle.serverPath` at `target/debug/oxstyle` (or `oxstyle.exe` on Windows) without staging. Release packaging uses `scripts/stage-server.ts` and the targets in `.github/workflows/publish-vscode.yml`.

The extension uses the same native server as `oxstyle --lsp`. JavaScript and TypeScript configuration files are evaluated through Node.js when available. JavaScript plugins, custom syntax modules and processors are not executed.

## License

MIT
