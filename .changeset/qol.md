---
"oxstyle": minor
---

Add CLI QoL helpers:

- `--init` creates a starter `.oxstylerc.json` with the recommended preset, and `--rules` lists all built-in rules with category, fixability, recommended status and docs URL (including `--format json`).
- `--debug=files` prints the resolved files that would be linted; `--debug=timings` appends per-rule execution timings.
- `--threads <INT>` controls the worker thread count.
- `-A/--allow`, `-W/--warn` and `-D/--deny` override rule severities by rule, category or `all`, applied left to right.
- `--no-ignore[=cli|config|vcs|all]` disables ignore sources; `--silent` suppresses diagnostics while preserving exit codes; `--deny-warnings` fails on warnings.
- Add `checkstyle`, `junit` and `sarif` report formats. `--format` is now an alias for `--formatter`.
