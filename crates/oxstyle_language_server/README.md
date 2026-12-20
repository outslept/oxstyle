# oxstyle_language_server

Stylelint-compatible language server library for [oxstyle](https://github.com/outslept/oxstyle).

The server is used by the CLI's `--lsp` mode and the native editor integrations. It exposes
settings, commands and code-action kinds under the `oxstyle` namespace, publishes diagnostics
with source `oxstyle`, and provides quick fixes, disable-comment actions and completions,
document formatting and workspace linting.

## Library entry points

- `Options` holds the initial workspace root, configuration paths and lint flags.
- `run_stdio(options)` starts the server over stdin/stdout on a new Tokio runtime.
- `run_server(options)` awaits the server from an existing async runtime.

## Tests

```sh
cargo test --locked -p oxstyle_language_server
```

See the [repository README](https://github.com/outslept/oxstyle#editor-integration) for the
editor integration overview and links to the VS Code, Zed and Neovim extension READMEs.
