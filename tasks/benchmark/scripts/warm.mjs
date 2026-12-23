// Compare in-process warm linting of the Rust files API example and Stylelint's
// JS API on initialized benchmark projects.

import fs from 'node:fs';
import path from 'node:path';
import { spawnSync } from 'node:child_process';

import {
  PACKAGE_ROOT,
  REPO_ROOT,
  RESULTS_DIR,
  configFile,
  loadProjects,
  repoDir,
  resolveStylelintBin,
  stylelintPackageDir,
  selectProjects,
  toNativePath,
} from './lib.mjs';

function parseArgs(argv) {
  const options = {
    project: undefined,
    warmup: 5,
    iterations: 20,
    concurrency: '4',
    skipBuild: false,
    help: false,
  };
  for (let index = 0; index < argv.length; index++) {
    const arg = argv[index];
    if (arg === '--project' || arg === '-p') options.project = argv[++index];
    else if (arg === '--warmup') options.warmup = Number(argv[++index]);
    else if (arg === '--iterations') options.iterations = Number(argv[++index]);
    else if (arg === '--concurrency') options.concurrency = argv[++index];
    else if (arg === '--skip-build') options.skipBuild = true;
    else if (arg === '--help' || arg === '-h') options.help = true;
    else throw new Error(`unknown argument: ${arg}`);
  }
  if (!Number.isInteger(options.warmup) || options.warmup < 0) {
    throw new Error('--warmup must be a non-negative integer');
  }
  if (!Number.isInteger(options.iterations) || options.iterations < 1) {
    throw new Error('--iterations must be a positive integer');
  }
  return options;
}

function runCapture(command, args, env) {
  const result = spawnSync(command, args, {
    encoding: 'utf8',
    maxBuffer: 100 * 1024 * 1024,
    env,
  });
  if (result.error) throw result.error;
  if (result.status !== 0) {
    throw new Error(
      `command failed (${result.status ?? result.signal}): ${[command, ...args].join(' ')}\n${result.stderr}`,
    );
  }
  return result.stdout.trim();
}

// Rust example and warm-stylelint scripts print the same key=value lines.
function parseOutput(output, project, engine) {
  const header = output.match(
    /files=(\d+) lines=(\d+) bytes=(\d+) threads=(\d+) warmup=(\d+) iterations=(\d+)/,
  );
  const result = output.match(
    /median=([\d.]+)ms p95=([\d.]+)ms min=([\d.]+)ms max=([\d.]+)ms warnings=(\d+)/,
  );
  if (!header || !result) {
    throw new Error(`could not parse ${engine} output for ${project.id}:\n${output}`);
  }
  return {
    project: project.id,
    engine,
    files: Number(header[1]),
    lines: Number(header[2]),
    bytes: Number(header[3]),
    threads: Number(header[4]),
    median: Number(result[1]),
    p95: Number(result[2]),
    min: Number(result[3]),
    max: Number(result[4]),
    warnings: Number(result[5]),
  };
}

function exampleBinary() {
  // Cargo appends `.exe` on Windows; `path.join` does not.
  const base = path.join(REPO_ROOT, 'target', 'release', 'examples', 'files_api_bench');
  if (process.platform === 'win32' && fs.existsSync(`${base}.exe`)) return `${base}.exe`;
  return base;
}

function printSummary(rows) {
  const headers = [
    'Project',
    'Engine',
    'Threads',
    'Files',
    'Median',
    'p95',
    'Min',
    'Max',
    'Warnings',
  ];
  const table = rows.map((row) => [
    row.project,
    row.engine,
    String(row.threads),
    String(row.files),
    `${row.median.toFixed(1)} ms`,
    `${row.p95.toFixed(1)} ms`,
    `${row.min.toFixed(1)} ms`,
    `${row.max.toFixed(1)} ms`,
    String(row.warnings),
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
    console.log(`Usage: node scripts/warm.mjs [options]

Options:
  -p, --project <ids>  Comma-separated project ids (default: all)
      --warmup <count> Warmup passes (default: 5)
      --iterations <n> Measured passes (default: 20)
      --concurrency <n|off> Stylelint worker count for the extra column (default: 4)
      --skip-build     Skip building the Rust warm API benchmark example
  -h, --help           Show this help`);
    return;
  }

  const projects = selectProjects(loadProjects(), options.project);
  const stylelintBin = resolveStylelintBin();
  const stylelintPackage = stylelintPackageDir(stylelintBin);
  const script = path.join(PACKAGE_ROOT, 'scripts', 'warm-stylelint.mjs');
  const concurrencyScript = path.join(
    PACKAGE_ROOT,
    'scripts',
    'warm-stylelint-concurrency.mjs',
  );

  if (!options.skipBuild) {
    const build = spawnSync(
      'cargo',
      [
        'build',
        '--locked',
        '--release',
        '-p',
        'oxstyle-benchmark',
        '--example',
        'files_api_bench',
      ],
      { cwd: REPO_ROOT, stdio: 'inherit' },
    );
    if (build.error) throw build.error;
    if (build.status !== 0) throw new Error(`cargo build failed (${build.status})`);
  }
  const rustBin = exampleBinary();
  if (!fs.existsSync(rustBin)) {
    throw new Error(`Rust warm benchmark binary not found at ${rustBin}`);
  }

  const rows = [];
  for (const project of projects) {
    if (!fs.existsSync(repoDir(project))) {
      throw new Error(
        `${project.id}: ${toNativePath(repoDir(project))} is missing; run \`node scripts/init.mjs\``,
      );
    }
    const config = configFile(project);
    const roots = project.warmRoots.map((root) => path.join(repoDir(project), root));
    const baseArgs = [
      config,
      String(options.warmup),
      String(options.iterations),
      project.extension,
      ...roots,
    ];

    console.log(`\n=== ${project.name} (${project.id}) ===`);

    const oneThreadEnv = { ...process.env, RAYON_NUM_THREADS: '1' };
    const oneThreadOutput = runCapture(rustBin, baseArgs, oneThreadEnv);
    console.log(oneThreadOutput);
    rows.push(parseOutput(oneThreadOutput, project, 'oxstyle api'));

    // Unset the override so this row measures rayon's default thread pool.
    const defaultEnv = { ...process.env };
    delete defaultEnv.RAYON_NUM_THREADS;
    const defaultOutput = runCapture(rustBin, baseArgs, defaultEnv);
    console.log(defaultOutput);
    rows.push(parseOutput(defaultOutput, project, 'oxstyle api (default threads)'));

    const stylelintEnv = { ...process.env, STYLELINT_PACKAGE_DIR: stylelintPackage };
    const syntax = project.stylelintCustomSyntax ?? '-';
    const stylelintOutput = runCapture(
      process.execPath,
      [
        script,
        config,
        String(options.warmup),
        String(options.iterations),
        project.extension,
        syntax,
        ...roots,
      ],
      stylelintEnv,
    );
    console.log(stylelintOutput);
    rows.push(parseOutput(stylelintOutput, project, 'stylelint api'));

    if (options.concurrency !== 'off') {
      const concurrencyOutput = runCapture(
        process.execPath,
        [
          concurrencyScript,
          config,
          String(options.warmup),
          String(options.iterations),
          project.extension,
          syntax,
          options.concurrency,
          ...roots,
        ],
        stylelintEnv,
      );
      console.log(concurrencyOutput);
      rows.push(
        parseOutput(
          concurrencyOutput,
          project,
          `stylelint api (concurrency ${options.concurrency})`,
        ),
      );
    }
  }

  printSummary(rows);
  const summaryFile = path.join(RESULTS_DIR, 'warm', 'summary.json');
  fs.mkdirSync(path.dirname(summaryFile), { recursive: true });
  fs.writeFileSync(summaryFile, `${JSON.stringify(rows, null, 2)}\n`);
  console.log(`\nWarm summary JSON: ${toNativePath(summaryFile)}`);
}

main();
