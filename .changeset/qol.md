---
"oxstyle": minor
---

Add CLI setup and discovery helpers: `--init` creates a starter `.oxstylerc.json` with the recommended preset, `--rules` lists all built-in rules with category, fixability, recommended status and docs URL (including `--format json`), and `--debug=files` prints the resolved files that would be linted. `--format` is now an alias for `--formatter`.
