// Shared extension configuration and protocol constants.

export const CLIENT_NAME = 'oxstyle'

export const COMMAND_APPLY_AUTOFIX = 'oxstyle.applyAutoFix'
export const COMMAND_OPEN_RULE_DOC = 'oxstyle.openRuleDoc'
export const COMMAND_LINT_FILES = 'oxstyle.lintFiles'
// Server-advertised command; vscode-languageclient registers it from executeCommandProvider.
export const COMMAND_CLEAR_ALL_PROBLEMS = 'oxstyle.clearAllProblems'

export const COMMAND_EXECUTE_AUTOFIX = 'oxstyle.executeAutofix'
export const COMMAND_LINT_ALL_FILES = 'oxstyle.lintAllFiles'
export const COMMAND_LINT_WORKSPACE_FOLDER = 'oxstyle.lintWorkspaceFolder'
export const COMMAND_RESTART = 'oxstyle.restart'
export const COMMAND_SHOW_OUTPUT = 'oxstyle.showOutputChannel'

export const DEFAULT_VALIDATE = ['css', 'postcss']

export const WATCH_PATTERNS = [
  '**/.oxstylerc.{json,jsonc}',
  '**/oxstyle.config.{js,cjs,mjs,ts,cts,mts}',
  '**/.oxstyleignore',
  '**/.stylelintignore',
]

/**
 * Documents the client sends to the language server.
 *
 * Untitled buffers have no file path, but the server still lints them from
 * in-memory text.
 */
export function documentSelector(): Array<{ scheme: string }> {
  return [{ scheme: 'file' }, { scheme: 'untitled' }]
}

/**
 * Builds LSP language selectors from the user's `validate` setting.
 *
 * The setting is user-controlled, so non-string and empty entries are dropped.
 * An empty list falls back to the default to avoid selecting every language.
 */
export function languageSelector(validate: unknown): Array<{ language: string }> {
  const languages =
    Array.isArray(validate) && validate.length > 0 ? validate : DEFAULT_VALIDATE
  return languages
    .filter((language): language is string => typeof language === 'string' && language.length > 0)
    .map((language) => ({ language }))
}

/**
 * Maps an `oxstyle/status` state code to a VS Code language status severity.
 *
 * The server reports 1 for clean, 2 for warnings, and 3 for errors; unknown
 * values stay informational.
 */
export function statusSeverity<T>(
  state: number,
  severity: { Error: T; Warning: T; Information: T },
): T {
  if (state === 3) return severity.Error
  if (state === 2) return severity.Warning
  return severity.Information
}
