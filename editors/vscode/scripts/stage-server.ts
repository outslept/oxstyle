import { chmodSync, copyFileSync, existsSync, mkdirSync, statSync } from 'node:fs'
import * as path from 'node:path'
import process from 'node:process'
import { fileURLToPath } from 'node:url'

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..')
const repoRoot = path.resolve(root, '..', '..')

interface StageArgs {
  from?: string
  platform?: string
  arch?: string
  optional: boolean
  positional?: string
}

const VALUE_FLAGS = {
  '--from': 'from',
  '--platform': 'platform',
  '--arch': 'arch',
} as const

function parseArgs(argv: readonly string[]): StageArgs {
  const parsed: StageArgs = { optional: false }
  for (let index = 0; index < argv.length; index += 1) {
    const token = argv[index]
    if (token === undefined) continue
    if (token === '--optional') {
      parsed.optional = true
      continue
    }
    const key = VALUE_FLAGS[token as keyof typeof VALUE_FLAGS]
    if (key) {
      const value = argv[index + 1]
      if (value === undefined) {
        console.error(`Missing value for ${token}`)
        process.exit(2)
      }
      parsed[key] = value
      index += 1
      continue
    }
    if (!token.startsWith('--') && parsed.positional === undefined) {
      parsed.positional = token
    }
  }
  return parsed
}

const args = parseArgs(process.argv.slice(2))
const source = process.env.OXSTYLE_SERVER_BINARY || args.from || args.positional

const targetPlatform = args.platform ?? process.env.OXSTYLE_TARGET_PLATFORM ?? process.platform
const targetArch = args.arch ?? process.env.OXSTYLE_TARGET_ARCH ?? process.arch
const supportedPlatforms = new Set(['win32', 'linux', 'darwin'])
const supportedArches = new Set(['x64', 'arm64'])
if (!supportedPlatforms.has(targetPlatform)) {
  console.error(`Unsupported target platform: ${targetPlatform}`)
  process.exit(1)
}
if (!supportedArches.has(targetArch)) {
  console.error(`Unsupported target architecture: ${targetArch}`)
  process.exit(1)
}

const hostExe = process.platform === 'win32' ? 'oxstyle.exe' : 'oxstyle'
const candidates = source
  ? [path.resolve(source)]
  : [
      path.join(repoRoot, 'target', 'release', hostExe),
      path.join(repoRoot, 'target', 'debug', hostExe),
    ]

const binary = candidates.find(
  (candidate) => existsSync(candidate) && statSync(candidate).isFile(),
)
if (!binary) {
  const message = `oxstyle server binary not found in:\n  ${candidates.join('\n  ')}\nBuild it with \`cargo build --release --bin oxstyle\` or pass --from <path>.`
  if (args.optional) {
    console.warn(message)
    process.exit(0)
  }
  console.error(message)
  process.exit(1)
}

const targetExe = targetPlatform === 'win32' ? 'oxstyle.exe' : 'oxstyle'
const platformKey = `${targetPlatform}-${targetArch}`
const destinationDir = path.join(root, 'bin', platformKey)
const destination = path.join(destinationDir, targetExe)
mkdirSync(destinationDir, { recursive: true })
copyFileSync(binary, destination)
// POSIX archives need the executable bit; Windows does not use it.
if (targetPlatform !== 'win32') chmodSync(destination, 0o755)
console.log(`Staged ${path.relative(root, destination)}`)
