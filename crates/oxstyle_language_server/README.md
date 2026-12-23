<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://oxstyle.vercel.app/logo-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="https://oxstyle.vercel.app/logo-light.svg">
    <img src="https://oxstyle.vercel.app/logo-light.svg" alt="Oxstyle" width="360">
  </picture>
</p>

# Oxstyle language server

[Language Server Protocol](https://microsoft.github.io/language-server-protocol/) server for
[Oxstyle](https://github.com/outslept/oxstyle), a Stylelint-compatible CSS, SCSS, Sass and Less
linter written in Rust. The `oxstyle --lsp` command starts it, and it powers the VS Code, Zed and
Neovim integrations.

## Features

- Diagnostics pushed through `textDocument/publishDiagnostics`, with rule codes, documentation
  links and configurable severities.
- Quick fixes, disable-comment actions and the `source.fixAll.oxstyle` code action.
- Document formatting through `textDocument/formatting` for indentation, trailing whitespace and
  final newline.
- Disable-comment completions for `oxstyle-disable-line`, `oxstyle-disable-next-line` and
  `oxstyle-disable`.
- Workspace commands `oxstyle.applyAutoFix`, `oxstyle.openRuleDoc`, `oxstyle.lintFiles` and
  `oxstyle.clearAllProblems`.
- Settings in the `oxstyle` section, including `run`, `validate`, `snippet`, `config`,
  `configFile`, `customSyntax`, ignore and disable-report options, `rules.customizations` and
  `lintFiles.glob`.
- Configuration discovery using `.oxstylerc.json`, `.oxstylerc.jsonc`, `oxstyle.config.ts`,
  `oxstyle.config.mts` and `.oxstyleignore`. Disable comments accept `oxstyle-disable*` and
  `stylelint-disable*`.

## Library entry points

- `Options` configures the initial workspace root, explicit configuration paths and command-line
  lint flags.
- `run_stdio(options)` runs the server over stdin/stdout on a fresh Tokio runtime.

`oxstyle --lsp` builds `Options` from its command line and calls `run_stdio`.

## Documentation

See [LSP config](https://oxstyle.vercel.app/guide/lsp-config) for settings, commands and formatting
behavior, and [Editor setup](https://oxstyle.vercel.app/guide/editors) for the VS Code, Zed and
Neovim integrations.

## Tests

```sh
cargo test --locked -p oxstyle_language_server
```

## License

MIT
