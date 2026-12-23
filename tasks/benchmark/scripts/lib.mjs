import fs from 'node:fs';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

export const PACKAGE_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
export const REPO_ROOT = path.resolve(PACKAGE_ROOT, '../..');
export const PROJECTS_DIR = path.join(PACKAGE_ROOT, 'projects');
export const CONFIGS_DIR = path.join(PACKAGE_ROOT, 'configs');
export const TMP_DIR = path.join(PACKAGE_ROOT, 'tmp');
export const REPOS_DIR = path.join(TMP_DIR, 'repos');
export const RESULTS_DIR = path.join(TMP_DIR, 'results');

export function toNativePath(value) {
  return value.replaceAll('\\', '/');
}

// Hyperfine parses command strings through a shell, so quote paths and escape
// embedded double quotes.
export function quote(value) {
  return `"${toNativePath(value).replaceAll('"', '\\"')}"`;
}

export function loadProjects() {
  const projects = fs
    .readdirSync(PROJECTS_DIR)
    .filter((name) => name.endsWith('.json'))
    .sort()
    .map((name) => {
      const project = JSON.parse(fs.readFileSync(path.join(PROJECTS_DIR, name), 'utf8'));
      const required = ['id', 'name', 'url', 'ref', 'config', 'targets', 'warmRoots', 'extension'];
      for (const field of required) {
        if (project[field] === undefined) {
          throw new Error(`${name}: missing required field "${field}"`);
        }
      }
      if (typeof project.ref !== 'string' || !/^[0-9a-f]{40}$/.test(project.ref)) {
        throw new Error(`${name}: "ref" must be a full 40-character commit SHA`);
      }
      if (!Array.isArray(project.targets) || project.targets.length === 0) {
        throw new Error(`${name}: "targets" must be a non-empty array`);
      }
      if (!Array.isArray(project.warmRoots) || project.warmRoots.length === 0) {
        throw new Error(`${name}: "warmRoots" must be a non-empty array`);
      }
      if (!fs.existsSync(path.join(CONFIGS_DIR, `${project.config}.json`))) {
        throw new Error(`${name}: unknown config "${project.config}"`);
      }
      return project;
    });
  const ids = new Set();
  for (const project of projects) {
    if (ids.has(project.id)) throw new Error(`duplicate project id "${project.id}"`);
    ids.add(project.id);
  }
  return projects;
}

export function selectProjects(projects, selector) {
  if (!selector) return projects;
  const ids = selector
    .split(',')
    .map((id) => id.trim())
    .filter(Boolean);
  const byId = new Map(projects.map((project) => [project.id, project]));
  return ids.map((id) => {
    const project = byId.get(id);
    if (!project) {
      throw new Error(`unknown project "${id}"; available: ${[...byId.keys()].join(', ')}`);
    }
    return project;
  });
}

export function repoDir(project) {
  return path.join(REPOS_DIR, project.id);
}

export function configFile(project) {
  return path.join(CONFIGS_DIR, `${project.config}.json`);
}

export function targetArgs(project) {
  return project.targets
    .map((target) => quote(path.join(repoDir(project), target)))
    .join(' ');
}

function resolveRelative(candidate) {
  if (path.isAbsolute(candidate)) return candidate;
  const fromPackage = path.resolve(PACKAGE_ROOT, candidate);
  if (fs.existsSync(fromPackage)) return fromPackage;
  return path.resolve(process.cwd(), candidate);
}

function withWindowsExe(candidate) {
  if (process.platform !== 'win32') return candidate;
  if (!fs.existsSync(candidate) && fs.existsSync(`${candidate}.exe`)) {
    return `${candidate}.exe`;
  }
  return candidate;
}

export function resolveOxstyleBin() {
  let candidate = process.env.OXSTYLE_BIN
    ? resolveRelative(process.env.OXSTYLE_BIN)
    : path.join(REPO_ROOT, 'target', 'release', 'oxstyle');
  candidate = withWindowsExe(candidate);
  if (!fs.existsSync(candidate)) {
    throw new Error(
      `oxstyle binary not found at ${candidate}; run \`pnpm run init\` or build \`target/release/oxstyle\``,
    );
  }
  return candidate;
}

export function resolveStylelintBin() {
  let candidate = process.env.STYLELINT_BIN
    ? resolveRelative(process.env.STYLELINT_BIN)
    : path.join(PACKAGE_ROOT, 'node_modules', 'stylelint', 'bin', 'stylelint.mjs');
  if (!fs.existsSync(candidate)) {
    throw new Error(
      `Stylelint CLI not found at ${candidate}; run \`pnpm install\` from the repository root`,
    );
  }
  return candidate;
}

export function stylelintPackageDir(stylelintBin) {
  return path.resolve(path.dirname(stylelintBin), '..');
}

export function run(command, args, options = {}) {
  const result = spawnSync(command, args, {
    stdio: 'inherit',
    ...options,
  });
  if (result.error) throw result.error;
  if (result.status !== 0 && !options.allowFailure) {
    throw new Error(
      `command failed (${result.status ?? result.signal}): ${[command, ...args].join(' ')}`,
    );
  }
  return result;
}

export function commandString(executable, args) {
  return [quote(executable), ...args].join(' ');
}

export function formatMs(value) {
  return `${value.toFixed(1)} ms`;
}

export function countLines(text) {
  if (text.length === 0) return 0;
  const lines = text.split(/\r\n|\r|\n/);
  if (lines.at(-1) === '') lines.pop();
  return lines.length;
}

export function summarizeLatencies(values) {
  const times = [...values].sort((a, b) => a - b);
  const len = times.length;
  const median =
    len % 2 === 0
      ? (times[len / 2 - 1] + times[len / 2]) / 2
      : times[Math.floor(len / 2)];
  const p95Rank = Math.min(len, Math.max(1, Math.ceil(len * 0.95)));
  return {
    median,
    p95: times[p95Rank - 1],
    min: times[0],
    max: times[len - 1],
  };
}
