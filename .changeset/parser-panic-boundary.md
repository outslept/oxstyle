---
"oxstyle": patch
---

Represent parser panics as an explicit parse failure instead of fabricating a zero-span `TryParseError`. Position-based retry repairs now run only for real parser errors, while source sanitation still runs before the final `CssSyntaxError` fallback.
