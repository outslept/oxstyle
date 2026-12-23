// Compare oxstyle and Stylelint diagnostics on initialized benchmark projects
// and print file, rule and diagnostic-parity totals.

import fs from 'node:fs';
import path from 'node:path';
import { spawnSync } from 'node:child_process';

import {
  PACKAGE_ROOT,
  RESULTS_DIR,
  configFile,
  loadProjects,
  repoDir,
  resolveOxstyleBin,
  resolveStylelintBin,
  selectProjects,
  toNativePath,
} from './lib.mjs';

function parseArgs(argv) {
  const options = { project: undefined, help: false };
  for (let index = 0; index < argv.length; index++) {
    const arg = argv[index];
    if (arg === '--project' || arg === '-p') options.project = argv[++index];
    else if (arg === '--help' || arg === '-h') options.help = true;
    else throw new Error(`unknown argument: ${arg}`);
  }
  return options;
}

// JSON output can land on either stream and be preceded by diagnostics, so scan
// each stream for its first JSON value.
function parseJsonArray(result, label, projectId) {
  for (const stream of [result.stdout, result.stderr]) {
    const index = stream.indexOf('[');
    if (index < 0) continue;
    try {
      const parsed = JSON.parse(stream.slice(index));
      if (Array.isArray(parsed)) return parsed;
    } catch {
      // Try the other stream or fail below.
    }
  }
  throw new Error(`${projectId}: could not parse ${label} JSON output`);
}

function parseJsonObject(result, label, projectId) {
  for (const stream of [result.stdout, result.stderr]) {
    const index = stream.indexOf('{');
    if (index < 0) continue;
    try {
      const parsed = JSON.parse(stream.slice(index));
      if (parsed && typeof parsed === 'object') return parsed;
    } catch {
      // Try the other stream or fail below.
    }
  }
  throw new Error(`${projectId}: could not parse ${label} JSON output`);
}

function checkStatus(result, label, projectId) {
  if (result.error) throw result.error;
  // Both CLIs use exit code 2 for lint problems; any other non-zero code is a
  // process failure.
  if (result.status !== 0 && result.status !== 2) {
    throw new Error(
      `${projectId}: ${label} exited with ${result.status ?? result.signal}\n${result.stderr}`,
    );
  }
}

// Normalize separators and Windows case so identical files produce identical
// keys across engines.
function normalizeFile(source, repo) {
  const relative = path.relative(repo, path.resolve(source)).replaceAll('\\', '/');
  return process.platform === 'win32' ? relative.toLowerCase() : relative;
}

// Count diagnostics as a multiset keyed by file, rule and position so duplicate
// warnings match one-to-one across engines.
function diagnosticCounts(results, repo) {
  const counts = new Map();
  for (const result of results) {
    const file = normalizeFile(result.source, repo);
    for (const warning of result.warnings ?? []) {
      const key = [
        file,
        warning.rule ?? 'unknown',
        warning.line ?? 0,
        warning.column ?? 0,
      ].join('\0');
      counts.set(key, (counts.get(key) ?? 0) + 1);
    }
  }
  return counts;
}

function sumCounts(counts) {
  let total = 0;
  for (const count of counts.values()) total += count;
  return total;
}

function overlapCounts(left, right) {
  let overlap = 0;
  for (const [key, count] of left) overlap += Math.min(count, right.get(key) ?? 0);
  return overlap;
}

function formatParity(value) {
  return Math.abs(value - 100) < 1e-9 ? '100.0%' : `${value.toFixed(2)}%`;
}

function main() {
  const options = parseArgs(process.argv.slice(2));
  if (options.help) {
    console.log(`Usage: node scripts/verify.mjs [options]

Options:
  -p, --project <ids>  Comma-separated project ids (default: all)
  -h, --help           Show this help`);
    return;
  }

  const projects = selectProjects(loadProjects(), options.project);
  const oxstyleBin = resolveOxstyleBin();
  const stylelintBin = resolveStylelintBin();
  const rows = [];

  for (const project of projects) {
    const repo = repoDir(project);
    if (!fs.existsSync(repo)) {
      throw new Error(
        `${project.id}: ${toNativePath(repo)} is missing; run \`node scripts/init.mjs\``,
      );
    }
    const config = configFile(project);
    const targets = project.targets.map((target) =>
      toNativePath(path.join(repo, target)),
    );

    const oxstyleResult = spawnSync(
      oxstyleBin,
      ['--config', config, '--formatter', 'json', ...targets],
      { encoding: 'utf8', maxBuffer: 500 * 1024 * 1024 },
    );
    checkStatus(oxstyleResult, 'oxstyle', project.id);
    const oxstyleResults = parseJsonArray(oxstyleResult, 'oxstyle', project.id);

    const stylelintArgs = [stylelintBin, '--config', config];
    if (project.stylelintCustomSyntax) {
      stylelintArgs.push('--custom-syntax', project.stylelintCustomSyntax);
    }
    stylelintArgs.push('--formatter', 'json', ...targets);
    const stylelintResult = spawnSync(process.execPath, stylelintArgs, {
      encoding: 'utf8',
      maxBuffer: 500 * 1024 * 1024,
    });
    checkStatus(stylelintResult, 'stylelint', project.id);
    const stylelintResults = parseJsonArray(stylelintResult, 'stylelint', project.id);

    const firstSource = stylelintResults[0]?.source ?? oxstyleResults[0]?.source;
    const printConfig = spawnSync(
      oxstyleBin,
      ['--config', config, '--print-config', firstSource ?? repo],
      { encoding: 'utf8', maxBuffer: 100 * 1024 * 1024 },
    );
    checkStatus(printConfig, 'oxstyle --print-config', project.id);
    const resolved = parseJsonObject(printConfig, 'oxstyle --print-config', project.id);
    const rules = resolved.rules ?? {};
    const rulesSupported = Object.values(rules).filter((value) => value !== null).length;

    const oxstyleCounts = diagnosticCounts(oxstyleResults, repo);
    const stylelintCounts = diagnosticCounts(stylelintResults, repo);
    const oxstyleDiagnostics = sumCounts(oxstyleCounts);
    const stylelintDiagnostics = sumCounts(stylelintCounts);
    const matchedDiagnostics = overlapCounts(oxstyleCounts, stylelintCounts);
    // Parity is the share of the union of both engines' diagnostics that the
    // two report identically.
    const union = oxstyleDiagnostics + stylelintDiagnostics - matchedDiagnostics;
    const diagnosticParity = union === 0 ? 100 : (matchedDiagnostics / union) * 100;

    const filesMatched =
      oxstyleResults.length === stylelintResults.length
        ? String(oxstyleResults.length)
        : `${oxstyleResults.length}/${stylelintResults.length}`;

    const row = {
      project: project.id,
      filesMatched,
      rulesSupported,
      stylelintDiagnostics,
      oxstyleDiagnostics,
      matchedDiagnostics,
      diagnosticParity,
    };
    rows.push(row);
    console.log(
      `${row.project}: files=${row.filesMatched} rules=${row.rulesSupported} stylelint=${row.stylelintDiagnostics} oxstyle=${row.oxstyleDiagnostics} parity=${formatParity(row.diagnosticParity)}`,
    );
  }

  console.log(
    '\n| Project | Files matched | Rules supported | Stylelint diagnostics | oxstyle diagnostics | Diagnostic parity |',
  );
  console.log('| --- | ---: | ---: | ---: | ---: | ---: |');
  for (const row of rows) {
    console.log(
      `| ${row.project} | ${row.filesMatched} | ${row.rulesSupported} | ${row.stylelintDiagnostics} | ${row.oxstyleDiagnostics} | ${formatParity(row.diagnosticParity)} |`,
    );
  }

  const outputDir = path.join(RESULTS_DIR, 'verify');
  fs.mkdirSync(outputDir, { recursive: true });
  fs.writeFileSync(
    path.join(outputDir, 'summary.json'),
    `${JSON.stringify(rows, null, 2)}\n`,
  );
  console.log(`\nVerification summary JSON: ${toNativePath(outputDir)}`);
}

main();
