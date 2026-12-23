// Child process for `warm.mjs`: lint the same sources in-process through
// Stylelint's JS API and print one summary line.
//
// Arguments: <config> <warmup> <iterations> <extension> <customSyntax|-> <root>...

import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

import { PACKAGE_ROOT } from './lib.mjs';

const configFile = path.resolve(process.argv[2]);
const warmup = Number(process.argv[3] ?? 5);
const iterations = Number(process.argv[4] ?? 20);
const extension = (process.argv[5] ?? 'css').replace(/^\./, '').toLowerCase();
const customSyntaxName = process.argv[6] && process.argv[6] !== '-' ? process.argv[6] : undefined;
const roots = process.argv.slice(7).map((root) => path.resolve(root));

// Match the Rust example: a trailing newline does not add an extra line.
function lineCount(text) {
  if (text.length === 0) return 0;
  const lines = text.split(/\r\n|\r|\n/);
  if (lines.at(-1) === '') lines.pop();
  return lines.length;
}

// Sort samples and return median, nearest-rank p95, min and max.
function stats(values) {
  const times = [...values].sort((a, b) => a - b);
  const len = times.length;
  const median =
    len % 2 === 0
      ? (times[len / 2 - 1] + times[len / 2]) / 2
      : times[Math.floor(len / 2)];
  const p95Rank = Math.min(len, Math.max(1, Math.ceil(len * 0.95)));
  return [median, times[p95Rank - 1], times[0], times[len - 1]];
}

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
let lintSource;
if (packageDir) {
  stylelint = (
    await import(pathToFileURL(path.join(packageDir, 'lib', 'index.mjs')).href)
  ).default;
  lintSource = (
    await import(pathToFileURL(path.join(packageDir, 'lib', 'lintSource.mjs')).href)
  ).default;
} else {
  stylelint = (await import('stylelint')).default;
  const entry = fileURLToPath(import.meta.resolve('stylelint'));
  lintSource = (
    await import(pathToFileURL(path.join(path.dirname(entry), 'lintSource.mjs')).href)
  ).default;
}

const files = [];
for (const root of roots) collectFiles(root, files);
const uniqueFiles = [...new Set(files)].sort();
const sources = uniqueFiles.map((file) => ({ file, text: fs.readFileSync(file, 'utf8') }));
const lines = sources.reduce((sum, { text }) => sum + lineCount(text), 0);
const bytes = sources.reduce((sum, { text }) => sum + Buffer.byteLength(text), 0);

const resolvedConfig = await stylelint.resolveConfig(uniqueFiles[0], {
  configFile,
  cwd: PACKAGE_ROOT,
  configBasedir: PACKAGE_ROOT,
});
if (!resolvedConfig) throw new Error(`No Stylelint configuration for ${uniqueFiles[0]}`);
const linterOptions = {
  config: resolvedConfig,
  cwd: PACKAGE_ROOT,
  configBasedir: PACKAGE_ROOT,
  color: false,
};
if (customSyntaxName) linterOptions.customSyntax = customSyntaxName;
// Use the private linter entry to run one pass over all sources and clear its
// parse cache between passes so every iteration does the same work.
const linter = stylelint._createLinter(linterOptions);

console.log(
  `files=${sources.length} lines=${lines} bytes=${bytes} threads=1 warmup=${warmup} iterations=${iterations}`,
);

async function runPass() {
  // Without clearing this cache, warm passes reuse parsed PostCSS results.
  linter._postcssResultCache.clear();
  const start = performance.now();
  const results = await Promise.all(
    sources.map(({ file, text }) => lintSource(linter, { code: text, codeFilename: file })),
  );
  const warnings = results.reduce(
    (sum, result) =>
      sum +
      result.messages.filter(
        (message) => !['deprecation', 'invalidOption', 'parseError'].includes(message.stylelintType),
      ).length,
    0,
  );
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
const [median, p95, min, max] = stats(times);
console.log(
  `stylelint api in-process: median=${median.toFixed(3)}ms p95=${p95.toFixed(3)}ms min=${min.toFixed(3)}ms max=${max.toFixed(3)}ms warnings=${warnings}`,
);
