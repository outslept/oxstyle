---
title: Quickstart
description: Install Oxstyle, lint a first stylesheet and set up common workflows
outline: deep
---

# Quickstart

This page takes one stylesheet from a lint error to a fixed file and lists the commands most projects add next.

## Install

Add Oxstyle as a dev dependency:

```sh
npm install --save-dev oxstyle
```

```sh
pnpm add -D oxstyle
```

```sh
yarn add -D oxstyle
```

```sh
bun add -D oxstyle
```

The package installs the `oxstyle` binary and the Node API. You can also install the standalone CLI from a checkout with Cargo:

```sh
cargo install --path crates/oxstyle_cli --bin oxstyle
```

Add scripts to `package.json`:

```json
{
  "scripts": {
    "lint": "oxstyle \"**/*.{css,scss,less}\"",
    "lint:fix": "oxstyle \"**/*.{css,scss,less}\" --fix"
  }
}
```

## Lint your first file

Create `styles.css`:

```css
a { color: red; color: blue; }
```

Run Oxstyle:

```sh
npx oxstyle styles.css
```

No config is required. Oxstyle uses the built-in `recommended` preset and reports on stderr:

```text
styles.css
  1:5  ✖  Duplicate property "color"  declaration-block-no-duplicate-properties

✖ 1 problem (1 error, 0 warnings)
  1 error potentially fixable with the "--fix" option.
```

The command exits with code `2`. Apply the safe fix:

```sh
npx oxstyle styles.css --fix
```

The file becomes:

```css
a { color: blue; }
```

Running the command again exits with code `0`. The report goes to stderr, so tools reading stdout stay clean. With `--stdin --fix`, stdout contains only the fixed stylesheet.

A discovered config replaces the built-in presets completely. To start from Stylelint's standard preset, create `.oxstylerc.json`:

```json
{
  "extends": ["stylelint-config-standard"],
  "rules": {
    "color-hex-length": "short"
  }
}
```

For a typed TypeScript config, use `oxstyle.config.ts`:

```ts
import { defineConfig } from "oxstyle";

export default defineConfig({
  extends: ["stylelint-config-standard"],
  rules: {
    "color-hex-length": "short",
  },
});
```

See [Configuration](/guide/configuration) for discovery rules, presets and overrides.

## Common workflows

### Fix problems

Apply safe fixes to a tree:

```sh
npx oxstyle "src/**/*.{css,scss,less}" --fix
```

`--fix` defaults to `strict`, which skips files with syntax errors. Use `--fix=lax` to fix files with recoverable parse errors; fatal errors still remain untouched. See [Automatic fixes](/guide/automatic-fixes).

### Read problems as JSON

```sh
npx oxstyle "src/**/*.css" --formatter json
```

Add `--compute-edit-info` to include fix ranges and replacement text on fixable warnings. See [Output formats](/guide/output-formats).

### Lint stdin

```sh
cat styles.css | npx oxstyle --stdin --stdin-filename styles.css --formatter json
```

`--stdin-filename` selects syntax detection and config lookup for the virtual file. Write fixed code back to stdout with:

```sh
npx oxstyle --stdin --stdin-filename styles.css --fix < styles.css > styles.fixed.css
```

### Ignore generated files

Create `.oxstyleignore` using gitignore-style patterns:

```text
dist/
build/
**/*.min.css
```

See [Ignore files](/guide/ignore-files) for automatic ignores, config `ignoreFiles` and command-line patterns.

### Inspect the effective config

Print the config that applies to one file, including resolved presets and overrides:

```sh
npx oxstyle --print-config src/styles.css
```

### Fail CI reliably

```sh
npx oxstyle "**/*.css" --max-warnings 0
```

Warning-severity problems alone exit with code `0` unless `--max-warnings` is set. `--max-warnings 0` makes the run exit with code `2` for any warning-severity problem as well as errors. Use `--quiet` to omit warning-severity problems from the report and exit status entirely. See [CI & other setup](/guide/ci).

## Next steps

- [Configuration](/guide/configuration)
- [Editor setup](/guide/editors)
- [Coding agents](/guide/coding-agents)
- [From Stylelint](/guide/migration-from-stylelint)
- [CLI reference](/guide/cli)
