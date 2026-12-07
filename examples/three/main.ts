import { BrowserWindow, type AppModule } from 'omapp'

export default {
  ready() {
    const window = new BrowserWindow({ width: 800, height: 600, title: 'Three.js · WebGPU' })
    window.loadFile(import.meta.resolve('./index.html'))
  },
  windowClose(app) {
    if (!app.hasWindows) app.quit()
  },
} satisfies AppModule
