<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://oxstyle.vercel.app/logo-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="https://oxstyle.vercel.app/logo-light.svg">
    <img src="https://oxstyle.vercel.app/logo-light.svg" alt="Oxstyle" width="360">
  </picture>
</p>

# Oxstyle

CSS, SCSS, Sass and Less linter with Stylelint-compatible rules.

This crate provides the lint engine, configuration loading, file discovery,
suppressions and caching used by the CLI, language server and Node API.

- 320 built-in rules following Stylelint 18.2.0 options, warning text and fixes.
- Configuration discovery for `.oxstylerc.json`, `.oxstylerc.jsonc`,
  `oxstyle.config.ts` and `oxstyle.config.mts`.
- Strict fixing, plus lax recovery for files with syntax errors.
- `lint_source`, `lint_file`, `lint_files` and the `run` pipeline for file sets and caches.

## Install

```sh
cargo add oxstyle
```

## Documentation

See [oxstyle.vercel.app](https://oxstyle.vercel.app/) for configuration, CLI and Node API
guides, and [docs.rs/oxstyle](https://docs.rs/oxstyle) for the Rust API.

## License

MIT
