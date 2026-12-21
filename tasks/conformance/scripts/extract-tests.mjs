// Extracts Stylelint / plugin rule test cases as JSON for the conformance
// runner. Runs against a cloned upstream checkout with no `node_modules`:
// external imports are replaced with inert stubs, and the test files are
// imported only to record their `testRule(...)` schemas.
//
// Usage: node tasks/conformance/scripts/extract-tests.mjs

import fs from 'node:fs';
import Module from 'node:module';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const SUITES = {
  standard: {
    repo: 'stylelint',
    root: 'lib',
    rules: 'lib/rules',
    testPath: '__tests__/index.mjs',
  },
  order: {
    repo: 'stylelint-order',
    root: 'rules',
    rules: 'rules',
    testPath: 'tests',
  },
  scss: {
    repo: 'stylelint-scss',
    root: 'src',
    rules: 'src/rules',
    testPath: '__tests__/index.js',
  },
  less: {
    repo: 'stylelint-less',
    root: 'packages/stylelint-less/src',
    rules: 'packages/stylelint-less/src/rules',
    testPath: '__tests__/index.js',
  },
  stylistic: {
    repo: 'stylelint-stylistic',
    root: 'lib',
    rules: 'lib/rules',
    testPath: 'index.test.ts',
    style: 'stylistic',
    syntaxRules: {
      less: 'lib/syntaxes/less/rules',
      scss: 'lib/syntaxes/scss/rules',
    },
  },
};

const conformanceDir = path.resolve(import.meta.dirname, '..');
const reposDir = path.join(conformanceDir, 'repos');
const extractionCache = process.env.OXSTYLE_EXTRACT_CACHE;
if (extractionCache && fs.existsSync(extractionCache)) {
  fs.writeSync(1, fs.readFileSync(extractionCache));
  process.exit(0);
}
const stubDir = fs.mkdtempSync(path.join(os.tmpdir(), 'oxstyle-extract-'));

const fileUrl = (file) => pathToFileURL(file).href;
const suiteRepo = (suite) => path.join(reposDir, suite.repo);
const suiteRulesDir = (suite) => path.join(suiteRepo(suite), suite.rules);

const suitePrefix = (suiteName, separator) =>
  suiteName === 'standard' ? '' : `${suiteName}${separator}`;

function fail(message, error) {
  const detail = error ? `${message}: ${error.stack ?? error}` : message;
  process.stderr.write(`extract-tests: ${detail}\n`);
  if (process.env.OX_KEEP_STUB) {
    process.stderr.write(`stubs kept in ${stubDir}\n`);
  } else {
    fs.rmSync(stubDir, { recursive: true, force: true });
  }
  process.exit(1);
}

// --- Discover external imports so every one can be stubbed ---------------

const specs = new Map();

function addSpec(spec, names = []) {
  if (
    spec.startsWith('.') ||
    spec.startsWith('/') ||
    spec.startsWith('file:') ||
    spec.startsWith('node:') ||
    spec.startsWith('data:') ||
    Module.isBuiltin(spec)
  ) {
    return;
  }

  if (!specs.has(spec)) {specs.set(spec, new Set());}

  for (const name of names) {specs.get(spec).add(name);}
}

function collectImports(file) {
  const source = fs.readFileSync(file, 'utf8');

  for (const match of source.matchAll(/import\s+([^'";]+?)\s+from\s*['"]([^'"]+)['"]/g)) {
    const names = [];
    const braces = match[1].match(/\{([\s\S]*?)\}/);

    if (braces) {
      for (const part of braces[1].split(',')) {
        const name = part.trim().replace(/^type\s+/, '').split(/\s+as\s+/)[0].trim();

        if (name) {names.push(name);}
      }
    }

    addSpec(match[2], names);
  }

  for (const match of source.matchAll(/export\s+[^'";]+?\s+from\s*['"]([^'"]+)['"]/g)) {
    addSpec(match[1], []);
  }

  for (const match of source.matchAll(/require\(['"]([^'"]+)['"]\)/g)) {
    addSpec(match[1], []);
  }
}

function walkFiles(dir, out = []) {
  if (!fs.existsSync(dir)) {return out;}

  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);

    if (entry.isDirectory()) {
      if (entry.name === 'node_modules' || entry.name === 'fixtures') {continue;}

      walkFiles(full, out);
    } else if (
      /\.(?:m?js|cjs|mts|cts|ts)$/.test(entry.name) &&
      !entry.name.endsWith('.d.ts')
    ) {
      out.push(full);
    }
  }

  return out;
}

for (const suite of Object.values(SUITES)) {
  const repo = suiteRepo(suite);
  const rulesDir = suiteRulesDir(suite);

  if (!fs.existsSync(rulesDir)) {
    fail(`rules directory not found: ${rulesDir}`);
  }

  for (const file of walkFiles(path.join(repo, suite.root))) {
    collectImports(file);
  }
}

function proxySource() {
  return `
const makeProxy = () => {
  const fn = function () { return makeProxy(); };
  return new Proxy(fn, {
    get(_target, prop) {
      if (prop === 'then') return undefined;
      if (prop === Symbol.toPrimitive) return () => '';
      if (prop === 'toString') return () => '';
      if (prop === 'valueOf') return () => 0;
      if (prop === 'length') return 0;
      if (prop === 'name') return '';
      if (prop === Symbol.iterator) return function* () {};
      return makeProxy();
    },
    apply() { return makeProxy(); },
    construct() { return makeProxy(); },
  });
};
`;
}

function stripIndent(strings, ...vals) {
  let text = String.raw({ raw: strings }, ...vals);
  text = text.replace(/^\r?\n/, '').replace(/\r?\n[ \t]*$/, '');
  const lines = text.split('\n');

  const indents = lines
    .filter((line) => line.trim().length > 0)
    .map((line) => (line.match(/^[ \t]*/) || [''])[0].length);

  const min = indents.length ? Math.min(...indents) : 0;

  return lines.map((line) => line.slice(min)).join('\n');
}

const special = {
  vitest: `
const noop = () => {};
export const describe = (_name, fn) => { if (typeof fn === 'function') fn(); };
describe.only = describe; describe.skip = noop; describe.each = () => () => {};
export const it = noop; it.only = noop; it.skip = noop; it.each = () => noop;
export const test = it;
test.only = noop; test.skip = noop; test.each = () => noop;
export const beforeAll = noop;
export const afterAll = noop;
export const beforeEach = noop;
export const afterEach = noop;
export const expect = makeProxy();
export const assert = makeProxy();
export const vi = makeProxy();
export default { describe, it, test, expect, vi, assert, beforeAll, afterAll, beforeEach, afterEach };
`,
  '@morev/stylelint-testing-library': `
export const createTestUtils = (options = {}) => ({
  createTestRule: (defaults = {}) => {
    if (typeof globalThis.createTestRule === 'function') {
      return globalThis.createTestRule({
        ...(options && options.autoStripIndent ? { autoStripIndent: true } : {}),
        ...(defaults && typeof defaults === 'object' ? defaults : {}),
      });
    }
    return () => {};
  },
  createTestRuleConfig: (...args) =>
    typeof globalThis.createTestRuleConfig === 'function'
      ? globalThis.createTestRuleConfig(...args)
      : () => {},
});
export default { createTestUtils };
`,
  stylelint: `
function ruleMessages(ruleName, messages) {
  const out = {};
  for (const [id, text] of Object.entries(messages)) {
    if (typeof text === 'string') {
      out[id] = text + ' (' + ruleName + ')';
    } else {
      out[id] = (...args) => text(...args) + ' (' + ruleName + ')';
      Object.defineProperty(out[id], 'length', { value: text.length });
    }
  }
  return out;
}
const proxied = (target) => new Proxy(target, {
  get(target, key) {
    if (key in target) return target[key];
    return makeProxy();
  },
});
const utils = proxied({
  ruleMessages,
  validateOptions: () => true,
  report: () => {},
  checkAgainstRule: async () => {},
  addEmptyLineBefore: () => '',
  removeEmptyLinesBefore: () => '',
  whitespaceChecker: () => new Proxy({}, { get: () => () => {} }),
});
const stylelint = proxied({
  utils,
  createPlugin: (name, rule) => ({ ruleName: name, rule }),
  report: () => {},
  lint: async () => makeProxy(),
});
const out = {
  default: stylelint,
  utils,
  createPlugin: stylelint.createPlugin,
  report: stylelint.report,
  lint: stylelint.lint,
};
for (const name of __NAMES__) if (!(name in out)) out[name] = makeProxy();
export default stylelint;
__EXPORTS__
`,
  'stylelint-test-rule-node': `
const fn = (arg) => {
  if (globalThis.__oxstyleRecord) globalThis.__oxstyleRecord(arg);
  return fn;
};
fn.only = fn;
fn.skip = () => {};
export const testRule = fn;
export const createTestRule = (defaults = {}) =>
  typeof globalThis.createTestRule === 'function'
    ? globalThis.createTestRule(defaults)
    : fn;
export const testRuleConfigs = () => {};
export default fn;
`,
  'jest-preset-stylelint': `
export const getTestRule = () => (arg) => {
  if (globalThis.__oxstyleRecord) globalThis.__oxstyleRecord(arg);
};
export const testRule = (arg) => {
  if (globalThis.__oxstyleRecord) globalThis.__oxstyleRecord(arg);
};
export default { getTestRule };
`,
  'common-tags': `
const tag = ${stripIndent.toString()};
export { tag as stripIndent, tag as dedent };
export default { stripIndent: tag, dedent: tag };
`,
  'known-css-properties': `
export const all = [];
export default { all: [] };
`,
};

function renderExports(names, excluded = []) {
  const lines = [];

  for (const name of names) {
    if (name === 'default' || excluded.includes(name)) {
      continue;
    }

    lines.push(`export const ${name} = makeProxy();`);
  }

  return lines.join('\n');
}

const refs = new Map();
const jsonStub = path.join(stubDir, 'syntax-patches.json');
const syntaxPatches = { next: { properties: {}, types: {} }, properties: {}, types: {} };

fs.writeFileSync(jsonStub, JSON.stringify(syntaxPatches));

for (const [spec, names] of specs) {
  const stubPath = path.join(stubDir, `stub-${refs.size}.mjs`);
  let source;

  if (special[spec]) {
    source = special[spec]
      .replaceAll('__NAMES__', JSON.stringify([...names]))
      .replace('__EXPORTS__', renderExports(names, ['utils', 'createPlugin', 'report', 'lint']));
  } else {
    source = '\nexport default makeProxy();\n' + renderExports(names);
  }

  fs.writeFileSync(stubPath, proxySource() + source);
  refs.set(spec, fileUrl(stubPath));
}

Module.registerHooks({
  resolve(specifier, context, nextResolve) {
    if (specifier === '@csstools/css-syntax-patches-for-csstree') {
      return { shortCircuit: true, url: fileUrl(jsonStub), format: 'json' };
    }

    if (refs.has(specifier)) {
      return { shortCircuit: true, url: refs.get(specifier), format: 'module' };
    }

    if (specifier === 'node:test') {
      return {
        shortCircuit: true,
        url:
          'data:text/javascript,' +
          encodeURIComponent(
            'const noop = () => {};' +
              'const describe = (_name, fn) => { if (typeof fn === "function") fn(); };' +
              'describe.only = describe; describe.skip = noop;' +
              'const it = noop; it.only = noop; it.skip = noop;' +
              'export { describe, it, it as test, noop as before, noop as after, noop as beforeEach, noop as afterEach };' +
              'export default { describe, it, test: it, before: noop, after: noop, beforeEach: noop, afterEach: noop };',
          ),
        format: 'module',
      };
    }

    if ((specifier.startsWith('.') || specifier.startsWith('/')) && context.parentURL?.startsWith('file:')) {
      const base = path.resolve(path.dirname(fileURLToPath(context.parentURL)), specifier);
      const candidates = [base, base + '.js', base + '.mjs', path.join(base, 'index.js'), path.join(base, 'index.mjs')];

      for (const candidate of candidates) {
        try {
          if (fs.statSync(candidate).isFile()) {
            const ts = candidate.endsWith('.ts') || candidate.endsWith('.mts') || candidate.endsWith('.cts');
            return {
              shortCircuit: true,
              url: fileUrl(candidate),
              ...(ts ? {} : { format: candidate.endsWith('.cjs') ? 'commonjs' : 'module' }),
            };
          }
        } catch {
          // the next candidate
        }
      }
    }

    return nextResolve(specifier, context);
  },
  load(url, context, nextLoad) {
    if (
      url.endsWith('/postcss-naive-css-in-js.cjs') ||
      url.endsWith(String.raw`\postcss-naive-css-in-js.cjs`)
    ) {
      return {
        shortCircuit: true,
        format: 'commonjs',
        source: 'module.exports = { parse() {}, stringify() {} };',
      };
    }

    if (url.endsWith('/vitest.helpers.ts')) {
      return {
        shortCircuit: true,
        format: 'module',
        source: `
export const pick = (list, index = 0) => list[index];
export const race = async () => ({ ours: undefined, theirs: undefined, left: [] });
`,
      };
    }

    return nextLoad(url, context);
  },
});

let currentSchemas = [];

const recordRule = (arg) => {
  if (arg && (Array.isArray(arg.accept) || Array.isArray(arg.reject) || arg.ruleName)) {
    currentSchemas.push(arg);
  }

  return recordRule;
};

recordRule.only = recordRule;

recordRule.skip = () => {};

globalThis.__oxstyleRecord = recordRule;

globalThis.createTestRule = (defaults = {}) => {
  const fn = (schema = {}) => {
    const caseSchema = schema && typeof schema === 'object' ? schema : {};
    const merged = { ...(defaults && typeof defaults === 'object' ? defaults : {}), ...caseSchema };

    // Keep the factory's autoStripIndent when the group does not spell it.
    if (caseSchema.autoStripIndent === undefined && defaults && typeof defaults === 'object') {
      merged.autoStripIndent = defaults.autoStripIndent;
    }

    recordRule(merged);
    return fn;
  };

  fn.only = fn;
  fn.skip = () => {};

  return fn;
};

globalThis.createTestRuleConfig = () => () => {};

globalThis.describe = (_name, fn) => fn();

globalThis.it = () => {};

globalThis.test = () => {};

globalThis.beforeEach = () => {};

globalThis.afterEach = () => {};

globalThis.testRule = recordRule;

globalThis.testConfig = () => {};

globalThis.dedent = (strings) =>
  strings[0].replaceAll(/^[ \t]+/gm, '').replaceAll(/^\s*\n/gm, '');

globalThis.stripIndent = stripIndent;

const JS_FN_MARKER = '__oxstyle_JS_FUNCTION__';

function normValue(value) {
  if (typeof value === 'function') {
    return JS_FN_MARKER;
  }

  if (value instanceof RegExp) {
    return value.toString();
  }

  if (Array.isArray(value)) {
    return value.map(normValue);
  }

  if (value && typeof value === 'object') {
    const out = {};

    for (const [key, item] of Object.entries(value)) {
      out[key] = normValue(item);
    }

    return out;
  }

  return value;
}

function normMessage(message) {
  if (message === null || message === undefined) {
    return null;
  }

  if (typeof message === 'function') {
    return JS_FN_MARKER;
  }

  return message instanceof RegExp ? message.toString() : String(message);
}

function filename(value) {
  if (!value) {return null;}

  const parts = String(value).split(/[\\/]/);

  return parts.at(-1);
}

function normWarning(warning) {
  const hasFix = Object.prototype.hasOwnProperty.call(warning, 'fix');
  const editInfo =
    warning.fix && Array.isArray(warning.fix.range)
      ? { range: warning.fix.range, text: warning.fix.text }
      : null;

  return {
    hasFix,
    rule: warning.rule === undefined || warning.rule === null ? null : String(warning.rule),
    message: normMessage(warning.message),
    line: warning.line ?? null,
    column: warning.column ?? null,
    endLine: warning.endLine ?? null,
    endColumn: warning.endColumn ?? null,
    editInfo,
  };
}

function autoStripIndentFixture(text) {
  let out = String(text);

  out = out.replace(/^\r?\n/, '').replace(/\r?\n[ \t]*$/, '');

  const lines = out.split('\n');
  const indents = lines
    .filter((line) => line.trim().length > 0)
    .map((line) => (line.match(/^[ \t]*/) || [''])[0].length);
  const min = indents.length ? Math.min(...indents) : 0;

  return lines.map((line) => line.slice(min)).join('\n');
}

function normCaseBase(testCase, groupSkip, groupAutoStrip, suiteName) {
  const strip =
    suiteName === 'stylistic'
      ? testCase.autoStripIndent ?? groupAutoStrip ?? true
      : false;
  const code =
    strip && typeof testCase.code === 'string'
      ? autoStripIndentFixture(testCase.code)
      : testCase.code;

  return {
    code,
    codeFilename: filename(testCase.codeFilename),
    skip: Boolean(groupSkip || testCase.skip),
  };
}

function normReject(testCase, groupSkip, groupAutoStrip, suiteName) {
  const warnings = Array.isArray(testCase.warnings) ? testCase.warnings : [testCase];
  const strip =
    suiteName === 'stylistic'
      ? testCase.autoStripIndent ?? groupAutoStrip ?? true
      : false;
  const fixed =
    testCase.fixed ?? null;

  return {
    ...normCaseBase(testCase, groupSkip, groupAutoStrip, suiteName),
    fixed:
      strip && typeof fixed === 'string' ? autoStripIndentFixture(fixed) : fixed,
    unfixable: Boolean(testCase.unfixable),
    warnings: warnings.map(normWarning),
  };
}

function normGroup(schema, fallbackRuleName, suiteName) {
  const groupAutoStrip = schema.autoStripIndent ?? true;

  return {
    ruleName: schema.ruleName ?? fallbackRuleName,
    config: normValue(schema.config ?? null),
    languageOptions: schema.languageOptions ? normValue(schema.languageOptions) : null,
    customSyntax:
      typeof schema.customSyntax === 'string'
        ? schema.customSyntax
        : schema.customSyntax
          ? 'custom-syntax-object'
          : null,
    fix: suiteName === 'stylistic' ? true : Boolean(schema.fix),
    computeEditInfo: Boolean(schema.computeEditInfo),
    extraRules:
      suiteName === 'stylistic' && schema.extraRules
        ? normValue(schema.extraRules)
        : null,
    accept: (schema.accept ?? []).map((testCase) =>
      normCaseBase(testCase, Boolean(schema.skip), groupAutoStrip, suiteName),
    ),
    reject: (schema.reject ?? []).map((testCase) =>
      normReject(testCase, Boolean(schema.skip), groupAutoStrip, suiteName),
    ),
  };
}

let importCounter = 0;

async function importTestFile(file, label, requireSchemas) {
  currentSchemas = [];
  const query = importCounter;
  importCounter += 1;

  try {
    await import(`${fileUrl(file)}?extract=${query}`);
  } catch (error) {
    fail(`failed to import ${label}`, error);
  }

  if (requireSchemas && currentSchemas.length === 0) {
    fail(`no testRule schemas recorded in ${label}`);
  }

  return currentSchemas;
}

const out = {};

function stylisticTestFiles(dir) {
  return fs
    .readdirSync(dir, { withFileTypes: true })
    .filter(
      (file) =>
        file.isFile() &&
        file.name.endsWith('.test.ts') &&
        !file.name.endsWith('integration.test.ts'),
    )
    .map((file) => path.join(dir, file.name))
    .sort();
}

try {
  for (const [suiteName, suite] of Object.entries(SUITES)) {
    const rulesDir = suiteRulesDir(suite);
    const prefix = suitePrefix(suiteName, '/');
    const filePrefix = suitePrefix(suiteName, '__');

    if (suite.style === 'stylistic') {
      for (const syntax of ['', 'less', 'scss']) {
        const baseDir =
          syntax === ''
            ? rulesDir
            : path.join(suiteRepo(suite), suite.syntaxRules[syntax]);
        if (!fs.existsSync(baseDir)) {continue;}

        const ruleNamePrefix =
          syntax === ''
            ? '@stylistic/'
            : `@stylistic/${syntax}/`;
        const keyPrefix =
          syntax === ''
            ? filePrefix
            : `${filePrefix}${syntax}__`;

        const ruleEntries = fs
          .readdirSync(baseDir, { withFileTypes: true })
          .filter((entry) => entry.isDirectory());

        for (const entry of ruleEntries) {
          const name = entry.name;
          const ruleDir = path.join(baseDir, name);
          const testFiles = stylisticTestFiles(ruleDir);
          if (testFiles.length === 0) {continue;}

          const groups = [];
          for (const testFile of testFiles) {
            const label = `${keyPrefix}${name}/${path.basename(testFile)}`;
            const schemas = await importTestFile(testFile, label, false);
            if (schemas.length > 0) {
              groups.push(
                ...schemas.map((schema) =>
                  normGroup(schema, ruleNamePrefix + name, suiteName),
                ),
              );
            }
          }
          if (groups.length > 0) {out[keyPrefix + name] = groups;}
        }
      }
      continue;
    }

    const ruleEntries = fs
      .readdirSync(rulesDir, { withFileTypes: true })
      .filter((entry) => entry.isDirectory() && entry.name !== '__tests__');

    for (const entry of ruleEntries) {
      const name = entry.name;
      const ruleDir = path.join(rulesDir, name);
      const testPath = path.join(ruleDir, suite.testPath);

      if (!fs.existsSync(testPath)) {continue;}

      const isDirectory = fs.statSync(testPath).isDirectory();

      const testFiles = isDirectory
        ? fs
            .readdirSync(testPath, { withFileTypes: true })
            .filter((file) => file.isFile() && file.name.endsWith('.js'))
            .map((file) => path.join(testPath, file.name))
            .sort()
        : [testPath];

      const groups = [];

      for (const testFile of testFiles) {
        const label = isDirectory
          ? `${prefix}${name}/${path.basename(testFile)}`
          : prefix + name;

        const schemas = await importTestFile(testFile, label, !isDirectory);

        if (schemas.length > 0) {
          groups.push(...schemas.map((schema) => normGroup(schema, prefix + name, suiteName)));
        }
      }

      if (groups.length > 0) {out[filePrefix + name] = groups;}
    }
  }
} catch (error) {
  fail('extraction failed', error);
}

fs.rmSync(stubDir, { recursive: true, force: true });

const serialized = JSON.stringify(out);
if (extractionCache) fs.writeFileSync(extractionCache, serialized);
fs.writeSync(1, serialized);
