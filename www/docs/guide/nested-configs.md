---
title: Nested configs
description: How Oxstyle resolves different configuration files across a project tree
outline: deep
---

# Nested configs

Oxstyle resolves configuration per file. A monorepo can use a root config for most packages and a different config inside one package, and each linted file gets the config closest to it.

## How resolution works

For a file in `packages/ui/src/button.css`, Oxstyle:

1. Uses `--config` if one was passed.
2. Otherwise walks up from `packages/ui/src/` looking for `.oxstylerc.json`, `.oxstylerc.jsonc`, `oxstyle.config.ts` or `oxstyle.config.mts`.
3. Within a directory, checks those names in that order.
4. Uses the first config it finds. If none is found above the file, Oxstyle falls back to the config discovered from the working directory, then to the built-in recommended preset.

The nested file replaces the parent config for files below its directory. Use `extends` if a nested config should build on the root one.

Only discovered names are used. `.stylelintrc*`, `stylelint.config.*` and `package.json` fields are ignored. Passing an unsupported format such as YAML with `--config` fails with exit code `78`.

## Example

```text
repo/
├── .oxstylerc.json
└── packages/
    └── ui/
        └── .oxstylerc.json
```

Root config:

```json
{
  "extends": ["stylelint-config-standard"],
  "rules": {
    "color-hex-length": "short"
  }
}
```

`packages/ui/.oxstylerc.json` reuses the root config and changes one rule:

```json
{
  "extends": ["../../.oxstylerc.json"],
  "rules": {
    "color-hex-length": "long"
  }
}
```

Files under `packages/ui/` use the nested config. Other files in the repository use the root config. Relative paths in `extends`, `ignoreFiles` and `referenceFiles` resolve against the config that declares them, or against `--config-basedir` when supplied; `overrides[].files` resolves against that config's directory. In a single config file that directory is the file's own directory.

When configs are inherited with `extends`, relative `ignoreFiles` and `referenceFiles` paths are rebased so they still refer to the same files relative to the extending config. `overrides[].files` globs from an extended config are matched against the root config's directory, matching Stylelint.

## Paths inside nested configs

- `ignoreFiles` and `overrides[].files` in a config file are relative to that config's directory.
- `extends` paths resolve relative to the config directory; package names resolve through ancestor `node_modules` directories of the config or working directory.
- A nested config that extends a root file can use relative paths from the nested file's location.
- `--config path/to/config.json` applies that file to every input and disables discovery.
- `--config-basedir <dir>` changes the base directory used for relative paths in the config.

## Inspecting what applies

Use `--print-config` with one file path to see the merged config for that file:

```sh
npx oxstyle --print-config packages/ui/src/button.css
```

## When to use overrides instead

If one config file is easier to maintain, use `overrides` inside it instead of creating nested files:

```json
{
  "extends": ["stylelint-config-standard"],
  "overrides": [
    {
      "files": ["packages/ui/**/*.css"],
      "rules": {
        "color-hex-length": "long"
      }
    }
  ]
}
```

`overrides` is per glob in the same config; nested configs are separate files in the tree with their own discovery, extends and ignore rules.
