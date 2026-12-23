# oxstyle_report

Stylelint-compatible result model and report formatters for
[Oxstyle](https://github.com/outslept/oxstyle).

Documentation is at [oxstyle.vercel.app](https://oxstyle.vercel.app/).

This crate owns the shared `Report`, `LintResult`, `Warning` and metadata types and renders
the `agent`, `checkstyle`, `compact`, `github`, `gitlab`, `json`, `junit`, `sarif`, `string`,
`tap`, `unix` and `verbose` formatters. The Stylelint formatter output is byte-compatible with
Stylelint, including its terminal color, wrapping and path handling. The `agent`, `github`,
`gitlab`, `checkstyle`, `junit` and `sarif` formats are intended for coding agents, GitHub
Actions annotations, GitLab Code Quality reports and CI dashboards.

The CLI and Node-API formatter API build a `Report` from engine results and call
`Report::render` to produce the final output.

## Tests

```sh
cargo test --locked -p oxstyle_report
```
