---
title: Syntaxes & embedded styles
description: Supported stylesheet syntaxes, custom syntax overrides and embedded markup files
outline: deep
---

# Syntaxes & embedded styles

Oxstyle parses CSS, PostCSS, SCSS, Sass and Less directly. It also extracts styles from Vue, Svelte, Astro and HTML files and maps diagnostics and fixes back to the original file.

## Stylesheet extensions

The syntax is selected from the file extension, case-insensitively:

| Extension | Syntax |
| --- | --- |
| `.css`, `.pcss`, `.postcss` | CSS / PostCSS |
| `.scss` | SCSS |
| `.sass`, `.sss`, `.sugarss` | Sass |
| `.less` | Less |

All syntaxes are parsed by the same Rust parser without invoking PostCSS or preprocessor tools.

## Override the syntax

Use `--custom-syntax <NAME>` to parse every stylesheet with a specific built-in syntax:

```sh
npx oxstyle styles.txt --custom-syntax scss
```

Accepted names and aliases:

| Name / aliases | Syntax |
| --- | --- |
| `css`, `postcss`, `postcss-safe-parser` | CSS |
| `scss`, `postcss-scss` | SCSS |
| `sass`, `sugarss`, `postcss-sass` | Sass |
| `less`, `postcss-less` | Less |

The same built-in names are accepted by the Node API `customSyntax` option, the config `customSyntax` property and the LSP `customSyntax` setting. An unknown name is a usage error. The CLI and Node API `customSyntax` option take precedence over the config value.

JavaScript custom syntax modules are not loaded. A `customSyntax` key in a config file accepts only the built-in names above.

For embedded markup files, `--custom-syntax` sets the default syntax for `<style>` blocks without a `lang` attribute. A section's `lang` attribute still selects its own syntax.

## Embedded styles

Markup files support `<style>` blocks and inline `style` attributes:

| Extension | File kind |
| --- | --- |
| `.vue` | Vue single-file components |
| `.svelte` | Svelte components |
| `.astro` | Astro components |
| `.html`, `.htm`, `.xhtml` | HTML documents |

Each non-empty `<style>` block is linted as its own stylesheet. Line and column diagnostics are mapped back to positions in the original markup file, and fixes are applied to the whole file without disturbing surrounding markup.

### `<style lang>`

A `<style>` block can choose its syntax with `lang` (case-insensitive, surrounding whitespace ignored):

| `lang` value | Syntax |
| --- | --- |
| `css`, `postcss`, `pcss` | CSS |
| `scss` | SCSS |
| `sass` | Sass |
| `less` | Less |

A block without `lang` uses the file default (CSS, unless overridden by `--custom-syntax`). Blocks with an unsupported `lang` (for example `stylus`) are skipped rather than linted as CSS.

### Supported markup details

- `<style src="...">` blocks are skipped; Oxstyle does not read external styles from `src`.
- Self-closing `<style />` tags, empty blocks and whitespace-only blocks are skipped.
- `<script>` bodies and HTML comments are ignored while scanning for styles, so strings or comments containing `<style>` are not treated as sections.
- Astro frontmatter before the first `---` fence is skipped.
- Inline `style="..."` attribute values are linted as inline CSS. Template expressions such as `{{ value }}` are masked while parsing so positions still match the original attribute.
- One-line `<style>...</style>` blocks report positions on the markup line.

## Fixing embedded styles

`--fix` applies fixes to extracted `<style>` sections and writes the updated markup back to disk. Remaining warnings are recomputed against the fixed sections, and `--compute-edit-info` ranges are in whole-file UTF-16 code-unit coordinates. Inline `style` attribute values are currently fixed only with `--fix=lax`; strict mode treats the root declaration list as a recoverable parse error and leaves the file untouched.

```sh
npx oxstyle "src/**/*.vue" --fix
```

As with standalone stylesheets, strict mode skips files with syntax errors; lax mode recovers and fixes files with syntax errors. See [Automatic fixes](/guide/automatic-fixes).

## Parse errors and fallbacks

- Syntax errors are reported as warnings with rule `CssSyntaxError` and severity `error`.
- For constructs PostCSS accepts but the underlying parser rejects, Oxstyle retries with a same-length sanitized copy so warnings and fixes still use original source positions.
- On a fatal parse error, tree-based rules do not run. Rules that scan the raw text can still report against the source, in addition to the `CssSyntaxError` warning.
- Fixes are rolled back if a pass would introduce a fatal parse error or increase the number of syntax errors.

## Unsupported syntaxes

- Outside these extensions, pass `--custom-syntax` for in-memory or renamed stylesheets.
- CSS-in-JS templates, YAML configs, JavaScript custom syntax packages and Stylelint processors are not supported.
- If a project relies on a custom PostCSS syntax module that has no built-in equivalent, keep that file on Stylelint or add it to the ignore list for Oxstyle.
