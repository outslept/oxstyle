---
title: Caching
description: Reuse clean lint results between Oxstyle runs with the file cache
outline: deep
---

# Caching

Large projects can reuse results for files that have not changed since the previous run. Caching is opt-in and stores only files that linted cleanly.

## Enable the cache

```sh
npx oxstyle "src/**/*.css" --cache
```

By default the cache file is `./.oxstylecache` relative to the working directory.

The `cache` config property enables the cache when the CLI flag is absent:

```json
{
  "cache": true
}
```

Pass `--no-cache` to disable caching even if the config enables it. When caching is disabled, Oxstyle removes the cache file for the configured location.

## Cache location

Use `--cache-location <PATH>` to choose a file or directory:

```sh
npx oxstyle "**/*.css" --cache --cache-location .cache/oxstyle
```

- If the path exists as a directory, or ends with a path separator, Oxstyle writes `.oxstylecache_<hash>` inside that directory. The hash is derived from the working directory so multiple projects can share a directory.
- Otherwise the path is used as the cache file. Parent directories are created when the cache is written.

`--cache-location` and `--cache-strategy` are CLI and Node API options. In a config file they are accepted but have no effect.

## Invalidation strategy

`--cache-strategy` accepts `metadata` (default) or `content`:

| Strategy | What is hashed for each file |
| --- | --- |
| `metadata` | File modification time and size. |
| `content` | The file contents. |

Cache hashes include the configuration of the first linted file in the run and the lint settings. Changing that configuration or settings such as `--fix` or `--quiet` invalidates entries on the next run. With nested configs, changing a different config file may not invalidate existing entries; remove the cache file (or run once with `--no-cache`) after editing a non-root config.

Use `content` when modification times are unreliable, such as restored build caches or generated files with preserved timestamps:

```sh
npx oxstyle "**/*.css" --cache --cache-strategy content
```

An unsupported strategy fails the run with:

```text
"<value>" cache strategy is unsupported. Specify either "metadata" or "content"
```

## What gets cached

- Only files with no warnings are stored. A file that reports problems has its cache entry removed so it is linted again next time.
- Ignored files are left out of cache updates and keep any existing cache entry untouched.
- Entries for files that no longer exist are pruned when the cache is saved.
- Missing, corrupt or old-format cache files are treated as empty.

Caching applies to file runs. In-memory input through `--stdin` or the Node API `code` option is not cached.

## CI usage

Persist `.cache/oxstyle` between CI jobs to reuse clean results. Make sure the cache key includes the config and dependency lockfile state so restored caches are meaningful.

```yaml
- uses: actions/cache@v4
  with:
    path: .cache/oxstyle
    key: oxstyle-${{ hashFiles('.oxstylerc.json', 'oxstyle.config.ts', 'pnpm-lock.yaml') }}
- run: npx oxstyle "src/**/*.css" --cache --cache-location .cache/oxstyle
```

Caching only skips clean files; files with warnings are linted again on every run. For a full clean verification in CI, run without `--cache` so every file is checked fresh.
