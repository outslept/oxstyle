---
title: LSP config reference
description: Language server settings, commands, capabilities and protocol behavior
outline: deep
---

# LSP config reference

The Oxstyle language server is built into the `oxstyle` binary:

```sh
oxstyle --lsp
```

It speaks the Language Server Protocol over stdio. Editor integrations in [Editor setup](/guide/editors) launch this server and forward their settings as the `oxstyle` section.

## Settings transport

Settings are optional. They can be sent:

- as the `oxstyle` section of `initializationOptions`
- through `workspace/didChangeConfiguration`
- as the response to `workspace/configuration` for section `oxstyle`

A bare settings object without an `oxstyle` key is also accepted. Malformed settings produce a warning and keep the previous configuration. Command-line flags passed with `--lsp` (config path, ignore patterns, custom syntax and so on) fill in settings the client does not send.

```json
{
  "initializationOptions": {
    "oxstyle": {
      "run": "onType",
      "validate": ["css", "postcss", "scss"],
      "snippet": ["css", "postcss", "scss"],
      "config": null,
      "configFile": "",
      "configBasedir": "",
      "customSyntax": "",
      "ignorePath": "",
      "ignoreDisables": false,
      "reportNeedlessDisables": false,
      "reportInvalidScopeDisables": false,
      "reportDescriptionlessDisables": false,
      "reportUnscopedDisables": false,
      "codeAction": {
        "disableRuleComment": {
          "location": "separateLine"
        }
      },
      "rules": {
        "customizations": []
      },
      "lintFiles": {
        "glob": "**/*.css"
      }
    }
  }
}
```

## Settings

| Setting | Type | Default | Description |
| --- | --- | --- | --- |
| `run` | `"onType" \| "onSave"` | `"onType"` | Lint open documents while typing (with a 300 ms debounce) or only on save. Applies to push diagnostics. |
| `validate` | `string[]` | `["css", "postcss"]` | Language identifiers to validate. Documents with other language IDs are skipped. Add `scss`, `less`, `sass`, `postcss`, `sugarss`, etc. as needed. |
| `snippet` | `string[]` | `["css", "postcss"]` | Language identifiers that receive disable-comment completion snippets. |
| `config` | `object \| null` | `null` | Inline config object. When set, config-file lookup is skipped. An empty object triggers a warning because it overrides discovery. |
| `configFile` | `string` | `""` | Explicit configuration file path. Empty values are treated as unset. |
| `configBasedir` | `string` | `""` | Base directory for relative `extends`, `plugins` and other paths in the configuration. |
| `customSyntax` | `string` | `""` | Built-in syntax name (`css`, `scss`, `sass`, `less` and their aliases) overriding extension-based syntax detection. |
| `ignorePath` | `string` | `""` | Path to an ignore file replacing `.oxstyleignore` discovery (`.stylelintignore` is used as a fallback). |
| `ignoreDisables` | `boolean` | `false` | Ignore disable comments and report the problems they suppress. |
| `reportNeedlessDisables` | `boolean` | `false` | Report disable comments that suppress no problems. |
| `reportInvalidScopeDisables` | `boolean` | `false` | Report disable comments for rules that are not listed in the configuration. |
| `reportDescriptionlessDisables` | `boolean` | `false` | Report disable comments without a description. |
| `reportUnscopedDisables` | `boolean` | `false` | Report disable comments that are not scoped to at least one rule. |
| `codeAction.disableRuleComment.location` | `"separateLine" \| "sameLine"` | `"separateLine"` | Place the line-disable action on a separate line (`oxstyle-disable-next-line`) or at the end of the offending line (`oxstyle-disable-line`). |
| `rules.customizations` | `RuleCustomization[]` | `[]` | Override diagnostic severities by rule name, wildcard or negation pattern. |
| `lintFiles.glob` | `string` | `"**/*.css"` | Glob used by `oxstyle.lintFiles` workspace linting. |

### Rule customizations

`rules.customizations` is an array of objects with `rule` and `severity` fields:

```json
{
  "oxstyle": {
    "rules": {
      "customizations": [
        { "rule": "color-*", "severity": "warn" },
        { "rule": "!color-hex-*", "severity": "info" },
        { "rule": "color-named", "severity": "off" }
      ]
    }
  }
}
```

`rule` supports `*` wildcards and a leading `!` that negates the pattern (the entry applies to rules that do not match the rest of the pattern). The last matching entry wins.

| Severity | Effect |
| --- | --- |
| `"downgrade"` | `error` becomes `warning`; `warning` becomes `information`. |
| `"upgrade"` | `warning` becomes `error`; other severities stay unchanged. |
| `"error"` | Force error severity. |
| `"warn"` | Force warning severity. |
| `"info"` | Force information severity. |
| `"off"` | Suppress the diagnostic. |
| `"default"` | Restore the original severity. |

## Diagnostics

The server always operates in push mode. `textDocument/didOpen` validates the document immediately. When `run` is `"onType"`, changes are validated after a 300 ms debounce if no newer document version has arrived. When `run` is `"onSave"`, `textDocument/didSave` validates the document instead. `textDocument/didClose` clears its diagnostics.

Diagnostics use:

- `source`: `"oxstyle"`
- `code`: the rule name
- `codeDescription.href`: a link to the rule documentation when a URL is available

Configuration notices and fatal errors are reported with `window/showMessage`. A custom `oxstyle/status` notification carries:

```json
{
  "uri": "file:///path/to/styles.css",
  "state": 1
}
```

`state` is `1` (`ok`) or `3` (`error`).

Pull diagnostics (`textDocument/diagnostic`) are not implemented.

## Formatting

`textDocument/formatting` applies the LSP `FormattingOptions` directly as whitespace formatting, without requiring style rules in the Oxstyle configuration:

- `tabSize` and `insertSpaces` reindent by brace depth, preserving a BOM and existing line endings.
- `trimTrailingWhitespace` removes trailing spaces and tabs.
- `insertFinalNewline` appends the document's dominant line ending when missing.

This matches the Stylelint language server's `indentation`, `no-missing-end-of-source-newline` and `no-eol-whitespace` options. Formatting is supported directly, or through dynamic registration when the client advertises `textDocument.formatting.dynamicRegistration`.

## Code actions

The server advertises code action kinds `quickfix` and `source.fixAll.oxstyle`.

Available actions include:

- Quick fixes for individual warnings that have an edit.
- Rule documentation links for a warning.
- Disable actions that insert `oxstyle-disable-line` or `oxstyle-disable-next-line` for one rule on a line, or `oxstyle-disable` at the top of the file for the whole document. The line action uses `codeAction.disableRuleComment.location` to choose same-line or separate-line placement.
- Per-rule fix-all actions when a rule has at least two non-overlapping fixes.
- A full-document `source.fixAll.oxstyle` action.

Disable-report diagnostics are excluded from generated disable actions, so the server does not suggest disabling a rule because of a disable-comment report. Quick actions do not insert `oxstyle-enable`; only the `oxstyle-disable` completion snippet inserts a matching enable comment.

## Completions

`textDocument/completion` returns disable-comment snippets:

- `oxstyle-disable-line`
- `oxstyle-disable-next-line`
- `oxstyle-disable`

Completions are offered when the document's language ID is enabled for both `validate` and `snippet`. The server uses diagnostics on the current and next lines to suggest rule names.

## Commands

| Command | Arguments | Behavior |
| --- | --- | --- |
| `oxstyle.applyAutoFix` | `{ "uri": "<document URI>", "version": <number> }` | Runs strict fixing for an open document when its version still matches and applies the edits with `workspace/applyEdit`. |
| `oxstyle.openRuleDoc` | `{ "uri": "<documentation URL>" }` | Opens a rule documentation URL with `window/showDocument` using `external: true`. |
| `oxstyle.lintFiles` | Optional folder URI string | Lints files matching `lintFiles.glob` in the given folder, or in the client's workspace folders when omitted, and publishes diagnostics. |
| `oxstyle.clearAllProblems` | None | Clears diagnostics published by the server and drops cached diagnostic entries. |

## Workspace and lifecycle behavior

- **Initialize:** workspace folders come from `workspaceFolders`, falling back to `rootUri`; without either, the server uses the working directory from `Options::cwd`. When the client supports `workspace.configuration`, per-workspace settings are requested via `workspace/configuration` and the server registers `workspace/didChangeConfiguration` for section `oxstyle`.
- **Workspace configuration:** `workspace/didChangeConfiguration` updates settings, clears caches, re-registers formatters and revalidates open documents.
- **Watched files:** `workspace/didChangeWatchedFiles` clears cached workspace state and revalidates open documents. This picks up config and ignore-file changes.
- **Workspace folders:** `workspace/didChangeWorkspaceFolders` updates the folder list, clears caches, re-registers formatters and revalidates open documents.
- **Shutdown:** unregisters dynamically registered document formatters.
- **File operations:** `textDocument/didOpen` caches the document and registers a formatter when dynamic registration is enabled. `textDocument/didClose` removes document state, unregisters its formatter and clears diagnostics.

Client requests used by the server include `client/registerCapability`, `client/unregisterCapability`, `window/showDocument`, `window/showMessage` and `window/showMessageRequest`.

## Server capabilities

- Text document synchronization: `FULL`
- Diagnostics: push via `textDocument/publishDiagnostics`
- Code actions: `quickfix`, `source.fixAll.oxstyle`
- Formatting: direct or dynamically registered
- Completions: disable-comment snippets
- Workspace: folders, configuration, watched files and executable commands
