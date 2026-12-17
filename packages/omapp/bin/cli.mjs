import { spawnSync } from 'node:child_process'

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
  const { status, signal, error } = spawnSync(binary, args, { stdio: 'inherit' })
  if (error) throw error
  if (signal) {
    process.removeAllListeners('SIGINT')
    process.kill(process.pid, signal)
  }
  process.exit(status ?? 1)
}
