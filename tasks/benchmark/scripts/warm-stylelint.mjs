import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

import { PACKAGE_ROOT, countLines } from './lib.mjs';

const configFile = path.resolve(process.argv[2]);
const warmup = Number(process.argv[3] ?? 5);
const iterations = Number(process.argv[4] ?? 20);
const extension = (process.argv[5] ?? 'css').replace(/^\./, '').toLowerCase();
const customSyntaxName = process.argv[6] && process.argv[6] !== '-' ? process.argv[6] : undefined;
const roots = process.argv.slice(7).map((root) => path.resolve(root));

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
const lines = sources.reduce((sum, { text }) => sum + countLines(text), 0);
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
console.log(
  JSON.stringify({
    files: sources.length,
    lines,
    bytes,
    threads: 1,
    warmup,
    iterations,
    samples: times,
    warnings,
  }),
);
