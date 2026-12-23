<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://oxstyle.vercel.app/logo-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="https://oxstyle.vercel.app/logo-light.svg">
    <img src="https://oxstyle.vercel.app/logo-light.svg" alt="Oxstyle" width="360">
  </picture>
</p>

# Oxstyle for Zed

CSS, SCSS, Sass and Less linting for [Zed](https://zed.dev), powered by the native Oxstyle language server. See [Editor setup](https://oxstyle.vercel.app/guide/editors) for shared settings and other integrations.

## Features

- Inline diagnostics with rule codes and documentation links.
- Quick fixes for fixable problems and actions that insert `oxstyle-disable` comments.
- Fix all auto-fixable problems on save with `source.fixAll.oxstyle`.
- Document formatting.
- Completion snippets for `oxstyle-disable*` comments.
- Configuration discovery using `.oxstylerc.json`, `.oxstylerc.jsonc`, `oxstyle.config.ts`, `oxstyle.config.mts` and `.oxstyleignore`. Directive comments also recognize `stylelint-disable*`.

## Install as a dev extension

The extension is not published in the Zed extension marketplace. Install it from `editors/zed`:

1. Install Rust via [rustup](https://rustup.rs). Zed compiles extensions with `wasm32-wasip2` and installs that target automatically when Rust is managed by `rustup`. You can also run:

   ```sh
   rustup target add wasm32-wasip2
   ```

2. Open the command palette and run `zed: install dev extension`, or open the Extensions page and click **Install Dev Extension**.
3. Select `editors/zed` inside the Oxstyle checkout. This directory contains `extension.toml`.
4. Zed builds the Rust extension and loads it as the dev extension `oxstyle-lsp`.

After changing `editors/zed/src/lib.rs`, rebuild or reinstall the dev extension from the Extensions page.

To use a locally built language server from the same checkout:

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

Without `lsp.oxstyle.binary.path`, the extension uses `oxstyle` from the worktree `PATH` or downloads the matching Oxstyle release.

## Configure

Settings live under `lsp.oxstyle.settings`. For example, enable SCSS, Less and Sass and fix on save:

```json
{
  "lsp": {
    "oxstyle": {
      "settings": {
        "validate": ["css", "postcss", "scss", "less", "sass"]
      }
    }
  },
  "languages": {
    "SCSS": { "language_servers": ["oxstyle", "..."] },
    "LESS": { "language_servers": ["oxstyle", "..."] },
    "Sass": { "language_servers": ["oxstyle", "..."] },
    "CSS": {
      "formatter": [{ "code_action": "source.fixAll.oxstyle" }]
    }
  }
}
```

By default `css` and `postcss` are validated. See [Editor setup](https://oxstyle.vercel.app/guide/editors) and [LSP config](https://oxstyle.vercel.app/guide/lsp-config) for all settings and commands.

If diagnostics do not appear, run `zed: open log` or start Zed with `zed --foreground`.

## Development

```sh
cd editors/zed
cargo test --locked
cargo clippy --locked --target wasm32-wasip2 -- -D warnings
cargo build --locked --release --target wasm32-wasip2
```

From the repository root, `just zed` runs the same test, lint and build steps. The release Wasm artifact is written to `target/wasm32-wasip2/release/oxstyle_zed.wasm`.

## License

MIT. See [`LICENSE`](LICENSE).
