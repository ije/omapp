// Links bin/omapp.mjs to the native CLI, so `omapp` and `oma` run without a Node process.
import { realpathSync, renameSync, symlinkSync } from 'node:fs'
import { dirname, relative } from 'node:path'
import { fileURLToPath } from 'node:url'

// On a glibc below 2.36 the native CLI can't start, so the Node shim stays and names the reason.
const [major, minor] = (process.platform === 'linux' && process.report.getReport().header.glibcVersionRuntime || '9').split('.').map(Number)
if (process.platform !== 'win32' && (major > 2 || minor >= 36)) {
  try {
    const binary = realpathSync((await import(`@omapp/${process.platform}-${process.arch}`)).default)
    const shim = fileURLToPath(new URL('bin/omapp.mjs', import.meta.url))
    symlinkSync(relative(dirname(shim), binary), shim + '.tmp')
    renameSync(shim + '.tmp', shim)
  } catch {}
}
