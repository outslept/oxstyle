---
"oxstyle": patch
---

Remove legacy task-runner fallbacks: the conformance extractor no longer replays `OXSTYLE_EXTRACT_CACHE`, the conformance runner no longer reads a `RULE` environment filter, and the benchmark harness no longer migrates old name-only input caches.
