---
title: Versioning
description: How Oxstyle versions packages, changelogs and releases
outline: deep
---

# Versioning

Oxstyle uses [Changesets](https://github.com/changesets/changesets) to version the core workspace. Every published core package shares the same version; the site navigation reads the current version from the root `Cargo.toml`.

Editor integrations live in separate repositories under the [oxstyle organization](https://github.com/oxstyle): [`oxstyle-vscode`](https://github.com/oxstyle/oxstyle-vscode), [`oxstyle-zed`](https://github.com/oxstyle/oxstyle-zed) and [`oxstyle-nvim`](https://github.com/oxstyle/oxstyle-nvim). They are versioned and released independently from the core.

All core versions, `napi/CHANGELOG.md` and release notes are managed by release tooling. Do not edit the version in `Cargo.toml`, `Cargo.lock` or `napi/package.json` by hand.

## What is published

A core release ships:

- **npm packages:** the `oxstyle` package, including the CLI binary, Node API, TypeScript declarations and `configuration_schema.json`, plus its platform-specific native binding packages.
- **crates.io:** the `oxstyle`, `oxstyle_report`, `oxstyle_language_server` and `oxstyle_cli` crates through trusted publishing, published in dependency order.
- **GitHub release:** standalone CLI archives for supported platforms and `SHA256SUMS`.

Editor integrations are distributed from their own repositories:

- **VS Code extension:** platform-specific VSIX packages are published to the VS Code Marketplace and Open VSX from `oxstyle-vscode`.
- **Zed extension:** installed as a dev extension from `oxstyle-zed`. The extension metadata ID is `oxstyle-lsp` and it downloads the matching Oxstyle binary from core GitHub releases.
- **Neovim plugin:** installed from `oxstyle-nvim`.

## Adding a changeset

Changes that affect users need a changeset: rule behavior, CLI output, configuration, the Node API, the public Rust API, performance fixes and packaging. Documentation, test-only and CI-only changes normally do not.

From the repository root:

```sh
pnpm changeset
```

Choose `oxstyle`, pick the semver bump (`patch`, `minor` or `major`) and write a short user-facing summary in English. Commit the generated markdown file under `.changeset/` with the pull request. That summary becomes the changelog entry and the GitHub release notes.

## Release flow

A push to `main` runs the Changesets action and creates or updates the `ci: release` pull request when unreleased changesets exist. That pull request runs the root `version` script:

```sh
changeset version && node .github/scripts/sync-cargo-version.mjs
```

Changesets updates `napi/package.json` and the canonical `napi/CHANGELOG.md`. The sync script then writes the same version into the Cargo workspace and `Cargo.lock`, and generates changelog copies for the Rust crates and tasks. Those changelogs are generated, not hand-maintained.

Merging the release pull request runs `.github/workflows/release.yml`. It checks the repository, builds and tests all targets, packs and smoke-tests the npm packages, attests the standalone CLI archives, publishes the npm packages and the `oxstyle`, `oxstyle_report`, `oxstyle_language_server` and `oxstyle_cli` crates through trusted publishing, verifies the published npm package, and creates the `v<version>` GitHub release with the CLI archives and `SHA256SUMS`. Editor extensions are released independently from their own repositories.

Publishing prerequisites for maintainers:

- The repository must allow GitHub Actions to create and approve pull requests for the release PR.
- npm and crates.io use trusted publishing with GitHub OIDC; no long-lived publish tokens are required.
- The VS Code publisher `oxstyle` must be configured in both extension registries and `oxstyle-vscode` registered as a trusted publisher.

Republishing skips targets that already contain the version, so a failed publish can be retried.

## Prereleases

Prereleases use Changesets pre mode. From the repository root:

```sh
pnpm changeset pre enter beta
pnpm changeset pre exit
```

Commit the generated `.changeset/pre.json` through a pull request, and exit pre mode before the final release.

While pre mode is active, versions look like `0.2.0-beta.0`. They are published to npm under the `next` tag, to crates.io as prereleases, and as GitHub prereleases.

## Manual releases

Maintainers can start the release workflow manually from GitHub Actions. A manual run is a dry-run by default (`dry-run: true`); set it to `false` to publish or retry a release. Pushing a tag matching `v<version>` also releases that version.

## Compatibility target

Oxstyle targets Stylelint 18.2.0 configuration and behavior, including rule option handling, warning text, positions, fixes, formatters and exit codes. Known differences are listed in [From Stylelint](/guide/migration-from-stylelint#what-is-not-supported) and on affected pages; check rule pages in the [rules reference](/rules/) for per-rule differences.
