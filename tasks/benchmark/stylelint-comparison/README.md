# Benchmark for oxstyle and Stylelint

Manifest-driven real-world benchmarks comparing
[oxstyle](https://github.com/outslept/oxstyle) and
[Stylelint](https://stylelint.io), modeled after
[oxc-project/bench-linter](https://github.com/oxc-project/bench-linter).

Each project is pinned to an exact commit in `projects/*.json` and uses the
same Stylelint configuration and file set for both linters. The current setup
installs the `https://pkg.pr.new/stylelint@0f99a98` preview of Stylelint
(PR #9423, which adds the experimental `concurrency` option).

## Projects

-   **carbon-svelte** - Carbon Components Svelte SCSS (`standard-scss`)
-   **starlight** - Starlight Astro components (`standard`, `postcss-html` for
    Stylelint)
-   **gitlab** - GitLab stylesheets (`standard-scss`)
-   **primer-css** - Primer CSS SCSS (`standard-scss`)
-   **uikit** - UIkit Less (`standard-less`)
-   **semantic-ui-less** - Semantic UI LESS (`standard-less`)

Project manifests set the repository URL, exact commit SHA, optional sparse
checkout paths, the shared config in `configs/`, CLI target globs, the warm API
roots and file extension. Repositories are cloned into `tmp/repos/` and ignored
by git.

## Setup

Run from `tasks/benchmark/stylelint-comparison` with Node.js, pnpm, Rust, git,
and [hyperfine](https://github.com/sharkdp/hyperfine) available:

```sh
pnpm run init
```

`init` clones the pinned repositories (using sparse, blob-filtered checkouts),
verifies every checkout is at the manifest's full commit SHA (updating an
existing checkout if it differs), runs
`pnpm install --frozen-lockfile --ignore-scripts --config.strict-dep-builds=false`
from the repository root, and builds the release `oxstyle` binary. Useful options are `--project <ids>`,
`--skip-deps`, and `--skip-build`. The root `pnpm-lock.yaml` pins the Stylelint
preview tarball and all config packages, so reinstalling does not resolve newer
versions.

## CLI benchmarks

Run all projects, or one project:

```sh
pnpm run bench
pnpm run bench -- --project gitlab --runs 3 --warmup 1
```

The runner invokes hyperfine for `oxstyle` (default thread pool and
`RAYON_NUM_THREADS=1`) and `stylelint` on the same target globs and exports raw
JSON results to `tmp/results/cli/`. Pass `--concurrency <n|auto>` to add a
third command that benchmarks the preview Stylelint build with
`--concurrency <n|auto>`.

Environment overrides: `OXSTYLE_BIN` selects a different `oxstyle` binary and
`STYLELINT_BIN` selects a different `node_modules/stylelint/bin/stylelint.mjs`.

## Warm API benchmarks

Preload config and source files and measure only in-process linting with one
long-lived process per engine:

```sh
pnpm run bench:warm
pnpm run bench:warm -- --project starlight --warmup 5 --iterations 20
```

This builds the Rust API benchmark example and reports oxstyle with one Rayon
thread and with its default thread pool, Stylelint on one Node thread, and
Stylelint with `--concurrency 4` (change it with `--concurrency <n|off>`).
For the single-thread path, Stylelint is preloaded once and its per-run PostCSS
result cache is cleared before each pass so every pass parses and lints fresh
source. The concurrency path calls `stylelint.lint` with files and worker
threads in the warmed Node process; because Stylelint's worker path reads files
from disk and creates its worker pool per call, that column includes those
costs. Summary JSON is written to `tmp/results/warm/summary.json`.

## Diagnostic parity

Run `pnpm run bench:verify` to compare the same target files with the shared
config before timing. `Files matched` and diagnostic counts come from each
linter's JSON formatter; `Rules supported` is the number of enabled rules in the
shared config resolved by oxstyle; `Diagnostic parity` is the exact
`(file, rule, line, column)` multiset overlap divided by the union of both
diagnostic sets.

## Results

Single-machine run on Windows 10 Pro (build 19045), Intel Core i3-1115G4
(2 cores / 4 threads, 3.00 GHz), 8 GB RAM, Node.js 26.13.0, pnpm 12.18.0,
Stylelint preview `0f99a98`, and a release `oxstyle` build from this checkout.
Run the commands locally to reproduce; raw results are written under
`tmp/results/` and ignored by git.

### Diagnostic parity

| Project | Files matched | Rules supported | Stylelint diagnostics | oxstyle diagnostics | Diagnostic parity |
| --- | ---: | ---: | ---: | ---: | ---: |
| carbon-svelte | 289 | 108 | 4693 | 4694 | 99.98% |
| gitlab | 231 | 108 | 4266 | 4266 | 100.0% |
| primer-css | 113 | 108 | 1332 | 1332 | 100.0% |
| semantic-ui-less | 46 | 82 | 8263 | 8263 | 100.0% |
| starlight | 53 | 86 | 294 | 294 | 100.0% |
| uikit | 147 | 82 | 2084 | 2084 | 100.0% |

`carbon-svelte` has one extra `scss/at-if-no-null` warning on an
`@else if ... == null` comparison. The conformance target
(`stylelint-scss` main at `f45bafce3aac`) checks `@else if`, while the released
`stylelint-scss 7.5.0` pinned by the benchmark's config package does not yet
include that change. The parity metric compares exact
`(file, rule, line, column)` multisets and does not include message text.

### Warm API

Preload config and source files, then report median (p95) milliseconds from 20
measured passes after 5 warmup passes. `oxstyle` default uses the machine's
Rayon thread pool (4 threads here). Stylelint concurrency 4 includes its worker
pool and file-read costs per pass.

| Project | Files | oxstyle (1 thread) | oxstyle (default threads) | Stylelint (1 thread) | Stylelint (concurrency 4) | Comparison: Stylelint 1 thread vs oxstyle 1 thread | Comparison: Stylelint concurrency 4 vs oxstyle default threads |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| carbon-svelte | 289 | 172.2 (205.3) | 78.8 (83.7) | 6734.6 (6861.7) | 6984.0 (7150.5) | 39.1x | 88.7x |
| gitlab | 231 | 143.8 (165.2) | 62.7 (78.4) | 1902.5 (2690.0) | 3229.8 (3274.0) | 13.2x | 51.5x |
| primer-css | 113 | 27.3 (29.6) | 12.5 (13.7) | 396.8 (417.0) | 2141.5 (2273.2) | 14.5x | 170.7x |
| semantic-ui-less | 46 | 93.3 (97.7) | 47.2 (50.4) | 904.1 (978.6) | 2920.3 (2966.1) | 9.7x | 61.9x |
| starlight | 53 | 11.4 (11.7) | 5.7 (6.5) | 114.0 (122.4) | 1552.9 (1602.2) | 10.0x | 273.1x |
| uikit | 147 | 46.2 (48.4) | 23.8 (24.8) | 442.7 (494.9) | 2298.7 (2401.3) | 9.6x | 96.6x |

### CLI

Hyperfine mean ± standard deviation milliseconds from 5 measured runs after 1
warmup run, including process startup and file discovery.

| Project | Files | oxstyle (default threads) | oxstyle (1 thread) | Stylelint | Comparison: Stylelint vs oxstyle |
| --- | ---: | ---: | ---: | ---: | ---: |
| carbon-svelte | 289 | 109.5 ± 3.0 | 204.7 ± 3.2 | 9282.7 ± 892.3 | 84.7x |
| gitlab | 231 | 77.4 ± 3.1 | 152.2 ± 5.1 | 3065.3 ± 139.8 | 39.6x |
| primer-css | 113 | 30.6 ± 0.7 | 55.9 ± 1.3 | 1554.1 ± 118.0 | 50.8x |
| semantic-ui-less | 46 | 71.3 ± 2.6 | 114.0 ± 3.0 | 2683.5 ± 233.7 | 37.6x |
| starlight | 53 | 16.6 ± 0.7 | 24.0 ± 0.2 | 927.9 ± 6.4 | 55.8x |
| uikit | 147 | 37.6 ± 1.6 | 65.0 ± 1.3 | 1473.5 ± 27.5 | 39.1x |

A comparison value is the Stylelint time divided by the oxstyle time for the
adjacent columns.

## Checking a clean run

All generated repositories and results live under ignored `tmp/`. To reproduce
a run from scratch, remove `tmp/` and execute `pnpm run init`, then
`pnpm run bench:verify`, `pnpm run bench`, and `pnpm run bench:warm`. The
manifest refs and lockfile are the only inputs; no benchmark step rewrites
pinned files or snapshots.
