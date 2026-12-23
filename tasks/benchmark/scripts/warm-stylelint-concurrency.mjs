import fs from 'node:fs';
import path from 'node:path';
import { pathToFileURL } from 'node:url';

import { PACKAGE_ROOT, countLines } from './lib.mjs';

const configFile = path.resolve(process.argv[2]);
const warmup = Number(process.argv[3] ?? 5);
const iterations = Number(process.argv[4] ?? 20);
const extension = (process.argv[5] ?? 'css').replace(/^\./, '').toLowerCase();
const customSyntaxName = process.argv[6] && process.argv[6] !== '-' ? process.argv[6] : undefined;
const rawConcurrency = process.argv[7] ?? '4';
const concurrency = rawConcurrency === 'auto' ? 'auto' : Number(rawConcurrency);
const roots = process.argv.slice(8).map((root) => path.resolve(root));

function collectFiles(root, out) {
  for (const entry of fs.readdirSync(root, { withFileTypes: true })) {
    const full = path.join(root, entry.name);
    if (entry.isDirectory()) collectFiles(full, out);
    else if (entry.name.toLowerCase().endsWith(`.${extension}`)) out.push(full);
  }
}

const packageDir = process.env.STYLELINT_PACKAGE_DIR
  ? path.resolve(process.env.STYLELINT_PACKAGE_DIR)
  : undefined;
let stylelint;
if (packageDir) {
  stylelint = (
    await import(pathToFileURL(path.join(packageDir, 'lib', 'index.mjs')).href)
  ).default;
} else {
  stylelint = (await import('stylelint')).default;
}

const files = [];
for (const root of roots) collectFiles(root, files);
const uniqueFiles = [...new Set(files)].sort();
const sources = uniqueFiles.map((file) => ({ file, text: fs.readFileSync(file, 'utf8') }));
const lines = sources.reduce((sum, { text }) => sum + countLines(text), 0);
const bytes = sources.reduce((sum, { text }) => sum + Buffer.byteLength(text), 0);
const inputFiles = uniqueFiles.map((file) => file.replaceAll('\\', '/'));

const baseOptions = {
  // The public file-based API exercises Stylelint's worker concurrency path.
  files: inputFiles,
  configFile,
  cwd: PACKAGE_ROOT,
  configBasedir: PACKAGE_ROOT,
  concurrency,
  color: false,
};
if (customSyntaxName) baseOptions.customSyntax = customSyntaxName;

async function runPass() {
  const start = performance.now();
  const result = await stylelint.lint(baseOptions);
  const warnings = result.results.reduce((sum, file) => sum + file.warnings.length, 0);
  return [performance.now() - start, warnings];
}

for (let i = 0; i < warmup; i++) await runPass();
const times = [];
let warnings = 0;
for (let i = 0; i < iterations; i++) {
  const [duration, count] = await runPass();
  times.push(duration);
  warnings = count;
}
console.log(
  JSON.stringify({
    files: sources.length,
    lines,
    bytes,
    threads: concurrency,
    warmup,
    iterations,
    samples: times,
    warnings,
  }),
);
