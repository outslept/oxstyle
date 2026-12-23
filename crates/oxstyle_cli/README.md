<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://oxstyle.vercel.app/logo-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="https://oxstyle.vercel.app/logo-light.svg">
    <img src="https://oxstyle.vercel.app/logo-light.svg" alt="Oxstyle" width="360">
  </picture>
</p>

# Oxstyle CLI

Command-line interface for [Oxstyle](https://github.com/outslept/oxstyle), a Stylelint-compatible
CSS, SCSS, Sass and Less linter written in Rust.

This crate builds the `oxstyle` binary. It parses options, runs linting and fixing through the
`oxstyle` crate, renders reports with `oxstyle_report`, maps outcomes to exit codes and dispatches
`--lsp` to `oxstyle_language_server`.

## Install

```sh
cargo install oxstyle_cli --bin oxstyle
```

From a repository checkout, use `cargo install --path crates/oxstyle_cli --bin oxstyle`. The npm
package `oxstyle` installs the same binary.

## Usage

```sh
oxstyle "src/**/*.css"
oxstyle src/styles --fix --formatter json
oxstyle --stdin --stdin-filename styles.scss
oxstyle --lsp
```

Exit codes are `0` for success, `1` for runtime failures, `2` for lint problems or an exceeded
warning limit, `64` for invalid command-line usage and `78` for configuration errors. See the
[CLI reference](https://oxstyle.vercel.app/guide/cli) for flags, formatters and behavior.

## Tests

```sh
cargo test --locked -p oxstyle_cli
```

## License

MIT
