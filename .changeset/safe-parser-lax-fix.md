---
"oxstyle": patch
---

Fix `--fix=lax` to recover syntax errors like Stylelint's `postcss-safe-parser`: unclosed blocks and comments are closed, stray closing braces are moved to the end, and safe fixes are applied instead of reporting a fatal parse error.
