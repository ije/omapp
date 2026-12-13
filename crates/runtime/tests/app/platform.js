(async () => {
  const { app, BrowserWindow, dialog, Notification, Menu, safeStorage } = __omapp;
  const os = process.platform;
  const check = (ok, message) => { if (!ok) throw Error(message); };
  const message = name => name + '() is not supported on ' + os;
  const throws = (fn, expected) => {
    try { fn(); } catch (error) { check(error instanceof Error && error.message === expected, String(error)); return; }
    throw Error('Expected ' + expected);
  };
  __omappEvent('ready');
  const win = new BrowserWindow({ show: false });
  check(('dock' in app) === (os === 'darwin'), 'app.dock');
  check(Notification.isSupported() === (os !== 'win32'), 'Notification.isSupported');
  // Only a native message box checks its options. The other platforms answer as canceled.
  if (os === 'darwin') throws(() => dialog.showMessageBoxSync({ title: 42 }), 'Expected text option: title');
  check(('isInApplicationsFolder' in app) === (os === 'darwin') && ('setSecureKeyboardEntryEnabled' in app) === (os === 'darwin'), 'macOS app methods');
  if (os === 'darwin') return;
  check(app.getApplicationNameForProtocol('https://') === '' && (await app.getGPUInfo('basic')).gpuDevice.length === 0, 'Protocol app and GPU');
  check(await app.getApplicationInfoForProtocol('https://').then(() => false, error => error.message === 'Unable to retrieve installation path to app'), 'Protocol app info');
  win.setEnabled(false);
  check(win.isEnabled() === (os === 'linux') && win.isFullScreenable(), 'Window flags');
  const menu = new Menu();
  Menu.setApplicationMenu(menu);
  check(Menu.getApplicationMenu() === menu, 'Menu state');
  check(app.requestSingleInstanceLock() && app.hasSingleInstanceLock(), 'Lock state');
  app.releaseSingleInstanceLock();
  check(!app.hasSingleInstanceLock() && !app.setAsDefaultProtocolClient('item9'), 'Release and protocol client');
  throws(() => safeStorage.decryptString(1), 'Expected encrypted bytes');
  // Windows shows a real message box, which waits for the user.
  if (os !== 'win32') {
    check(dialog.showMessageBoxSync({ buttons: ['OK', 'No'] }) === 1, 'Canceled message box');
    const promise = dialog.showMessageBox({ cancelId: 2 });
    check(promise instanceof Promise && (await promise).response === 2, 'Canceled async message box');
  }
  win.setProgressBar(0.5);
  win.flashFrame(true);
  if (os === 'win32') {
    const notification = new Notification({ title: 'test' });
    let failed = false;
    const failure = new Promise(resolve => notification.once('failed', (_, error) => { failed = true; resolve(error); }));
    notification.show();
    check(!failed && await failure === message('Notification.show'), 'Notification failure event');
  }
  let conversions = 0;
  check((await app.getFileIcon({ toString() { ++conversions; return 'missing'; } })).isEmpty() && conversions === 1, 'File icon fallback');
  if (os === 'win32') {
    __omapp.nativeTheme.themeSource = 'dark';
    check(__omapp.nativeTheme.shouldUseDarkColors && __omapp.nativeTheme.themeSource === 'dark', 'Theme fallback');
    let failure;
    try { __omapp.utilityProcess.fork('probe.js'); } catch (error) { failure = error; }
    check(failure?.code === 'ERR_FEATURE_UNAVAILABLE_ON_PLATFORM' && failure.message === message('utilityProcess.fork'), 'Utility process error');
    win.setOpacity(0.5);
    check(win.getOpacity() === 0.5, 'Windows opacity');
    __omapp.clipboard.writeText('test');
    check(__omapp.clipboard.readRTF() === '', 'Empty clipboard');
  } else {
    win.setOpacity(0.5);
    check(win.getOpacity() === 0.5, 'Linux opacity');
    const bounds = win.getBounds();
    win.setBounds({ x: bounds.x + 10, width: bounds.width + 8 });
    const moved = win.getBounds();
    check(moved.width === bounds.width + 8 && moved.x === bounds.x + 10, 'Move and resize');
    win.setFocusable(false); win.setMovable(false); win.setAlwaysOnTop(true); win.blur(); win.hide();
    check(!win.isVisible() && win.isAlwaysOnTop(), 'Window state');
  }
})().then(() => globalThis.platformResult = 'ok', error => globalThis.platformResult = String(error) + '\n' + error.stack);
