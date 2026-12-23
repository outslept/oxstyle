// Build the napi-rs Node binding into `src-js/`.
//
// CARGO_BUILD_TARGET selects a cross target. Without one, Windows x64 builds
// name the MSVC target explicitly; musl targets use napi-rs cross-compilation.

import { createBuildCommand } from '@napi-rs/cli'

const buildTarget = process.env.CARGO_BUILD_TARGET
const target = buildTarget
  ? ['--target', buildTarget]
  : process.platform === 'win32' && process.arch === 'x64'
    ? ['--target', 'x86_64-pc-windows-msvc']
    : []
const crossCompile = buildTarget?.endsWith('-musl') ? ['--cross-compile'] : []

await createBuildCommand([
  '--platform',
  '--release',
  '--no-const-enum',
  '--output-dir',
  'src-js',
  '--js',
  'bindings.cjs',
  '--dts',
  'index.d.ts',
  ...target,
  ...crossCompile,
  '--',
  '--locked',
  ...process.argv.slice(2),
]).execute()
