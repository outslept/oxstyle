# Change Log

<!-- Generated for the oxstyle_language_server crate from napi/CHANGELOG.md by .github/scripts/sync-cargo-version.mjs. Do not edit manually. -->

## 0.3.0

### Minor Changes

- [`df5e9e6`](https://github.com/outslept/oxstyle/commit/df5e9e6685184693046d4571215b06de20391c5a) Thanks [@outslept](https://github.com/outslept)! - Wire `languageOptions` and `referenceFiles` into the rules. Custom at-rule descriptors and preludes, custom property names, CSS-wide keywords, directionality validation, reference-file globs, loaders, custom syntaxes, overrides and the six reference-aware rules now follow Stylelint.

- [`05a84d1`](https://github.com/outslept/oxstyle/commit/05a84d10b66920d75c3c9b21d80ab2f6339e925f) Thanks [@outslept](https://github.com/outslept)! - Wire the remaining declared options into the lint run. `globbyOptions` now controls input glob matching (brace expansion, case sensitivity, dot files, extglob, symbolic links and ignore globs), with the matching `--globby-options` CLI flag. Experimental suppressions (`suppressAll`, `suppressRule`, `suppressLocation`) now create, apply and prune `oxstyle-suppressions.json` files through the Node API and `--suppress[=<rule>]` / `--suppress-location` CLI flags. Config files now accept built-in `customSyntax` values at the root and in overrides, apply `ignoreFiles` from overrides and their extended configs, honor per-override `validate`, and accept built-in plugin entries in overrides.

- [`8e3cb5e`](https://github.com/outslept/oxstyle/commit/8e3cb5e623ea954c11757c04a09b7c2648ba3635) Thanks [@outslept](https://github.com/outslept)! - Add CLI QoL helpers:
  
  - `--init` creates a starter `.oxstylerc.json` with the recommended preset, and `--rules` lists all built-in rules with category, fixability, recommended status and docs URL (including `--format json`).
  - `--debug=files` prints the resolved files that would be linted; `--debug=timings` appends per-rule execution timings.
  - `--threads <INT>` controls the worker thread count.
  - `-A/--allow`, `-W/--warn` and `-D/--deny` override rule severities by rule, category or `all`, applied left to right.
  - `--no-ignore[=cli|config|vcs|all]` disables ignore sources; `--silent` suppresses diagnostics while preserving exit codes; `--deny-warnings` fails on warnings.
  - Add `checkstyle`, `junit` and `sarif` report formats. `--format` is now an alias for `--formatter`.

### Patch Changes

- [`8fee6a6`](https://github.com/outslept/oxstyle/commit/8fee6a6548086a24c45663b88a046d16dd13e3fc) Thanks [@outslept](https://github.com/outslept)! - Remove the leftover conformance extraction cache write so the extractor streams test data to the runner again and `just conformance-check` works after the legacy cache was removed.

- [`229c5f9`](https://github.com/outslept/oxstyle/commit/229c5f99cd0486be53915256c64a7b00817faaec) Thanks [@outslept](https://github.com/outslept)! - Evaluate the `postcss-naive-css-in-js` fixture and the CSS custom-parser cases in the conformance runner. The runner now extracts each `css\`...\`;` template body, keeps warning and edit-info positions in the body's local coordinates, and splices fixes back into the host JavaScript text. Custom parser cases that remove PostCSS `raws.before` runs restore the whitespace PostCSS prints before checking the rules. This adds 77 evaluated conformance cases and reduces unsupported-syntax skips from 111 to 34.
  
  `color-hex-length` fixes now carry their declaration node, so only the first overlapping fix in a declaration receives edit info, matching Stylelint. `custom-property-empty-line-before` treats declarations in an inline `style` attribute as first-nested for its `ignore` and `except` options. Inline style template masking now leaves CSS blocks such as `@media` intact for the parser while still masking `{{...}}` and preprocessor interpolations.

- [`4aae649`](https://github.com/outslept/oxstyle/commit/4aae649b1ba75fcc3344936753d0731e5e6a12ce) Thanks [@outslept](https://github.com/outslept)! - Report out-of-order disable comments as positioned `CssSyntaxError` warnings instead of silently dropping every disable directive in the file. A poisoned configuration cache lock now fails resolution explicitly rather than recovering the guard and continuing with uncertain cache state. Rule span handling for `no-empty-source` and `no-invalid-double-slash-comments` now uses checked conversions instead of truncating byte offsets.

- [`087781a`](https://github.com/outslept/oxstyle/commit/087781ac029987b23a30dfa0e5f14c8bbc257a3f) Thanks [@outslept](https://github.com/outslept)! - Add the Zed dev-extension installation and usage guide (installed from `editors/zed`, not the marketplace) and update documentation for the current formatter defaults, conformance counts, out-of-order disable directives, VS Code config loading and report formatters.

- [`716e892`](https://github.com/outslept/oxstyle/commit/716e892247717e7f75b2b6445e25a081469756a4) Thanks [@outslept](https://github.com/outslept)! - Make the VS Code extension's server launch and client lifecycle explicit. Configured paths resolve through typed targets, log levels use a typed optional value, restart settings compare typed fields instead of JSON, enable and restart configuration handlers are separate, status-item and disposable cleanup are centralized, and `stage-server` parses its arguments with a typed parser.

- [`cad2709`](https://github.com/outslept/oxstyle/commit/cad2709d38c7dfe18d13c93befef2f771a09c198) Thanks [@outslept](https://github.com/outslept)! - Route fatal parser repairs and lax fix masking through named, typed rewrite passes. Each parser error kind now dispatches to a named same-length rewrite case, and lax masking selects named mask targets. Error spans continue to reference the original source.

- [`40ab37a`](https://github.com/outslept/oxstyle/commit/40ab37a4dd61367e5290bf2de7d397c38986fa04) Thanks [@outslept](https://github.com/outslept)! - Improve embedded HTML and `postcss-html` support. The conformance runner previously treated `postcss-html` as an unsupported custom syntax, so embedded HTML fixtures were skipped before evaluation. It now has a dedicated HTML syntax slot and lints those fixtures through the same embedded-markup pipeline used by the library, which extracts `<style>` blocks and inline `style` attributes and maps warning positions and fixes back to the original document. The by-syntax report and conformance summary now include an `html` bucket, and all 244 previously skipped `postcss-html` cases are evaluated.
  
  Empty `<style>` blocks are now linted in HTML files. The section extractor used to drop blank blocks before the linter saw them, which meant rules such as `no-empty-source` had nothing to report on. HTML sections are now kept even when their text is empty, while other embedded file kinds continue to skip blank blocks.
  
  Inline `style` attributes are now treated as declaration blocks. Their declarations live directly under the root node rather than inside a `SimpleBlock`, so several rules did not visit them. `declaration-block-no-duplicate-properties` now creates an implicit root block for the inline style root and removes the surrounding whitespace correctly when the first duplicate declaration is deleted. `declaration-block-no-redundant-longhand-properties` and `declaration-block-no-shorthand-property-overrides` also inspect the stylesheet root when the source is an inline style attribute, and the `order` rules build a root container so property ordering works on inline style declarations too. Regular stylesheet blocks keep the existing behavior.
  
  `property-no-unknown` now checks template interpolation against the original source text. Inline style templates replace constructions like `{{unknown}}` with equal-length placeholder characters before parsing, and the rule previously read the sanitized identifier and reported it as an unknown property. It now skips identifiers whose original source contains interpolation, while still reporting real unknown properties.
  
  `computeEditInfo` for `postcss-html` now matches Stylelint, including its handling of section-relative CSS input and document-wide node offsets. Fixes from embedded sections carry their section range, `fix.node` is shifted together with the edits, and edit-info calculation uses the same narrowing rules as Stylelint for HTML sections. Normal CSS, SCSS and Less edit-info output is unchanged.

- [`779c3ae`](https://github.com/outslept/oxstyle/commit/779c3aea586ffeebef27d41f9a121b2dd6cccf4a) Thanks [@outslept](https://github.com/outslept)! - Serialize Stylelint-shaped `LinterResult`, `LintResult`, and `Warning` properties in canonical order directly from the Node binding, sort `ruleMetadata` by key, and type `parseErrors` as the empty tuple. Custom formatters now use a dedicated native lint path that skips report rendering instead of rewriting a JSON report, mixed source and test type assertions no longer rely on `@ts-expect-error`, and snapshot preparation no longer deletes a non-existent `_postcssResult` field.

- [`edb1c8f`](https://github.com/outslept/oxstyle/commit/edb1c8fdcaf9845af9ef7ddc65e7b3ce1da884d0) Thanks [@outslept](https://github.com/outslept)! - Centralize the N-API object conversion in a documented helper so strict workspace Clippy passes with `-D warnings`.

- [`8ad38da`](https://github.com/outslept/oxstyle/commit/8ad38da59822028234ee080a702a56108f9488de) Thanks [@outslept](https://github.com/outslept)! - Represent parser panics as an explicit parse failure instead of fabricating a zero-span `TryParseError`. Position-based retry repairs now run only for real parser errors, while source sanitation still runs before the final `CssSyntaxError` fallback.

- [`7467b25`](https://github.com/outslept/oxstyle/commit/7467b25d4269a0ceb392bbbc7a49a329b59caabf) Thanks [@outslept](https://github.com/outslept)! - Split parser-reject sanitation into named same-length rewrite passes with direct tests. Each pass reports whether it changed the parse copy, and the combined pass still preserves byte offsets and UTF-8.

- [`2dea4cd`](https://github.com/outslept/oxstyle/commit/2dea4cdbb582b41f76e7325290db12ceeb0c1312) Thanks [@outslept](https://github.com/outslept)! - Remove legacy task-runner fallbacks: the conformance extractor no longer replays `OXSTYLE_EXTRACT_CACHE`, the conformance runner no longer reads a `RULE` environment filter, and the benchmark harness no longer migrates old name-only input caches.

## 0.2.0

### Minor Changes

- [`173fd69`](https://github.com/outslept/oxstyle/commit/173fd69be565d3a91946caf9a59a9139adc6811b) Thanks [@outslept](https://github.com/outslept)! - Add `agent`, `github` and `gitlab` output formats. `agent` prints compact one-line-per-problem diagnostics, `github` emits GitHub Actions annotations with a summary, and `gitlab` emits a GitLab Code Quality JSON report. They are available through `--formatter`, configuration files and the Node API.

### Patch Changes

- [`03adde7`](https://github.com/outslept/oxstyle/commit/03adde749593bd4dd379b9461f76f4661cec7d08) Thanks [@outslept](https://github.com/outslept)! - Break the `project::error` / `project::run` module cycle by keeping the unknown-formatter message with the domain errors.

- [`6cfeb13`](https://github.com/outslept/oxstyle/commit/6cfeb13bc833cc0b0d4b1e1bd0d9ca59cf37e4ca) Thanks [@outslept](https://github.com/outslept)! - Publish the `oxstyle_report`, `oxstyle_language_server` and `oxstyle_cli` crates alongside `oxstyle` on crates.io.

- [`2b33306`](https://github.com/outslept/oxstyle/commit/2b33306df06df9bf2dd0a104a36a906171f4d2ef) Thanks [@outslept](https://github.com/outslept)! - Fix `--fix=lax` to recover syntax errors like Stylelint's `postcss-safe-parser`: unclosed blocks and comments are closed, stray closing braces are moved to the end, and safe fixes are applied instead of reporting a fatal parse error.

## 0.1.0

### Minor Changes

- [`f663ce0`](https://github.com/outslept/oxstyle/commit/f663ce0e1cb544b516768debfe9353df7015e297) Thanks [@outslept](https://github.com/outslept)! - Add all 86 rules from `@stylistic/stylelint-plugin` (including their SCSS and Less aliases), bringing the built-in rule set to 320 rules with configuration schema, public types, documentation and conformance coverage.
  
  Add Oxstyle-branded configuration discovery (`.oxstylerc*`, `.config/oxstylerc*`, `oxstyle.config.*` and `"oxstyle"` in `package.json`), `.oxstyleignore`, `oxstyle-disable*` directives and the `oxstyle.*` language-server namespace while keeping Stylelint-compatible fallbacks.
  
  Add native editor integrations for VS Code, Zed and Neovim, automated extension changelogs, VS Code Marketplace/Open VSX publishing and Neovim plugin release archives.
  
  Improve PostCSS-compatible parser fallback handling for malformed selectors, at-rule preludes, declarations and preprocessor literals; fix Stylelint parity across selector, value, SCSS, reporting and fix-edit rules; and preserve warning and fix ordering.
  
  Ship the Node-API configuration JSON schema with enriched public types, documentation and validation, and reduce allocations across the linter, formatter, CLI and language server.

## 0.0.3

### Patch Changes

- Rename the project, workspace crates and published crate to Oxstyle.

## 0.0.2

### Patch Changes

- Release 0.0.2 with platform packages under the `oxstyle-napi` prefix after the bootstrap npm packages were removed.

## 0.0.1

### Patch Changes

- [`88968c9`](https://github.com/outslept/oxstyle/commit/88968c9bc4f81e09fc48fe4914311446957953e7) Thanks [@outslept](https://github.com/outslept)! - Initial public release of Oxstyle, a Stylelint-compatible CSS, SCSS, Sass and Less linter with CLI, Node-API bindings, LSP server and release automation.
