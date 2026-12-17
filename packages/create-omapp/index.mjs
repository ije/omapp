#!/usr/bin/env node
import { run } from 'omapp/bin/cli.mjs'

run(['init', ...process.argv.slice(2)])
