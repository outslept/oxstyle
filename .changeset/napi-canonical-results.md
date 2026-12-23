---
"oxstyle": patch
---

Serialize Stylelint-shaped `LinterResult`, `LintResult`, and `Warning` properties in canonical order directly from the Node binding, sort `ruleMetadata` by key, and type `parseErrors` as the empty tuple. Custom formatters now use a dedicated native lint path that skips report rendering instead of rewriting a JSON report, mixed source and test type assertions no longer rely on `@ts-expect-error`, and snapshot preparation no longer deletes a non-existent `_postcssResult` field.
