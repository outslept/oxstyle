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

// Stylelint exposes each built-in formatter as a lazily resolved promise, so
// getters keep that shape while routing formatting to the native binding.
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

const globbyOptionNames = [
  'braceExpansion',
  'caseSensitiveMatch',
  'dot',
  'extglob',
  'followSymbolicLinks',
  'ignore',
]

function configurationError(message) {
  const error = new Error(message)
  error.name = 'ConfigurationError'
  error.code = 78
  return error
}

function validateGlobbyOptions(globbyOptions) {
  if (globbyOptions === undefined) return
  if (
    globbyOptions === null ||
    typeof globbyOptions !== 'object' ||
    Array.isArray(globbyOptions)
  ) {
    throw configurationError(
      `Invalid globbyOptions configuration: expected an object. Got "${globbyOptions}".`,
    )
  }
  const unknown = Object.keys(globbyOptions).find((name) => !globbyOptionNames.includes(name))
  if (unknown !== undefined) {
    const supported = globbyOptionNames.map((name) => `"${name}"`).join(', ')
    throw configurationError(
      `Invalid globbyOptions configuration: unknown option "${unknown}". Supported options: ${supported}.`,
    )
  }
}

/**
 * Lints code or files through the native binding.
 *
 * A custom formatter function (or a promise of one) may be passed as
 * `options.formatter` or `config.formatter`; the option wins when both exist.
 */
async function lint(options) {
  if (!options || typeof options !== 'object') return binding.lint(options)
  validateGlobbyOptions(options.globbyOptions)
  const formatter = options.formatter
  const configFormatter =
    options.config && typeof options.config === 'object' && isFormatterLike(options.config.formatter)
      ? options.config.formatter
      : undefined
  const customFormatter = isFormatterLike(formatter) ? formatter : configFormatter
  if (customFormatter === undefined) return binding.lint(options)
  const next = { ...options }
  delete next.formatter
  if (configFormatter !== undefined) {
    // Strip the function from the cloned config before passing it down.
    next.config = { ...options.config }
    delete next.config.formatter
  }
  const result = await binding.__lintWithoutReport(next)
  const format = await customFormatter
  return { ...result, report: format(result.results, result) }
}

/**
 * Resolves the effective configuration for a file.
 *
 * The binding returns serialized JSON, or nothing when no path was supplied;
 * this wrapper decodes the JSON for JavaScript callers.
 */
async function resolveConfig(filePath, options = {}) {
  const json = await binding.__resolveConfigJson(filePath ?? null, options || {})
  return typeof json === 'string' ? JSON.parse(json) : undefined
}

/** Identity at runtime; TypeScript uses it to check configuration object shapes. */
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
