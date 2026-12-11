import { BrowserWindow } from 'omapp';

export default {
  ready() {
    const window = new BrowserWindow({ width: 1280, height: 900, title: 'micro' });
    window.loadFile('index.html');
  },
  windowClose(app) {
    if (!app.hasWindows) app.quit();
  },
};
