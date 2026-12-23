---
"oxstyle": minor
---

Wire the remaining declared options into the lint run. `globbyOptions` now controls input glob matching (brace expansion, case sensitivity, dot files, extglob, symbolic links and ignore globs), with the matching `--globby-options` CLI flag. Experimental suppressions (`suppressAll`, `suppressRule`, `suppressLocation`) now create, apply and prune `oxstyle-suppressions.json` files through the Node API and `--suppress[=<rule>]` / `--suppress-location` CLI flags. Config files now accept built-in `customSyntax` values at the root and in overrides, apply `ignoreFiles` from overrides and their extended configs, honor per-override `validate`, and accept built-in plugin entries in overrides.
