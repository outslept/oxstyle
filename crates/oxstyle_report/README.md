# oxstyle_report

Stylelint-compatible result model and report formatters for
[oxstyle](https://github.com/outslept/oxstyle).

This crate owns the shared `Report`, `LintResult`, `Warning` and metadata types and renders
the six built-in Stylelint formatters: `compact`, `json`, `string`, `tap`, `unix` and
`verbose`. Formatter output is byte-compatible with Stylelint, including its terminal color,
wrapping and path handling.

The CLI and Node-API formatter API build a `Report` from engine results and call
`Report::render` or `render` to produce the final output.

## Tests

```sh
cargo test --locked -p oxstyle_report
```
