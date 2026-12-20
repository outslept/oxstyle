# Stylelint conformance runner

`oxstyle-conformance` evaluates upstream Stylelint rule test suites against `oxstyle` across the
supported syntaxes (`css`, `scss`, `sass`, `less`), isolates panics per case, and maintains
deterministic snapshot files under `snapshots/`.

## Suites

The runner covers pinned checkouts of:

- Stylelint (standard rules)
- `stylelint-order`
- `stylelint-scss`
- `stylelint-less`
- `stylelint-stylistic`

Repositories are pinned by commit SHA in the runner source, cloned shallowly with sparse
checkouts into git-ignored `repos/`, and their JavaScript rule tests are extracted at runtime
with Node. No `npm install` or generated fixture corpus is needed.

## Running

From the repository root:

```sh
just conformance                              # run all suites and refresh snapshots
just conformance-check                        # verify snapshots and fail on any panic
just conformance -- --suite stylelint-scss    # run one upstream suite (repeatable)
just conformance -- --suite stylelint-stylistic
just conformance -- color -v                  # filter rules and print failures
just conformance -- --clone                   # clone or update pinned repositories only
just conformance -- --clean                   # remove cloned repositories
```

Direct Cargo invocation works the same way:

```sh
cargo run --release -p oxstyle-conformance -- --check
cargo run --release -p oxstyle-conformance -- --help
```

Partial runs print to stdout and leave snapshots untouched. `--check` cannot be combined with
rule filters or suite selection.

## Snapshots

- `snapshots/summary.snap` — global metrics, per-syntax breakdown, failure kinds and the
  per-rule conformance table.
- `snapshots/failures.snap` — one-line ledger of failing or panicking cases with canonical
  coordinates.
- `snapshots/formatters.snap` — Stylelint formatter output comparison, checked separately by
  `scripts/formatters.mjs`.

Never edit snapshots by hand. Refresh conformance snapshots with the runner, and regenerate
formatter snapshots with `node tasks/conformance/scripts/formatters.mjs` from the repository
root.

## Layout

- `src/` — Rust conformance runner and its local modules.
- `scripts/extract-tests.mjs` — extracts upstream rule test cases.
- `scripts/formatters.mjs` — checks formatter output against pinned Stylelint.
- `snapshots/` — committed conformance snapshots.
- `repos/` — local git-ignored upstream checkouts.
