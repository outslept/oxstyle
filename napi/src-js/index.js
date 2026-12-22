// Public Node entry point: mirrors the parts of Stylelint's default export that can be
// served without a JavaScript runtime. JS plugins, custom syntaxes and processors remain
// unsupported (D2). Custom formatter functions are executed on the JavaScript side below.
import { createRequire } from 'node:module'
import packageJson from '../package.json' with { type: 'json' }

const require = createRequire(import.meta.url)
const binding = require('./bindings.cjs')
const { version } = packageJson

const formatterNames = [
  'agent',
  'compact',
  'github',
  'gitlab',
  'json',
  'string',
  'tap',
  'unix',
  'verbose',
]
const formatters = {}

for (const name of formatterNames) {
  Object.defineProperty(formatters, name, {
    enumerable: true,
    get() {
      return Promise.resolve((results, returnValue) =>
        binding.format(name, results || [], returnValue || {}),
      )
    },
  })
}

// `lint` accepts a formatter function (or a promise of one) like Stylelint. The
// native binding only knows the built-in names, so run with JSON first and
// replace the report with the result of the function.
const isFormatterLike = (value) =>
  typeof value === 'function' ||
  (value !== null && typeof value === 'object' && typeof value.then === 'function')

// Native objects expose fields in declaration order (required before optional)
// and ruleMetadata in HashMap order. Stylelint's public objects have a stable
// property order used by JSON output and snapshots; rebuild them in that order
// and sort the metadata keys.
const order = (source, keys) => {
  const out = {}
  for (const key of keys) {
    if (source[key] !== undefined) out[key] = source[key]
  }
  for (const key of Object.keys(source)) {
    if (!(key in out) && source[key] !== undefined) out[key] = source[key]
  }
  return out
}

const canonicalWarning = (warning) =>
  order(warning, ['line', 'column', 'endLine', 'endColumn', 'fix', 'rule', 'severity', 'text', 'url'])

const canonicalResult = (result) => {
  const warnings = (result.warnings || []).map(canonicalWarning)
  return order({ ...result, warnings }, [
    'source',
    'deprecations',
    'invalidOptionWarnings',
    'parseErrors',
    'errored',
    'warnings',
    'ignored',
    'autofixed',
  ])
}

const canonicalMetadata = (metadata) => {
  const sorted = {}
  for (const name of Object.keys(metadata || {}).sort()) {
    sorted[name] = order(metadata[name], ['url', 'deprecated', 'fixable'])
  }
  return sorted
}

const canonicalLinterResult = (result) =>
  order(
    {
      ...result,
      results: (result.results || []).map(canonicalResult),
      ruleMetadata: canonicalMetadata(result.ruleMetadata),
    },
    [
      'cwd',
      'errored',
      'results',
      'report',
      'reportedDisables',
      'ruleMetadata',
      'maxWarningsExceeded',
      'color',
      'code',
    ],
  )

async function lint(options) {
  if (!options || typeof options !== 'object') return binding.lint(options)
  const formatter = options.formatter
  const configFormatter =
    options.config && typeof options.config === 'object' && isFormatterLike(options.config.formatter)
      ? options.config.formatter
      : undefined
  const customFormatter = isFormatterLike(formatter) ? formatter : configFormatter
  if (customFormatter === undefined) return canonicalLinterResult(await binding.lint(options))
  const next = { ...options, formatter: 'json' }
  if (configFormatter !== undefined) {
    next.config = { ...options.config }
    delete next.config.formatter
  }
  const result = canonicalLinterResult(await binding.lint(next))
  const format = await customFormatter
  return { ...result, report: format(result.results, result) }
}

async function resolveConfig(filePath, options = {}) {
  const json = await binding.__resolveConfigJson(filePath ?? null, options || {})
  return typeof json === 'string' ? JSON.parse(json) : undefined
}

const defineConfig = (config) => config
const { __runCli } = binding

const api = {
  version,
  lint,
  resolveConfig,
  defineConfig,
  formatters,
  __runCli,
}

export { __runCli, defineConfig, formatters, lint, resolveConfig, version }
export default api
