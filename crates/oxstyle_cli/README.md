# oxstyle_cli

Command-line interface for [oxstyle](https://github.com/outslept/oxstyle), a drop-in
Stylelint replacement written in Rust.

This crate owns the `oxstyle` binary: it wires command-line options into the lint workflow,
writes reports, maps outcomes to exit codes and dispatches `--lsp` to the language server.
The lint engine lives in the `oxstyle` crate and report rendering lives in `oxstyle_report`.

## Build and install

From the repository root:

```sh
cargo build --locked -p oxstyle_cli
cargo install --path crates/oxstyle_cli --bin oxstyle
```

## Usage

```sh
oxstyle "src/**/*.css"
oxstyle src/styles --fix --formatter json
oxstyle --stdin --stdin-filename styles.scss
oxstyle --lsp
```

Exit codes are `0` for success, `1` for runtime failures, `2` for lint problems or an
exceeded warning limit, `64` for invalid command-line usage and `78` for configuration errors.
See the [repository README](https://github.com/outslept/oxstyle#command-line-reference) for the
full flag reference and behavior.

## Tests

```sh
cargo test --locked -p oxstyle_cli
```
