# Oxstyle for Neovim

CSS, SCSS, Sass and Less linting for Neovim, powered by the native
[Oxstyle](https://github.com/outslept/oxstyle) language server.

See the [Editor setup](https://oxstyle.vercel.app/guide/editors) page for the shared settings
and other integrations.

Requires Neovim 0.11 or newer (uses `vim.lsp.config` and `vim.lsp.enable`).

## Features

- Inline diagnostics with rule codes and documentation links.
- Quick fixes, disable-comment code actions and generated `oxstyle-disable` / `oxstyle-enable`
  comments (`stylelint-disable` directives are also recognized).
- Fix all problems with `:OxstyleFixAll` or the `source.fixAll.oxstyle` code action.
- Document formatting and disable-comment completion snippets through the language server.
- Commands to restart the server, lint the workspace and clear problems.
- Configuration discovery using `.oxstylerc.json`, `.oxstylerc.jsonc`, `oxstyle.config.ts`,
  `oxstyle.config.mts` and `.oxstyleignore`.

## Installation

Add this plugin directory to Neovim's runtimepath with your plugin manager. For example, with
[lazy.nvim](https://github.com/folke/lazy.nvim):

```lua
{
  dir = '/path/to/oxstyle/editors/nvim',
  config = function()
    require('oxstyle').setup()
  end,
}
```

Alternatively, download `oxstyle-nvim-v<version>.tar.gz` from the
[Oxstyle releases](https://github.com/outslept/oxstyle/releases) and unpack `oxstyle.nvim` into a
Neovim package directory on `runtimepath`:

```sh
mkdir -p ~/.local/share/nvim/site/pack/oxstyle/start
tar -xzf oxstyle-nvim-v0.0.3.tar.gz -C ~/.local/share/nvim/site/pack/oxstyle/start
```

Then call `require('oxstyle').setup()` from your Neovim configuration. The extension needs an
`oxstyle` executable on `PATH`, or an explicit `cmd` in `setup()`:

```lua
require('oxstyle').setup({
  cmd = { '/absolute/path/to/oxstyle', '--lsp' },
})
```

## Setup and settings

Call `require('oxstyle').setup()` to register Oxstyle with Neovim's built-in LSP client and enable
it for CSS, SCSS, Less, Sass, PostCSS and SugarSS filetypes. Pass `settings` using the Oxstyle
language server fields directly:

```lua
require('oxstyle').setup({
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
      disableRuleComment = {
        location = 'separateLine',
      },
    },
    rules = {
      customizations = {},
    },
  },
})
```

Configuration files use `.oxstylerc.json`, `.oxstylerc.jsonc`, `oxstyle.config.ts` and
`oxstyle.config.mts`, plus `.oxstyleignore`. Directive comments use `oxstyle-disable*`;
existing `stylelint-disable*` comments are recognized too.

You can also use Neovim's built-in LSP configuration directly:

```lua
vim.lsp.config('oxstyle', {
  cmd = { 'oxstyle', '--lsp' },
  filetypes = { 'css', 'scss', 'less', 'sass', 'postcss', 'sugarss' },
})
vim.lsp.enable('oxstyle')
```

## Commands

- `:OxstyleFixAll` — apply all auto-fixable problems in the current buffer using the
  `source.fixAll.oxstyle` code action.
- `:OxstyleRestart` — restart Oxstyle language server clients.
- `:OxstyleLintWorkspace` — ask Oxstyle to lint all files in the workspace.
- `:OxstyleClearProblems` — clear diagnostics published by Oxstyle.

Formatting and code actions are also available through Neovim's standard LSP commands:

```lua
vim.lsp.buf.code_action()
vim.lsp.buf.format({ async = true })
```

## Development

Run the headless test suite from `editors/nvim`. It uses the checkout build at
`target/debug/oxstyle` (or set `OXSTYLE_BIN` to another executable):

```sh
nvim --headless -u NONE -l test/run.lua
```

See `:help oxstyle` after installation for the in-editor documentation.
