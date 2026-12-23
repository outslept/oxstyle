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
// The conformance runner sets this cache path to avoid re-importing upstream
// tests on every run; if it already exists, replay the JSON and exit.
if (extractionCache && fs.existsSync(extractionCache)) {
  await new Promise((resolve, reject) => {
    process.stdout.write(fs.readFileSync(extractionCache), (error) =>
      error ? reject(error) : resolve(),
    );
  });
  process.exit(0);
}
const stubDir = fs.mkdtempSync(path.join(os.tmpdir(), 'oxstyle-extract-'));

// Stub modules run in this process and record limitations/usage through
// globals so the final metadata can report what they approximated.
const limitations = {
  testRuleConfigs: 0,
  unsupportedTestGenerators: 0,
  describeSkipBlocks: 0,
};
const stubOperations = new Map();

function noteLimitation(name, amount = 1) {
  limitations[name] = (limitations[name] ?? 0) + amount;
}

function noteStubOperation(specifier, operation) {
  let operations = stubOperations.get(specifier);

  if (!operations) {
    operations = {};
    stubOperations.set(specifier, operations);
  }

  operations[operation] = (operations[operation] ?? 0) + 1;
}

globalThis.__oxstyleNoteLimitation = noteLimitation;
globalThis.__oxstyleStubUsage = noteStubOperation;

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
  // Relative, absolute and Node built-in imports load normally; only external
  // packages need stubs.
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

  // Skip fixtures (test data, not modules) and node_modules.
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

// Stub modules export recursive proxies so arbitrary property access, calls and
// construction succeed while recording usage. `then` stays undefined so the
// module namespace is not mistaken for a thenable.
function proxySource(specifier) {
  return `
const __stubSpec = ${JSON.stringify(specifier)};
const __noteStub = (operation) => {
  if (globalThis.__oxstyleStubUsage) globalThis.__oxstyleStubUsage(__stubSpec, operation);
};
const makeProxy = () => {
  const fn = function () { return makeProxy(); };
  return new Proxy(fn, {
    get(_target, prop) {
      if (prop === 'then') return undefined;
      if (prop === Symbol.toPrimitive) { __noteStub('toPrimitive'); return () => ''; }
      if (prop === 'toString') { __noteStub('toString'); return () => ''; }
      if (prop === 'valueOf') { __noteStub('valueOf'); return () => 0; }
      if (prop === 'length') { __noteStub('length'); return 0; }
      if (prop === 'name') { __noteStub('name'); return ''; }
      if (prop === Symbol.iterator) { __noteStub('iterate'); return function* () {}; }
      __noteStub('get');
      return makeProxy();
    },
    apply() { __noteStub('apply'); return makeProxy(); },
    construct() { __noteStub('construct'); return makeProxy(); },
  });
};
`;
}

// Tagged-template implementation used for `common-tags`' `stripIndent`/`dedent`;
// injected into the upstream test process as source text.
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

// Hand-written stand-ins for packages whose test helpers need behavior rather
// than an inert proxy: test frameworks, rule recorders and whitespace tags.
const special = {
  vitest: `
const noop = () => {};
const noteLimitation = (name) => {
  if (globalThis.__oxstyleNoteLimitation) globalThis.__oxstyleNoteLimitation(name);
};
const eachBlock = (rows, fn) => {
  if (!Array.isArray(rows)) {
    noteLimitation('unsupportedTestGenerators');
    return;
  }
  for (const row of rows) {
    if (Array.isArray(row)) fn(...row);
    else fn(row);
  }
};
export const describe = (_name, fn) => { if (typeof fn === 'function') fn(); };
describe.only = describe;
describe.skip = () => noteLimitation('describeSkipBlocks');
describe.each = (rows) => (_name, fn) => eachBlock(rows, fn);
const eachTest = () => {
  noteLimitation('unsupportedTestGenerators');
  return noop;
};
export const it = noop;
it.only = noop; it.skip = noop; it.each = eachTest;
export const test = it;
test.only = noop; test.skip = noop; test.each = eachTest;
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
  createTestRuleConfig: (...args) => {
    if (typeof globalThis.createTestRuleConfig === 'function') {
      return globalThis.createTestRuleConfig(...args);
    }
    if (globalThis.__oxstyleNoteLimitation) globalThis.__oxstyleNoteLimitation('testRuleConfigs');
    return () => {};
  },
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
fn.skip = (arg) => {
  if (arg && typeof arg === 'object' && globalThis.__oxstyleRecord) {
    globalThis.__oxstyleRecord({ ...arg, skip: true });
  }
  return fn;
};
export const testRule = fn;
export const createTestRule = (defaults = {}) =>
  typeof globalThis.createTestRule === 'function'
    ? globalThis.createTestRule(defaults)
    : fn;
export const testRuleConfigs = () => {
  if (globalThis.__oxstyleNoteLimitation) globalThis.__oxstyleNoteLimitation('testRuleConfigs');
};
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

  fs.writeFileSync(stubPath, proxySource(spec) + source);
  refs.set(spec, fileUrl(stubPath));
}

// Node module hooks redirect external packages to generated stubs, resolve
// extensionless relative imports the way the upstream test runners do, and
// replace two fixture modules that would otherwise need real dependencies.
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
              'const noteLimitation = (name) => { if (globalThis.__oxstyleNoteLimitation) globalThis.__oxstyleNoteLimitation(name); };' +
              'const eachBlock = (rows, fn) => { if (!Array.isArray(rows)) { noteLimitation("unsupportedTestGenerators"); return; } for (const row of rows) { if (Array.isArray(row)) fn(...row); else fn(row); } };' +
              'const describe = (_name, fn) => { if (typeof fn === "function") fn(); };' +
              'describe.only = describe; describe.skip = () => noteLimitation("describeSkipBlocks");' +
              'describe.each = (rows) => (_name, fn) => eachBlock(rows, fn);' +
              'const it = noop; it.only = noop; it.skip = noop; it.each = () => { noteLimitation("unsupportedTestGenerators"); return noop; };' +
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
        source: "module.exports = { parse() {}, stringify() {}, __oxstyleSyntax: 'postcss-naive-css-in-js' };",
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

// Schemas recorded during one test-file import. Each file is imported with a
// fresh query string so its top-level testRule calls run again.
let currentSchemas = [];

const recordRule = (arg) => {
  if (arg && (Array.isArray(arg.accept) || Array.isArray(arg.reject) || arg.ruleName)) {
    currentSchemas.push(arg);
  }

  return recordRule;
};

recordRule.only = recordRule;

recordRule.skip = (arg) => {
  if (arg && typeof arg === 'object') {
    recordRule({ ...arg, skip: true });
  }
  return recordRule;
};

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
  fn.skip = (schema = {}) => {
    fn({ ...(schema && typeof schema === 'object' ? schema : {}), skip: true });
    return fn;
  };

  return fn;
};

globalThis.createTestRuleConfig = () => () => {
  if (globalThis.__oxstyleNoteLimitation) globalThis.__oxstyleNoteLimitation('testRuleConfigs');
};

const eachBlock = (rows, fn) => {
  if (!Array.isArray(rows)) {
    if (globalThis.__oxstyleNoteLimitation) globalThis.__oxstyleNoteLimitation('unsupportedTestGenerators');
    return;
  }
  for (const row of rows) {
    if (Array.isArray(row)) fn(...row);
    else fn(row);
  }
};

const describe = (_name, fn) => fn();
describe.only = describe;
describe.skip = () => {
  if (globalThis.__oxstyleNoteLimitation) globalThis.__oxstyleNoteLimitation('describeSkipBlocks');
};
describe.each = (rows) => (_name, fn) => eachBlock(rows, fn);
globalThis.describe = describe;

const it = () => {};
it.only = it;
it.skip = it;
it.each = () => {
  if (globalThis.__oxstyleNoteLimitation) globalThis.__oxstyleNoteLimitation('unsupportedTestGenerators');
  return () => {};
};
globalThis.it = it;

globalThis.test = it;

globalThis.beforeEach = () => {};

globalThis.afterEach = () => {};

globalThis.testRule = recordRule;

globalThis.testConfig = () => {
  if (globalThis.__oxstyleNoteLimitation) globalThis.__oxstyleNoteLimitation('testRuleConfigs');
};

globalThis.dedent = stripIndent;

globalThis.stripIndent = stripIndent;

// JSON cannot carry functions or regular expressions, so encode them as stable
// placeholders/strings for the Rust conformance runner.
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

// Keep nullish messages distinct from strings, and mark message functions.
function normMessage(message) {
  if (message === null || message === undefined) {
    return null;
  }

  if (typeof message === 'function') {
    return JS_FN_MARKER;
  }

  return message instanceof RegExp ? message.toString() : String(message);
}

// Only the basename matters in conformance warnings, and separators differ
// between Windows and POSIX.
function filename(value) {
  if (!value) {return null;}

  const parts = String(value).split(/[\\/]/);

  return parts.at(-1);
}

function normWarning(warning) {
  // Preserve whether `fix` was present; absent and present-but-empty differ.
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

// Reproduce the indentation stripping some upstream test helpers apply before
// a fixture reaches the linter.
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
  // stylelint-stylistic strips fixture indentation by default unless a case
  // opts out; other suites keep source bytes untouched.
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

function normCustomSyntax(value) {
  if (!value) return null;
  if (typeof value === 'string') return value;
  if (value.__oxstyleSyntax) return value.__oxstyleSyntax;

  let parseSource = '';
  try {
    parseSource = String(value.parse ?? '');
  } catch {
    // fall through to the generic marker
  }
  if (parseSource.includes('delete statement.first.raws.before')) {
    return 'custom-syntax-head-without-a-run';
  }
  if (parseSource.includes('delete decl.raws.before')) {
    return 'custom-syntax-declarations-without-a-run';
  }
  return 'custom-syntax-object';
}

function normGroup(schema, fallbackRuleName, suiteName) {
  const groupAutoStrip = schema.autoStripIndent ?? true;

  return {
    ruleName: schema.ruleName ?? fallbackRuleName,
    config: normValue(schema.config ?? null),
    languageOptions: schema.languageOptions ? normValue(schema.languageOptions) : null,
    // Syntax objects cannot cross the JSON boundary; name known parser shapes
    // explicitly and mark the rest without evaluating them.
    customSyntax: normCustomSyntax(schema.customSyntax),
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
  // Unique query busts Node's module cache so top-level testRule calls rerun.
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
const suiteStats = {};
const emptyTestFiles = [];
const rulesWithoutTests = [];

for (const suiteName of Object.keys(SUITES)) {
  suiteStats[suiteName] = {
    filesDiscovered: 0,
    filesProcessed: 0,
    filesFailed: 0,
    emptyFiles: 0,
    rulesDiscovered: 0,
    rulesWithTests: 0,
    groupsExtracted: 0,
    acceptCases: 0,
    rejectCases: 0,
  };
}

function recordGroups(stats, groups) {
  stats.groupsExtracted += groups.length;

  for (const group of groups) {
    stats.acceptCases += (group.accept ?? []).length;
    stats.rejectCases += (group.reject ?? []).length;
  }
}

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
    const stats = suiteStats[suiteName];
    const rulesDir = suiteRulesDir(suite);
    const prefix = suitePrefix(suiteName, '/');
    const filePrefix = suitePrefix(suiteName, '__');

    if (suite.style === 'stylistic') {
      // stylelint-stylistic keeps core tests under lib/rules and separate
      // Less/SCSS syntax tests under nested directories.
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
          stats.rulesDiscovered += 1;
          const name = entry.name;
          const ruleDir = path.join(baseDir, name);
          const testFiles = stylisticTestFiles(ruleDir);
          if (testFiles.length === 0) {
            rulesWithoutTests.push(`${suiteName}:${syntax}:${name}`);
            continue;
          }

          const groups = [];
          for (const testFile of testFiles) {
            stats.filesDiscovered += 1;
            const label = `${keyPrefix}${name}/${path.basename(testFile)}`;
            const schemas = await importTestFile(testFile, label, false);
            stats.filesProcessed += 1;
            if (schemas.length === 0) {
              stats.emptyFiles += 1;
              emptyTestFiles.push(`${suiteName}:${label}`);
              continue;
            }
            const normalized = schemas.map((schema) =>
              normGroup(schema, ruleNamePrefix + name, suiteName),
            );
            recordGroups(stats, normalized);
            groups.push(...normalized);
          }
          if (groups.length > 0) {
            out[keyPrefix + name] = groups;
            stats.rulesWithTests += 1;
          } else {
            rulesWithoutTests.push(`${suiteName}:${syntax}:${name}`);
          }
        }
      }
      continue;
    }

    const ruleEntries = fs
      .readdirSync(rulesDir, { withFileTypes: true })
      .filter((entry) => entry.isDirectory() && entry.name !== '__tests__');

    for (const entry of ruleEntries) {
      stats.rulesDiscovered += 1;
      const name = entry.name;
      const ruleDir = path.join(rulesDir, name);
      const testPath = path.join(ruleDir, suite.testPath);

      if (!fs.existsSync(testPath)) {
        rulesWithoutTests.push(`${suiteName}:${name}`);
        continue;
      }

      const isDirectory = fs.statSync(testPath).isDirectory();

      // Some suites keep per-rule tests as a directory of .js files instead of
      // a single entry file.
      const testFiles = isDirectory
        ? fs
            .readdirSync(testPath, { withFileTypes: true })
            .filter((file) => file.isFile() && file.name.endsWith('.js'))
            .map((file) => path.join(testPath, file.name))
            .sort()
        : [testPath];

      const groups = [];

      for (const testFile of testFiles) {
        stats.filesDiscovered += 1;
        const label = isDirectory
          ? `${prefix}${name}/${path.basename(testFile)}`
          : prefix + name;

        const schemas = await importTestFile(testFile, label, !isDirectory);
        stats.filesProcessed += 1;
        if (schemas.length === 0) {
          stats.emptyFiles += 1;
          emptyTestFiles.push(`${suiteName}:${label}`);
          continue;
        }
        const normalized = schemas.map((schema) => normGroup(schema, prefix + name, suiteName));
        recordGroups(stats, normalized);
        groups.push(...normalized);
      }

      if (groups.length > 0) {
        out[filePrefix + name] = groups;
        stats.rulesWithTests += 1;
      } else {
        rulesWithoutTests.push(`${suiteName}:${name}`);
      }
    }
  }
} catch (error) {
  fail('extraction failed', error);
}

fs.rmSync(stubDir, { recursive: true, force: true });

const totals = {
  filesDiscovered: 0,
  filesProcessed: 0,
  filesFailed: 0,
  emptyFiles: 0,
  rulesDiscovered: 0,
  rulesWithTests: 0,
  groupsExtracted: 0,
  acceptCases: 0,
  rejectCases: 0,
};

for (const stats of Object.values(suiteStats)) {
  for (const key of Object.keys(totals)) totals[key] += stats[key];
}

const serializedStubOperations = {};
for (const [spec, ops] of [...stubOperations.entries()].sort(([a], [b]) => a.localeCompare(b))) {
  serializedStubOperations[spec] = Object.fromEntries(
    Object.entries(ops).sort(([a], [b]) => a.localeCompare(b)),
  );
}

const metadata = {
  schemaVersion: 1,
  ...totals,
  limitations: {
    ...limitations,
    stubOperations: serializedStubOperations,
  },
  emptyTestFiles,
  rulesWithoutTests,
  suites: suiteStats,
};

const serialized = JSON.stringify({ metadata, rules: out });
if (extractionCache) fs.writeFileSync(extractionCache, serialized);
await new Promise((resolve, reject) => {
  process.stdout.write(serialized, (error) => (error ? reject(error) : resolve()));
});
