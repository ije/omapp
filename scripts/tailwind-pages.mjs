#!/usr/bin/env node
// Writes the CSS of Tailwind into the pages of crates/runtime/tests/page/chrome/tailwind, so that Chrome and omapp load
// the same CSS in scripts/chrome-diff.mjs. The first comment of the style element of each page is its Tailwind source.
//
//   node scripts/tailwind-pages.mjs path/to/node_modules/tailwindcss
import fs from 'node:fs'
import path from 'node:path'
import { createRequire } from 'node:module'

const twDir = path.resolve(process.argv[2] ?? '')
const tw = createRequire(path.join(path.dirname(twDir), 'index.js'))('tailwindcss')
const loadStylesheet = async id => {
  const file = id === 'tailwindcss' ? 'index.css' : id.replace(/^tailwindcss\//, '').replace(/(\.css)?$/, '.css')
  return { path: file, base: twDir, content: fs.readFileSync(path.join(twDir, file), 'utf8') }
}
const dir = path.join(import.meta.dirname, '../crates/runtime/tests/page/chrome/tailwind')
for (const name of fs.readdirSync(dir).filter(name => name.endsWith('.html'))) {
  const html = fs.readFileSync(path.join(dir, name), 'utf8')
  const [, source] = html.match(/<style>\/\*\n([\s\S]*?)\*\//)
  const classes = [...html.matchAll(/class="([^"]*)"/g)].flatMap(match => match[1].split(/\s+/)).filter(Boolean)
  const compiler = await tw.compile(source, { base: twDir, loadStylesheet, polyfills: tw.Polyfills.None })
  const css = compiler.build(classes).replace(/^\s+/gm, '')
  fs.writeFileSync(path.join(dir, name), html.replace(/<style>[\s\S]*?<\/style>/, () => `<style>/*\n${source}*/\n${css}</style>`))
}
