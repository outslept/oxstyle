# Benchmark for oxstyle and Stylelint

Manifest-driven comparison against Stylelint on six pinned real-world projects
using the same Stylelint config and file set:
[Carbon Svelte](https://github.com/carbon-design-system/carbon-components-svelte/tree/f8147250ef14c75b091c2b354f07f11b87e4ab60),
[Starlight](https://github.com/withastro/starlight/tree/38ba094af1d8ce0568a3c4ebe75d30bb953e251b),
[GitLab](https://github.com/gitlabhq/gitlabhq/tree/d7b9a6176ab4e279465ba3ee09922cde2b74de47),
[Primer CSS](https://github.com/primer/css/tree/116bef30a432d1f223e7b2951b87461ff91d49a2),
[UIkit](https://github.com/uikit/uikit/tree/5d8b55bea6cffc304279e0c2cd0a9ef1721b48fa), and
[Semantic UI LESS](https://github.com/Semantic-Org/Semantic-UI-LESS/tree/806bd67fcc445ce254a55a7dd153dae408f4485d).

## Pipeline benchmark

Criterion `linter` and `fix` benches measure `oxstyle::lint_source` on pinned
real-world inputs cached in `target/benchmark-inputs`. Run them with
`just benchmark` or `just benchmark --bench linter`. CI compares per-benchmark
instruction counts through `.github/workflows/benchmark.yml` and
`.github/scripts/benchmark-instructions.sh`.

## Run

```sh
pnpm run init # clone pinned repos, install deps, build release oxstyle
pnpm run bench:verify
pnpm run bench
pnpm run bench:warm
```

`bench:verify` compares `(file, rule, line, column)` diagnostic multisets only,
not warning text, severity, ordering, or fixes; `bench` measures the CLI;
`bench:warm` builds the Rust `files_api_bench` example and measures in-process
linting. Commands accept `--project <ids>` and their benchmark-specific options,
including `--concurrency <n|auto>` for `bench` and `--concurrency <n|off>` for
`bench:warm`.

## Results

Windows 10 Pro, Intel Core i3-1115G4 (4 threads), 8 GB RAM, Node.js 26.13.0,
pnpm 12.18.0, Stylelint preview `0f99a98` (PR #9423 concurrency build),
`stylelint-scss` `f45bafce3aac`, release `oxstyle` build from this checkout.
Single-machine run; timings are indicative and vary with host load.

### Diagnostic parity

| Project | Files matched | Rules supported | Stylelint diagnostics | oxstyle diagnostics | Diagnostic parity |
| --- | ---: | ---: | ---: | ---: | ---: |
| carbon-svelte | 289 | 108 | 4694 | 4694 | 100.0% |
| gitlab | 231 | 108 | 4266 | 4266 | 100.0% |
| primer-css | 113 | 108 | 1332 | 1332 | 100.0% |
| semantic-ui-less | 46 | 82 | 8263 | 8263 | 100.0% |
| starlight | 53 | 86 | 294 | 294 | 100.0% |
| uikit | 147 | 82 | 2084 | 2084 | 100.0% |

### Warm API

Median (p95) milliseconds from 20 measured passes after 5 warmup passes.
`oxstyle` default uses 4 Rayon threads; `Stylelint (concurrency 4)` uses the
preview build's concurrency option.

| Project | Files | oxstyle (1 thread) | oxstyle (default threads) | Stylelint (1 thread) | Stylelint (concurrency 4) | Comparison: Stylelint 1 thread vs oxstyle 1 thread | Comparison: Stylelint concurrency 4 vs oxstyle default threads |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| carbon-svelte | 289 | 175.5 (188.3) | 94.8 (101.7) | 7275.9 (8492.9) | 7045.2 (7446.4) | 41.5x | 74.4x |
| gitlab | 231 | 103.9 (108.2) | 61.2 (66.5) | 1563.3 (1642.0) | 3404.0 (3449.9) | 15.1x | 55.6x |
| primer-css | 113 | 27.5 (31.0) | 12.8 (20.4) | 390.5 (421.6) | 2142.8 (2192.0) | 14.2x | 167.8x |
| semantic-ui-less | 46 | 91.7 (96.7) | 51.6 (55.7) | 918.8 (995.7) | 2793.5 (2843.4) | 10.0x | 54.1x |
| starlight | 53 | 11.0 (11.9) | 5.6 (6.1) | 106.7 (119.2) | 1475.3 (1491.7) | 9.7x | 263.6x |
| uikit | 147 | 43.5 (46.8) | 20.3 (20.8) | 397.7 (461.4) | 1954.1 (2000.3) | 9.2x | 96.2x |

### CLI

Hyperfine mean ± standard deviation milliseconds from 5 measured runs after 1
warmup run, including process startup and file discovery.

| Project | Files | oxstyle (default threads) | oxstyle (1 thread) | Stylelint | Comparison: Stylelint vs oxstyle |
| --- | ---: | ---: | ---: | ---: | ---: |
| carbon-svelte | 289 | 101.9 ± 3.0 | 204.6 ± 3.7 | 7711.6 ± 39.6 | 75.7x |
| gitlab | 231 | 75.9 ± 4.9 | 144.4 ± 2.4 | 2876.0 ± 32.5 | 37.9x |
| primer-css | 113 | 29.1 ± 1.2 | 52.0 ± 1.5 | 1385.7 ± 10.8 | 47.6x |
| semantic-ui-less | 46 | 67.1 ± 13.3 | 113.0 ± 2.8 | 2507.1 ± 100.7 | 37.4x |
| starlight | 53 | 15.3 ± 0.3 | 24.3 ± 1.3 | 897.7 ± 15.5 | 58.6x |
| uikit | 147 | 34.4 ± 0.9 | 65.2 ± 2.5 | 1439.3 ± 69.5 | 41.8x |
