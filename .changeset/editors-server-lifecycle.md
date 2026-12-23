---
"oxstyle": patch
---

Make the VS Code extension's server launch and client lifecycle explicit. Configured paths resolve through typed targets, log levels use a typed optional value, restart settings compare typed fields instead of JSON, enable and restart configuration handlers are separate, status-item and disposable cleanup are centralized, and `stage-server` parses its arguments with a typed parser.
