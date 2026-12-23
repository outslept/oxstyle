---
"oxstyle": patch
---

Report out-of-order disable comments as positioned `CssSyntaxError` warnings instead of silently dropping every disable directive in the file. A poisoned configuration cache lock now fails resolution explicitly rather than recovering the guard and continuing with uncertain cache state. Rule span handling for `no-empty-source` and `no-invalid-double-slash-comments` now uses checked conversions instead of truncating byte offsets.
