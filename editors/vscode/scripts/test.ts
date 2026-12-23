// Bundle the VS Code TypeScript tests with esbuild and run them through
// `node --test`.
//
// Output goes to `test-dist/` and is removed before and after each run.

import * as esbuild from 'esbuild'
import { spawnSync } from 'node:child_process'
import { readdirSync, rmSync } from 'node:fs'
import * as path from 'node:path'
import process from 'node:process'
import { fileURLToPath } from 'node:url'

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..')
const testDir = path.join(root, 'test')
const outDir = path.join(root, 'test-dist')

const entries = readdirSync(testDir)
  .filter((name) => name.endsWith('.test.ts'))
  .map((name) => path.join('test', name))

if (entries.length === 0) {
  throw new Error('No TypeScript test files found in test/')
}

rmSync(outDir, { recursive: true, force: true })

await esbuild.build({
  absWorkingDir: root,
  entryPoints: entries,
  outdir: 'test-dist',
  // The package is ESM, so CommonJS test output needs a `.cjs` extension.
  outExtension: { '.js': '.cjs' },
  bundle: true,
  format: 'cjs',
  platform: 'node',
  target: 'node20',
  logLevel: 'info',
})

const outputs = readdirSync(outDir)
  .filter((name) => name.endsWith('.cjs'))
  .map((name) => path.join(outDir, name))

const result = spawnSync(process.execPath, ['--test', ...outputs], {
  cwd: root,
  stdio: 'inherit',
})

// Remove compiled tests even when the runner fails or exits non-zero.
rmSync(outDir, { recursive: true, force: true })
process.exit(result.status ?? 1)
