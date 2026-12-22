---
title: Ignore files
description: Control which files Oxstyle discovers with ignore files, config patterns and CLI options
outline: deep
---

# Ignore files

Oxstyle skips ignored files before linting. Patterns can come from an ignore file, `ignoreFiles` in a config, default ignores for dependency directories and `!` exclusions on the command line.

## Which files are linted

Pass files, directories or quoted globs on the command line:

```sh
npx oxstyle src/styles.css
npx oxstyle src
npx oxstyle "src/**/*.{css,scss,less}"
```

A directory is walked recursively and filtered by extension. A glob or explicit file is taken as written; an explicit file with an unknown extension is linted as CSS.

Directory walks discover these file types:

| Extensions | Syntax |
| --- | --- |
| `.css`, `.pcss`, `.postcss` | CSS / PostCSS |
| `.scss` | SCSS |
| `.sass`, `.sss`, `.sugarss` | Sass |
| `.less` | Less |
| `.vue`, `.svelte`, `.astro`, `.html`, `.htm`, `.xhtml` | Embedded `<style>` blocks |

See [Syntaxes & embedded styles](/guide/syntaxes) for how each file type is parsed.

Prefix a path or glob with `!` to exclude it:

```sh
npx oxstyle src "!src/generated/**"
```

If no files match, Oxstyle exits with code `1`. Pass `--allow-empty-input` to succeed instead.

## Ignore files

Create `.oxstyleignore` in the working directory using gitignore syntax:

```text
dist/
build/
coverage/
**/*.min.css
```

As a compatibility fallback, Oxstyle reads `.stylelintignore` when `.oxstyleignore` does not exist. If both exist, `.oxstyleignore` wins.

Use `-i, --ignore-path <PATH>` to replace `.oxstyleignore` and `.stylelintignore` with one or more explicit ignore files:

```sh
npx oxstyle "**/*.css" --ignore-path config/oxstyle.ignore
```

Ignore file paths and patterns are resolved relative to the working directory. `--ignore-path` is repeatable.

## Extra ignore patterns

`--ignore-pattern <GLOB>` adds gitignore-style patterns for the current run without editing an ignore file. It is repeatable:

```sh
npx oxstyle "**/*.css" --ignore-pattern "**/*.generated.css" --ignore-pattern vendor/
```

## Config `ignoreFiles`

`ignoreFiles` in a config file accepts a glob or a list of globs. Patterns are relative to the config file's directory (or `--config-basedir` when set), and apply only to files resolved by that config:

```json
{
  "ignoreFiles": ["dist/**", "**/*.min.css", "vendor/**"]
}
```

In a project with [nested configs](/guide/nested-configs), each config's `ignoreFiles` applies to files that resolve to that config. Files matched by the effective config's `ignoreFiles` are skipped.

For stdin input, `--stdin-filename` lets run-wide ignores and the effective config's `ignoreFiles` apply as if that path were a file:

```sh
cat dist/a.css | npx oxstyle --stdin --stdin-filename dist/a.css
```

## Default ignores

Directory walks skip:

- `.git` directories
- `node_modules` directories

Pass `--disable-default-ignores` to walk into `node_modules`; `.git` is still skipped. In the Node API the equivalent option is `disableDefaultIgnores: true`. In the LSP, `oxstyle --lsp --disable-default-ignores` sets the same behavior for the server process.

## Precedence

For one run, ignore rules apply in this order:

1. **Default ignores:** `.git` and, unless disabled, `node_modules`.
2. **Run-wide ignore files and patterns:** `.oxstyleignore` (or `.stylelintignore` fallback) or `--ignore-path` files, plus `--ignore-pattern` entries.
3. **Command-line exclusions:** `!glob` path arguments.
4. **Config `ignoreFiles`:** applied by the config that resolves for the file.

Files skipped by the first three layers never enter config lookup. Config `ignoreFiles` runs after a file has resolved to its config.
