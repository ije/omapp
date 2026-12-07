import { fileURLToPath } from 'node:url'

export default fileURLToPath(new URL('bin/omapp', import.meta.url))
