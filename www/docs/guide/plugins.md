---
title: Built-in plugins
description: Stylelint rule packs compiled into Oxstyle
outline: deep
---

# Built-in plugins

Oxstyle includes the rule namespaces teams normally install as Stylelint plugins. They are compiled into the binary and need no JavaScript dependencies at lint time.

## Included rule packs

| Namespace | Rules | Source |
| --- | ---: | --- |
| Standard | 153 | Stylelint core rules |
| `scss/` | 71 | `stylelint-scss` |
| `@stylistic/` | 86 | `@stylistic/stylelint-plugin` |
| `less/` | 6 | `stylelint-less` |
| `order/` | 4 | `stylelint-order` |

Rule names match the upstream plugins. Browse the full list, grouped by namespace, in the [rules reference](/rules/).

## Configuring plugin rules

Use plugin rule names like standard rules:

```json
{
  "extends": ["stylelint-config-standard"],
  "rules": {
    "scss/dollar-variable-pattern": "^[a-z][a-zA-Z0-9]+$",
    "order/properties-order": ["position", "display", "margin", "padding"],
    "@stylistic/declaration-colon-space-after": "always"
  }
}
```

The `plugins` field accepts the built-in plugin names in all common path forms:

- `stylelint-order`
- `stylelint-scss`
- `stylelint-less`
- `@stylistic/stylelint-plugin`

Including `node_modules/...` path variants or `index.js` suffixes for those packages is also accepted. They are already compiled in, so these entries are accepted for compatibility and not loaded at runtime.

## What is not supported

JavaScript plugins are not executed. Any other entry in `plugins` produces a warning and is ignored. The same applies to JavaScript custom syntax modules and Stylelint processors.

If your config depends on a third-party JavaScript plugin, keep that rule in Stylelint or run both linters while you replace the plugin with built-in rules. There is no plugin API for adding new rules to Oxstyle at runtime.

## Presets

Built-in presets include:

- `stylelint-config-recommended`
- `stylelint-config-standard`
- `stylelint-config-modern`
- `stylelint-config-recommended-scss` and `stylelint-config-standard-scss`
- `stylelint-config-recommended-less` and `stylelint-config-standard-less`

See [Configuration](/guide/configuration) for `extends` behaviour and the [rules reference](/rules/) for every rule option.
