import { BrowserWindow } from 'omapp';

export default {
  ready() {
    const window = new BrowserWindow({ width: 560, height: 560 });
    window.loadFile(import.meta.resolve('./index.html'));
  },
  windowClose(app) {
    if (!app.hasWindows) app.quit();
  },
};
