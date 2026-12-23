---
title: Versioning
description: How Oxstyle versions packages, changelogs and releases
outline: deep
---

# Versioning

Oxstyle uses [Changesets](https://github.com/changesets/changesets) to version the workspace. Every published package and editor extension shares the same version; the site navigation reads the current version from the root `Cargo.toml`.

All versions, `napi/CHANGELOG.md` and release notes are managed by release tooling. Do not edit the version in `Cargo.toml`, `Cargo.lock`, `napi/package.json` or the editor manifests by hand.

## What is published

A release ships:

- **npm packages:** the `oxstyle` package, including the CLI binary, Node API, TypeScript declarations and `configuration_schema.json`, plus its platform-specific native binding packages.
- **crates.io:** the `oxstyle`, `oxstyle_report`, `oxstyle_language_server` and `oxstyle_cli` crates through trusted publishing, published in dependency order.
- **GitHub release:** standalone CLI archives for supported platforms, the Neovim plugin archive `oxstyle-nvim-v<version>.tar.gz`, and `SHA256SUMS`.
- **VS Code extension:** platform-specific VSIX packages published to the VS Code Marketplace and Open VSX.
- **Zed and Neovim integrations:** versioned with the same release. The Zed extension archive is
  `oxstyle-zed-v<version>.tar.gz` (installed from a checkout as a dev extension; not in the Zed
  marketplace), the extension metadata ID is `oxstyle-lsp`, and the Neovim plugin is
  distributed from the release archive.

## Adding a changeset

Changes that affect users need a changeset: rule behavior, CLI output, configuration, the Node API, the public Rust API, performance fixes and packaging. Documentation, test-only and CI-only changes normally do not.

From the repository root:

```sh
pnpm changeset
```

Choose `oxstyle`, pick the semver bump (`patch`, `minor` or `major`) and write a short user-facing summary in English. Commit the generated markdown file under `.changeset/` with the pull request. That summary becomes the changelog entry and the GitHub release notes.

## Release flow

A push to `dev` or `main` runs the Changesets action and creates or updates the `ci: release` pull request when unreleased changesets exist. That pull request runs the root `version` script:

```sh
changeset version && node .github/scripts/sync-cargo-version.mjs
```

Changesets updates `napi/package.json` and the canonical `napi/CHANGELOG.md`. The sync script then writes the same version into the Cargo workspace and `Cargo.lock`, the VS Code extension manifests, the Zed extension manifests and lockfile, and generates changelog copies for the Rust crates, tasks and editor extensions. Those changelogs are generated, not hand-maintained.

Merging the release pull request runs `.github/workflows/release.yml`. It checks the repository, builds and tests all targets, packs and smoke-tests the npm packages, attests the standalone CLI archives, publishes the npm packages and the `oxstyle`, `oxstyle_report`, `oxstyle_language_server` and `oxstyle_cli` crates through trusted publishing, verifies the published npm package, and creates the `v<version>` GitHub release with the CLI archives, Neovim plugin archive, Zed extension archive and `SHA256SUMS`. It then calls the VS Code publishing workflow for the Marketplace and Open VSX.

Publishing prerequisites for maintainers:

- The repository must allow GitHub Actions to create and approve pull requests for the release PR.
- npm, crates.io, VS Code Marketplace and Open VSX use trusted publishing with GitHub OIDC; no long-lived publish tokens are required.
- The VS Code publisher `oxstyle` must be configured in both extension registries and registered as a trusted publisher for the repository.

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
