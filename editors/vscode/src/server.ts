import { existsSync } from 'node:fs'
import * as path from 'node:path'
import process from 'node:process'

import type { Executable } from 'vscode-languageclient/node'

/** Arguments every launched server executable or module receives. */
export const SERVER_ARGS = ['--lsp']

export const SERVER_LOG_LEVELS = ['error', 'warn', 'info', 'debug'] as const

export type ServerLogLevel = (typeof SERVER_LOG_LEVELS)[number]

export function parseLogLevel(value: unknown): ServerLogLevel | undefined {
  return typeof value === 'string' &&
    (SERVER_LOG_LEVELS as readonly string[]).includes(value)
    ? (value as ServerLogLevel)
    : undefined
}

export interface ServerLaunchOptions {
  env: NodeJS.ProcessEnv
  cwd?: string
}

export interface ServerLaunch {
  kind: 'executable' | 'node'
  command: string
  args: string[]
  options: ServerLaunchOptions
}

/**
 * Resolution failure reported instead of falling back to another server.
 *
 * An explicitly configured path wins over every automatic lookup, so a typo
 * should surface to the user rather than silently launching a different server.
 */
export interface ServerError {
  error: string
}

export type ServerResolution = ServerLaunch | ServerError

/**
 * Inputs for {@link resolveServer}.
 *
 * Defaults come from the host. Tests inject `exists`, `platform`, and `arch` to
 * exercise lookup order without touching the filesystem or depending on the
 * host platform. `nodePath` overrides the Node executable used for JS modules.
 */
export interface ResolveServerInput {
  extensionPath?: string
  workspaceFolders?: readonly string[]
  serverPath?: string | null
  runtime?: string | null
  execArgv?: readonly string[] | null
  logLevel?: ServerLogLevel | null
  env?: NodeJS.ProcessEnv
  platform?: NodeJS.Platform
  arch?: string
  cwd?: string
  nodePath?: string
  exists?: (candidate: string) => boolean
}

export function isServerError(result: ServerResolution): result is ServerError {
  return 'error' in result
}

export function executableName(platform: NodeJS.Platform = process.platform): string {
  return platform === 'win32' ? 'oxstyle.exe' : 'oxstyle'
}

export function platformKey(platform: NodeJS.Platform = process.platform, arch: string = process.arch): string {
  return `${platform}-${arch}`
}

/**
 * Replaces every `${workspaceFolder}` placeholder; an undefined folder becomes
 * an empty string.
 */
export function expandWorkspaceFolder(value: string, folder: string | undefined): string {
  return value.replaceAll('${workspaceFolder}', folder ?? '')
}

/**
 * Returns `start` and each ancestor directory up to the filesystem root,
 * nearest first.
 */
export function ancestorDirectories(start: string): string[] {
  const directories: string[] = []
  let current = path.resolve(start)
  for (;;) {
    directories.push(current)
    const parent = path.dirname(current)
    if (parent === current) return directories
    current = parent
  }
}

function workspaceCliPath(folder: string): string {
  return path.join(folder, 'node_modules', 'oxstyle', 'src-js', 'cli.js')
}

export interface WorkspaceServer {
  script: string
  folder: string
}

/**
 * Walks each workspace folder upward and returns the first ancestor containing
 * the workspace-installed `oxstyle` CLI.
 *
 * The returned `folder` stays the original workspace folder, not the ancestor
 * holding `node_modules`, so the language server runs with the workspace as cwd.
 */
export function findWorkspaceServer(
  folders: readonly string[] = [],
  exists: (candidate: string) => boolean = existsSync,
): WorkspaceServer | undefined {
  for (const folder of folders) {
    if (typeof folder !== 'string' || folder.length === 0) continue
    for (const directory of ancestorDirectories(folder)) {
      const candidate = workspaceCliPath(directory)
      if (exists(candidate)) return { script: candidate, folder }
    }
  }
  return undefined
}

/**
 * Bundled server layouts in lookup order: the staged platform key, a nested
 * platform/arch directory, then a single binary in `bin/`.
 */
export function bundledServerCandidates(
  extensionPath: string,
  platform: NodeJS.Platform,
  arch: string,
): string[] {
  const exe = executableName(platform)
  return [
    path.join(extensionPath, 'bin', platformKey(platform, arch), exe),
    path.join(extensionPath, 'bin', platform, arch, exe),
    path.join(extensionPath, 'bin', exe),
  ]
}

export function findBundledServer(
  extensionPath: string,
  platform: NodeJS.Platform,
  arch: string,
  exists: (candidate: string) => boolean = existsSync,
): string | undefined {
  for (const candidate of bundledServerCandidates(extensionPath, platform, arch)) {
    if (exists(candidate)) return candidate
  }
  return undefined
}

/**
 * Cargo outputs in the repository root, two levels above `editors/vscode`.
 * Release builds win over debug builds.
 */
export function devServerCandidates(extensionPath: string, platform: NodeJS.Platform): string[] {
  const exe = executableName(platform)
  const root = path.resolve(extensionPath, '..', '..')
  return [path.join(root, 'target', 'release', exe), path.join(root, 'target', 'debug', exe)]
}

export function findDevServer(
  extensionPath: string,
  platform: NodeJS.Platform,
  exists: (candidate: string) => boolean = existsSync,
): string | undefined {
  for (const candidate of devServerCandidates(extensionPath, platform)) {
    if (exists(candidate)) return candidate
  }
  return undefined
}

function normalizeStringList(value: unknown): string[] {
  if (!Array.isArray(value)) return []
  return value.filter((item): item is string => typeof item === 'string')
}

function normalizeString(value: unknown): string {
  return typeof value === 'string' ? value.trim() : ''
}

function baseEnv(input: ResolveServerInput): NodeJS.ProcessEnv {
  const env: NodeJS.ProcessEnv = { ...(input.env ?? process.env) }
  if (input.logLevel) {
    env.OXSTYLE_LOG_LEVEL = input.logLevel
  }
  return env
}

function optionsFor(env: NodeJS.ProcessEnv, cwd: string | undefined): ServerLaunchOptions {
  return cwd ? { env, cwd } : { env }
}

function executableLaunch(
  command: string,
  input: ResolveServerInput,
  cwd: string | undefined,
): ServerLaunch {
  return {
    kind: 'executable',
    command,
    args: [...SERVER_ARGS],
    options: optionsFor(baseEnv(input), cwd),
  }
}

function nodeLaunch(
  script: string,
  input: ResolveServerInput,
  cwd: string | undefined,
): ServerLaunch {
  const runtime = normalizeString(input.runtime)
  const command = runtime || input.nodePath || process.execPath
  const env = baseEnv(input)
  if (!runtime) {
    // VS Code's extension host executable is Electron. Forking it as Node needs
    // these variables; plain Node ignores them.
    env.ELECTRON_RUN_AS_NODE = env.ELECTRON_RUN_AS_NODE ?? '1'
    env.ELECTRON_NO_ASAR = env.ELECTRON_NO_ASAR ?? '1'
  }
  const args = [...normalizeStringList(input.execArgv), script, ...SERVER_ARGS]
  return {
    kind: 'node',
    command,
    args,
    options: optionsFor(env, cwd),
  }
}

type ConfiguredTarget =
  | { kind: 'command'; name: string }
  | { kind: 'module'; path: string }
  | { kind: 'executable'; path: string }
  | { kind: 'missing'; configured: string }

function classifyConfiguredTarget(
  expanded: string,
  folder: string,
  exists: (candidate: string) => boolean,
): ConfiguredTarget {
  const resolved = path.resolve(folder, expanded)
  const isBareCommand = !/[\\/]/.test(expanded) && !path.isAbsolute(expanded)
  if (isBareCommand && !exists(resolved)) {
    return { kind: 'command', name: expanded }
  }
  if (!exists(resolved)) {
    return { kind: 'missing', configured: expanded }
  }
  if (/\.(?:c|m)?js$/i.test(resolved)) {
    return { kind: 'module', path: resolved }
  }
  return { kind: 'executable', path: resolved }
}

function launchConfiguredTarget(
  target: ConfiguredTarget,
  input: ResolveServerInput,
  cwd: string | undefined,
): ServerResolution {
  switch (target.kind) {
    case 'command':
      return executableLaunch(target.name, input, cwd)
    case 'module':
      return nodeLaunch(target.path, input, cwd)
    case 'executable':
      return executableLaunch(target.path, input, cwd)
    case 'missing':
      return { error: `Configured oxstyle.serverPath does not exist: ${target.configured}` }
  }
}

function configuredLaunch(
  configuredPath: string,
  input: ResolveServerInput,
  cwd: string | undefined,
  workspaceFolders: readonly string[],
  exists: (candidate: string) => boolean,
): ServerResolution {
  const folder = workspaceFolders[0] ?? cwd ?? process.cwd()
  const expanded = expandWorkspaceFolder(configuredPath, folder)
  const target = classifyConfiguredTarget(expanded, folder, exists)
  return launchConfiguredTarget(target, input, cwd)
}

/**
 * Picks the first available server in configuration order.
 *
 * Lookup order: configured `serverPath`, workspace package, bundled binary,
 * repository development build, then `oxstyle` on PATH. A configured path is
 * authoritative: a missing path returns an error instead of falling through.
 */
export function resolveServer(input: ResolveServerInput): ServerResolution {
  const platform = input.platform ?? process.platform
  const arch = input.arch ?? process.arch
  const exists = input.exists ?? existsSync
  const workspaceFolders = (input.workspaceFolders ?? [])
    .filter((folder): folder is string => typeof folder === 'string' && folder.length > 0)
    .map((folder) => path.resolve(folder))
  const cwd = input.cwd ?? workspaceFolders[0]
  const normalizedInput: ResolveServerInput = {
    ...input,
    nodePath: input.nodePath ?? process.execPath,
  }

  const configuredPath = normalizeString(input.serverPath)
  if (configuredPath.length > 0) {
    return configuredLaunch(configuredPath, normalizedInput, cwd, workspaceFolders, exists)
  }

  const workspace = findWorkspaceServer(workspaceFolders, exists)
  if (workspace) {
    return nodeLaunch(workspace.script, normalizedInput, workspace.folder)
  }

  const extensionPath = input.extensionPath ?? process.cwd()
  const bundled = findBundledServer(extensionPath, platform, arch, exists)
  if (bundled) {
    return executableLaunch(bundled, normalizedInput, cwd)
  }

  const development = findDevServer(extensionPath, platform, exists)
  if (development) {
    return executableLaunch(development, normalizedInput, cwd)
  }

  return executableLaunch('oxstyle', normalizedInput, cwd)
}

/** Drops the resolution tag and returns the fields `LanguageClient` consumes. */
export function toLanguageClientServerOptions(launch: ServerLaunch): Executable {
  return {
    command: launch.command,
    args: launch.args,
    options: launch.options,
  }
}
