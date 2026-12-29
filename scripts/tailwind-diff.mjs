#!/usr/bin/env node
// Compares the Tailwind output of omapp with the real Tailwind on the same classes and CSS.
//
//   node scripts/tailwind-diff.mjs classes.txt app.css path/to/node_modules/tailwindcss
//
// `classes.txt` has one class on each line, or is `all` for each class that Tailwind lists, and a modifier of
// each class with modifiers. Imports of other packages in `app.css`, like `tw-animate-css`, are
// put inline first. omapp's side comes from the ignored `dump` test of `crates/cli/src/bundler/tailwind/dump.rs`.
// The script prints the differences of the utilities, their order, the theme variables, `@property`, keyframes,
// the base styles and the author CSS (with `@apply`).
import { execFileSync } from 'node:child_process'
import { createRequire } from 'node:module'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'

const root = path.resolve(import.meta.dirname, '..')
const [listFile, cssFile, twDir] = process.argv.slice(2)
if (!twDir) {
  console.error('Usage: node scripts/tailwind-diff.mjs <classes.txt> <app.css> <tailwindcss dir>')
  process.exit(1)
}
const require = createRequire(path.join(path.dirname(twDir), 'index.js'))
const tw = require('tailwindcss')
const postcss = require('postcss')

// Puts the imports of files and packages inline, but not the ones of Tailwind.
const inline = (file, seen = new Set()) => fs.readFileSync(file, 'utf8').replace(/@import\s+(['"])([^'"]+)\1\s*;/g, (all, _, id) => {
  if (/^tailwindcss(\/|$)/.test(id)) return all
  let target = path.resolve(path.dirname(file), id)
  if (!id.startsWith('.')) {
    const [scope, name, ...rest] = id.split('/')
    const pkg = scope.startsWith('@') ? `${scope}/${name}` : scope
    const sub = (scope.startsWith('@') ? rest : [name, ...rest]).filter(Boolean).join('/')
    let dir = path.dirname(file)
    while (!fs.existsSync(path.join(dir, 'node_modules', pkg)) && dir !== path.dirname(dir)) dir = path.dirname(dir)
    dir = path.join(dir, 'node_modules', pkg)
    const meta = JSON.parse(fs.readFileSync(path.join(dir, 'package.json'), 'utf8'))
    const entry = meta.exports?.[sub ? `./${sub}` : '.']
    target = path.join(dir, entry?.style ?? entry?.default ?? (typeof entry === 'string' ? entry : null) ?? (sub || meta.style))
  }
  if (seen.has(target)) return ''
  seen.add(target)
  return inline(target, seen)
})
const css = inline(path.resolve(cssFile))

const value = text => text.replace(/\s+/g, ' ').replace(/\s*([,()])\s*/g, '$1').replace(/'/g, '"').replace(/(^|[^\w.])0\.(\d)/g, '$1.$2').trim()
// A space after `)` is a combinator in selectors, and `*::marker` is `::marker`.
const selectorText = text =>
  text.replace(/\s+/g, ' ').replace(/\s*([,>+~])\s*/g, '$1').replace(/\(\s+/g, '(').replace(/\s+\)/g, ')').replace(/'/g, '"')
    .replace(/(^|[\s>+~(,])\*(?=::)/g, '$1').trim()
const selectors = selector => {
  const out = ['']
  let depth = 0
  for (const char of selector) {
    depth += char === '(' || char === '[' ? 1 : char === ')' || char === ']' ? -1 : 0
    if (char === ',' && !depth) out.push('')
    else out[out.length - 1] += char
  }
  return out.filter(Boolean)
}
// Tailwind writes `group-*` and `peer-*` as `:is(.group:hover .x)`, which is `.x:is(.group:hover *)`.
const hoisted = selector => {
  if (!selector.startsWith(':is(')) return selector
  // The places of the top-level characters of `:is()`, and its end.
  const tops = []
  let i = 4
  for (let depth = 0; i < selector.length; i++) {
    if (selector[i] === '\\') i++
    else if ('(['.includes(selector[i])) depth++
    else if (selector[i] === ']' || (selector[i] === ')' && depth)) depth--
    else if (selector[i] === ')') break
    else if (!depth) tops.push(i)
  }
  const cut = tops.filter(at => ' ~+>'.includes(selector[at])).at(-1)
  const right = selector.slice(cut + 1, i)
  if (!cut || tops.some(at => selector[at] === ',') || !/^[.:]/.test(right)) return selector
  return `${hoisted(right)}:is(${selector.slice(4, cut + 1)}*)${selector.slice(i + 1)}`
}
// Flattens nested rules into `at-rules | selector { declarations }` lines, and sorts the parts of the header.
const parse = text => {
  const parts = { theme: new Map(), property: new Map(), keyframes: new Map(), base: [], utilities: [], author: [] }
  const walk = (node, at, selector, part) => {
    let decls = []
    // A selector list is a rule for each selector, and a rule joins the one before with the same selector and at-rules.
    const flush = () => {
      const lines = parts[part] ?? parts.author
      for (const one of decls.length ? selectors(selector).map(hoisted) : []) {
        const head = `${at}| ${one} {`
        if (lines.at(-1)?.startsWith(head) && !lines.at(-1).slice(head.length).includes('{')) {
          lines.push(`${lines.pop().slice(0, -1)};${decls.join(';')}}`)
        } else lines.push(`${head}${decls.join(';')}}`)
      }
      decls = []
    }
    for (const child of node.nodes ?? []) {
      if (child.type === 'comment') continue
      if (child.type === 'decl') {
        decls.push(`${child.prop}:${value(child.value)}${child.important ? ' !important' : ''}`)
        continue
      }
      flush()
      if (child.type === 'rule') {
        const own = child.selectors.map(selectorText)
        const inner = selector ? own.map(s => (s.includes('&') ? s.replaceAll('&', selector.includes(',') ? `:is(${selector})` : selector) : `${selector}${/^[>+~]/.test(s) ? '' : ' '}${s}`)) : own
        if (part === 'theme' && /^:root,:host$/.test(inner.join(','))) {
          for (const decl of child.nodes) if (decl.type === 'decl') parts.theme.set(decl.prop, value(decl.value))
        } else walk(child, at, inner.join(','), part)
      } else if (child.type === 'atrule') {
        const params = value(child.params).replace(/\s*:\s*/g, ':')
        // The `properties` layer is a fallback for browsers without `@property`.
        if (child.name === 'layer' && (!child.nodes || params === 'properties')) continue
        if (child.name === 'layer' && !at && !selector) walk(child, at, selector, params.split('.').pop())
        else if (child.name === 'property') parts.property.set(params, flat(child).split(';').sort().join(';'))
        else if (child.name === 'keyframes') parts.keyframes.set(params, flat(child))
        else walk(child, `${at}@${child.name} ${params} `, selector, part)
      }
    }
    flush()
  }
  const flat = node => {
    const seen = []
    const frame = text => value(text).replace(/\bfrom\b/g, '0%').replace(/\bto\b/g, '100%')
    node.walkDecls(decl => seen.push(`${decl.parent === node ? '' : frame(decl.parent.selector ?? '') + ' '}${decl.prop}:${value(decl.value)}`))
    return seen.join(';')
  }
  walk(postcss.parse(text), '', '', 'author')
  return parts
}

const loadStylesheet = async id => {
  const file = id === 'tailwindcss' ? 'index.css' : id.replace(/^tailwindcss\//, '').replace(/(\.css)?$/, '.css')
  return { path: file, base: twDir, content: fs.readFileSync(path.join(twDir, file), 'utf8') }
}
// omapp has `color-mix()` and `@property`, so the fallbacks for old browsers are off.
const options = { base: twDir, loadStylesheet, polyfills: tw.Polyfills.None }
const system = await tw.__unstable__loadDesignSystem(css, options)
const list = listFile === 'all'
  ? system.getClassList().flatMap(([name, { modifiers }]) => [name, ...modifiers.slice(modifiers.length >> 1, (modifiers.length >> 1) + 1).map(modifier => `${name}/${modifier}`)])
  : fs.readFileSync(listFile, 'utf8').split('\n').map(line => line.trim()).filter(Boolean)
const tailwind = (await tw.compile(css, options)).build(list)
// `candidatesToCss` moves nested at-rules, so each class gets a build of its own.
// The rules of `@source inline()` and the author CSS are in every build. Utilities without a layer are author CSS.
const empty = parse((await tw.compile(css, options)).build([]))
const [utilities, author] = [new Set(empty.utilities), new Set(empty.author)]
const theirs = new Map()
for (const name of list) {
  const text = (await tw.compile(css, options)).build([name])
  const parts = parse(text)
  const own = [
    ...parts.utilities.filter(line => !utilities.has(line)),
    ...parts.author.filter(line => !author.has(line) && !line.startsWith('| :root,:host {')),
  ]
  if (own.length) theirs.set(name, own.join('\n'))
}
const order = system.getClassOrder([...theirs.keys()]).sort((a, b) => (a[1] < b[1] ? -1 : a[1] > b[1] ? 1 : 0)).map(([name]) => name)

const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'tailwind-diff-'))
fs.writeFileSync(path.join(tmp, 'list.txt'), list.join('\n'))
fs.writeFileSync(path.join(tmp, 'app.css'), css)
execFileSync('cargo', ['test', '-q', '-p', 'omapp-cli', '--bin', 'omapp', 'bundler::tailwind::dump::dump', '--', '--ignored', '--exact'], {
  cwd: root,
  stdio: ['ignore', 'ignore', 'inherit'],
  env: { ...process.env, TW_LIST: path.join(tmp, 'list.txt'), TW_CSS: path.join(tmp, 'app.css'), TW_OUT: path.join(tmp, 'out.json') },
})
const ours = JSON.parse(fs.readFileSync(path.join(tmp, 'out.json'), 'utf8'))
fs.rmSync(tmp, { recursive: true })


let differences = 0
const report = (title, lines) => {
  if (!lines.length) return
  differences += lines.length
  console.log(`\n## ${title} (${lines.length})`)
  for (const line of lines.slice(0, 50)) console.log(line)
  if (lines.length > 50) console.log(`… and ${lines.length - 50} more`)
}

// A class can have parts that sort apart, like a core utility and a custom one.
const mine = new Map()
for (const [name, text] of ours.classes) mine.set(name, (mine.get(name) ?? '') + text)
report('Classes only Tailwind compiles', [...theirs.keys()].filter(name => !mine.has(name)))
report('Classes only omapp compiles', [...mine.keys()].filter(name => !theirs.has(name)))
const rules = []
for (const [name, text] of theirs) {
  if (!mine.has(name)) continue
  const [a, b] = [text, parse(mine.get(name)).author.join('\n')]
  if (a !== b) rules.push(`${name}\n  tailwind: ${a.replaceAll('\n', '\n            ')}\n  omapp:    ${b.replaceAll('\n', '\n            ')}`)
}
report('Rules that differ', rules)
const both = order.filter(name => mine.has(name))
const place = new Map(both.map((name, i) => [name, i]))
const sorted = [...mine.keys()].filter(name => place.has(name))
report('Order', sorted.slice(1).flatMap((name, i) => (place.get(name) < place.get(sorted[i]) ? [`omapp puts ${sorted[i]} before ${name}`] : [])))

const [a, b] = [parse(tailwind), parse(ours.css)]
const maps = (x, y) => [
  ...[...x].filter(([k, v]) => !y.has(k) || y.get(k) !== v).map(([k, v]) => `- ${k}: ${v}${y.has(k) ? `\n+ ${k}: ${y.get(k)}` : ''}`),
  ...[...y].filter(([k]) => !x.has(k)).map(([k, v]) => `+ ${k}: ${v}`),
]
const lists = (x, y) => [...x.filter(line => !y.includes(line)).map(line => `- ${line}`), ...y.filter(line => !x.includes(line)).map(line => `+ ${line}`)]
report('Theme variables (- Tailwind, + omapp)', maps(a.theme, b.theme))
report('@property (- Tailwind, + omapp)', maps(a.property, b.property))
report('@keyframes (- Tailwind, + omapp)', maps(a.keyframes, b.keyframes))
report('Base styles (- Tailwind, + omapp)', lists(a.base, b.base))
report('Author CSS and @apply (- Tailwind, + omapp)', lists(a.author, b.author))
console.log(differences ? `\n${differences} differences` : 'No differences')
