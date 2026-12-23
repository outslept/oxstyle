#!/usr/bin/env node

// Executable entry for the `oxstyle` bin. The native binding parses arguments
// and returns the process exit code.

import { __runCli } from './index.js'

try {
  // clap expects argv[0] to be the program name, so drop only the Node
  // executable and keep the script path.
  process.exitCode = __runCli(process.argv.slice(1))
} catch (error) {
  console.error(error.message)
  process.exitCode = 1
}
