#!/usr/bin/env node
// Lists the Electron and Node.js API names that omapp does not have.
//
//   node scripts/api-diff.mjs [electron package dir] [--update] [types] [electron] [events] [node]
//
// - types: the members and events of each type of electron.d.ts against packages/omapp/types/index.d.ts.
// - electron: scripts/api-walk.cjs in the Electron main process and in `omapp run`.
// - events: the order of app, window and IPC events of the scripts/event-order app in Electron and in `omapp run`.
// - node: scripts/api-walk.cjs in `node` and in `ELECTRON_RUN_AS_NODE=1 omapp run`.
//
// The Electron package is the one of benchmarks/package.json by default (`npm install` in benchmarks). Without a
// kind it runs all four. Names in scripts/api-diff.expected are known gaps. The script exits with 1
// when a name is missing that is not in that file, or a name in that file is no longer missing. --update writes
// the file again. The Electron and Node.js versions are in the file: the list is only right for them, on macOS.
import { execFileSync } from 'node:child_process'
import { existsSync, mkdtempSync, readFileSync, writeFileSync } from 'node:fs'
import { createRequire } from 'node:module'
import { tmpdir } from 'node:os'
import { join, resolve } from 'node:path'

const root = join(import.meta.dirname, '..')
const args = process.argv.slice(2)
const electronDir = args.find(arg => !arg.startsWith('-') && existsSync(arg)) ?? join(root, 'benchmarks/node_modules/electron')
const kinds = ['types', 'electron', 'events', 'node'].filter(kind => args.includes(kind))
if (!existsSync(join(electronDir, 'package.json'))) {
  console.error('Usage: node scripts/api-diff.mjs [electron package dir] [--update] [types] [electron] [events] [node]')
  process.exit(2)
}
if (!kinds.length) kinds.push('types', 'electron', 'events', 'node')
const omapp = process.env.OMAPP ?? join(root, 'target/debug/omapp')
const walker = join(root, 'scripts/api-walk.cjs')
const temp = mkdtempSync(join(tmpdir(), 'api-diff-'))
const missing = []

const emitter = ['on', 'off', 'once', 'addListener', 'removeListener', 'removeAllListeners', 'emit', 'listenerCount', 'listeners']
// Members, `on` events and bases of each class and interface. Enough for the two generated and hand-written files.
const parse = file => {
  const text = readFileSync(file, 'utf8').replace(/\/\*[\s\S]*?\*\//g, '').replace(/\/\/.*/g, '')
  const types = new Map()
  const head = /^\s*(?:export\s+)?(?:declare\s+)?(?:class|interface)\s+(\w+)/gm
  for (let match; (match = head.exec(text));) {
    // The header can hold type arguments with braces, like `extends EventEmitter<{ done: [] }>`.
    let angle = 0, h = head.lastIndex
    for (; h < text.length && !(angle === 0 && text[h] === '{'); h++) {
      if (text[h] === '<') angle++
      else if (text[h] === '>' && text[h - 1] !== '=') angle--
    }
    const header = text.slice(head.lastIndex, h)
    head.lastIndex = h + 1
    let depth = 1, i = head.lastIndex, start = i
    const parts = []
    for (; depth && i < text.length; i++) {
      const c = text[i]
      if (c === '{' || c === '(' || c === '[' || c === '<') depth++
      else if (c === '}' || c === ')' || c === ']' || (c === '>' && text[i - 1] !== '=')) depth--
      if (depth === 1 && (c === ';' || c === '\n')) parts.push(text.slice(start, i)), (start = i + 1)
    }
    parts.push(text.slice(start, i - 1))
    const type = types.get(match[1]) ?? { members: new Set(), events: new Set(), bases: [] }
    for (const part of parts) {
      const member = /^\s*(?:(?:static|readonly|get|set|private|protected)\s+)*['"]?([\w$-]+)['"]?\??\s*[(:<]/.exec(part)
      if (!member) continue
      const event = /^\s*(on|off|once|addListener|removeListener)\(event:\s*'([^']+)'/.exec(part)
      if (event?.[1] === 'on') type.events.add(event[2])
      else if (!event) type.members.add(member[1])
    }
    const literal = /EventEmitter<\{([\s\S]*)\}>/.exec(header)
    if (literal) {
      let level = 0, flat = ''
      for (const c of literal[1]) (level += '{[('.includes(c) - '}])'.includes(c)), (flat += level || '{[('.includes(c) ? ' ' : c)
      for (const event of flat.matchAll(/(?:^|[;\n])\s*['"]?([\w-]+)['"]?\??\s*:/g)) type.events.add(event[1])
    }
    for (const base of header.replace(/<\{[\s\S]*\}>/, '').matchAll(/(?:extends|implements|,)\s*([\w.]+)(?:<\s*(\w+)\s*>)?/g)) {
      type.bases.push(base[1].replace(/^Electron\./, ''))
      if (/EventEmitter$/.test(base[1])) for (const name of emitter) type.members.add(name)
      if (base[1] === 'EventEmitter' && base[2]) type.eventsFrom = base[2]
    }
    types.set(match[1], type)
  }
  const all = (name, key, seen = new Set()) => {
    const type = types.get(name)
    if (!type || seen.has(name)) return new Set()
    seen.add(name)
    const set = new Set(key === 'events' && type.eventsFrom ? types.get(type.eventsFrom)?.members : type[key])
    for (const base of type.bases) for (const value of all(base, key, seen)) set.add(value)
    return set
  }
  return { types, all, text }
}

const report = (kind, owner, names) => {
  for (const name of names) missing.push(`${kind} ${owner} ${name}`)
}

if (kinds.includes('types')) {
  const electron = parse(join(electronDir, 'electron.d.ts'))
  const ours = parse(join(root, 'packages/omapp/types/index.d.ts'))
  const exports = electron.text.slice(electron.text.indexOf('namespace CrossProcessExports'))
  for (const [, name] of exports.matchAll(/^\s{4}(?:const|class|function)\s+(\w+)/gm))
    if (!new RegExp(`export\\s+(?:declare\\s+)?(?:const|class|function|let|var)\\s+${name}\\b`).test(ours.text))
      report('types', 'exports', [name])
  for (const name of electron.types.keys()) {
    if (!ours.types.has(name)) continue
    const members = ours.all(name, 'members'), events = ours.all(name, 'events')
    report('types', name, [...electron.all(name, 'members')].filter(member => !members.has(member)))
    report('types', name, [...electron.all(name, 'events')].filter(event => !events.has(event)).map(event => `'${event}'`))
  }
}

const walk = (command, argv, env) => {
  const out = join(temp, 'walk.json')
  writeFileSync(out, '{}')
  execFileSync(command, argv, { env: { ...process.env, ...env, API_WALK_OUT: out }, stdio: ['ignore', 'ignore', 'inherit'], timeout: 60000 })
  return JSON.parse(readFileSync(out, 'utf8'))
}
const diff = (kind, real, ours) => {
  for (const [key, names] of Object.entries(real)) {
    if (!(key in ours)) report(kind, 'exports', [key])
    else report(kind, key, names.filter(name => !ours[key].includes(name)))
  }
}
// Electron downloads its binary on first require.
const electron = kinds.includes('electron') || kinds.includes('events') ? createRequire(import.meta.url)(resolve(electronDir)) : null
if (kinds.includes('electron')) diff('electron', walk(electron, [walker], {}), walk(omapp, ['run', walker], {}))
if (kinds.includes('events')) {
  const app = join(root, 'scripts/event-order'), real = walk(electron, [app], {}), ours = walk(omapp, ['run', app], {})
  for (const [list, names] of Object.entries(real))
    if (names.join() !== ours[list]?.join()) missing.push(`events ${list} electron=${names.join()} omapp=${ours[list]?.join()}`)
}
if (kinds.includes('node')) {
  diff('node', walk('node', ['--no-warnings', walker], { API_WALK: 'node' }), walk(omapp, ['run', walker], { API_WALK: 'node', ELECTRON_RUN_AS_NODE: '1' }))
}

const expectedFile = join(root, 'scripts/api-diff.expected')
const versions = `# electron ${JSON.parse(readFileSync(join(electronDir, 'package.json'))).version}, node ${process.version}`
const lines = existsSync(expectedFile) ? readFileSync(expectedFile, 'utf8').split('\n') : []
const expected = new Set(lines.filter(line => line && !line.startsWith('#') && kinds.includes(line.split(' ')[0])))
const found = new Set(missing)
if (args.includes('--update')) {
  const kept = lines.filter(line => line && !line.startsWith('#') && !kinds.includes(line.split(' ')[0]))
  writeFileSync(expectedFile, `${versions}\n${[...kept, ...missing].sort().join('\n')}\n`)
  process.exit(0)
}
const counts = {}
for (const line of missing) {
  const [kind, owner] = line.split(' ')
  counts[kind] ??= {}
  counts[kind][owner] = (counts[kind][owner] ?? 0) + 1
}
for (const [kind, owners] of Object.entries(counts)) {
  const top = Object.entries(owners).sort((a, b) => b[1] - a[1])
  console.log(`${kind}: ${top.reduce((sum, [, n]) => sum + n, 0)} missing in ${top.length} APIs. Most: ${top.slice(0, 12).map(([owner, n]) => `${owner} ${n}`).join(', ')}`)
}
const added = missing.filter(line => !expected.has(line))
const fixed = [...expected].filter(line => !found.has(line))
for (const line of added) console.log(`new gap: ${line}`)
for (const line of fixed) console.log(`no longer missing (remove from scripts/api-diff.expected): ${line}`)
if (lines[0] && lines[0] !== versions) console.log(`note: scripts/api-diff.expected is for ${lines[0].slice(2)}`)
process.exit(added.length || fixed.length ? 1 : 0)
