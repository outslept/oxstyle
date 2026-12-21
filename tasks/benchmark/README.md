# Benchmarks

Benchmark tooling for `oxstyle`, modeled after oxc's `tasks/benchmark`:

- Criterion benchmarks for linting and fixing (`benches/`, documented below)
- the `oxstyle-bench` CLI for synthetic system workspaces
- [`stylelint-comparison/`](stylelint-comparison/README.md), a standalone Node project
  comparing `oxstyle` with Stylelint on real repositories (excluded from the Cargo package)

## Criterion benchmarks

Criterion inputs are real-world CSS / SCSS / Less / Sass files pinned by URL and cached
in `target/benchmark-inputs` on first run. They are downloaded once; later runs
work offline.

```sh
# Run everything
just benchmark

# Run one benchmark binary
just benchmark --bench linter
just benchmark --bench fix

# Save and compare baselines (critcmp: cargo binstall critcmp)
cargo bench -p oxstyle-benchmark --bench linter -- --save-baseline pr
git checkout main
cargo bench -p oxstyle-benchmark --bench linter -- --save-baseline main
critcmp main pr
```

Benches:

- `linter` - `oxstyle::lint_source` with the syntax-matching standard
  preset (`standard`, `standard-scss`, `standard-less`).
- `fix` - `lint_source` with `FixMode::Strict` and the same presets.

The parser is owned by `oxc-css-parser` and benchmarked there; oxstyle only
benchmarks its own linting and fixing pipeline.

## Stylelint comparison

[`stylelint-comparison/`](stylelint-comparison/README.md) contains the
manifest-driven real-world comparison against Stylelint on 6 pinned projects
across SCSS, Less and Astro, with both CLI and warm in-process API benchmark
modes plus a diagnostic-parity verification mode. It uses `hyperfine`, has its
own setup script, and is a standalone Node project, not part of the Cargo
package or workspace build.

## System benchmarking

`oxstyle-bench system` mirrors Stylelint's `scripts/benchmarking` runner. It
generates deterministic synthetic workspaces (`small`, `medium`, `large`,
`xlarge`) with realistic CSS/SCSS/Less/PCSS files, rules, overrides, built-in
presets and reference files, then measures the library API and the `oxstyle`
CLI in fresh child processes. `API` means a fresh `api-worker` process that
includes config loading, file discovery, file I/O and linting, but excludes
process startup and CLI parsing; it is distinct from the warm long-lived API
benchmark in `stylelint-comparison`. Timing statistics (trimmed mean, median,
CV, p95), peak RSS and per-file cost are reported as text or JSON. Progress
messages go to stderr, so `--output json` writes only JSON to stdout.

```sh
# Generate and benchmark all sizes, API and CLI modes.
just benchmark-system

# Only the small and medium workspaces, API mode.
just benchmark-system --sizes=small,medium --modes=api

# Faster local smoke run.
just benchmark-system --sizes=small --iterations=3 --warmup=1

# Save a baseline, then compare another run against it.
just benchmark-system --sizes=medium --save=baseline.json
just benchmark-system --sizes=medium --compare=baseline.json

# Compare two saved reports directly, or show a saved report.
cargo run --locked --release -p oxstyle-benchmark --bin oxstyle-bench -- \
  system --compare=old.json --compare-to=new.json
cargo run --locked --release -p oxstyle-benchmark --bin oxstyle-bench -- \
  system --show=results.json
```

JS plugins and custom syntax modules are unsupported (D2), so the generated
configs use only built-in rules and presets. The CLI mode resolves the
`oxstyle` binary next to `oxstyle-bench` (or `OXSTYLE_BIN`); `just benchmark-system`
builds the release binary first. Peak RSS is queried from the OS on Windows and
sampled from `/proc` on Linux; other platforms report `N/A`. Workspace metrics
distinguish configured rule entries, explicitly enabled/disabled entries,
resolved active rules per file, and generated/declared overrides.
