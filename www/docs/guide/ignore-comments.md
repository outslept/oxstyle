---
title: Inline ignore comments
description: Disable rules for a line, a range or a whole file with Oxstyle disable comments
outline: deep
---

# Inline ignore comments

Use configuration comments inside a stylesheet to suppress reports for specific rules, lines or sections. Oxstyle accepts `oxstyle-disable*` comments and Stylelint-compatible `stylelint-disable*` comments by default.

## Disable directives

Comments support four directives:

| Comment | Effect |
| --- | --- |
| `oxstyle-disable` | Disable the listed rules (or all rules when none are listed) from this point on. |
| `oxstyle-enable` | Re-enable the listed rules, or all rules when none are listed. |
| `oxstyle-disable-line` | Disable the listed rules on the line containing the comment. |
| `oxstyle-disable-next-line` | Disable the listed rules on the line after the comment. |

A comment can list one or more rule names separated by commas. Without rule names, it applies to every rule.

```css
/* oxstyle-disable-next-line block-no-empty -- placeholder until layout is final */
.empty {}

/* oxstyle-disable color-named */
a {
  color: red;
}
/* oxstyle-enable color-named */
```

Line comments work in preprocessor syntaxes:

```scss
// oxstyle-disable-next-line scss/dollar-variable-pattern -- design token
$BrandColor: #0af;
```

## Stylelint-compatible comments

The `stylelint-` prefix is accepted everywhere the `oxstyle-` prefix is accepted:

```css
/* stylelint-disable-next-line block-no-empty */
.empty {}
```

This lets existing Stylelint stylesheets keep their suppressions without edits. Both `oxstyle-disable*` and `stylelint-disable*` forms work in the same file.

## Descriptions

Add a `--` description after the directive and rule list:

```css
/* oxstyle-disable-next-line color-no-hex -- legacy theme value */
a {
  color: #ffffff;
}
```

Descriptions document why a suppression exists and can be enforced with `reportDescriptionlessDisables`.

## Configure the directive prefix

The `configurationComment` option changes the prefix used for configuration comments. Setting it replaces both `oxstyle` and `stylelint` as accepted prefixes; it does not add a third prefix:

```json
{
  "configurationComment": "lint"
}
```

Files then use `/* lint-disable */`, `/* lint-disable-next-line ... */`, `/* lint-enable */` and `/* lint-disable-line ... */`.

## Options

These linter options control how directives are interpreted and reported. They can be set in a config file, on the CLI or through the Node API.

| Option | CLI flag | Default | Behavior |
| --- | --- | --- | --- |
| `ignoreDisables` | `--ignore-disables` | `false` | Ignore disable comments and report the problems they suppress. |
| `reportNeedlessDisables` | `--report-needless-disables` | off | Report disable comments that suppress no problems. |
| `reportInvalidScopeDisables` | `--report-invalid-scope-disables` | off | Report disable comments for rules not listed in the effective config. |
| `reportDescriptionlessDisables` | `--report-descriptionless-disables` | off | Report disable comments without a `-- description`. |
| `reportUnscopedDisables` | `--report-unscoped-disables` | off | Report disable comments that are not scoped to at least one rule. |

The config-file forms are more flexible than the CLI flags. Each `report*` option accepts a boolean, an options object, or a tuple with both:

```json
{
  "reportNeedlessDisables": true,
  "reportDescriptionlessDisables": {
    "severity": "warning"
  },
  "reportUnscopedDisables": [true, { "severity": "warning" }]
}
```

Options objects accept `except` (rule names or patterns) and `severity` (`"error"` or `"warning"`). With reporting enabled, `except` excludes the matching rules from the report:

```json
{
  "reportNeedlessDisables": {
    "except": ["comment-no-empty"],
    "severity": "warning"
  }
}
```

The inverted form `[false, { except: [...] }]` enables reporting only for the rules matched by `except`.

The `report*Disables` options are also available on `LinterOptions` in the Node API and as LSP settings.

## Per-rule disable reporting

The universal secondary option `reportDisables` reports disable comments that suppress a specific rule. It is useful when one rule should not be silenced without being noticed:

```json
{
  "rules": {
    "color-no-hex": [true, { "reportDisables": true }]
  }
}
```

A comment that names a rule configured with `reportDisables` is reported as a problem even if it does not suppress a warning. Blanket disable comments that name no rule are not reported by this option.

## Interaction with fixes

- A warning suppressed by a disable comment is not reported and does not contribute a fix from `--fix`.
- Disable comments are recognized in embedded `<style>` blocks in Vue, Svelte, Astro and HTML files.
- Directives must be in a valid order. If a directive is out of order (for example enabling a rule that is not disabled, or disabling a rule twice), Oxstyle currently drops all disable directives in that file instead of reporting a syntax error; this differs from Stylelint.
- A custom `configurationComment` replaces the built-in `oxstyle` and `stylelint` prefixes, so files using a custom prefix must update their comments.

## When to use a config override instead

Disable comments are tied to a file and should stay local. If a whole directory or file pattern needs different rules, use [config `overrides`](/guide/configuration) or [nested configs](/guide/nested-configs) so the behavior lives in configuration instead of comments.
