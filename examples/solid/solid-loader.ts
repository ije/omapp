import { transform } from '@solidjs/compiler'

export default {
  load({ filename, content }: { filename: string; content: string }) {
    const { code, map } = transform(content, { filename, sourceMap: true })
    return { type: 'ts', code, map }
  },
}
