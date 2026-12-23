// Compare oxstyle and Stylelint CLI runtimes with hyperfine on initialized
// benchmark projects, including a single-threaded oxstyle run.

import fs from 'node:fs';
import path from 'node:path';

import {
  RESULTS_DIR,
  commandString,
  configFile,
  loadProjects,
  quote,
  repoDir,
  resolveOxstyleBin,
  resolveStylelintBin,
  run,
  selectProjects,
  targetArgs,
  toNativePath,
} from './lib.mjs';

function parseArgs(argv) {
  const options = {
    project: undefined,
    warmup: 1,
    runs: 5,
    concurrency: undefined,
    help: false,
  };
  for (let index = 0; index < argv.length; index++) {
    const arg = argv[index];
    if (arg === '--project' || arg === '-p') options.project = argv[++index];
    else if (arg === '--warmup') options.warmup = Number(argv[++index]);
    else if (arg === '--runs' || arg === '-r') options.runs = Number(argv[++index]);
    else if (arg === '--concurrency') options.concurrency = argv[++index];
    else if (arg === '--help' || arg === '-h') options.help = true;
    else throw new Error(`unknown argument: ${arg}`);
  }
  if (!Number.isInteger(options.warmup) || options.warmup < 0) {
    throw new Error('--warmup must be a non-negative integer');
  }
  if (!Number.isInteger(options.runs) || options.runs < 1) {
    throw new Error('--runs must be a positive integer');
  }
  return options;
}

// Hyperfine has used both flat and nested `summary` result layouts, so accept
// either when reading exported JSON.
function hyperfineResults(file) {
  const data = JSON.parse(fs.readFileSync(file, 'utf8'));
  return data.results.map((result) => {
    const summary = result.summary?.time_wall_clock;
    const toMs = (value) => (value ?? 0) * 1000;
    return {
      name: result.name ?? result.command,
      mean: toMs(summary?.mean ?? result.mean),
      stddev: toMs(summary?.stddev ?? result.stddev),
      median: toMs(summary?.median ?? result.median),
      min: toMs(summary?.min ?? result.min),
      max: toMs(summary?.max ?? result.max),
    };
  });
}

function printSummary(rows) {
  if (rows.length === 0) return;
  const headers = ['Project', 'Engine', 'Mean', 'Stddev', 'Median', 'Min', 'Max', 'Ratio'];
  const table = rows.map((row) => [
    row.project,
    row.engine,
    `${row.mean.toFixed(1)} ms`,
    `${row.stddev.toFixed(1)} ms`,
    `${row.median.toFixed(1)} ms`,
    `${row.min.toFixed(1)} ms`,
    `${row.max.toFixed(1)} ms`,
    row.ratio === undefined ? '-' : `${row.ratio.toFixed(1)}x`,
  ]);
  const widths = headers.map((header, column) =>
    Math.max(header.length, ...table.map((row) => row[column].length)),
  );
  const format = (cells) => cells.map((cell, column) => cell.padEnd(widths[column])).join('  ');
  console.log(`\n${format(headers)}`);
  console.log(widths.map((width) => '-'.repeat(width)).join('  '));
  for (const row of table) console.log(format(row));
}

function main() {
  const options = parseArgs(process.argv.slice(2));
  if (options.help) {
    console.log(`Usage: node scripts/bench.mjs [options]

Options:
  -p, --project <ids>    Comma-separated project ids (default: all)
      --warmup <count>   Hyperfine warmup runs (default: 1)
  -r, --runs <count>     Hyperfine measured runs (default: 5)
      --concurrency <n|auto> Also benchmark Stylelint with --concurrency <n|auto>
  -h, --help             Show this help

Environment:
  OXSTYLE_BIN    Override the oxstyle binary path
  STYLELINT_BIN  Override node_modules/stylelint/bin/stylelint.mjs`);
    return;
  }

  const projects = selectProjects(loadProjects(), options.project);
  const oxstyleBin = resolveOxstyleBin();
  const stylelintBin = resolveStylelintBin();
  const resultsDir = path.join(RESULTS_DIR, 'cli');
  fs.mkdirSync(resultsDir, { recursive: true });
  const summary = [];

  for (const project of projects) {
    if (!fs.existsSync(repoDir(project))) {
      throw new Error(
        `${project.id}: ${toNativePath(repoDir(project))} is missing; run \`node scripts/init.mjs\``,
      );
    }
    const config = configFile(project);
    const targets = targetArgs(project);
    const syntax = project.stylelintCustomSyntax
      ? ` --custom-syntax ${project.stylelintCustomSyntax}`
      : '';
    const commands = [
      {
        name: 'oxstyle',
        command: commandString(oxstyleBin, ['--config', quote(config), targets]),
      },
      {
        name: 'stylelint',
        command: `node ${quote(stylelintBin)} --config ${quote(config)}${syntax} ${targets}`,
      },
    ];
    if (options.concurrency) {
      commands.push({
        name: `stylelint-concurrency-${options.concurrency}`,
        command: `node ${quote(stylelintBin)} --config ${quote(config)} --concurrency ${options.concurrency}${syntax} ${targets}`,
      });
    }

    console.log(`\n=== ${project.name} (${project.id}) ===`);
    const exportFile = path.join(resultsDir, `${project.id}.json`);
    const hyperfineArgs = [
      '--warmup',
      String(options.warmup),
      '--runs',
      String(options.runs),
      '--ignore-failure',
      '--export-json',
      exportFile,
    ];
    for (const entry of commands) {
      hyperfineArgs.push('--command-name', entry.name, entry.command);
    }
    run('hyperfine', hyperfineArgs);

    // Measure single-core cost separately from rayon's default thread pool.
    const singleThreadFile = path.join(resultsDir, `${project.id}-oxstyle-1-thread.json`);
    run('hyperfine', [
      '--warmup',
      String(options.warmup),
      '--runs',
      String(options.runs),
      '--ignore-failure',
      '--env',
      'RAYON_NUM_THREADS=1',
      '--export-json',
      singleThreadFile,
      '--command-name',
      'oxstyle-1-thread',
      commands[0].command,
    ]);

    const results = [
      ...hyperfineResults(singleThreadFile),
      ...hyperfineResults(exportFile),
    ];
    const oxstyleMean = results.find((result) => result.name === 'oxstyle')?.mean;
    for (const result of results) {
      summary.push({
        project: project.id,
        engine: result.name,
        mean: result.mean,
        stddev: result.stddev,
        median: result.median,
        min: result.min,
        max: result.max,
        ratio:
          oxstyleMean && result.name.startsWith('stylelint')
            ? result.mean / oxstyleMean
            : undefined,
      });
    }
  }

  printSummary(summary);
  console.log(`\nRaw hyperfine JSON: ${toNativePath(resultsDir)}`);
}

main();
