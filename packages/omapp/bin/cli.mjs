import { spawn } from 'node:child_process'

const name = `@omapp/${process.platform}-${process.arch}`
let binary
try {
  binary = (await import(name)).default
} catch {
  const musl = process.platform === 'linux' && !process.report.getReport().header.glibcVersionRuntime
  console.error(
    musl
      ? 'omapp: Linux with musl libc is not supported. Use a glibc Linux.'
      : `omapp: ${name} is missing. Reinstall omapp with optional dependencies.`,
  )
  process.exit(1)
}
// The runtime uses packed relocations, which the loader knows from glibc 2.36.
const glibc = process.platform === 'linux' && process.report.getReport().header.glibcVersionRuntime
if (glibc && glibc.split('.').reduce((major, minor) => major * 1000 + Number(minor), 0) < 2036) {
  console.error(`omapp: glibc ${glibc} is too old. omapp needs glibc 2.36 or later.`)
  process.exit(1)
}

export function run(args) {
  // omapp stops the app on Ctrl+C, so Node must outlive it.
  process.on('SIGINT', () => {})
  const child = spawn(binary, args, { stdio: 'inherit' })
  child.once('error', error => {
    console.error(`omapp: ${error.message}`)
    process.exit(1)
  })
  // The terminal sends Ctrl+C to omapp too, but these can come to Node alone.
  if (process.platform !== 'win32') {
    for (const signal of ['SIGTERM', 'SIGHUP']) process.on(signal, () => child.kill(signal))
  }
  child.once('exit', (status, signal) => {
    if (signal) {
      process.removeAllListeners(signal)
      process.kill(process.pid, signal)
    }
    process.exit(status ?? 1)
  })
}
