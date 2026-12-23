<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://oxstyle.vercel.app/logo-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="https://oxstyle.vercel.app/logo-light.svg">
    <img src="https://oxstyle.vercel.app/logo-light.svg" alt="Oxstyle" width="360">
  </picture>
</p>

# Oxstyle for Neovim

CSS, SCSS, Sass and Less linting for Neovim, powered by the native Oxstyle language server. See [Editor setup](https://oxstyle.vercel.app/guide/editors) for shared settings and other integrations.

Requires Neovim 0.11 or newer because the plugin uses `vim.lsp.config` and `vim.lsp.enable`.

## Features

- Inline diagnostics with rule codes and documentation links.
- Quick fixes and actions that insert `oxstyle-disable` comments.
- Fix all auto-fixable problems with `:OxstyleFixAll` or `source.fixAll.oxstyle`.
- Document formatting and disable-comment completion snippets.
- Commands to restart the server, lint the workspace and clear problems.
- Configuration discovery using `.oxstylerc.json`, `.oxstylerc.jsonc`, `oxstyle.config.ts`, `oxstyle.config.mts` and `.oxstyleignore`. Directive comments also recognize `stylelint-disable*`.

## Install

Add `editors/nvim` to Neovim's runtimepath. With [lazy.nvim](https://github.com/folke/lazy.nvim):

```lua
{
  dir = '/path/to/oxstyle/editors/nvim',
  config = function()
    require('oxstyle').setup()
  end,
}
```

The release archive `oxstyle-nvim-v<version>.tar.gz` contains an `oxstyle.nvim` package you can unpack into a package directory on `runtimepath`.

The plugin needs an `oxstyle` executable on `PATH`, or `cmd` in `setup()`:

```lua
require('oxstyle').setup({
  cmd = { '/absolute/path/to/oxstyle', '--lsp' },
})
```

## Configure

`setup()` registers Oxstyle with Neovim's built-in LSP client for CSS, SCSS, Less, Sass, PostCSS and SugarSS. Pass language server settings through `settings`:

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
      disableRuleComment = { location = 'separateLine' },
    },
    rules = { customizations = {} },
  },
})
```

You can also configure the built-in client directly:

```lua
vim.lsp.config('oxstyle', {
  cmd = { 'oxstyle', '--lsp' },
  filetypes = { 'css', 'scss', 'less', 'sass', 'postcss', 'sugarss' },
})
vim.lsp.enable('oxstyle')
```

See [LSP config](https://oxstyle.vercel.app/guide/lsp-config) for all settings.

## Commands

- `:OxstyleFixAll` applies `source.fixAll.oxstyle` in the current buffer.
- `:OxstyleRestart` restarts Oxstyle language server clients.
- `:OxstyleLintWorkspace` lints all files in the workspace.
- `:OxstyleClearProblems` clears published diagnostics.

Formatting and code actions use Neovim's standard commands:

```lua
vim.lsp.buf.code_action()
vim.lsp.buf.format({ async = true })
```

## Development

Run the headless tests from `editors/nvim`:

```sh
nvim --headless -u NONE -l test/run.lua
```

The tests look for `target/debug/oxstyle` or `target/release/oxstyle` in the checkout, then `oxstyle` on `PATH`. Set `OXSTYLE_BIN` to use another executable. See `:help oxstyle` for the in-editor help.
