#!/usr/bin/env node

import { execFileSync } from 'node:child_process'
import { existsSync, readFileSync, readdirSync, writeFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'
import process from 'node:process'

const check = process.argv.includes('--check')
const root = fileURLToPath(new URL('../..', import.meta.url))
const napiDir = `${root}/napi`

const pkg = JSON.parse(readFileSync(`${napiDir}/package.json`, 'utf8'))
const version = pkg.version
if (typeof version !== 'string' || version.length === 0) {
  console.error('napi/package.json has no version')
  process.exit(1)
}

function newlineOf(text) {
  return text.includes('\r\n') ? '\r\n' : '\n'
}

function updateCargoWorkspaceVersion(text) {
  const newline = newlineOf(text)
  let section = ''
  let updated = false
  const output = text
    .split(/\r?\n/)
    .map((line) => {
      const trimmed = line.trim()
      if (trimmed.startsWith('[') && trimmed.endsWith(']')) {
        section = trimmed
        return line
      }
      if (section === '[workspace.package]' && /^version\s*=/.test(trimmed)) {
        updated = true
        return line.replace(/(version\s*=\s*")[^"]*(")/, `$1${version}$2`)
      }
      if (
        section === '[workspace.dependencies]' &&
        /^\w+\s*=\s*\{.*\bpath\s*=.*\bversion\s*=/.test(trimmed)
      ) {
        return line.replace(/(version\s*=\s*")[^"]*(")/, `$1${version}$2`)
      }
      return line
    })
    .join(newline)
  if (!updated) {
    console.error('Cargo.toml has no version in [workspace.package]')
    process.exit(1)
  }
  return output
}

function renderGeneratedChangelog(label) {
  const source = readFileSync(`${napiDir}/CHANGELOG.md`, 'utf8').trimEnd()
  const lines = source.split(/\r?\n/)
  if (!lines[0].startsWith('# ')) {
    console.error('napi/CHANGELOG.md has no heading')
    process.exit(1)
  }
  lines[0] = '# Change Log'
  const marker = `<!-- Generated for ${label} from napi/CHANGELOG.md by .github/scripts/sync-cargo-version.mjs. Do not edit manually. -->`
  return `${lines[0]}\n\n${marker}\n\n${lines.slice(1).join('\n').replace(/^\n+/, '')}\n`
}

function cargoCrateChangelogs() {
  const entries = []
  for (const group of ['crates', 'tasks']) {
    const groupDir = `${root}/${group}`
    if (!existsSync(groupDir)) continue
    for (const entry of readdirSync(groupDir, { withFileTypes: true })) {
      if (!entry.isDirectory()) continue
      const dir = `${groupDir}/${entry.name}`
      const manifestPath = `${dir}/Cargo.toml`
      if (!existsSync(manifestPath)) continue
      const manifest = readFileSync(manifestPath, 'utf8')
      const name =
        manifest.match(/^\[package\][\s\S]*?^name\s*=\s*"([^"]+)"/m)?.[1] ?? entry.name
      entries.push({
        path: `${dir}/CHANGELOG.md`,
        label: `the ${name} crate`,
      })
    }
  }
  return entries.sort((left, right) => left.path.localeCompare(right.path))
}

function updateFile(path, transform) {
  return { path, content: transform(readFileSync(path, 'utf8')) }
}

function generatedFile(path, content) {
  return { path, content, generated: true }
}

const generatedChangelogs = cargoCrateChangelogs()

const updates = [
  updateFile(`${root}/Cargo.toml`, updateCargoWorkspaceVersion),
  ...generatedChangelogs.map(({ path, label }) =>
    generatedFile(path, renderGeneratedChangelog(label)),
  ),
]

const mismatches = []
for (const update of updates) {
  let current = null
  try {
    current = readFileSync(update.path, 'utf8')
  } catch (error) {
    if (error.code !== 'ENOENT') throw error
  }
  if (current === update.content) continue
  if (check) {
    if (current === null && update.generated) continue
    mismatches.push(update.path.replace(`${root}/`, ''))
  } else {
    writeFileSync(update.path, update.content)
  }
}

if (check) {
  if (mismatches.length > 0) {
    console.error(
      `Release metadata is out of sync with napi/package.json (${version}):\n` +
        mismatches.map((path) => `- ${path}`).join('\n') +
        '\nRun `pnpm run version` to regenerate it.',
    )
    process.exit(1)
  }
  execFileSync('cargo', ['metadata', '--locked', '--no-deps', '--format-version', '1'], {
    cwd: root,
    stdio: ['ignore', 'ignore', 'inherit'],
  })
  console.log(`Release metadata agrees: ${version}`)
} else {
  execFileSync('cargo', ['metadata', '--format-version=1'], {
    cwd: root,
    stdio: ['ignore', 'ignore', 'inherit'],
  })
  console.log(`Synced release metadata to ${version}`)
}
