import { fileURLToPath } from 'node:url'

export default fileURLToPath(new URL('bin/omapp.exe', import.meta.url))
