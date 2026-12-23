# Oxstyle for Zed

CSS, SCSS, Sass and Less linting for [Zed](https://zed.dev), powered by the native
[Oxstyle](https://github.com/outslept/oxstyle) language server.

See the [Editor setup](https://oxstyle.vercel.app/guide/editors) page for the shared settings
and other integrations.

## Features

- Inline diagnostics with rule codes and documentation links.
- Quick fixes for auto-fixable problems and generated `oxstyle-disable` / `oxstyle-enable`
  comments (`stylelint-disable` directives are also recognized).
- Fix all problems on save with the `source.fixAll.oxstyle` code action.
- Document formatting through the Oxstyle formatter service.
- Completion snippets for `oxstyle-disable*` comments.
- Configuration discovery using `.oxstylerc.json`, `.oxstylerc.jsonc`, `oxstyle.config.ts`,
  `oxstyle.config.mts` and `.oxstyleignore`.

## Installation

The extension is not published in the Zed extension marketplace yet. Install it from this
checkout as a dev extension:

1. Install Rust via [rustup](https://rustup.rs). Zed compiles extensions with the
   `wasm32-wasip2` target and installs that target automatically when Rust is managed by
   `rustup`. You can also install it yourself:

   ```sh
   rustup target add wasm32-wasip2
   ```

2. Open the command palette and run `zed: install dev extension` (or open the Extensions page
   and click **Install Dev Extension**).

3. Select this directory: `editors/zed` inside the Oxstyle checkout. It must be the directory
   containing `extension.toml`.

4. Zed builds the Rust extension to WebAssembly and loads it as the dev extension
   `oxstyle-lsp`.

After changing `editors/zed/src/lib.rs`, rebuild or reinstall the dev extension from the
Extensions page (or run `zed: install dev extension` again).

For the language server itself, use a locally built binary so you are testing the matching
Oxstyle revision:

```sh
# from the repository root
cargo build --locked --release --bin oxstyle
```

Then point the extension at the built executable in Zed settings:

```json
{
  "lsp": {
    "oxstyle": {
      "binary": {
        "path": "C:/path/to/oxstyle/target/release/oxstyle.exe"
      }
    }
  }
}
```

Use `target/release/oxstyle` on macOS and Linux. If `lsp.oxstyle.binary.path` is not set, the
extension falls back to `oxstyle` on the worktree `PATH`, then to the matching GitHub release
binary.

## Language server

The extension resolves the Oxstyle language server in this order:

1. The explicit `lsp.oxstyle.binary.path` setting.
2. An `oxstyle` binary found on the worktree `PATH` (including a workspace-installed npm
   package's bin directory when present on `PATH`).
3. The latest Oxstyle release binary downloaded from GitHub for the current platform.

The managed download uses the release archives published at
[`outslept/oxstyle` releases](https://github.com/outslept/oxstyle/releases). Prebuilt binaries are
available for macOS, Linux and Windows on x86_64 and aarch64.

Local binaries communicate with Zed over stdio using `--lsp`. You can pass custom arguments or
environment variables with `binary.arguments` and `binary.env`:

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
      }
    }
  }
}
```

## Configuration

Settings under `lsp.oxstyle.settings` use the same fields as the Oxstyle language server. The
default `validate` list enables `css` and `postcss`; add `scss`, `less`, or `sass` to lint those
languages too:

```json
{
  "lsp": {
    "oxstyle": {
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
  }
}
```

Configuration files use `.oxstylerc.json`, `.oxstylerc.jsonc`, `oxstyle.config.ts` and
`oxstyle.config.mts`, plus `.oxstyleignore`. Disable comments use `oxstyle-disable*`; existing
`stylelint-disable*` comments are recognized too.

### Linting SCSS, Less and Sass

Add the language identifiers to `validate` and the extension's language server to the language
settings in Zed:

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
    "SCSS": {
      "language_servers": ["oxstyle", "..."]
    },
    "LESS": {
      "language_servers": ["oxstyle", "..."]
    },
    "Sass": {
      "language_servers": ["oxstyle", "..."]
    }
  }
}
```

### Fix on save

Enable the Oxstyle fix-all code action in your language formatter chain:

```json
{
  "languages": {
    "CSS": {
      "formatter": [
        { "code_action": "source.fixAll.oxstyle" }
      ]
    }
  }
}
```

## Release metadata

The extension is not published in the Zed extension marketplace; it is installed from this
checkout as a dev extension. Its metadata uses the ID `oxstyle-lsp` (language-server
extensions use an `-lsp` suffix in the Zed registry when published). This directory is the
extension root inside the Oxstyle repository, so a future `zed-industries/extensions` entry
can point at the repository submodule with `path = "editors/zed"`. Each Oxstyle GitHub Release
also attaches a prebuilt `oxstyle-zed-v<version>.tar.gz` archive containing `extension.toml`
and `oxstyle_zed.wasm`. The extension code is MIT-licensed; see [`LICENSE`](LICENSE). The
version and `CHANGELOG.md` are generated from `napi/CHANGELOG.md` by the release version
script; do not update them manually.

## Usage guide

1. Open a CSS, SCSS, Less or Sass file in a project. Oxstyle discovers
   `.oxstylerc.json`, `.oxstylerc.jsonc`, `oxstyle.config.ts`, `oxstyle.config.mts` and
   `.oxstyleignore` from the worktree, or uses `lsp.oxstyle.settings.config` when an inline
   config is supplied.
2. By default `css` and `postcss` are validated. Add `scss`, `less` or `sass` to
   `lsp.oxstyle.settings.validate` and add `oxstyle` to the corresponding language server list:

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
       "Sass": { "language_servers": ["oxstyle", "..."] }
     }
   }
   ```

3. Diagnostics appear inline with rule codes and documentation links. Use the quick-fix menu to
   apply fixable problems or insert an `oxstyle-disable` comment. Existing `stylelint-disable*`
   comments are recognized too.
4. To fix all auto-fixable problems on save, add the `source.fixAll.oxstyle` code action to a
   language formatter chain:

   ```json
   {
     "languages": {
       "CSS": {
         "formatter": [{ "code_action": "source.fixAll.oxstyle" }]
       }
     }
   }
   ```

5. If diagnostics do not appear, run `zed: open log` or start Zed from a terminal with
   `zed --foreground` and check that the configured binary accepts `--lsp`. The extension
   default arguments are `["--lsp"]`; a custom `binary.arguments` array replaces that default,
   so include `"--lsp"` in any custom arguments.

## Development

The Zed dev extension build compiles the extension from source; you do not have to copy a
`.wasm` file into `editors/zed` for **Install Dev Extension**. The manual build is useful for
checking the release artifact and running tests:

```sh
cd editors/zed
cargo test --locked
cargo clippy --locked --target wasm32-wasip2 -- -D warnings
cargo build --locked --release --target wasm32-wasip2
```

The release Wasm artifact is written to `target/wasm32-wasip2/release/oxstyle_zed.wasm`.
From the repository root, `just zed` runs the same test, lint and build steps. For a local
end-to-end test, install `editors/zed` as a dev extension and set
`lsp.oxstyle.binary.path` to `target/release/oxstyle` (`oxstyle.exe` on Windows) built from the
same checkout.
