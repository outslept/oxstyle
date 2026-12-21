#!/usr/bin/env node

import { __runCli } from './index.js'

try {
  process.exitCode = __runCli(process.argv.slice(1))
} catch (error) {
  console.error(error.message)
  process.exitCode = 1
}
