// Fetch pinned benchmark projects and optionally install dependencies and
// build the release oxstyle binary.

import fs from 'node:fs';
import path from 'node:path';

import {
  PACKAGE_ROOT,
  REPO_ROOT,
  REPOS_DIR,
  loadProjects,
  repoDir,
  run,
  selectProjects,
  toNativePath,
} from './lib.mjs';

function parseArgs(argv) {
  const options = { project: undefined, skipDeps: false, skipBuild: false };
  for (let index = 0; index < argv.length; index++) {
    const arg = argv[index];
    if (arg === '--project' || arg === '-p') options.project = argv[++index];
    else if (arg === '--skip-deps') options.skipDeps = true;
    else if (arg === '--skip-build') options.skipBuild = true;
    else if (arg === '--help' || arg === '-h') options.help = true;
    else throw new Error(`unknown argument: ${arg}`);
  }
  return options;
}

function gitHead(dir) {
  const result = run('git', ['-C', dir, 'rev-parse', 'HEAD'], {
    stdio: ['ignore', 'pipe', 'pipe'],
  });
  return result.stdout?.toString().trim();
}

function fetchPinned(project, dir) {
  const fetchArgs = ['-C', dir, 'fetch', '--depth=1', '--quiet'];
  const sparse = Array.isArray(project.sparse) && project.sparse.length > 0;
  // Sparse projects request blobs on demand and check out only their configured paths.
  if (sparse) fetchArgs.push('--filter=blob:none');
  fetchArgs.push('origin', project.ref);
  run('git', fetchArgs);

  if (sparse) {
    if (project.sparseCone === false) {
      run('git', ['-C', dir, 'sparse-checkout', 'init', '--no-cone']);
    } else {
      run('git', ['-C', dir, 'sparse-checkout', 'init', '--cone']);
    }
    run('git', ['-C', dir, 'sparse-checkout', 'set', ...project.sparse]);
  }

  run('git', ['-C', dir, 'checkout', '--force', '-q', 'FETCH_HEAD']);
  // Verify the checked out commit so benchmarks cannot drift off the pinned SHA.
  const head = gitHead(dir);
  if (head !== project.ref) {
    throw new Error(`${project.id}: checked out ${head}, expected ${project.ref}`);
  }
}

function cloneProject(project) {
  const dir = repoDir(project);
  if (fs.existsSync(path.join(dir, '.git'))) {
    const head = gitHead(dir);
    if (head === project.ref) {
      console.log(`${project.id}: ${toNativePath(dir)} already at ${project.ref}, skipping`);
      return;
    }
    console.log(`${project.id}: updating ${head} -> ${project.ref}`);
    fetchPinned(project, dir);
    console.log(`${project.id}: ${project.ref}`);
    return;
  }
  if (fs.existsSync(dir)) {
    throw new Error(`${dir} exists but is not a git repository`);
  }

  console.log(`${project.id}: cloning ${project.url} @ ${project.ref}`);
  fs.mkdirSync(dir, { recursive: true });
  run('git', ['-C', dir, 'init', '-q']);
  run('git', ['-C', dir, 'remote', 'add', 'origin', project.url]);
  fetchPinned(project, dir);
  console.log(`${project.id}: ${project.ref}`);
}

function main() {
  const options = parseArgs(process.argv.slice(2));
  if (options.help) {
    console.log(`Usage: node scripts/init.mjs [options]

Options:
  -p, --project <ids>   Comma-separated project ids (default: all)
      --skip-deps       Skip pnpm install in the repository root
      --skip-build      Skip building the release oxstyle binary
  -h, --help            Show this help`);
    return;
  }

  const projects = selectProjects(loadProjects(), options.project);
  fs.mkdirSync(REPOS_DIR, { recursive: true });
  for (const project of projects) cloneProject(project);

  if (!options.skipDeps) {
    console.log('\nInstalling benchmark dependencies...');
    run(
      'pnpm',
      ['install', '--frozen-lockfile', '--ignore-scripts', '--config.strict-dep-builds=false'],
      { cwd: REPO_ROOT },
    );
  }
  if (!options.skipBuild) {
    console.log('\nBuilding oxstyle release binary...');
    run('cargo', ['build', '--locked', '--release', '--bin', 'oxstyle'], { cwd: REPO_ROOT });
  }

  console.log(`\nInitialized ${projects.length} project(s) in ${toNativePath(REPOS_DIR)}.`);
  console.log(`Run benchmarks with: node scripts/bench.mjs (from ${toNativePath(PACKAGE_ROOT)})`);
}

main();
