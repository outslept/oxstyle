---
"oxstyle": patch
---

Split parser-reject sanitation into named same-length rewrite passes with direct tests. Each pass reports whether it changed the parse copy, and the combined pass still preserves byte offsets and UTF-8.
