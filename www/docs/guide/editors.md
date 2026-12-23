---
title: Editor setup
description: Set up Oxstyle in VS Code, Zed, Neovim or any LSP editor
outline: deep
---

# Editor setup

Oxstyle ships a native language server. Start it over stdio with `oxstyle --lsp` or use one of the editor integrations below. The server provides diagnostics, quick fixes, disable-comment completions, formatting and fix-all code actions.

## Visual Studio Code

Install the Oxstyle extension from the VS Code Marketplace or Open VSX, or build a platform-specific VSIX from `editors/vscode`.

Features:

- Inline diagnostics with rule codes and documentation links.
- Quick fixes for fixable problems and actions that generate `oxstyle-disable` comments. The block-comment completion snippet inserts a matching `oxstyle-enable` comment.
- Fix all auto-fixable problems on save with `source.fixAll.oxstyle`.
- Document formatting.
- Completion snippets for `oxstyle-disable*` comments.
- Commands for workspace linting, linting files matching a glob, clearing diagnostics, restarting the server, showing the output channel and applying autofixes.
- Works without a config file and discovers `.oxstylerc.json`, `.oxstylerc.jsonc`, `oxstyle.config.ts`, `oxstyle.config.mts` and `.oxstyleignore`.

The extension resolves a server in this order:

1. `oxstyle.serverPath` (an executable or a JavaScript CLI module)
2. A workspace-installed `oxstyle` npm package (`node_modules/oxstyle/src-js/cli.js`)
3. A bundled platform binary
4. A checkout build at `target/release/oxstyle` or `target/debug/oxstyle`
5. `oxstyle` on `PATH`

Common settings live under `oxstyle.*`:

| Setting | Default | Purpose |
| --- | --- | --- |
| `oxstyle.enable` | `true` | Enable or disable the extension. |
| `oxstyle.run` | `"onType"` | Lint on change (`onType`) or only on save (`onSave`). |
| `oxstyle.validate` | `["css", "postcss"]` | Language identifiers to lint. Add `scss`, `less`, `sass`, etc. |
| `oxstyle.snippet` | `["css", "postcss"]` | Languages that receive disable-comment completions. |
| `oxstyle.serverPath` | `""` | Explicit server executable or JavaScript CLI module. |
| `oxstyle.runtime` | `null` | Node.js binary used when running the workspace npm package. |
| `oxstyle.execArgv` | `null` | Extra Node.js arguments for the workspace npm package. |
| `oxstyle.logLevel` | `"info"` | Extension and server log level. |
| `oxstyle.config` | `null` | Inline config object; skips config-file lookup when set. |
| `oxstyle.configFile` | `""` | Explicit config file path. |
| `oxstyle.configBasedir` | `""` | Base directory for relative config paths. |
| `oxstyle.customSyntax` | `""` | Built-in syntax override. |
| `oxstyle.ignorePath` | `""` | Explicit ignore file path. |
| `oxstyle.ignoreDisables` | `false` | Ignore disable comments and report the problems they suppress. |
| `oxstyle.reportNeedlessDisables` | `false` | Report disable comments that suppress nothing. |
| `oxstyle.reportInvalidScopeDisables` | `false` | Report disable comments for rules not listed in the config. |
| `oxstyle.reportDescriptionlessDisables` | `false` | Report disable comments without a description. |
| `oxstyle.codeAction.disableRuleComment` | `{"location":"separateLine"}` | Disable-comment location (`separateLine` or `sameLine`) for the line quick fix. |
| `oxstyle.rules.customizations` | `[]` | Per-rule or wildcard severity overrides. |
| `oxstyle.lintFiles.glob` | `"**/*.css"` | Glob used by workspace lint commands. |

To lint SCSS as well:

```json
{
  "oxstyle.validate": ["css", "postcss", "scss"],
  "oxstyle.lintFiles.glob": "**/*.{css,scss}"
}
```

Fix on save:

```json
{
  "editor.codeActionsOnSave": {
    "source.fixAll.oxstyle": "explicit"
  }
}
```

Tasks can also consume diagnostics with the contributed `$oxstyle-compact` and `$oxstyle-unix` problem matchers.

The language server uses the same configuration discovery and built-in syntaxes as the CLI, including JavaScript or TypeScript config files when Node.js is available. JavaScript plugins and JavaScript custom syntax modules are still not executed.

## Zed

The Zed extension is not published in the extension marketplace yet; install `editors/zed` as a dev extension from this repository. The extension metadata ID is `oxstyle-lsp` and settings live under `lsp.oxstyle`.

### Install as a dev extension

1. Install Rust via [rustup](https://rustup.rs). Zed compiles extensions with `wasm32-wasip2` and installs that target automatically when Rust is managed by `rustup`. You can also run `rustup target add wasm32-wasip2` yourself.
2. Open the command palette and run `zed: install dev extension` (or open the Extensions page and click **Install Dev Extension**).
3. Select `editors/zed` from the Oxstyle checkout — the directory containing `extension.toml`.
4. Zed builds the extension and loads it as the dev extension `oxstyle-lsp`.

After changing the extension source, rebuild or reinstall it from the Extensions page. The dev installation compiles the extension itself, so no manual `.wasm` copy is needed.

To test the language server from the same checkout, build the binary and point the extension at it:

```sh
cargo build --locked --release --bin oxstyle
```

```json
{
  "lsp": {
    "oxstyle": {
      "binary": {
        "path": "/absolute/path/to/oxstyle/target/release/oxstyle"
      }
    }
  }
}
```

On Windows use `target\release\oxstyle.exe`. If `lsp.oxstyle.binary.path` is omitted, the extension uses `oxstyle` from the worktree `PATH`, then the matching GitHub release binary.

The language server is resolved in this order:

1. `lsp.oxstyle.binary.path`
2. `oxstyle` on the worktree `PATH`
3. The matching Oxstyle release binary downloaded from GitHub

Example settings:

```json
{
  "lsp": {
    "oxstyle": {
      "binary": {
        "path": "/absolute/path/to/oxstyle",
        "arguments": ["--lsp"],
        "env": {
          "OXSTYLE_LOG_LEVEL": "debug"
        }
      },
      "settings": {
        "validate": ["css", "postcss", "scss", "less", "sass"],
        "config": null,
        "configFile": "",
        "configBasedir": "",
        "customSyntax": "",
        "ignorePath": "",
        "ignoreDisables": false,
        "reportNeedlessDisables": false,
        "reportInvalidScopeDisables": false,
        "reportDescriptionlessDisables": false,
        "snippet": ["css", "postcss"],
        "codeAction": {
          "disableRuleComment": {
            "location": "separateLine"
          }
        },
        "rules": {
          "customizations": []
        }
      }
    }
  },
  "languages": {
    "SCSS": { "language_servers": ["oxstyle", "..."] },
    "LESS": { "language_servers": ["oxstyle", "..."] },
    "Sass": { "language_servers": ["oxstyle", "..."] }
  }
}
```

### Use the extension

1. Open a CSS, SCSS, Less or Sass file in a project. Configuration discovery reads `.oxstylerc.json`, `.oxstylerc.jsonc`, `oxstyle.config.ts`, `oxstyle.config.mts` and `.oxstyleignore`, or uses `lsp.oxstyle.settings.config` when supplied.
2. `css` and `postcss` are validated by default. For SCSS, Less and Sass, add them to `lsp.oxstyle.settings.validate` and add `oxstyle` to the matching `languages` entry as shown above.
3. Diagnostics include rule codes and documentation links. Quick fixes apply fixable problems or insert `oxstyle-disable` comments; existing `stylelint-disable*` comments are recognized too.
4. `source.fixAll.oxstyle` applies all auto-fixable problems when wired into a language formatter chain.

### Fix on save in Zed

Fix on save in Zed uses the `source.fixAll.oxstyle` code action:

```json
{
  "languages": {
    "CSS": {
      "formatter": [{ "code_action": "source.fixAll.oxstyle" }]
    }
  }
}
```

### Troubleshooting

Run `zed: open log` in Zed, or start Zed from a terminal with `zed --foreground`, and check that the configured server binary accepts `--lsp`. The extension's default arguments are `["--lsp"]`; a custom `binary.arguments` array replaces the default, so include `"--lsp"` in custom arguments.

## Neovim

The plugin requires Neovim 0.11 or newer because it uses `vim.lsp.config` and `vim.lsp.enable`. Add `editors/nvim` to your runtimepath, or unpack the `oxstyle-nvim-v<version>.tar.gz` release archive into a package directory.

With `lazy.nvim`:

```lua
{
  dir = '/path/to/oxstyle/editors/nvim',
  config = function()
    require('oxstyle').setup()
  end,
}
```

The server needs an `oxstyle` executable on `PATH`, or an explicit `cmd`:

```lua
require('oxstyle').setup({
  cmd = { '/absolute/path/to/oxstyle', '--lsp' },
  settings = {
    validate = { 'css', 'postcss', 'scss', 'less', 'sass', 'sugarss' },
    config = nil,
    configFile = '',
    configBasedir = '',
    customSyntax = '',
    ignorePath = '',
    ignoreDisables = false,
    reportNeedlessDisables = false,
    reportInvalidScopeDisables = false,
    reportDescriptionlessDisables = false,
    snippet = { 'css', 'postcss' },
    codeAction = {
      disableRuleComment = { location = 'separateLine' },
    },
    rules = { customizations = {} },
  },
})
```

The plugin enables CSS, SCSS, Less, Sass, PostCSS and SugarSS filetypes. It adds diagnostics, quick fixes, disable-comment actions, formatting, snippets and these commands:

- `:OxstyleFixAll` applies all auto-fixable problems through `source.fixAll.oxstyle`.
- `:OxstyleRestart` restarts Oxstyle language server clients.
- `:OxstyleLintWorkspace` lints workspace files.
- `:OxstyleClearProblems` clears diagnostics published by Oxstyle.

You can also configure Neovim's LSP client directly:

```lua
vim.lsp.config('oxstyle', {
  cmd = { 'oxstyle', '--lsp' },
  filetypes = { 'css', 'scss', 'less', 'sass', 'postcss', 'sugarss' },
})
vim.lsp.enable('oxstyle')
```

## Other editors

Start the language server over stdio:

```sh
oxstyle --lsp
```

The server implements the Stylelint language-server protocol surface: full document synchronization, push diagnostics, code actions (`quickfix` and `source.fixAll.oxstyle`), formatting, disable-comment completions, workspace folders, watched-file updates and workspace configuration. See [LSP config reference](/guide/lsp-config) for every setting and command.
