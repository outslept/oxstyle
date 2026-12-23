// Copy a built oxstyle server binary into `bin/<platform>-<arch>/` for the
// packaged extension.
//
// The source can come from OXSTYLE_SERVER_BINARY, `--from`, or a positional
// path; otherwise the host's release and debug cargo outputs are tried. Target
// flags allow cross-packaging with a host-built binary.

import { chmodSync, copyFileSync, existsSync, mkdirSync, statSync } from 'node:fs'
import * as path from 'node:path'
import process from 'node:process'
import { fileURLToPath } from 'node:url'

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..')
const repoRoot = path.resolve(root, '..', '..')
const args = process.argv.slice(2)

const valueAfter = (flag: string): string | undefined => {
  const index = args.indexOf(flag)
  return index === -1 ? undefined : args[index + 1]
}

const fromFlag = valueAfter('--from')
const platformFlag = valueAfter('--platform')
const archFlag = valueAfter('--arch')
const optional = args.includes('--optional')

let source = process.env.OXSTYLE_SERVER_BINARY ?? fromFlag
if (!source) {
  const valueFlags = new Set(['--from', '--platform', '--arch'])
  // First positional argument that is not the value of a flag.
  const positionalIndex = args.findIndex(
    (arg, index) => !arg.startsWith('--') && !valueFlags.has(args[index - 1] ?? ''),
  )
  if (positionalIndex !== -1) source = args[positionalIndex]
}

const targetPlatform = platformFlag ?? process.env.OXSTYLE_TARGET_PLATFORM ?? process.platform
const targetArch = archFlag ?? process.env.OXSTYLE_TARGET_ARCH ?? process.arch
// The packaged extension only ships these platform/architecture pairs.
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
  // Packaging can opt out of failing when the target binary was not built.
  if (optional) {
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
