---
"oxstyle": patch
---

Route fatal parser repairs and lax fix masking through named, typed rewrite passes. Each parser error kind now dispatches to a named same-length rewrite case, and lax masking selects named mask targets. Error spans continue to reference the original source.
