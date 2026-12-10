// Writes the API names of Electron (main process) or of the Node.js built-in modules as JSON to API_WALK_OUT.
// scripts/api-diff.mjs runs it in Electron, Node.js and omapp. Keys: `name` is the own and inherited names of an
// object or the static names of a class, `name#` is the names of the prototype of a class or of an instance.
const fs = require('fs')
const out = {}
const stop = new Set([Object.prototype, Function.prototype])
const hidden = /^(_|constructor$|length$|prototype$|arguments$|caller$)/
const names = (value, isClass) => {
  const all = new Set()
  for (let o = value; o && !stop.has(o); o = Object.getPrototypeOf(o)) {
    for (const name of Object.getOwnPropertyNames(o)) if (!hidden.test(name) && !(isClass && name === 'name')) all.add(name)
  }
  return [...all].sort()
}
const isClass = value => typeof value === 'function' && value.prototype && /^[A-Z]/.test(value.name)
const add = (key, value) => {
  if (value === null || (typeof value !== 'object' && typeof value !== 'function')) return (out[key] = [])
  if (typeof value === 'function' && !isClass(value)) return (out[key] = [])
  out[key] = names(value, typeof value === 'function')
  if (typeof value === 'function') out[key + '#'] = names(value.prototype)
}

if (process.env.API_WALK === 'node') {
  for (const name of require('module').builtinModules) {
    let value
    try {
      value = require(name)
    } catch {
      continue
    }
    add(name, value)
    if (value && typeof value === 'object')
      for (const key of Object.keys(value)) if (isClass(value[key])) out[`${name}.${key}#`] = names(value[key].prototype)
  }
  fs.writeFileSync(process.env.API_WALK_OUT, JSON.stringify(out))
} else {
  const electron = require('electron')
  electron.app.whenReady().then(() => {
    for (const key of Object.keys(electron)) add(key, electron[key])
    const { BrowserWindow, Menu, MenuItem, WebContentsView, Notification, nativeImage, session } = electron
    const win = new BrowserWindow({ show: false })
    for (const [key, make] of Object.entries({
      'BrowserWindow#': () => win,
      'WebContents#': () => win.webContents,
      'WebFrameMain#': () => win.webContents.mainFrame,
      'NavigationHistory#': () => win.webContents.navigationHistory,
      'Debugger#': () => win.webContents.debugger,
      'Session#': () => session.defaultSession,
      'Cookies#': () => session.defaultSession.cookies,
      'Dock#': () => electron.app.dock,
      'CommandLine#': () => electron.app.commandLine,
      'Menu#': () => new Menu(),
      'MenuItem#': () => new MenuItem({ label: 'a' }),
      'WebContentsView#': () => new WebContentsView(),
      'Notification#': () => new Notification(),
      'NativeImage#': () => nativeImage.createEmpty()
    })) {
      try {
        const value = make()
        if (value) out[key] = names(value)
      } catch {}
    }
    fs.writeFileSync(process.env.API_WALK_OUT, JSON.stringify(out))
    electron.app.exit(0)
  })
}
