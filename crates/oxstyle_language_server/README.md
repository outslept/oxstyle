# oxstyle_language_server

This crate provides a [Language Server Protocol](https://microsoft.github.io/language-server-protocol/)
server for [oxstyle](https://github.com/outslept/oxstyle), a Stylelint-compatible CSS, SCSS,
Sass and Less linter written in Rust. The server is used by `oxstyle --lsp` and powers the
native VS Code, Zed and Neovim integrations.

It implements diagnostics, quick fixes, disable-comment code actions and completions, document
formatting, and workspace linting. Configuration and ignore discovery is handled by the
`oxstyle` engine, including `.oxstylerc*`, `oxstyle.config.*`, the `"oxstyle"` field in
`package.json` and `.oxstyleignore`, with Stylelint-compatible names as fallback. Disable
comments accept both `oxstyle-disable*` and `stylelint-disable*` forms.

## Library entry points

- `Options` holds the initial workspace root, configuration paths and command-line lint flags.
- `run_stdio(options)` starts the server over stdin/stdout on a fresh Tokio runtime.
- `run_server(options)` runs the server over stdin/stdout from an existing async runtime.

`oxstyle --lsp` builds `Options` from its command line and calls `run_stdio`.

## Server Capabilities

- [Text Document Synchronization](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/#textDocument_synchronization):
  `FULL`.
- [Workspace commands](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/#workspace_executeCommand):
  - `oxstyle.applyAutoFix`
  - `oxstyle.openRuleDoc`
  - `oxstyle.lintFiles`
  - `oxstyle.clearAllProblems`
- [Code Actions Provider](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/#codeActionKind):
  - `quickfix`
  - `source.fixAll.oxstyle`
- [Document Formatting Provider](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/#textDocument_formatting):
  - supported directly, or through dynamic registration when the client advertises
    `textDocument.formatting.dynamicRegistration`.
- [Completion Provider](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/#textDocument_completion):
  - disable-comment snippets.
- Diagnostics are pushed with
  [textDocument/publishDiagnostics](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/#textDocument_publishDiagnostics).
  Pull diagnostics (`textDocument/diagnostic`) are not implemented.
- Workspace folders are accepted in `initialize` and tracked through
  [workspace/didChangeWorkspaceFolders](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/#workspace_didChangeWorkspaceFolders).

## Workspace Options

Settings can be sent as the `oxstyle` section of `initializationOptions`,
`workspace/didChangeConfiguration` settings, or a `workspace/configuration` response for section
`oxstyle`. A bare settings object is also accepted when it has no `oxstyle` key.

| Option key | Value(s) | Default | Description |
| --- | --- | --- | --- |
| `run` | `"onType" \| "onSave"` | `"onType"` | Lint open documents while typing (with a short debounce) or only on save. Applies to push diagnostics. |
| `validate` | `string[]` | `["css", "postcss"]` | Language identifiers to validate. Documents whose language id is not listed are skipped. Add `scss`, `less`, `sass`, etc. as needed. |
| `snippet` | `string[]` | `["css", "postcss"]` | Language identifiers that receive disable-comment completions. |
| `config` | `object \| null` | `null` | Inline configuration object. When set, config-file lookup is skipped. An empty object triggers a warning because it overrides discovery. |
| `configFile` | `string` | `""` | Explicit configuration file path. Empty values are treated as unset. |
| `configBasedir` | `string` | `""` | Base directory for relative `extends`, `plugins` and other paths in the configuration. |
| `customSyntax` | `string` | `""` | Built-in syntax name (`css`, `scss`, `sass`, `less` and their aliases) overriding extension-based syntax detection. |
| `ignorePath` | `string` | `""` | Path to an ignore file replacing `.oxstyleignore` discovery (`.stylelintignore` is used as fallback). |
| `ignoreDisables` | `boolean` | `false` | Ignore disable comments and report the problems they suppress. |
| `reportNeedlessDisables` | `boolean` | `false` | Report disable comments that suppress no problems. |
| `reportInvalidScopeDisables` | `boolean` | `false` | Report disable comments for rules that are not enabled in the configuration. |
| `reportDescriptionlessDisables` | `boolean` | `false` | Report disable comments without a `--` description. |
| `reportUnscopedDisables` | `boolean` | `false` | Report disable comments that are not scoped to at least one rule. |
| `codeAction.disableRuleComment.location` | `"separateLine" \| "sameLine"` | `"separateLine"` | Place generated disable comments on a separate line (`oxstyle-disable-next-line`) or at the end of the offending line (`oxstyle-disable-line`). |
| `rules.customizations` | `RuleCustomization[]` | `[]` | Override diagnostic severities by rule name, wildcard or negation pattern. |
| `lintFiles.glob` | `string` | `"**/*.css"` | Glob used by `oxstyle.lintFiles` workspace linting. |

### Rule customizations

`rules.customizations` is an array of objects:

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

Each entry has a `rule` string and a `severity` value. `rule` supports `*` wildcards and a
leading `!` that negates the pattern (the entry applies to rules that do not match); the last
matching entry wins. Severity values are:

- `"downgrade"` — `error` to `warning`, and `warning` to `information`;
- `"upgrade"` — `warning` to `error`;
- `"error"`, `"warn"`, `"info"` — force that diagnostic severity;
- `"off"` — suppress the diagnostic;
- `"default"` — restore the original severity.

## Diagnostics

The server always operates in push mode. `textDocument/didOpen` validates the document
immediately. When `run` is `"onType"`, changes are validated after a 300 ms debounce if no
newer document version has arrived. When `run` is `"onSave"`, `textDocument/didSave` validates
the document instead. `textDocument/didClose` clears its diagnostics.

Diagnostics use `source: "oxstyle"`, the rule name as `code`, and a `codeDescription.href`
pointing at the rule documentation when a URL is available. Configuration notices and fatal
errors are reported with `window/showMessage`; a custom `oxstyle/status` notification carries
`{ "uri": ..., "state": <1|3> }` (`ok` or `error`).

Configuration changes, workspace-folder changes and watched-file changes clear cached
configuration state and revalidate all open documents. The server requests workspace
configuration with `workspace/configuration` for section `oxstyle` when the client advertises
`workspace.configuration`, and registers `workspace/didChangeConfiguration` for that section.

## Formatting

[textDocument/formatting](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/#textDocument_formatting)
applies the LSP `FormattingOptions` to the document:

- `tabSize` and `insertSpaces` reindent by brace depth, preserving BOM and existing line
  endings;
- `trimTrailingWhitespace` removes trailing spaces and tabs;
- `insertFinalNewline` appends the document's dominant line ending when missing.

Formatting is direct whitespace formatting, matching the Stylelint language server's
`indentation`, `no-missing-end-of-source-newline` and `no-eol-whitespace` options without
requiring those rules in the oxstyle configuration.

## Supported LSP Specifications

### Initialize

[initialize](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/#initialize)
returns the [Server Capabilities](#server-capabilities). Workspace folders come from
`workspaceFolders`, falling back to the deprecated `rootUri`; without either, the server uses
the `Options::cwd` passed by the CLI.

Settings can be supplied in `initializationOptions`:

```json
{
  "initializationOptions": {
    "oxstyle": {
      "run": "onType",
      "validate": ["css", "postcss"],
      "config": null,
      "rules": {
        "customizations": []
      }
    }
  }
}
```

A bare object without the `oxstyle` key is also accepted. If the client supports
`workspace.configuration`, per-workspace configuration is requested with
`workspace/configuration` and the server registers `workspace/didChangeConfiguration` for
section `oxstyle` after initialized.

### Initialized

After [initialized](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/#initialized),
the server registers configuration change notifications for section `oxstyle` when the client
supports workspace configuration.

### Shutdown

[shutdown](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/#shutdown)
unregisters all dynamically registered document formatters.

### Workspace

- [workspace/didChangeConfiguration](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/#workspace_didChangeConfiguration):
  updates settings, clears workspace caches, re-registers formatters and revalidates open
  documents. Malformed settings produce a warning and keep the previous configuration.
- [workspace/didChangeWatchedFiles](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/#workspace_didChangeWatchedFiles):
  clears cached workspace state and revalidates open documents.
- [workspace/didChangeWorkspaceFolders](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/#workspace_didChangeWorkspaceFolders):
  updates the workspace folder list and root, clears caches, re-registers formatters and
  revalidates open documents.
- [workspace/executeCommand](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/#workspace_executeCommand):
  executes one of the server commands below.
- [workspace/configuration](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/#workspace_configuration):
  requests per-document settings for section `oxstyle` when the client supports it.
- [workspace/workspaceFolders](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/#workspace_workspaceFolders):
  used by `oxstyle.lintFiles` when no folder argument is supplied.

### Commands

| Command | Arguments | Behavior |
| --- | --- | --- |
| `oxstyle.applyAutoFix` | `{ "uri": "<document URI>", "version": <number> }` | Runs strict fixing for an open document when its version still matches and applies the resulting edits with `workspace/applyEdit`. |
| `oxstyle.openRuleDoc` | `{ "uri": "<documentation URL>" }` | Opens a rule documentation URL through `window/showDocument` with `external: true`. |
| `oxstyle.lintFiles` | Optional folder URI string | Lints files matching `lintFiles.glob` in the given folder, or in the client's workspace folders when omitted, and publishes diagnostics. |
| `oxstyle.clearAllProblems` | None | Clears diagnostics published by the server and drops cached diagnostic entries. |

### Text Document

- [textDocument/didOpen](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/#textDocument_didOpen):
  caches the document, warns about an empty inline `config`, validates it and registers a
  formatter when dynamic registration is enabled.
- [textDocument/didChange](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/#textDocument_didChange):
  applies content changes, updates the version, and validates after the debounce when `run` is
  `"onType"`.
- [textDocument/didSave](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/#textDocument_didSave):
  validates when `run` is `"onSave"`.
- [textDocument/didClose](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/#textDocument_didClose):
  removes the document state, unregisters its formatter and clears its published diagnostics.
- [textDocument/completion](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/#textDocument_completion):
  returns disable-comment snippets (`oxstyle-disable-line`, `oxstyle-disable-next-line`,
  `oxstyle-disable`) for documents whose language id is enabled for both validation and
  snippets, using diagnostics on the current and next lines to suggest rule names.
- [textDocument/codeAction](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/#textDocument_codeAction):
  returns quick fixes for individual diagnostics, rule documentation links, disable actions for
  a line or whole file, per-rule fix-all actions, and the `source.fixAll.oxstyle` full-document
  fix action. Disable-report diagnostics are excluded from generated disable actions.
- [textDocument/formatting](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/#textDocument_formatting):
  formats the document as described in [Formatting](#formatting).

## Client Requests and Capabilities

- [textDocument/publishDiagnostics](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/#textDocument_publishDiagnostics):
  server-to-client push diagnostics for open and workspace-linted documents.
- [client/registerCapability](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/#client_registerCapability)
  and [client/unregisterCapability](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/#client_unregisterCapability):
  registers configuration notifications and dynamic document formatters.
- [window/showDocument](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/#window_showDocument):
  opens rule documentation and, in VS Code, the `oxstyle.config` setting from the empty-config
  warning.
- [window/showMessage](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/#window_showMessage)
  and [window/showMessageRequest](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/#window_showMessageRequest):
  surface configuration errors, warnings and the empty-config prompt.
- `oxstyle/status`: custom server-to-client notification carrying the lint status URI and state.

## Tests

```sh
cargo test --locked -p oxstyle_language_server
```

See the [repository README](https://github.com/outslept/oxstyle#editor-integration) for native
editor integration details and links to the VS Code, Zed and Neovim extension READMEs.
