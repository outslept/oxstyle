# Stylelint conformance suite

`oxstyle-conformance` evaluates upstream Stylelint rule tests against Oxstyle across the supported syntaxes. It extracts tests from pinned repository checkouts at runtime, isolates panics per case, and compares deterministic snapshots.

## Suites

| Suite | Rules |
| --- | --- |
| `stylelint` | Standard Stylelint rules |
| `stylelint-order` | `stylelint-order` rules |
| `stylelint-scss` | `stylelint-scss` rules |
| `stylelint-less` | `stylelint-less` rules |
| `stylelint-stylistic` | `@stylistic/stylelint-plugin` rules |

Each suite is pinned to a commit in `src/corpus.rs`. Repositories are cloned shallowly with sparse checkout into `repos/`, which is git-ignored. The runner needs Rust, Node.js and Git. It does not run `npm install`.

## Run

From the repository root:

```sh
just conformance-check                    # verify snapshots and fail on any panic
just conformance                          # run all suites and refresh snapshots
just conformance -- --suite stylelint-scss
just conformance -- color -v              # filter rules by substring and print failures
just conformance -- --clone               # clone or update pinned repositories only
just conformance -- --clean               # remove repos/
```

Cargo works the same way:

```sh
cargo run --release -p oxstyle-conformance -- --check
cargo run --release -p oxstyle-conformance -- --help
```

`--check` fails on a snapshot mismatch or any panic. It cannot be combined with rule filters or `--suite`. Filtered and suite-limited runs print to stdout and leave snapshots untouched. `-v` prints individual failure records and is enabled automatically for partial runs.

## Snapshots

| File | Contents |
| --- | --- |
| `snapshots/summary.snap` | Totals, per-syntax counts, failure categories and per-rule results |
| `snapshots/failures.snap` | Failure records with coordinates |
| `snapshots/formatters.snap` | Formatter output comparison against pinned Stylelint |

Refresh conformance snapshots with the runner. Regenerate formatter snapshots with `node tasks/conformance/scripts/formatters.mjs`. Do not edit snapshot files by hand.
