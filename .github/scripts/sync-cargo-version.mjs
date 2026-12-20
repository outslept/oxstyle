#!/usr/bin/env node
// Keep every release-tracked version and generated changelog in sync with napi/package.json.
//
// Run after `changeset version`: changesets updates napi/package.json and
// napi/CHANGELOG.md; this script propagates the version to the Cargo workspace,
// the VS Code and Zed extensions, and regenerates all editor extension
// CHANGELOG.md files from napi/CHANGELOG.md.
//
// Pass --playground to also point playground/package.json at the published
// oxstyle version and refresh pnpm-lock.yaml. Run that mode only after the
// version is published to npm, because pnpm resolves it from the registry.
//
// Pass --check to verify the files are already in sync without writing them.

import { execFileSync, execSync } from 'node:child_process'
import { existsSync, readFileSync, readdirSync, writeFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'
import process from 'node:process'

const check = process.argv.includes('--check')
const includePlayground = process.argv.includes('--playground')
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

function updateVersionInSection(text, sectionName) {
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
      if (section === sectionName && /^version\s*=/.test(trimmed)) {
        updated = true
        return line.replace(/(version\s*=\s*")[^"]*(")/, `$1${version}$2`)
      }
      return line
    })
    .join(newline)
  if (!updated) {
    console.error(`TOML file has no version in ${sectionName}`)
    process.exit(1)
  }
  return output
}

function updateTopLevelTomlVersion(text) {
  const newline = newlineOf(text)
  let inSection = false
  let updated = false
  const output = text
    .split(/\r?\n/)
    .map((line) => {
      const trimmed = line.trim()
      if (trimmed.startsWith('[') && trimmed.endsWith(']')) {
        inSection = true
        return line
      }
      if (!inSection && /^version\s*=/.test(trimmed)) {
        updated = true
        return line.replace(/(version\s*=\s*")[^"]*(")/, `$1${version}$2`)
      }
      return line
    })
    .join(newline)
  if (!updated) {
    console.error('extension.toml has no top-level version')
    process.exit(1)
  }
  return output
}

function updateLockPackageVersion(text, packageName) {
  const newline = newlineOf(text)
  const lines = text.split(/\r?\n/)
  let updated = false
  let index = 0
  while (index < lines.length) {
    if (lines[index].trim() !== '[[package]]') {
      index += 1
      continue
    }
    let end = index + 1
    while (end < lines.length && lines[end].trim() !== '[[package]]') {
      end += 1
    }
    const isPackage = lines
      .slice(index + 1, end)
      .some((line) => line.trim() === `name = "${packageName}"`)
    if (isPackage) {
      for (let lineIndex = index + 1; lineIndex < end; lineIndex += 1) {
        if (/^version\s*=/.test(lines[lineIndex].trim())) {
          lines[lineIndex] = lines[lineIndex].replace(
            /(version\s*=\s*")[^"]*(")/,
            `$1${version}$2`,
          )
          updated = true
          break
        }
      }
    }
    index = end
  }
  if (!updated) {
    console.error(`Cargo.lock has no version for package ${packageName}`)
    process.exit(1)
  }
  return lines.join(newline)
}

function updatePackageJsonVersion(text) {
  const json = JSON.parse(text)
  json.version = version
  return `${JSON.stringify(json, null, 2)}\n`
}

function updatePlaygroundPackageJson(text) {
  const json = JSON.parse(text)
  if (!json.dependencies || typeof json.dependencies.oxstyle !== 'string') {
    console.error('playground/package.json has no dependencies.oxstyle')
    process.exit(1)
  }
  json.dependencies.oxstyle = version
  return `${JSON.stringify(json, null, 2)}\n`
}

function updateReleaseAgeExclude(text) {
  const newline = newlineOf(text)
  let inSection = false
  let updated = 0
  const output = text
    .split(/\r?\n/)
    .map((line) => {
      const trimmed = line.trim()
      if (trimmed.startsWith('[') && trimmed.endsWith(']')) {
        inSection = false
        return line
      }
      if (trimmed === 'minimumReleaseAgeExclude:') {
        inSection = true
        return line
      }
      if (inSection) {
        const match = line.match(/^(\s*-\s*)([A-Za-z0-9._-]+)@[^\s]+(\s*)$/)
        if (match) {
          updated += 1
          return `${match[1]}${match[2]}@${version}${match[3]}`
        }
        if (trimmed && !trimmed.startsWith('#')) inSection = false
      }
      return line
    })
    .join(newline)
  if (updated === 0) {
    console.error('pnpm-workspace.yaml has no minimumReleaseAgeExclude entries')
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

const generatedChangelogs = [
  { path: `${root}/editors/vscode/CHANGELOG.md`, label: 'the VS Code extension' },
  { path: `${root}/editors/zed/CHANGELOG.md`, label: 'the Zed extension' },
  { path: `${root}/editors/nvim/CHANGELOG.md`, label: 'the Neovim plugin' },
  ...cargoCrateChangelogs(),
]

const updates = [
  updateFile(`${root}/Cargo.toml`, updateCargoWorkspaceVersion),
  updateFile(`${root}/editors/vscode/package.json`, updatePackageJsonVersion),
  updateFile(`${root}/editors/zed/extension.toml`, updateTopLevelTomlVersion),
  updateFile(`${root}/editors/zed/Cargo.toml`, (text) =>
    updateVersionInSection(text, '[package]'),
  ),
  updateFile(`${root}/editors/zed/Cargo.lock`, (text) =>
    updateLockPackageVersion(text, 'oxstyle-zed'),
  ),
  ...generatedChangelogs.map(({ path, label }) =>
    generatedFile(path, renderGeneratedChangelog(label)),
  ),
]

if (includePlayground) {
  updates.push(
    updateFile(`${root}/pnpm-workspace.yaml`, updateReleaseAgeExclude),
    updateFile(`${root}/playground/package.json`, updatePlaygroundPackageJson),
  )
}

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
        '\nRun `pnpm run version` to regenerate it, or' +
        '\n`node .github/scripts/sync-cargo-version.mjs --playground` after publishing.',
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
  if (includePlayground) {
    execSync('pnpm install --lockfile-only --ignore-scripts', {
      cwd: root,
      stdio: ['ignore', 'inherit', 'inherit'],
    })
  }
  console.log(`Synced release metadata to ${version}`)
}
