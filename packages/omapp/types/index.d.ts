/// <reference types="node" />
/// <reference path="./client.d.ts" />

import { EventEmitter } from 'node:events'
import type { Readable } from 'node:stream'

export interface Point { x: number; y: number }
export interface Size { width: number; height: number }
export interface Rectangle extends Point, Size {}

export type Event<Params extends object = {}> = Params & {
  preventDefault(): void
  readonly defaultPrevented: boolean
}

// App

export type PathName = 'home' | 'appData' | 'userData' | 'sessionData' | 'temp' | 'exe' | 'desktop' | 'documents' | 'downloads' | 'music' | 'pictures' | 'videos' | 'logs'

export interface AppEvents {
  'will-finish-launching': []
  ready: [event: Event, launchInfo: Record<string, any>]
  'window-all-closed': []
  /** Fires after each window closes. */
  'window-close': []
  'before-quit': [event: Event]
  'will-quit': [event: Event]
  quit: [event: Event, exitCode: number]
  activate: [event: Event, hasVisibleWindows: boolean]
  'open-file': [event: Event, path: string]
  'open-url': [event: Event, url: string]
  'browser-window-created': [event: Event, window: BrowserWindow]
  'browser-window-focus': [event: Event, window: BrowserWindow]
  'browser-window-blur': [event: Event, window: BrowserWindow]
  'web-contents-created': [event: Event, webContents: WebContents]
  'second-instance': [event: Event, argv: string[], workingDirectory: string, additionalData: unknown]
  'session-created': [session: Session]
  'accessibility-support-changed': [event: Event, accessibilitySupportEnabled: boolean]
  // These never fire: omapp has no renderer or GPU processes, certificate prompts or Handoff.
  'render-process-gone': [event: Event, webContents: WebContents, details: { reason: string; exitCode: number }]
  'child-process-gone': [event: Event, details: { type: string; reason: string; exitCode: number }]
  login: [event: Event, webContents: WebContents | null, authenticationResponseDetails: { url: string }, authInfo: object, callback: (username?: string, password?: string) => void]
  'certificate-error': [event: Event, webContents: WebContents, url: string, error: string, certificate: object, callback: (isTrusted: boolean) => void, isMainFrame: boolean]
  'select-client-certificate': [event: Event, webContents: WebContents, url: string, certificateList: object[], callback: (certificate?: object) => void]
  'gpu-info-update': []
  'did-become-active': [event: Event]
  'did-resign-active': [event: Event]
  'new-window-for-tab': [event: Event]
  'continue-activity': [event: Event, type: string, userInfo: unknown, details: { webpageURL?: string }]
  'will-continue-activity': [event: Event, type: string]
  'continue-activity-error': [event: Event, type: string, error: string]
  'activity-was-continued': [event: Event, type: string, userInfo: unknown]
  'update-activity-state': [event: Event, type: string, userInfo: unknown]
  'app-shim-connected': [event: Event]
  'app-shim-version-mismatch': [event: Event]
}

export interface CommandLine {
  appendSwitch(name: string, value?: string): void
  appendArgument(value: string): void
  hasSwitch(name: string): boolean
  getSwitchValue(name: string): string
  removeSwitch(name: string): void
}

export interface Dock {
  bounce(type?: 'critical' | 'informational'): number
  cancelBounce(id: number): void
  downloadFinished(filePath: string): void
  setBadge(text: string): void
  getBadge(): string
  hide(): void
  show(): Promise<void>
  isVisible(): boolean
  setIcon(image: string | NativeImage | null): void
  /** The menu is kept, but the Dock doesn't show it. */
  setMenu(menu: Menu): void
  getMenu(): Menu | null
}

export interface AboutPanelOptions {
  applicationName?: string
  applicationVersion?: string
  copyright?: string
  version?: string
  credits?: string
  authors?: string[]
  website?: string
  iconPath?: string
}

export interface LoginItemSettings {
  openAtLogin: boolean
  status: 'not-registered' | 'enabled' | 'requires-approval' | 'not-found'
}

export interface App extends EventEmitter<AppEvents> {
  whenReady(): Promise<void>
  isReady(): boolean
  quit(): void
  exit(exitCode?: number): void
  /** Works in built apps. `omapp run` and `omapp dev` ignore it. */
  relaunch(options?: { args?: string[]; execPath?: string }): void
  focus(options?: { steal: boolean }): void
  hide(): void
  show(): void
  isHidden(): boolean
  isActive(): boolean
  getAppPath(): string
  getPath(name: PathName): string
  setPath(name: PathName, path: string): void
  getVersion(): string
  getName(): string
  setName(name: string): void
  name: string
  getLocale(): string
  getSystemLocale(): string
  getPreferredSystemLanguages(): string[]
  getLocaleCountryCode(): string
  readonly commandLine: CommandLine
  disableHardwareAcceleration(): void
  isHardwareAccelerationEnabled(): boolean
  getFileIcon(path: string, options?: { size?: 'small' | 'normal' | 'large' }): Promise<NativeImage>
  setAppUserModelId(id: string): void
  setDesktopName(desktopName: string): void
  readonly runningUnderARM64Translation: boolean
  readonly isPackaged: boolean
  readonly platform: NodeJS.Platform
  readonly hasWindows: boolean
  requestSingleInstanceLock(additionalData?: Record<any, any>): boolean
  hasSingleInstanceLock(): boolean
  releaseSingleInstanceLock(): void
  setAsDefaultProtocolClient(protocol: string, path?: string, args?: string[]): boolean
  isDefaultProtocolClient(protocol: string, path?: string, args?: string[]): boolean
  removeAsDefaultProtocolClient(protocol: string, path?: string, args?: string[]): boolean
  userAgentFallback: string
  showAboutPanel(): void
  setAboutPanelOptions(options: AboutPanelOptions): void
  getLoginItemSettings(options?: { type?: string; serviceName?: string }): LoginItemSettings
  setLoginItemSettings(settings: { openAtLogin?: boolean; type?: string; serviceName?: string }): void
  applicationMenu: Menu | null
  setActivationPolicy(policy: 'regular' | 'accessory' | 'prohibited'): void
  setBadgeCount(count?: number): boolean
  getBadgeCount(): number
  badgeCount: number
  /** Needs the file type in the app's Info.plist, which `omapp build` doesn't add. */
  addRecentDocument(path: string): void
  clearRecentDocuments(): void
  isEmojiPanelSupported(): boolean
  showEmojiPanel(): void
  /** macOS only. */
  readonly dock?: Dock
  getAppMetrics(): { pid: number; type: string; creationTime: number; cpu: { percentCPUUsage: number; cumulativeCPUUsage: number; idleWakeupsPerSecond: number }; memory: { workingSetSize: number; peakWorkingSetSize: number } }[]
  /** Changes the value of `getAppPath()` and the folder of relative `loadFile()` paths. */
  setAppPath(path: string): void
  setVersion(version: string): void
  /** Creates the folder of `getPath('logs')`, after it sets it to `path`. */
  setAppLogsPath(path?: string): void
  getGPUFeatureStatus(): Record<string, string>
  /** The GPU name and the Mac model on macOS. No devices on Windows and Linux. */
  getGPUInfo(infoType: 'basic' | 'complete'): Promise<{ auxAttributes: object; gpuDevice: { active: boolean; vendorId: number; deviceId: number; deviceString?: string }[]; machineModelName?: string; machineModelVersion?: string }>
  /** macOS only. An empty string on Windows and Linux. */
  getApplicationNameForProtocol(url: string): string
  /** macOS only. Rejects on Windows and Linux. */
  getApplicationInfoForProtocol(url: string): Promise<{ icon: NativeImage; path: string; name: string }>
  /** The proxy of `setProxy()`, or else of the environment and the system settings, for the requests of `BrowserWindow` pages and `fetch()`. */
  resolveProxy(url: string): Promise<string>
  /** Sets the proxy of `BrowserWindow` pages and `fetch()`. Takes `direct`, `system` and `fixed_servers` with HTTP proxies, and rejects other modes. */
  setProxy(config: { mode?: 'direct' | 'auto_detect' | 'pac_script' | 'fixed_servers' | 'system'; pacScript?: string; proxyRules?: string; proxyBypassRules?: string }): Promise<void>
  /** Throws after ready. Pages always run sandboxed. */
  enableSandbox(): void
  /** macOS only. */
  isInApplicationsFolder?(): boolean
  /** macOS only. Throws: move the app with the installer. */
  moveToApplicationsFolder?(options?: { conflictHandler?: (conflictType: 'exists' | 'existsAndRunning') => boolean }): boolean
  /** macOS only. */
  setSecureKeyboardEntryEnabled?(enabled: boolean): void
  isSecureKeyboardEntryEnabled?(): boolean
  /** macOS only. */
  getRecentDocuments?(): string[]
  // macOS only. These do nothing: Handoff needs entitlements.
  setUserActivity?(type: string, userInfo: any, webpageURL?: string): void
  getCurrentActivityType?(): string
  invalidateCurrentActivity?(): void
  resignCurrentActivity?(): void
  updateCurrentActivity?(type: string, userInfo: any): void
  accessibilitySupportEnabled: boolean
  isAccessibilitySupportEnabled(): boolean
  setAccessibilitySupportEnabled(enabled: boolean): void
  getAccessibilitySupportFeatures(): string[]
  setAccessibilitySupportFeatures(features: string[]): void
  // Windows only. Jump lists are not supported: `setUserTasks()` returns false and `setJumpList()` returns `error`.
  setUserTasks?(tasks: object[]): boolean
  setJumpList?(categories: object[] | null): 'ok' | 'error' | 'invalidSeparatorError' | 'fileTypeRegistrationError' | 'customCategoryAccessDeniedError'
  getJumpListSettings?(): { minItems: number; removedItems: object[] }
  // These do nothing.
  configureHostResolver(options: object): void
  disableDomainBlockingFor3DAPIs(): void
  setClientCertRequestPasswordHandler(handler: (details: object) => Promise<string>): void
  configureWebAuthn(options: object): void
  startAppShimServer(): void
  stopAppShimServer(): void
}

export declare const app: App

// Main module

/**
 * The default export of the main module.
 *
 * ```ts
 * export default { ready(app) { new BrowserWindow().loadFile('index.html') } } satisfies AppModule
 * ```
 */
export interface AppModule<WebSocketData = undefined> extends Partial<ServeOptions<WebSocketData>> {
  /** Runs once after the main module and the app are ready. */
  ready?(app: App): unknown
  activate?(app: App): unknown
  /** Runs after each window closes. */
  windowClose?(app: App): unknown
}

export interface GlobScanOptions {
  /** Defaults to the current working directory. */
  cwd?: string
  /** Include hidden files and directories. */
  dot?: boolean
  absolute?: boolean
  followSymlinks?: boolean
  throwErrorOnBrokenSymlink?: boolean
  /** Defaults to true. */
  onlyFiles?: boolean
}

export declare class Glob {
  constructor(pattern: string)
  match(path: string): boolean
  scan(root?: string | GlobScanOptions): AsyncIterableIterator<string>
  scanSync(root?: string | GlobScanOptions): IterableIterator<string>
}

// Server

export interface ServerWebSocket<Data = undefined> extends WebSocket {
  data: Data
}

export interface ServeOptions<WebSocketData = undefined> {
  fetch(request: Request, server: Server<WebSocketData>): Response | Promise<Response | undefined> | undefined
  /** Defaults to 3000. `0` picks a free port. */
  port?: number
  /** Defaults to `0.0.0.0`. */
  hostname?: string
  websocket?: {
    open?(socket: ServerWebSocket<WebSocketData>): void
    message?(socket: ServerWebSocket<WebSocketData>, message: string | ArrayBuffer): void
    close?(socket: ServerWebSocket<WebSocketData>, code: number, reason: string): void
    error?(socket: ServerWebSocket<WebSocketData>, event: globalThis.Event): void
  }
}

export interface Server<WebSocketData = undefined> {
  readonly port: number
  readonly hostname: string
  requestIP(request: Request): { address: string; family: string; port: number } | null
  upgrade(request: Request, options?: { protocol?: string; data?: WebSocketData }): ServerWebSocket<WebSocketData>
  /** Resolves when the server has closed. */
  stop(force?: boolean): Promise<void>
  /** Lets a headless script or worker end while the server listens. Requests in flight still keep it alive. */
  unref(): void
  ref(): void
}

export declare function serve<WebSocketData = undefined>(options: ServeOptions<WebSocketData>): Server<WebSocketData>

// Windows

export type VibrancyType = 'appearance-based' | 'titlebar' | 'selection' | 'menu' | 'popover' | 'sidebar' | 'header' | 'sheet' | 'window' | 'hud' | 'fullscreen-ui' | 'tooltip' | 'content' | 'under-window' | 'under-page'

export interface BaseWindowConstructorOptions {
  width?: number
  height?: number
  x?: number
  y?: number
  useContentSize?: boolean
  center?: boolean
  minWidth?: number
  minHeight?: number
  maxWidth?: number
  maxHeight?: number
  resizable?: boolean
  movable?: boolean
  minimizable?: boolean
  maximizable?: boolean
  closable?: boolean
  focusable?: boolean
  alwaysOnTop?: boolean
  fullscreen?: boolean
  skipTaskbar?: boolean
  show?: boolean
  parent?: BaseWindow
  modal?: boolean
  title?: string
  /** Ignored, as in Electron on macOS. */
  icon?: string | NativeImage
  backgroundColor?: string
  hasShadow?: boolean
  opacity?: number
  frame?: boolean
  transparent?: boolean
  titleBarStyle?: 'default' | 'hidden' | 'hiddenInset'
  trafficLightPosition?: Point
  vibrancy?: VibrancyType
  /** `active` keeps vibrancy and glass active while the window has no focus. */
  visualEffectState?: 'followWindow' | 'active' | 'inactive'
  fullscreenable?: boolean
  /** Full screen, as `setKiosk(true)`. */
  kiosk?: boolean
  hiddenInMissionControl?: boolean
  // Ignored, as they only tune Chromium.
  autoHideMenuBar?: boolean
  disableAutoHideCursor?: boolean
  titleBarOverlay?: boolean | object
  enableLargerThanScreen?: boolean
  tabbingIdentifier?: string
  acceptFirstMouse?: boolean
  thickFrame?: boolean
  paintWhenInitiallyHidden?: boolean
  roundedCorners?: boolean
  // Ignored.
  type?: string
  simpleFullscreen?: boolean
  darkTheme?: boolean
  zoomToPageWidth?: boolean
  name?: string
  accentColor?: boolean | string
  backgroundMaterial?: 'auto' | 'none' | 'mica' | 'acrylic' | 'tabbed'
  windowStatePersistence?: boolean | object
  appShim?: object
}

export interface BrowserWindowConstructorOptions extends BaseWindowConstructorOptions {
  webPreferences?: WebPreferences
}

/** The page events (`page-title-updated`, `ready-to-show` and the HTML full screen) fire only on a `BrowserWindow`. */
export interface BrowserWindowEvents {
  close: [event: Event]
  closed: []
  show: []
  hide: []
  focus: []
  blur: []
  minimize: []
  restore: []
  maximize: []
  unmaximize: []
  'enter-full-screen': []
  'leave-full-screen': []
  'enter-html-full-screen': []
  'leave-html-full-screen': []
  resize: []
  resized: []
  move: []
  moved: []
  /** Only for resizes by the user. `edge` is `right` or `bottom`. */
  'will-resize': [event: Event, newBounds: Rectangle, details: { edge: 'right' | 'bottom' }]
  /** Only for moves by the user. `preventDefault()` has no effect. */
  'will-move': [event: Event, newBounds: Rectangle]
  'always-on-top-changed': [event: Event, isAlwaysOnTop: boolean]
  'page-title-updated': [event: Event, title: string, explicitSet: boolean]
  'ready-to-show': []
  // These never fire.
  unresponsive: []
  responsive: []
  'app-command': [event: Event, command: string]
  swipe: [event: Event, direction: string]
  'rotate-gesture': [event: Event, rotation: number]
  'sheet-begin': []
  'sheet-end': []
  'new-window-for-tab': []
  'system-context-menu': [event: Event, point: Point]
  'session-end': [event: Event]
  'query-session-end': [event: Event]
  'persisted-state-restored': []
}

export interface LoadFileOptions {
  query?: Record<string, string>
  search?: string
  hash?: string
}

export interface LoadURLOptions {
  /** Ignored. */
  httpReferrer?: string
  userAgent?: string
  /** Only the handlers of `protocol.handle()` get the headers and the data, as a POST request. */
  extraHeaders?: string
  postData?: ({ type: 'rawData'; bytes: Buffer } | { type: 'file'; filePath: string; offset?: number; length?: number; modificationTime?: number })[]
}

/**
 * A window with no page: it shows the views of its `contentView`, like `WebContentsView`s, on its background color.
 * Getters return cached values. The real values arrive with the window events.
 */
export declare class BaseWindow extends EventEmitter<BrowserWindowEvents> {
  constructor(options?: BaseWindowConstructorOptions)
  /** All windows, also the `BrowserWindow`s. */
  static getAllWindows(): BaseWindow[]
  static getFocusedWindow(): BaseWindow | null
  static fromId(id: number): BaseWindow | null
  /** Does nothing. */
  static clearPersistedState(name: string): void
  readonly id: number
  /** Setting it is `setContentView()`. */
  contentView: View
  getContentView(): View
  /** Moves the views of the window to `view`, which must have no parent. */
  setContentView(view: View): void
  title: string
  resizable: boolean
  movable: boolean
  minimizable: boolean
  maximizable: boolean
  closable: boolean
  fullScreen: boolean
  fullScreenable: boolean
  focusable: boolean
  visibleOnAllWorkspaces: boolean
  shadow: boolean
  menuBarVisible: boolean
  autoHideMenuBar: boolean
  kiosk: boolean
  simpleFullScreen: boolean
  documentEdited: boolean
  representedFilename: string
  excludedFromShownWindowsMenu: boolean
  /** Kept, but not given to the system. */
  accessibleTitle: string
  readonly tabbingIdentifier?: string
  /** Full screen. The Dock, the menu bar and app switching stay. */
  setKiosk(flag: boolean): void
  isKiosk(): boolean
  /** The native full screen. */
  setSimpleFullScreen(flag: boolean): void
  isSimpleFullScreen(): boolean
  /** Drops the clicks, keys and scrolls of the user on macOS. */
  setEnabled(enable: boolean): void
  isEnabled(): boolean
  setFullScreenable(fullscreenable: boolean): void
  isFullScreenable(): boolean
  setHiddenInMissionControl(hidden: boolean): void
  isHiddenInMissionControl(): boolean
  /** `#RRGGBB`, without alpha. */
  getBackgroundColor(): string
  getMediaSourceId(): string
  isTabletMode(): boolean
  setThumbarButtons(buttons: object[]): boolean
  // These do nothing.
  setBackgroundMaterial(material: 'auto' | 'none' | 'mica' | 'acrylic' | 'tabbed'): void
  setShape(rects: Rectangle[]): void
  setTouchBar(touchBar: TouchBar | null): void
  previewFile(path: string, displayName?: string): void
  closeFilePreview(): void
  addTabbedWindow(browserWindow: BaseWindow): void
  selectNextTab(): void
  selectPreviousTab(): void
  showAllTabs(): void
  mergeAllWindows(): void
  moveTabToNewWindow(): void
  toggleTabBar(): void
  close(): void
  destroy(): void
  isDestroyed(): boolean
  getTitle(): string
  setTitle(title: string): void
  setBackgroundColor(color: string): void
  getBounds(): Rectangle
  setBounds(bounds: Partial<Rectangle>, animate?: boolean): void
  getContentBounds(): Rectangle
  setContentBounds(bounds: Rectangle, animate?: boolean): void
  getSize(): [number, number]
  setSize(width: number, height: number, animate?: boolean): void
  getContentSize(): [number, number]
  setContentSize(width: number, height: number, animate?: boolean): void
  getPosition(): [number, number]
  setPosition(x: number, y: number, animate?: boolean): void
  center(): void
  getMinimumSize(): [number, number]
  setMinimumSize(width: number, height: number): void
  getMaximumSize(): [number, number]
  setMaximumSize(width: number, height: number): void
  isResizable(): boolean
  setResizable(resizable: boolean): void
  isMovable(): boolean
  setMovable(movable: boolean): void
  isMinimizable(): boolean
  setMinimizable(minimizable: boolean): void
  isMaximizable(): boolean
  setMaximizable(maximizable: boolean): void
  isClosable(): boolean
  setClosable(closable: boolean): void
  isAlwaysOnTop(): boolean
  setAlwaysOnTop(flag: boolean, level?: 'normal' | 'floating' | 'torn-off-menu' | 'modal-panel' | 'main-menu' | 'status' | 'pop-up-menu' | 'screen-saver', relativeLevel?: number): void
  minimize(): void
  isMinimized(): boolean
  maximize(): void
  unmaximize(): void
  isMaximized(): boolean
  restore(): void
  isNormal(): boolean
  getNormalBounds(): Rectangle
  setFullScreen(flag: boolean): void
  isFullScreen(): boolean
  show(): void
  showInactive(): void
  hide(): void
  isVisible(): boolean
  focus(): void
  blur(): void
  isFocused(): boolean
  setOpacity(opacity: number): void
  getOpacity(): number
  setHasShadow(hasShadow: boolean): void
  hasShadow(): boolean
  invalidateShadow(): void
  setIgnoreMouseEvents(ignore: boolean, options?: { forward?: boolean }): void
  setVisibleOnAllWorkspaces(visible: boolean, options?: { visibleOnFullScreen?: boolean; skipTransformProcessType?: boolean }): void
  isVisibleOnAllWorkspaces(): boolean
  setContentProtection(enable: boolean): void
  isContentProtected(): boolean
  setFocusable(focusable: boolean): void
  isFocusable(): boolean
  setAspectRatio(aspectRatio: number, extraSize?: Size): void
  setProgressBar(progress: number, options?: { mode?: 'none' | 'normal' | 'indeterminate' | 'error' | 'paused' }): void
  flashFrame(flag: boolean): void
  setSkipTaskbar(skip: boolean): void
  setMenu(menu: Menu | null): void
  removeMenu(): void
  setAutoHideMenuBar(hide: boolean): void
  isMenuBarAutoHide(): boolean
  setMenuBarVisibility(visible: boolean): void
  isMenuBarVisible(): boolean
  /** `animationDuration` is ignored. */
  setVibrancy(type: VibrancyType | null, options?: { animationDuration?: number }): void
  setParentWindow(parent: BaseWindow | null): void
  getParentWindow(): BaseWindow | null
  getChildWindows(): BaseWindow[]
  isModal(): boolean
  setWindowButtonVisibility(visible: boolean): void
  setWindowButtonPosition(position: Point | null): void
  getWindowButtonPosition(): Point | null
  setAutoHideCursor(autoHide: boolean): void
  setTitleBarOverlay(options: object): void
  setOverlayIcon(overlay: NativeImage | null, description: string): void
  setIcon(icon: string | NativeImage): void
  setDocumentEdited(edited: boolean): void
  isDocumentEdited(): boolean
  setRepresentedFilename(filename: string): void
  getRepresentedFilename(): string
  setSheetOffset(offsetY: number, offsetX?: number): void
  getNativeWindowHandle(): Buffer
  moveTop(): void
  moveAbove(mediaSourceId: string): void
}

/** A `BaseWindow` with a page under its views. */
export declare class BrowserWindow extends BaseWindow {
  constructor(options?: BrowserWindowConstructorOptions)
  /** Only the `BrowserWindow`s. */
  static getAllWindows(): BrowserWindow[]
  static getFocusedWindow(): BrowserWindow | null
  static fromId(id: number): BrowserWindow | null
  static fromWebContents(webContents: WebContents): BrowserWindow | null
  static fromBrowserView(browserView: unknown): null
  readonly webContents: BrowserWindowWebContents
  capturePage(rect?: Rectangle): Promise<NativeImage>
  blurWebView(): void
  focusOnWebView(): void
  showDefinitionForSelection(): void
  getBrowserView(): null
  getBrowserViews(): []
  /** Throws for a view: use `WebContentsView`. */
  setBrowserView(browserView: null): void
  addBrowserView(browserView: never): void
  removeBrowserView(browserView: never): void
  setTopBrowserView(browserView: never): void
  /** Loads an HTML string. It gets no preload. */
  load(html: string): Promise<void>
  /** A string literal `<name>.html` is bundled with its scripts, styles and preload. */
  loadFile(filePath: string, options?: LoadFileOptions): Promise<void>
  loadURL(url: string, options?: LoadURLOptions): Promise<void>
  reload(): void
}

export interface ViewEvents {
  'bounds-changed': []
}

export declare class View extends EventEmitter<ViewEvents> {
  constructor()
  readonly children: View[]
  addChildView(view: View, index?: number): void
  removeChildView(view: View): void
  setBounds(bounds: Rectangle): void
  getBounds(): Rectangle
  setVisible(visible: boolean): void
  getVisible(): boolean
  // These do nothing.
  setBackgroundColor(color: string): void
  setBorderRadius(radius: number): void
  setBackgroundBlur(blur: number): void
  setLayout(layout: object): void
}

/**
 * The `webPreferences` of a `BrowserWindow`. Pages always run isolated, with the Node.js APIs only in preloads.
 * In development, a security key that asks for less security logs a warning.
 */
export interface WebPreferences {
  /** Runs in the bundled pages of the window, after the `package.json` preload. The build must read the path from the code, like `path.join(__dirname, 'preload.ts')`. */
  preload?: string
  accessibleTitle?: string
  /** The zoom of the window. */
  zoomFactor?: number
  /** `alert()`, `confirm()` and `prompt()` return at once, as if dismissed. */
  disableDialogs?: boolean
  nodeIntegration?: false
  nodeIntegrationInWorker?: false
  nodeIntegrationInSubFrames?: false
  contextIsolation?: true
  /** Preloads always have the Node.js APIs, so `false` changes nothing. */
  sandbox?: boolean
  webSecurity?: true
  allowRunningInsecureContent?: false
  experimentalFeatures?: false
  /** Turns on the `<webview>` element in bundled pages. macOS only. */
  webviewTag?: boolean
  // Ignored, with a warning in development: pages use the default session.
  partition?: string
  session?: Session
  // Ignored, with a warning in development for a value other than the default of Electron.
  additionalArguments?: string[]
  javascript?: boolean
  images?: boolean
  textAreasAreResizable?: boolean
  offscreen?: boolean | { useSharedTexture?: boolean; sharedTexturePixelFormat?: string; deviceScaleFactor?: number }
  navigateOnDragDrop?: boolean
  safeDialogs?: boolean
  safeDialogsMessage?: string
  enablePreferredSizeMode?: boolean
  imageAnimationPolicy?: 'animate' | 'animateOnce' | 'noAnimation'
  defaultFontFamily?: { standard?: string; serif?: string; sansSerif?: string; monospace?: string; cursive?: string; fantasy?: string; math?: string }
  defaultFontSize?: number
  defaultMonospaceFontSize?: number
  minimumFontSize?: number
  enableBlinkFeatures?: string
  disableBlinkFeatures?: string
  // Ignored, as they only tune Chromium or name features that omapp doesn't have.
  devTools?: boolean
  backgroundThrottling?: boolean
  autoplayPolicy?: 'no-user-gesture-required' | 'user-gesture-required' | 'document-user-activation-required'
  spellcheck?: boolean
  webgl?: boolean
  plugins?: boolean
  transparent?: boolean
  scrollBounce?: boolean
  defaultEncoding?: string
  v8CacheOptions?: 'none' | 'code' | 'bypassHeatCheck' | 'bypassHeatCheckAndEagerCompile'
  focusOnNavigation?: boolean
  disableHtmlFullscreenWindowResize?: boolean
  enableWebSQL?: boolean
  enableDeprecatedPaste?: boolean
  disableWakeLocks?: boolean
}

/** The `webPreferences` of a `WebContentsView`. Other keys, and other values of the security keys, throw an error. */
export interface WebContentsViewWebPreferences {
  partition?: string
  /** macOS. Bundled script in a private WebKit content world with view-scoped IPC. */
  preload?: string
  /** macOS. Unprivileged bundled script in the webpage's own world. */
  pageScript?: string
  javascript?: boolean
  /** Allows opening Web Inspector on macOS. */
  devTools?: boolean
  nodeIntegration?: false
  nodeIntegrationInWorker?: false
  nodeIntegrationInSubFrames?: false
  contextIsolation?: true
  sandbox?: true
  webSecurity?: true
  allowRunningInsecureContent?: false
  experimentalFeatures?: false
  webviewTag?: false
}

/** The `webPreferences` of a `<webview>`. Other keys do nothing. */
export interface WebviewWebPreferences {
  partition?: string
  /** A bundled script: a path that the build can read in the listener, or an import with `?guest`. */
  preload?: string
  javascript?: boolean
  devTools?: boolean
  /** Added to the `process.argv` of the preload. */
  additionalArguments?: string[]
  /** True without the `allowpopups` attribute. */
  disablePopups?: boolean
  [key: string]: any
}

/** macOS. Pin edges to window content insets in points. Opposite edges stretch the view. */
export interface WebContentsViewAnchors {
  left?: number
  top?: number
  right?: number
  bottom?: number
  maxWidth?: number
  maxHeight?: number
  /** The first matching window width sets the view width to clamp(min, windowWidth * fraction, max) + offset. */
  widthRules?: readonly { upTo: number; fraction: number; min?: number; max?: number; offset?: number }[]
}

/** Shows a page in the system web view (WKWebView, WebView2 or WebKitGTK) above the window. */
export declare class WebContentsView extends View {
  constructor(options?: { webPreferences?: WebContentsViewWebPreferences; webContents?: WebContentsViewWebContents })
  readonly webContents: WebContentsViewWebContents
  setBounds(bounds: Rectangle, anchors?: WebContentsViewAnchors): void
  /** macOS. Fit this logical size into the view. Pass null to follow the view bounds. */
  setViewportSize(size: Size | null): void
  getViewportSize(): Size | null
  /** macOS 13+. Hide these view-local regions and pass their pointer events through. */
  setExcludedRects(rects: readonly (Rectangle & { radius?: number })[]): void
  getExcludedRects(): (Rectangle & { radius: number })[]
}

// Web contents

export interface Input {
  type: 'keyDown' | 'keyUp'
  key: string
  code: string
  isAutoRepeat: boolean
  isComposing: boolean
  shift: boolean
  control: boolean
  alt: boolean
  meta: boolean
  location: number
  modifiers: string[]
}

export interface ContextMenuParams {
  x: number
  y: number
  frame: WebFrameMain | null
  linkURL: string
  linkText: string
  pageURL: string
  frameURL: string
  srcURL: string
  mediaType: 'none' | 'image' | 'audio' | 'video' | 'canvas' | 'file' | 'plugin'
  hasImageContents: boolean
  isEditable: boolean
  selectionText: string
  titleText: string
  altText: string
  suggestedFilename: string
  misspelledWord: string
  dictionarySuggestions: string[]
  inputFieldType: string
  /** The bounds of the selected text in the document, or zeros. */
  selectionRect: Rectangle
  frameCharset: string
  /** Always `default`. */
  referrerPolicy: string
  /** The type of the form control under the mouse, as Chromium names it, like `input-text`, `text-area` or `select-one`. */
  formControlType: string
  /** Always false: spell checking is not supported. */
  spellcheckEnabled: boolean
  menuSourceType: 'none' | 'mouse' | 'keyboard' | 'touch' | 'touchMenu' | 'longPress' | 'longTap' | 'touchHandle' | 'stylus' | 'adjustSelection' | 'adjustSelectionReset'
  /** Picture in picture, printing and rotation are always false. */
  mediaFlags: {
    inError: boolean
    isPaused: boolean
    isMuted: boolean
    canSave: boolean
    hasAudio: boolean
    isLooping: boolean
    isControlsVisible: boolean
    canToggleControls: boolean
    canPrint: boolean
    canRotate: boolean
    canShowPictureInPicture: boolean
    isShowingPictureInPicture: boolean
    canLoop: boolean
  }
  editFlags: {
    canUndo: boolean
    canRedo: boolean
    canCut: boolean
    canCopy: boolean
    canPaste: boolean
    canDelete: boolean
    canSelectAll: boolean
    canEditRichly: boolean
  }
  [key: string]: unknown
}

export interface HandlerDetails {
  url: string
  frameName: string
  features: string
  disposition: 'default' | 'foreground-tab' | 'background-tab' | 'new-window' | 'other'
  referrer: { url: string; policy: string }
  postBody?: unknown
}

export type WindowOpenHandlerResponse =
  | { action: 'deny' }
  | { action: 'allow'; overrideBrowserWindowOptions?: BrowserWindowConstructorOptions; outlivesOpener?: boolean }

export interface WebContentsEvents {
  'did-start-loading': []
  'did-stop-loading': []
  /** macOS. A `<webview>` of the page is about to get its web contents. */
  'will-attach-webview': [event: Event, webPreferences: WebviewWebPreferences, params: Record<string, any>]
  'did-attach-webview': [event: Event, webContents: WebContentsViewWebContents]
  /** Only for the web contents of a `<webview>`. */
  'load-commit': [event: Event, url: string, isMainFrame: boolean]
  'did-start-navigation': [event: Event<{ url: string; isMainFrame: boolean; isSameDocument: boolean }>, url: string, isInPlace: boolean, isMainFrame: boolean, frameProcessId: number, frameRoutingId: number]
  'will-navigate': [event: Event<{ url: string; isMainFrame: boolean; isSameDocument: boolean }>, url: string, isInPlace: boolean, isMainFrame: boolean, frameProcessId: number, frameRoutingId: number]
  /** Only for the pages of system web views on macOS. */
  'did-redirect-navigation': [event: Event<{ url: string; isMainFrame: boolean; isSameDocument: boolean }>, url: string, isInPlace: boolean, isMainFrame: boolean, frameProcessId: number, frameRoutingId: number]
  'did-navigate': [event: Event, url: string, httpResponseCode: number, httpStatusText: string]
  'did-navigate-in-page': [event: Event, url: string, isMainFrame: boolean, frameProcessId: number, frameRoutingId: number]
  'dom-ready': [event: Event]
  'did-frame-finish-load': [event: Event, isMainFrame: boolean, frameProcessId: number, frameRoutingId: number]
  'did-finish-load': [event: Event]
  'did-fail-load': [event: Event, errorCode: number, errorDescription: string, validatedURL: string, isMainFrame: boolean, frameProcessId: number, frameRoutingId: number]
  'page-title-updated': [event: Event, title: string, explicitSet: boolean]
  'page-favicon-updated': [event: Event, favicons: string[]]
  /** A `BrowserWindow` page gets the new window, a `WebContentsView` page its web contents. */
  'did-create-window': [window: BrowserWindow | WebContentsViewWebContents, details: HandlerDetails]
  'console-message': [event: Event<{ level: 'info' | 'warning' | 'error' | 'debug'; message: string; lineNumber: number; sourceId: string }>]
  'ipc-message': [event: Event, channel: string, ...args: any[]]
  'ipc-message-sync': [event: Event, channel: string, ...args: any[]]
  'found-in-page': [event: Event, result: { requestId: number; activeMatchOrdinal: number; matches: number; selectionArea: Rectangle; finalUpdate: boolean }]
  'render-process-gone': [event: Event, details: { reason: string; exitCode: number }]
  'before-input-event': [event: Event, input: Input]
  'input-event': [event: Event, inputEvent: object]
  'context-menu': [event: Event, params: ContextMenuParams]
  destroyed: []
  // For the web contents of a `<webview>`.
  focus: [event: Event]
  blur: [event: Event]
  // These never fire.
  'enter-html-full-screen': []
  'leave-html-full-screen': []
  'did-fail-provisional-load': [event: Event, errorCode: number, errorDescription: string, validatedURL: string, isMainFrame: boolean, frameProcessId: number, frameRoutingId: number]
  'did-frame-navigate': [event: Event, url: string, httpResponseCode: number, httpStatusText: string, isMainFrame: boolean, frameProcessId: number, frameRoutingId: number]
  'will-redirect': [event: Event, url: string]
  'will-frame-navigate': [event: Event]
  'frame-created': [event: Event, details: { frame: WebFrameMain }]
  'will-prevent-unload': [event: Event]
  'did-change-theme-color': [event: Event, color: string | null]
  'update-target-url': [event: Event, url: string]
  'cursor-changed': [event: Event, type: string]
  'zoom-changed': [event: Event, zoomDirection: 'in' | 'out']
  'content-bounds-updated': [event: Event, bounds: Rectangle]
  'preferred-size-changed': [event: Event, preferredSize: Size]
  'preload-error': [event: Event, preloadPath: string, error: Error]
  'unresponsive': []
  'responsive': []
  'media-started-playing': []
  'media-paused': []
  'audio-state-changed': [event: Event<{ audible: boolean }>]
  'before-mouse-event': [event: Event, mouse: object]
  'paint': [event: Event, dirtyRect: Rectangle, image: NativeImage]
  'login': [event: Event, authenticationResponseDetails: object, authInfo: object, callback: (username?: string, password?: string) => void]
  'certificate-error': [event: Event, url: string, error: string, certificate: object, callback: (isTrusted: boolean) => void, isMainFrame: boolean]
  'select-client-certificate': [event: Event, url: string, certificateList: object[], callback: (certificate?: object) => void]
  'select-bluetooth-device': [event: Event, devices: object[], callback: (deviceId: string) => void]
  'devtools-opened': []
  'devtools-closed': []
  'devtools-focused': []
  'devtools-reload-page': []
  'devtools-open-url': [event: Event, url: string]
  'devtools-search-query': [event: Event, query: string]
}

export interface WebFrameMain extends EventEmitter<{ 'dom-ready': [] }> {
  readonly url: string
  readonly name: string
  readonly origin: string
  readonly osProcessId: number
  readonly frameToken: string
  readonly ipc: IpcMain
  readonly top: WebFrameMain | null
  readonly parent: WebFrameMain | null
  readonly frames: WebFrameMain[]
  readonly framesInSubtree: WebFrameMain[]
  readonly processId: number
  readonly routingId: number
  readonly frameTreeNodeId: number
  readonly visibilityState: string
  readonly detached: boolean
  executeJavaScript(code: string, userGesture?: boolean): Promise<unknown>
  send(channel: string, ...args: any[]): void
  postMessage(channel: string, message: any): void
  isDestroyed(): boolean
  reload(): boolean
  /** Resolves an empty string. */
  collectJavaScriptCallStack(): Promise<string>
  /** Rejects: printing is not supported. */
  printToPDF(options?: object): Promise<Buffer>
  copyVideoFrameAt(x: number, y: number): void
  saveVideoFrameAs(x: number, y: number): void
}

export interface NavigationEntry { url: string; title: string; pageState?: string }

export interface NavigationHistory {
  canGoBack(): boolean
  canGoForward(): boolean
  goBack(): void
  goForward(): void
  canGoToOffset(offset: number): boolean
  goToOffset(offset: number): void
  goToIndex(index: number): void
  clear(): void
  getActiveIndex(): number
  length(): number
  getEntryAtIndex(index: number): NavigationEntry | null
  getAllEntries(): NavigationEntry[]
  /** Fails for the active entry. */
  removeEntryAtIndex(index: number): boolean
  /** Loads the active entry. */
  restore(options: { entries: NavigationEntry[]; index?: number }): Promise<void>
}

export interface Debugger extends EventEmitter<{ detach: [event: Event, reason: string]; message: [event: Event, method: string, params: any, sessionId: string] }> {
  attach(protocolVersion?: string): void
  detach(): void
  isAttached(): boolean
  /** Only for `WebContentsView`. Answers `Runtime.evaluate`, `Page.captureScreenshot`, `Page.reload`, `Target.getTargetInfo`, `Emulation.setEmulatedMedia` and the `enable` commands. */
  sendCommand(method: string, commandParams?: any, sessionId?: string): Promise<any>
}

/** The members that the web contents of a `BrowserWindow` and of a `WebContentsView` both have. */
export declare class WebContents extends EventEmitter<WebContentsEvents> {
  private constructor()
  static getAllWebContents(): (BrowserWindowWebContents | WebContentsViewWebContents)[]
  static getFocusedWebContents(): BrowserWindowWebContents | WebContentsViewWebContents | null
  static fromId(id: number): BrowserWindowWebContents | WebContentsViewWebContents | undefined
  static fromFrame(frame: WebFrameMain): BrowserWindowWebContents | WebContentsViewWebContents | undefined
  static fromDevToolsTargetId(targetId: string): BrowserWindowWebContents | WebContentsViewWebContents | undefined
  readonly id: number
  readonly session: Session
  readonly ipc: IpcMain
  readonly mainFrame: WebFrameMain
  readonly focusedFrame: WebFrameMain | null
  readonly navigationHistory: NavigationHistory
  // Deprecated as in Electron, which warns once for each: use `navigationHistory`.
  canGoBack(): boolean
  canGoForward(): boolean
  canGoToOffset(offset: number): boolean
  goBack(): void
  goForward(): void
  goToIndex(index: number): void
  goToOffset(offset: number): void
  clearHistory(): void
  readonly hostWebContents: BrowserWindowWebContents | null
  readonly devToolsWebContents: WebContents | null
  readonly debugger: Debugger
  loadFile(filePath: string, options?: LoadFileOptions): Promise<void>
  loadURL(url: string, options?: LoadURLOptions): Promise<void>
  getType(): 'backgroundPage' | 'window' | 'browserView' | 'remote' | 'webview' | 'offscreen'
  getURL(): string
  getTitle(): string
  isLoading(): boolean
  isLoadingMainFrame(): boolean
  isDestroyed(): boolean
  isFocused(): boolean
  isCrashed(): boolean
  focus(): void
  stop(): void
  reload(): void
  reloadIgnoringCache(): void
  getUserAgent(): string
  setUserAgent(userAgent: string): void
  setBackgroundThrottling(allowed: boolean): void
  getBackgroundThrottling(): boolean
  setIgnoreMenuShortcuts(ignore: boolean): void
  setAudioMuted(muted: boolean): void
  isAudioMuted(): boolean
  isCurrentlyAudible(): boolean
  /** Does nothing. Use MCP with omapp dev. */
  openDevTools(options?: { mode?: 'left' | 'right' | 'bottom' | 'undocked' | 'detach'; activate?: boolean }): void
  closeDevTools(): void
  isDevToolsOpened(): boolean
  send(channel: string, ...args: any[]): void
  executeJavaScript(code: string, userGesture?: boolean): Promise<any>
  executeJavaScriptInIsolatedWorld(worldId: number, scripts: { code: string; url?: string }[], userGesture?: boolean): Promise<any>
  insertCSS(css: string, options?: { cssOrigin?: 'user' | 'author' }): Promise<string>
  /** Opens only bundled pages and local files. Open other URLs with `shell.openExternal()`. */
  setWindowOpenHandler(handler: ((details: HandlerDetails) => WindowOpenHandlerResponse) | null): void
  undo(): void
  redo(): void
  delete(): void
  selectAll(): void
  unselect(): void
  replace(text: string): void
  /** Does nothing: with no spell checker, no word is misspelled. */
  replaceMisspelling(text: string): void
  // For a `WebContentsView`, these throw on Windows and Linux, where a page script can't paste.
  cut(): void
  copy(): void
  paste(): void
  pasteAndMatchStyle(): void
  /** Finds text in the text nodes that show, and highlights the matches. A `WebContentsView` page needs the CSS Custom Highlight API to show them. */
  findInPage(text: string, options?: { forward?: boolean; findNext?: boolean; matchCase?: boolean }): number
  stopFindInPage(action: 'clearSelection' | 'keepSelection' | 'activateSelection'): void
  /** For a `WebContentsView`, main downloads the file without the cookies of the page. */
  downloadURL(url: string): void
  insertText(text: string): Promise<void>
  /** Rejects frames with Liquid Glass. */
  capturePage(rect?: Rectangle): Promise<NativeImage>
  copyImageAt(x: number, y: number): void
  startDrag(item: { file: string; files?: string[]; icon: string | NativeImage }): void
  /** Does nothing for a `WebContentsView`. */
  sendInputEvent(inputEvent: { type: 'mouseDown' | 'mouseUp' | 'mouseMove' | 'mouseEnter' | 'mouseWheel' | 'keyDown' | 'keyUp' | 'char'; x?: number; y?: number; button?: 'left' | 'middle' | 'right'; clickCount?: number; keyCode?: string; modifiers?: string[]; deltaX?: number; deltaY?: number }): void
  setZoomFactor(factor: number): void
  getZoomFactor(): number
  setZoomLevel(level: number): void
  getZoomLevel(): number
  setVisualZoomLevelLimits(minimumLevel: number, maximumLevel: number): Promise<void>
  getOSProcessId(): number
  getProcessId(): number
  zoomFactor: number
  zoomLevel: number
  /** Kept, but zoom is always per window. */
  zoomMode: 'default' | 'isolated' | 'manual' | 'disabled'
  getZoomMode(): 'default' | 'isolated' | 'manual' | 'disabled'
  setZoomMode(mode: 'default' | 'isolated' | 'manual' | 'disabled'): void
  userAgent: string
  audioMuted: boolean
  backgroundThrottling: boolean
  frameRate: number
  getFrameRate(): number
  setFrameRate(fps: number): void
  toggleDevTools(): void
  isDevToolsFocused(): boolean
  removeInsertedCSS(key: string): Promise<void>
  /** Does nothing for a `WebContentsView`, as the page has no preload. */
  postMessage(channel: string, message: any, transfer?: MessagePortMain[]): void
  /** The main frame of the page that opened this one with `window.open()`. */
  readonly opener: WebFrameMain | null
  getOwnerBrowserWindow(): BrowserWindow | null
  getLastWebPreferences(): WebPreferences
  /** Sends to the main frame only. */
  sendToFrame(frameId: number | [number, number], channel: string, ...args: any[]): void
  scrollToTop(): void
  scrollToBottom(): void
  centerSelection(): void
  isOffscreen(): false
  isWaitingForResponse(): boolean
  isBeingCaptured(): boolean
  isPainting(): boolean
  getAllSharedWorkers(): []
  /** Resolves no printers, as printing is not supported. */
  getPrintersAsync(): Promise<[]>
  getMediaSourceId(requestWebContents?: WebContents): string
  getOrCreateDevToolsTargetId(): string
  getDevToolsTitle(): string
  setDevToolsTitle(title: string): void
  caretBrowsingEnabled: boolean
  isCaretBrowsingEnabled(): boolean
  getWebRTCIPHandlingPolicy(): string
  getWebRTCUDPPortRange(): { min: number; max: number }
  /** Throws: printing is not supported. */
  print(options?: object, callback?: (success: boolean, failureReason: string) => void): void
  /** Rejects: printing is not supported. */
  printToPDF(options?: object): Promise<Buffer>
  /** Rejects. */
  savePage(fullPath: string, saveType: 'HTMLOnly' | 'HTMLComplete' | 'MHTML'): Promise<void>
  /** Rejects. */
  takeHeapSnapshot(filePath: string): Promise<void>
  /** Throws: use `capturePage()`. */
  beginFrameSubscription(onlyDirty: boolean | ((image: NativeImage, dirtyRect: Rectangle) => void), callback?: (image: NativeImage, dirtyRect: Rectangle) => void): void
  // These do nothing.
  setCaretBrowsingEnabled(enabled: boolean): void
  setWebRTCIPHandlingPolicy(policy: string): void
  setWebRTCUDPPortRange(range: { min: number; max: number }): void
  endFrameSubscription(): void
  startPainting(): void
  stopPainting(): void
  invalidate(): void
  enableDeviceEmulation(parameters: object): void
  disableDeviceEmulation(): void
  setImageAnimationPolicy(policy: 'animate' | 'animateOnce' | 'noAnimation'): void
  adjustSelection(options: { start?: number; end?: number }): void
  showDefinitionForSelection(): void
  copyVideoFrameAt(x: number, y: number): void
  saveVideoFrameAs(x: number, y: number): void
  forcefullyCrashRenderer(): void
  setDevToolsWebContents(devToolsWebContents: WebContents): void
  addWorkSpace(path: string): void
  removeWorkSpace(path: string): void
  inspectElement(x: number, y: number): void
  inspectServiceWorker(): void
  inspectSharedWorker(): void
  inspectSharedWorkerById(workerId: string): void
  close(options?: { waitForBeforeUnload?: boolean }): void
}

/** The web contents of a `BrowserWindow`. */
export interface BrowserWindowWebContents extends WebContents {
  getType(): 'window'
  /** Runs in the page, though page code can't run strings itself. */
  executeJavaScript(code: string, userGesture?: boolean): Promise<any>
  getProcessMemoryInfo(): Promise<{ residentSet: number; private: number; shared: number }>
  /** Sends ports to the preload, where they arrive in `event.ports`. */
  postMessage(channel: string, message: any, transfer?: MessagePortMain[]): void
}

/** The web contents of a `WebContentsView`. */
export interface WebContentsViewWebContents extends WebContents {
  getType(): 'browserView'
  /** macOS. Return keyboard focus to the host if this view has it. */
  blur(): void
  /** macOS. Record the view to a new H.264 MP4 file at an absolute path. */
  startRecording(options: { path: string; frameRate?: number }): Promise<void>
  /** macOS. A transparent PNG over the recorded content only. Pass null to clear it. */
  setRecordingOverlay(png: Uint8Array | null): void
  stopRecording(): Promise<void>
}

export declare const webContents: typeof WebContents

// Sessions

export interface Cookie {
  name: string
  value: string
  domain?: string
  hostOnly?: boolean
  path?: string
  secure?: boolean
  httpOnly?: boolean
  session?: boolean
  expirationDate?: number
  sameSite?: 'unspecified' | 'no_restriction' | 'lax' | 'strict'
}

/** `changed` never fires. */
export interface Cookies extends EventEmitter<{ changed: [event: Event, cookie: Cookie, cause: 'inserted' | 'inserted-no-change-overwrite' | 'inserted-no-value-change-overwrite' | 'explicit' | 'overwrite' | 'expired' | 'evicted' | 'expired-overwrite', removed: boolean] }> {
  get(filter: { url?: string; name?: string; domain?: string; path?: string; secure?: boolean; session?: boolean; httpOnly?: boolean }): Promise<Cookie[]>
  set(details: Partial<Cookie> & { url: string }): Promise<void>
  remove(url: string, name: string): Promise<void>
  flushStore(): Promise<void>
}

export interface DownloadItem extends EventEmitter<{ updated: [event: Event, state: 'progressing' | 'interrupted']; done: [event: Event, state: 'completed' | 'cancelled' | 'interrupted'] }> {
  setSavePath(path: string): void
  getSavePath(): string
  setSaveDialogOptions(options: SaveDialogOptions): void
  getSaveDialogOptions(): SaveDialogOptions
  getURL(): string
  getURLChain(): string[]
  getMimeType(): string
  getFilename(): string
  getTotalBytes(): number
  getReceivedBytes(): number
  getPercentComplete(): number
  getState(): 'progressing' | 'completed' | 'cancelled' | 'interrupted'
  isDone(): boolean
  getStartTime(): number
  getEndTime(): number
  hasUserGesture(): boolean
  savePath: string
  /** 0, as the speed is not measured. */
  getCurrentBytesPerSecond(): number
  // Empty strings.
  getContentDisposition(): string
  getETag(): string
  getLastModifiedTime(): string
  getInitiatorOrigin(): string
  cancel(): void
  /** Does nothing. */
  pause(): void
  /** Does nothing. */
  resume(): void
  isPaused(): boolean
  canResume(): boolean
}

export interface WebRequestFilter {
  /** `<all_urls>` or patterns like `*://*.example.com/*`. An empty list takes all URLs. */
  urls: string[]
  excludeUrls?: string[]
  types?: WebRequestDetails['resourceType'][]
}

export interface WebRequestDetails {
  id: number
  url: string
  method: string
  webContentsId?: number
  webContents?: BrowserWindowWebContents
  frame?: WebFrameMain | null
  resourceType: 'mainFrame' | 'subFrame' | 'stylesheet' | 'script' | 'image' | 'font' | 'object' | 'xhr' | 'ping' | 'cspReport' | 'media' | 'webSocket' | 'other'
  referrer: string
  timestamp: number
}

type WebRequestListener<Details, Response> = ((details: Details, callback: (response: Response) => void) => void) | null

/**
 * Only the default session sees requests: the `fetch()`, XHR, `EventSource`, images, fonts and media of
 * `BrowserWindow` pages. It doesn't see the requests of `WebContentsView` pages. The five events that can't change
 * a request warn one time and never fire.
 */
export interface WebRequest {
  onBeforeRequest(listener: WebRequestListener<WebRequestDetails, { cancel?: boolean; redirectURL?: string }>): void
  onBeforeRequest(filter: WebRequestFilter, listener: WebRequestListener<WebRequestDetails, { cancel?: boolean; redirectURL?: string }>): void
  onBeforeSendHeaders(listener: WebRequestListener<WebRequestDetails & { requestHeaders: Record<string, string> }, { cancel?: boolean; requestHeaders?: Record<string, string | string[]> }>): void
  onBeforeSendHeaders(filter: WebRequestFilter, listener: WebRequestListener<WebRequestDetails & { requestHeaders: Record<string, string> }, { cancel?: boolean; requestHeaders?: Record<string, string | string[]> }>): void
  onHeadersReceived(listener: WebRequestListener<WebRequestDetails & { statusLine: string; statusCode: number; responseHeaders?: Record<string, string[]> }, { cancel?: boolean; responseHeaders?: Record<string, string | string[]>; statusLine?: string }>): void
  onHeadersReceived(filter: WebRequestFilter, listener: WebRequestListener<WebRequestDetails & { statusLine: string; statusCode: number; responseHeaders?: Record<string, string[]> }, { cancel?: boolean; responseHeaders?: Record<string, string | string[]>; statusLine?: string }>): void
  onSendHeaders(...args: any[]): void
  onResponseStarted(...args: any[]): void
  onBeforeRedirect(...args: any[]): void
  onCompleted(...args: any[]): void
  onErrorOccurred(...args: any[]): void
}

/** `will-download` fires only for the default session. The other events never fire. */
export declare class Session extends EventEmitter<{
  'will-download': [event: Event, item: DownloadItem, webContents: BrowserWindowWebContents | null]
  'extension-loaded': [event: Event, extension: object]
  'extension-unloaded': [event: Event, extension: object]
  'extension-ready': [event: Event, extension: object]
  'file-system-access-restricted': [event: Event, details: object, callback: (action: string) => void]
  preconnect: [event: Event, preconnectUrl: string, allowCredentials: boolean]
  'spellcheck-dictionary-initialized': [event: Event, languageCode: string]
  'spellcheck-dictionary-download-begin': [event: Event, languageCode: string]
  'spellcheck-dictionary-download-success': [event: Event, languageCode: string]
  'spellcheck-dictionary-download-failure': [event: Event, languageCode: string]
  'select-hid-device': [event: Event, details: object, callback: (deviceId?: string | null) => void]
  'hid-device-added': [event: Event, details: object]
  'hid-device-removed': [event: Event, details: object]
  'hid-device-revoked': [event: Event, details: object]
  'select-serial-port': [event: Event, portList: object[], webContents: WebContents, callback: (portId: string) => void]
  'serial-port-added': [event: Event, port: object, webContents: WebContents]
  'serial-port-removed': [event: Event, port: object, webContents: WebContents]
  'serial-port-revoked': [event: Event, details: object]
  'select-usb-device': [event: Event, details: object, callback: (deviceId?: string) => void]
  'usb-device-added': [event: Event, device: object, webContents: WebContents]
  'usb-device-removed': [event: Event, device: object, webContents: WebContents]
  'usb-device-revoked': [event: Event, details: object]
  'select-webauthn-account': [event: Event, details: object, callback: (accountId?: string | null) => void]
  'select-webauthn-authenticator': [event: Event, details: object, callback: (authenticatorId?: string | null) => void]
}> {
  private constructor()
  static readonly defaultSession: Session
  static fromPartition(partition: string, options?: { cache?: boolean }): Session
  /** Throws: use `fromPartition()`. */
  static fromPath(path: string, options?: { cache?: boolean }): Session
  readonly cookies: Cookies
  readonly webRequest: WebRequest
  readonly serviceWorkers: EventEmitter
  readonly protocol: Protocol
  readonly storagePath: string | null
  readonly availableSpellCheckerLanguages: string[]
  fetch(input: string | Request, init?: RequestInit): Promise<Response>
  clearStorageData(options?: object): Promise<void>
  clearCache(): Promise<void>
  clearAuthCache(): Promise<void>
  clearHostResolverCache(): Promise<void>
  flushStorageData(): void
  setPermissionRequestHandler(handler: ((webContents: WebContents, permission: string, callback: (granted: boolean) => void, details: object) => void) | null): void
  setPermissionCheckHandler(handler: ((webContents: WebContents | null, permission: string, requestingOrigin: string, details: object) => boolean) | null): void
  setDisplayMediaRequestHandler(handler: ((...args: any[]) => void) | null): void
  setDevicePermissionHandler(handler: ((...args: any[]) => boolean) | null): void
  setCertificateVerifyProc(proc: ((...args: any[]) => void) | null): void
  setUserAgent(userAgent: string, acceptLanguages?: string): void
  getUserAgent(): string
  setDownloadPath(path: string): void
  setSpellCheckerEnabled(enable: boolean): void
  isSpellCheckerEnabled(): boolean
  setSpellCheckerLanguages(languages: string[]): void
  getSpellCheckerLanguages(): string[]
  setProxy(config: object): Promise<void>
  resolveProxy(url: string): Promise<string>
  closeAllConnections(): Promise<void>
  getStoragePath(): string | null
  isPersistent(): boolean
  /** The same as `clearStorageData()`. */
  clearData(options?: object): Promise<void>
  /** Uses the system resolver, as `net.resolveHost()`. */
  resolveHost(host: string, options?: { queryType?: 'A' | 'AAAA' }): Promise<{ endpoints: { address: string; family: 'ipv4' | 'ipv6' }[] }>
  /** Saves the file as a click on an `<a download>` link, with `will-download` and a `DownloadItem`. */
  downloadURL(url: string): void
  /** Logs a warning the first time it gets a value: the TLS settings stay. */
  setSSLConfig(config: object): void
  /** `loadExtension()` rejects: extensions are not supported. */
  readonly extensions: EventEmitter & { loadExtension(path: string, options?: object): Promise<never>; getExtension(extensionId: string): null; getAllExtensions(): []; removeExtension(extensionId: string): void }
  getPreloadScripts(): []
  /** Throws: use `webPreferences.preload` or a `<script type="preload">`. */
  registerPreloadScript(script: object): string
  unregisterPreloadScript(id: string): void
  /** @deprecated Use `getPreloadScripts()`. */
  getPreloads(): []
  /** @deprecated Throws for a list that is not empty, as `registerPreloadScript()`. */
  setPreloads(preloads: string[]): void
  /** Rejects. */
  getBlobData(identifier: string): Promise<Buffer>
  getCacheSize(): Promise<number>
  /** `startLogging()` rejects. */
  readonly netLog: { readonly currentlyLogging: boolean; startLogging(path: string, options?: object): Promise<void>; stopLogging(): Promise<void> }
  // Spell checking is not supported: no words are kept.
  spellCheckerEnabled: boolean
  addWordToSpellCheckerDictionary(word: string): boolean
  removeWordFromSpellCheckerDictionary(word: string): boolean
  listWordsInSpellCheckerDictionary(): Promise<string[]>
  setSpellCheckerDictionaryDownloadURL(url: string): void
  // These do nothing.
  clearCodeCaches(options: object): Promise<void>
  clearSharedDictionaryCache(): Promise<void>
  clearSharedDictionaryCacheForIsolationKey(options: object): Promise<void>
  getSharedDictionaryInfo(options: object): Promise<[]>
  getSharedDictionaryUsageInfo(): Promise<[]>
  forceReloadProxyConfig(): Promise<void>
  preconnect(options: object): void
  enableNetworkEmulation(options: object): void
  disableNetworkEmulation(): void
  allowNTLMCredentialsForDomains(domains: string): void
  setCodeCachePath(path: string): void
  setBluetoothPairingHandler(handler: ((...args: any[]) => void) | null): void
  setUSBProtectedClassesHandler(handler: ((...args: any[]) => string[]) | null): void
  registerLocalAIHandler(handler: unknown): void
  createInterruptedDownload(options: object): void
}

export declare const session: typeof Session


export interface Protocol {
  registerSchemesAsPrivileged(customSchemes: { scheme: string; privileges?: Record<string, boolean> }[]): void
  /** Answers `loadURL()` and `net.fetch()` in main. */
  handle(scheme: string, handler: (request: Request) => Response | Promise<Response>): void
  unhandle(scheme: string): void
  isProtocolHandled(scheme: string): boolean
  getStandardSchemes(): string[]
  // Deprecated forms of `handle()`, with the same limits. They return false when the scheme has a handler.
  registerStringProtocol(scheme: string, handler: ProtocolHandler<string>): boolean
  registerBufferProtocol(scheme: string, handler: ProtocolHandler<Buffer>): boolean
  registerFileProtocol(scheme: string, handler: ProtocolHandler<string>): boolean
  registerHttpProtocol(scheme: string, handler: ProtocolHandler<never>): boolean
  registerStreamProtocol(scheme: string, handler: ProtocolHandler<NodeJS.ReadableStream>): boolean
  interceptStringProtocol(scheme: string, handler: ProtocolHandler<string>): boolean
  interceptBufferProtocol(scheme: string, handler: ProtocolHandler<Buffer>): boolean
  interceptFileProtocol(scheme: string, handler: ProtocolHandler<string>): boolean
  interceptHttpProtocol(scheme: string, handler: ProtocolHandler<never>): boolean
  interceptStreamProtocol(scheme: string, handler: ProtocolHandler<NodeJS.ReadableStream>): boolean
  unregisterProtocol(scheme: string): boolean
  uninterceptProtocol(scheme: string): boolean
  isProtocolRegistered(scheme: string): boolean
  isProtocolIntercepted(scheme: string): boolean
}

export interface ProtocolRequest {
  url: string
  method: string
  referrer: string
  headers: Record<string, string>
  uploadData?: { type: 'rawData'; bytes: Buffer }[]
  /** Always undefined, as main starts the requests. */
  initiatorOrigin?: string
}

/** File responses get no MIME type from the file name. */
export interface ProtocolResponse {
  /** A net error code, like -2, fails the request. */
  error?: number
  statusCode?: number
  headers?: Record<string, string | string[]>
  mimeType?: string
  charset?: string
  data?: string | Buffer | NodeJS.ReadableStream | null
  path?: string
  url?: string
  method?: string
  referrer?: string
  uploadData?: { contentType: string; data: string | Buffer }
  /** Ignored. */
  session?: Session | null
}

export type ProtocolHandler<Plain> = (request: ProtocolRequest, callback: (response?: Plain | ProtocolResponse) => void) => void

export declare const protocol: Protocol

export declare const net: {
  /** The handlers of `protocol.handle()` answer, unless `bypassCustomProtocolHandlers` is true. */
  fetch(input: string | Request, init?: RequestInit & { bypassCustomProtocolHandlers?: boolean }): Promise<Response>
  request(options: string | ClientRequestConstructorOptions): import('node:http').ClientRequest
  isOnline(): boolean
  readonly online: boolean
  /** Uses the system resolver. The options other than `queryType` are ignored. */
  resolveHost(host: string, options?: { queryType?: 'A' | 'AAAA' }): Promise<{ endpoints: { address: string; family: 'ipv4' | 'ipv6' }[] }>
  /** The `WebSocket` of the main process. */
  readonly WebSocket: typeof WebSocket
}

export interface ClientRequestConstructorOptions {
  url?: string
  method?: string
  headers?: Record<string, string | string[]>
  protocol?: string
  host?: string
  hostname?: string
  port?: number
  path?: string
  redirect?: 'follow' | 'error'
  /** Skips the handlers of `protocol.handle()`. */
  bypassCustomProtocolHandlers?: boolean
  /** The `cache` option of `fetch()` in main. */
  cache?: 'default' | 'no-store' | 'reload' | 'no-cache' | 'force-cache' | 'only-if-cached'
  /** Sets the `Origin` header of requests other than `GET` and `HEAD`. */
  origin?: string
  /** A `Referer` header that this policy would change blocks the request with `net::ERR_BLOCKED_BY_CLIENT`. */
  referrerPolicy?: '' | 'no-referrer' | 'no-referrer-when-downgrade' | 'same-origin' | 'origin' | 'strict-origin' | 'origin-when-cross-origin' | 'strict-origin-when-cross-origin' | 'unsafe-url'
  /** Main sends no cookies and has no `login` event, so only `omit` is supported. */
  credentials?: 'omit'
  // Ignored, as they only tune the scheduling of Chromium.
  priority?: 'throttled' | 'idle' | 'lowest' | 'low' | 'medium' | 'highest'
  priorityIncremental?: boolean
}

// IPC

export interface IpcMainEvent extends Event {
  type: 'frame'
  /** Only preload scripts send messages, so this is the web contents of a `BrowserWindow`. */
  sender: BrowserWindowWebContents
  /** The main frame of `sender`. */
  senderFrame: WebFrameMain
  processId: number
  frameId: number
  ports: MessagePortMain[]
  returnValue: any
  reply(channel: string, ...args: any[]): void
}

export type IpcMainInvokeEvent = Omit<IpcMainEvent, 'returnValue' | 'reply'>

export interface IpcRendererEvent extends Event {
  sender: IpcRenderer
  senderId: number
  ports: MessagePort[]
}

export interface IpcMain extends EventEmitter<Record<string, [event: IpcMainEvent, ...args: any[]]>> {
  handle(channel: string, listener: (event: IpcMainInvokeEvent, ...args: any[]) => any): void
  handleOnce(channel: string, listener: (event: IpcMainInvokeEvent, ...args: any[]) => any): void
  removeHandler(channel: string): void
}

export interface IpcRenderer extends EventEmitter<Record<string, [event: IpcRendererEvent, ...args: any[]]>> {
  invoke(channel: string, ...args: any[]): Promise<any>
  send(channel: string, ...args: any[]): void
  /** Only in the preload of a `<webview>` or a `WebContentsView`: reaches the element, or `ipc-message` of the view. */
  sendToHost(channel: string, ...args: any[]): void
  sendSync(channel: string, ...args: any[]): any
  /** Sends ports of the preload to main, where they arrive as `MessagePortMain` objects in `event.ports`. */
  postMessage(channel: string, message: any, transfer?: MessagePort[]): void
}

/** Main only. */
export declare class MessagePortMain extends EventEmitter<{ message: [event: { data: any; ports: MessagePortMain[] }]; close: [] }> {
  /** A port that went to the preload can't send ports. */
  postMessage(message: any, transfer?: MessagePortMain[]): void
  start(): void
  close(): void
}

/** Main only. */
export declare class MessageChannelMain {
  readonly port1: MessagePortMain
  readonly port2: MessagePortMain
}

/** Main only. */
export declare const ipcMain: IpcMain
/** Preload only. */
export declare const ipcRenderer: IpcRenderer

/** Preload only. */
export declare const contextBridge: {
  exposeInMainWorld(apiKey: string, api: any): void
}

export declare const webUtils: {
  /** Knows only files dropped on a page. */
  getPathForFile(file: File): string
}

export interface TerminalSessionOptions {
  /** A string is a command line for the login shell, an array is the program and its arguments. The default is the login shell. On Windows the shell is `cmd.exe`. */
  command?: string | string[] | null
  cwd?: string
  /** Changes to the environment of the app: a value of `null` or `undefined` removes a variable. */
  env?: Record<string, string | null | undefined>
  /** Start no program: show data with `output()` and read the input from `data` events. */
  manual?: boolean
  /** The most bytes that the scrollback keeps. The default is 10 MB, about 10,000 rows of 100 columns, and 0 keeps no scrollback. */
  scrollback?: number
  /** The first values of the properties of the session with the same names. */
  scrollbackLines?: number
  scrollOnInput?: boolean
  deviceAttributes?: readonly number[]
  wordSeparators?: string
  inlineImages?: boolean
  readImageFile?: TerminalSession['readImageFile']
}

/** Preload only. Sessions for the `<terminal>` elements of the page. It needs the `terminal` feature. */
export declare const terminal: {
  /** Starts the program at once, in a terminal of 80 by 24 cells. The element that shows the session gives it its size. */
  Session: { new (options?: TerminalSessionOptions): TerminalSession; prototype: TerminalSession }
}

export declare const webFrame: {
  getZoomFactor(): number
  getZoomLevel(): number
  setZoomFactor(factor: number): void
  setZoomLevel(level: number): void
  setVisualZoomLevelLimits(minimumLevel: number, maximumLevel: number): void
  insertCSS(css: string, options?: { cssOrigin?: 'author' | 'user' }): string
  removeInsertedCSS(key: string): void
}

// Images

export declare class NativeImage {
  private constructor()
  static createEmpty(): NativeImage
  static createFromBuffer(buffer: Buffer | Uint8Array): NativeImage
  static createFromPath(path: string): NativeImage
  static createFromDataURL(dataURL: string): NativeImage
  static createFromBitmap(buffer: Buffer | Uint8Array, options: { width: number; height: number }): NativeImage
  /** Always empty. */
  static createFromNamedImage(imageName: string): NativeImage
  /** Always empty. */
  static createMenuSymbol(imageName: string): NativeImage
  /** Image files only. Rejects for other files, which have no Quick Look preview here. */
  static createThumbnailFromPath(path: string, size: Size): Promise<NativeImage>
  isEmpty(): boolean
  getSize(): Size
  getAspectRatio(): number
  getScaleFactors(): number[]
  toPNG(): Buffer
  toJPEG(quality: number): Buffer
  toBitmap(): Buffer
  /** @deprecated Use `toBitmap()`. */
  getBitmap(): Buffer
  toDataURL(): string
  resize(options: { width?: number; height?: number; quality?: 'good' | 'better' | 'best' }): NativeImage
  crop(rect: Rectangle): NativeImage
  setTemplateImage(option: boolean): void
  isTemplateImage(): boolean
  isMacTemplateImage: boolean
  addRepresentation(options: object): void
  /** Throws: there is no native image object. */
  getNativeHandle(): Buffer
}

export declare const nativeImage: typeof NativeImage

// Menus

export type MenuItemRole =
  | 'undo' | 'redo' | 'cut' | 'copy' | 'paste' | 'pasteAndMatchStyle' | 'delete' | 'selectAll'
  | 'reload' | 'forceReload' | 'toggleDevTools' | 'resetZoom' | 'zoomIn' | 'zoomOut' | 'toggleSpellChecker' | 'togglefullscreen'
  | 'window' | 'minimize' | 'close' | 'help' | 'about' | 'services' | 'hide' | 'hideOthers' | 'unhide' | 'quit'
  | 'startSpeaking' | 'stopSpeaking' | 'zoom' | 'front' | 'appMenu' | 'fileMenu' | 'editMenu' | 'viewMenu' | 'windowMenu' | 'shareMenu'
  | 'recentDocuments' | 'clearRecentDocuments' | 'toggleTabBar' | 'selectNextTab' | 'selectPreviousTab' | 'showAllTabs' | 'mergeAllWindows'
  | 'moveTabToNewWindow' | 'showSubstitutions' | 'toggleSmartQuotes' | 'toggleSmartDashes' | 'toggleTextReplacement'

export interface MenuItemConstructorOptions {
  click?: (menuItem: MenuItem, window: BrowserWindow | undefined, event: KeyboardEvent) => void
  role?: MenuItemRole
  type?: 'normal' | 'separator' | 'submenu' | 'checkbox' | 'radio'
  label?: string
  /** macOS 14.4 or later. */
  sublabel?: string
  toolTip?: string
  accelerator?: string
  icon?: string | NativeImage
  enabled?: boolean
  visible?: boolean
  checked?: boolean
  registerAccelerator?: boolean
  submenu?: (MenuItemConstructorOptions | MenuItem)[] | Menu
  id?: string
  before?: string[]
  after?: string[]
  beforeGroupContaining?: string[]
  afterGroupContaining?: string[]
  acceleratorWorksWhenHidden?: boolean
  // Kept, but not shown.
  accessibilityLabel?: string
  badge?: object
  sharingItem?: object
}

export interface KeyboardEvent {
  altKey?: boolean
  ctrlKey?: boolean
  metaKey?: boolean
  shiftKey?: boolean
  triggeredByAccelerator?: boolean
}

export declare class MenuItem {
  constructor(options: MenuItemConstructorOptions)
  id: string | undefined
  label: string
  sublabel: string
  toolTip: string
  role: MenuItemRole | undefined
  type: 'normal' | 'separator' | 'submenu' | 'checkbox' | 'radio'
  accelerator: string | undefined
  icon: string | undefined
  enabled: boolean
  visible: boolean
  checked: boolean
  registerAccelerator: boolean
  submenu: Menu | undefined
  menu: Menu | null
  click: (event?: KeyboardEvent, window?: BrowserWindow, webContents?: BrowserWindowWebContents) => void
  readonly commandId: number
  readonly userAccelerator: null
  acceleratorWorksWhenHidden: boolean
  accessibilityLabel: string
  badge: object | undefined
  sharingItem: object | undefined
  getDefaultRoleAccelerator(): string | undefined
}

export interface PopupOptions {
  window?: BrowserWindow
  x?: number
  y?: number
  positioningItem?: number
  callback?: () => void
  // Ignored. They tune Writing Tools of macOS and the menu style of Windows and Linux in Chromium.
  frame?: WebFrameMain
  sourceType?: ContextMenuParams['menuSourceType']
}

/** Changes to a `MenuItem` after `setApplicationMenu()` need another `setApplicationMenu()`. */
export declare class Menu extends EventEmitter<{ 'menu-will-show': [event: Event]; 'menu-will-close': [event: Event] }> {
  constructor()
  static buildFromTemplate(template: (MenuItemConstructorOptions | MenuItem)[]): Menu
  static setApplicationMenu(menu: Menu | null): void
  static getApplicationMenu(): Menu | null
  readonly items: MenuItem[]
  append(menuItem: MenuItem): void
  insert(pos: number, menuItem: MenuItem): void
  getMenuItemById(id: string): MenuItem | null
  /** Returns at once, as in Electron. */
  popup(options?: PopupOptions): void
  closePopup(window?: BrowserWindow): void
  /** macOS only. Does nothing on Windows and Linux. */
  static sendActionToFirstResponder(action: string): void
  /** Does nothing. */
  static setHighlightColors(options: object | null): void
}

// Tray

export interface TrayClickEvent extends Event {
  shiftKey: boolean
  ctrlKey: boolean
  altKey: boolean
  metaKey: boolean
}

export interface TrayEvents {
  click: [event: TrayClickEvent, bounds: Rectangle, position: Point]
  'right-click': [event: TrayClickEvent, bounds: Rectangle]
  'double-click': [event: TrayClickEvent, bounds: Rectangle]
  'mouse-up': [event: TrayClickEvent, position: Point]
  'mouse-down': [event: TrayClickEvent, position: Point]
  'mouse-enter': [event: TrayClickEvent, position: Point]
  'mouse-leave': [event: TrayClickEvent, position: Point]
  'mouse-move': [event: TrayClickEvent, position: Point]
  'drag-enter': [event: TrayClickEvent]
  'drag-leave': [event: TrayClickEvent]
  'drag-end': [event: TrayClickEvent]
  drop: [event: TrayClickEvent]
  'drop-files': [event: TrayClickEvent, files: string[]]
  'drop-text': [event: TrayClickEvent, text: string]
  /** Windows and Linux. */
  'middle-click': [event: TrayClickEvent, bounds: Rectangle]
  // Windows only.
  'balloon-show': []
  'balloon-click': []
  'balloon-closed': []
}

/** Use an empty string for a title-only tray. */
export declare class Tray extends EventEmitter<TrayEvents> {
  constructor(image: string | NativeImage, guid?: string)
  destroy(): void
  isDestroyed(): boolean
  setImage(image: string | NativeImage): void
  setPressedImage(image: string | NativeImage): void
  setToolTip(toolTip: string): void
  setTitle(title: string, options?: { fontType?: 'monospaced' | 'monospacedDigit' }): void
  getTitle(): string
  getGUID(): string | null
  setIgnoreDoubleClickEvents(ignore: boolean): void
  getIgnoreDoubleClickEvents(): boolean
  getBounds(): Rectangle
  /** Call it again after editing menu items. */
  setContextMenu(menu: Menu | null): void
  popUpContextMenu(menu?: Menu, position?: Point): void
  closeContextMenu(): void
  // These show a notification of the shell on Windows, and do nothing elsewhere.
  displayBalloon(options: { icon?: string | NativeImage; iconType?: 'none' | 'info' | 'warning' | 'error' | 'custom'; title: string; content: string; largeIcon?: boolean; noSound?: boolean; respectQuietTime?: boolean }): void
  removeBalloon(): void
  focus(): void
}

// Notifications

export interface NotificationConstructorOptions {
  title?: string
  subtitle?: string
  body?: string
  silent?: boolean
  icon?: string
  hasReply?: boolean
  replyPlaceholder?: string
  sound?: string
  urgency?: 'normal' | 'critical' | 'low'
  actions?: { type: 'button'; text?: string }[]
  closeButtonText?: string
  id?: string
  groupId?: string
  groupTitle?: string
  timeoutType?: 'default' | 'never'
  toastXml?: string
}

/** Needs an app bundle identifier, so in `omapp run` and `omapp dev` `show()` emits `failed`. Only `title`, `subtitle`, `body`, `silent` and `sound` apply. */
export declare class Notification extends EventEmitter<{
  show: [event: Event]
  click: [event: Event]
  close: [event: Event]
  failed: [event: Event, error: string]
  /** Never fires. */
  action: [event: Event, index: number]
  /** Never fires. */
  reply: [event: Event, reply: string]
}> {
  constructor(options?: NotificationConstructorOptions)
  static isSupported(): boolean
  /** The notifications that this run of the app shows. */
  static getHistory(): Promise<Notification[]>
  static remove(id: string | string[]): void
  static removeAll(): void
  static removeGroup(groupId: string): void
  readonly id: string
  title: string
  subtitle: string
  body: string
  silent: boolean
  sound: string
  hasReply: boolean
  replyPlaceholder: string
  urgency: string
  timeoutType: string
  actions: { type: 'button'; text?: string }[]
  closeButtonText: string
  toastXml: string
  groupId: string
  groupTitle: string
  show(): void
  close(): void
}

// Dialogs

export interface FileFilter { name: string; extensions: string[] }

export interface OpenDialogOptions {
  title?: string
  defaultPath?: string
  buttonLabel?: string
  filters?: FileFilter[]
  properties?: ('openFile' | 'openDirectory' | 'multiSelections' | 'showHiddenFiles' | 'createDirectory' | 'promptToCreate' | 'noResolveAliases' | 'treatPackageAsDirectory' | 'dontAddToRecent')[]
  message?: string
  securityScopedBookmarks?: boolean
}

export interface SaveDialogOptions {
  title?: string
  defaultPath?: string
  buttonLabel?: string
  filters?: FileFilter[]
  message?: string
  nameFieldLabel?: string
  showsTagField?: boolean
  properties?: ('showHiddenFiles' | 'createDirectory' | 'treatPackageAsDirectory' | 'showOverwriteConfirmation' | 'dontAddToRecent')[]
  securityScopedBookmarks?: boolean
}

export interface MessageBoxOptions {
  message: string
  type?: 'none' | 'info' | 'error' | 'question' | 'warning'
  buttons?: string[]
  defaultId?: number
  signal?: AbortSignal
  title?: string
  detail?: string
  checkboxLabel?: string
  checkboxChecked?: boolean
  icon?: string | NativeImage
  textWidth?: number
  cancelId?: number
  noLink?: boolean
  normalizeAccessKeys?: boolean
}

export declare const dialog: {
  showOpenDialog(window: BrowserWindow, options: OpenDialogOptions): Promise<{ canceled: boolean; filePaths: string[] }>
  showOpenDialog(options: OpenDialogOptions): Promise<{ canceled: boolean; filePaths: string[] }>
  showOpenDialogSync(window: BrowserWindow, options: OpenDialogOptions): string[] | undefined
  showOpenDialogSync(options: OpenDialogOptions): string[] | undefined
  showSaveDialog(window: BrowserWindow, options: SaveDialogOptions): Promise<{ canceled: boolean; filePath: string }>
  showSaveDialog(options: SaveDialogOptions): Promise<{ canceled: boolean; filePath: string }>
  showSaveDialogSync(window: BrowserWindow, options: SaveDialogOptions): string
  showSaveDialogSync(options: SaveDialogOptions): string
  showMessageBox(window: BrowserWindow, options: MessageBoxOptions): Promise<{ response: number; checkboxChecked: boolean }>
  showMessageBox(options: MessageBoxOptions): Promise<{ response: number; checkboxChecked: boolean }>
  showMessageBoxSync(window: BrowserWindow, options: MessageBoxOptions): number
  showMessageBoxSync(options: MessageBoxOptions): number
  showErrorBox(title: string, content: string): void
  /** Rejects. */
  showCertificateTrustDialog(window: BrowserWindow, options: { certificate: object; message: string }): Promise<void>
}

// System

export declare const clipboard: {
  readText(type?: 'selection' | 'clipboard'): string
  writeText(text: string, type?: 'selection' | 'clipboard'): void
  readHTML(type?: 'selection' | 'clipboard'): string
  writeHTML(markup: string, type?: 'selection' | 'clipboard'): void
  readRTF(type?: 'selection' | 'clipboard'): string
  writeRTF(text: string, type?: 'selection' | 'clipboard'): void
  /** Reads PNG or TIFF data. */
  readImage(type?: 'selection' | 'clipboard'): NativeImage
  writeImage(image: NativeImage, type?: 'selection' | 'clipboard'): void
  /** `format` is a pasteboard type, like `public.png`. */
  readBuffer(format: string): Buffer
  writeBuffer(format: string, buffer: Buffer, type?: 'selection' | 'clipboard'): void
  availableFormats(type?: 'selection' | 'clipboard'): string[]
  /** Takes a pasteboard type or a MIME type from `availableFormats()`. */
  has(format: string, type?: 'selection' | 'clipboard'): boolean
  write(data: { text?: string; html?: string; rtf?: string; image?: NativeImage }, type?: 'selection' | 'clipboard'): void
  write(items: ClipboardItem[]): Promise<void>
  clear(type?: 'selection' | 'clipboard'): void
  /** The data of a pasteboard type as text. */
  read(format: string): string
}

export declare const shell: {
  /** Rejects `file:`, `javascript:`, `vbscript:`, `data:`, `blob:` and `about:` URLs. */
  openExternal(url: string, options?: { activate?: boolean }): Promise<void>
  openPath(path: string): Promise<string>
  showItemInFolder(fullPath: string): void
  trashItem(path: string): Promise<void>
  beep(): void
}

export declare const nativeTheme: EventEmitter<{ updated: [] }> & {
  readonly shouldUseDarkColors: boolean
  readonly shouldUseHighContrastColors: boolean
  readonly shouldUseDarkColorsForSystemIntegratedUI: boolean
  readonly shouldUseInvertedColorScheme: boolean
  readonly inForcedColorsMode: boolean
  readonly prefersReducedTransparency: boolean
  readonly shouldDifferentiateWithoutColor: boolean
  themeSource: 'system' | 'light' | 'dark'
}

export declare const safeStorage: {
  isEncryptionAvailable(): boolean
  getSelectedStorageBackend(): string
  encryptString(plainText: string): Buffer
  decryptString(encrypted: Buffer): string
  isAsyncEncryptionAvailable(): Promise<boolean>
  encryptStringAsync(plainText: string): Promise<Buffer>
  decryptStringAsync(encrypted: Buffer): Promise<{ shouldReEncrypt: boolean; result: string }>
  /** Does nothing. */
  setUsePlainTextEncryption(usePlainText: boolean): void
}

export declare const globalShortcut: {
  /** Returns `false` for media keys. */
  register(accelerator: string, callback: () => void): boolean
  registerAll(accelerators: string[], callback: () => void): void
  unregister(accelerator: string): void
  unregisterAll(): void
  isRegistered(accelerator: string): boolean
  /** While suspended, the keys go to other apps. */
  setSuspended(suspended: boolean): void
  isSuspended(): boolean
}

export declare const powerMonitor: EventEmitter<{
  suspend: []
  resume: []
  shutdown: []
  'thermal-state-change': [details: { state: 'unknown' | 'nominal' | 'fair' | 'serious' | 'critical' }]
}> & {
  isOnBatteryPower(): boolean
  readonly onBatteryPower: boolean
  getSystemIdleTime(): number
  getSystemIdleState(idleThreshold: number): 'active' | 'idle' | 'locked' | 'unknown'
  getCurrentThermalState(): 'unknown' | 'nominal' | 'fair' | 'serious' | 'critical'
}

export declare const powerSaveBlocker: {
  start(type: 'prevent-app-suspension' | 'prevent-display-sleep'): number
  stop(id: number): boolean
  isStarted(id: number): boolean
}

export interface ForkOptions {
  env?: Record<string, string | undefined>
  execArgv?: string[]
  cwd?: string
  /** For stdout and stderr. stdin is always `ignore`. */
  stdio?: 'pipe' | 'ignore' | 'inherit' | Array<'pipe' | 'ignore' | 'inherit'>
  serviceName?: string
  // Ignored, as they tune Chromium.
  allowLoadingUnsignedLibraries?: boolean
  disclaim?: boolean
  respondToAuthRequestsFromMainProcess?: boolean
  partition?: string
  session?: Session
}

/** Messages are sent as JSON. `error` and `login` never fire. */
export declare class UtilityProcess extends EventEmitter<{ spawn: []; exit: [code: number]; message: [message: any]; error: [type: 'FatalError', location: string, report: string]; login: [event: Event, authenticationResponseDetails: object, authInfo: object, callback: (username?: string, password?: string) => void] }> {
  readonly pid: number | undefined
  readonly stdout: Readable | null
  readonly stderr: Readable | null
  postMessage(message: any): void
  kill(): boolean
}

/** `modulePath` must be a path the build can read, like `import.meta.resolve('./child.ts')` or `path.join(__dirname, 'child.ts')`. */
export declare const utilityProcess: {
  fork(modulePath: string, args?: string[], options?: ForkOptions): UtilityProcess
}

export interface Display {
  id: number
  label: string
  bounds: Rectangle
  workArea: Rectangle
  size: Size
  workAreaSize: Size
  scaleFactor: number
  rotation: number
  internal: boolean
  monochrome: boolean
  colorDepth: number
  colorSpace: string
  depthPerComponent: number
  displayFrequency: number
  accelerometerSupport: 'available' | 'unavailable' | 'unknown'
  touchSupport: 'available' | 'unavailable' | 'unknown'
  detected: boolean
}

export declare const screen: EventEmitter<{
  'display-added': [event: Event, newDisplay: Display]
  'display-removed': [event: Event, oldDisplay: Display]
  'display-metrics-changed': [event: Event, display: Display, changedMetrics: string[]]
}> & {
  getAllDisplays(): Display[]
  getPrimaryDisplay(): Display
  getCursorScreenPoint(): Point
  getDisplayNearestPoint(point: Point): Display
  getDisplayMatching(rect: Rectangle): Display
  screenToDipPoint(point: Point): Point
  dipToScreenPoint(point: Point): Point
  screenToDipRect(window: BrowserWindow | null, rect: Rectangle): Rectangle
  dipToScreenRect(window: BrowserWindow | null, rect: Rectangle): Rectangle
}

export declare const systemPreferences: {
  readonly effectiveAppearance: 'dark' | 'light' | 'unknown'
  getAccentColor(): string
  getColor(color: string): string
  getSystemColor(color: 'blue' | 'brown' | 'gray' | 'green' | 'orange' | 'pink' | 'purple' | 'red' | 'yellow'): string
  getEffectiveAppearance(): 'dark' | 'light' | 'unknown'
  getMediaAccessStatus(mediaType: 'microphone' | 'camera' | 'screen'): 'not-determined' | 'granted' | 'denied' | 'restricted' | 'unknown'
  /** Needs `NSCameraUsageDescription` or `NSMicrophoneUsageDescription` in the app's Info.plist. */
  askForMediaAccess(mediaType: 'microphone' | 'camera'): Promise<boolean>
  isTrustedAccessibilityClient(prompt: boolean): boolean
  getUserDefault(key: string, type: 'string' | 'boolean' | 'integer' | 'float' | 'double' | 'url' | 'array' | 'dictionary'): any
  setUserDefault(key: string, type: 'string' | 'boolean' | 'integer' | 'float' | 'double' | 'url' | 'array' | 'dictionary', value: any): void
  removeUserDefault(key: string): void
  registerDefaults(defaults: Record<string, string | boolean | number>): void
  isSwipeTrackingFromScrollEventsEnabled(): boolean
  getAnimationSettings(): { shouldRenderRichAnimation: boolean; scrollAnimationsEnabledBySystem: boolean; prefersReducedMotion: boolean }
  canPromptTouchID(): boolean
  promptTouchID(reason: string): Promise<void>
  /** User info that isn't JSON, like dates and data, arrives as an empty object. */
  subscribeNotification(event: string | null, callback: (event: string, userInfo: Record<string, unknown>, object: string) => void): number
  unsubscribeNotification(id: number): void
  postNotification(event: string, userInfo: Record<string, any>, deliverImmediately?: boolean): void
  subscribeLocalNotification(event: string | null, callback: (event: string, userInfo: Record<string, unknown>, object: string) => void): number
  unsubscribeLocalNotification(id: number): void
  postLocalNotification(event: string, userInfo: Record<string, any>): void
  subscribeWorkspaceNotification(event: string | null, callback: (event: string, userInfo: Record<string, unknown>, object: string) => void): number
  unsubscribeWorkspaceNotification(id: number): void
  postWorkspaceNotification(event: string, userInfo: Record<string, any>): void
}

/** `checkForUpdates()` emits `error`, as Electron does in an unsigned app. */
export declare const autoUpdater: EventEmitter<{
  error: [error: Error]
  'checking-for-update': []
  'update-available': []
  'update-not-available': []
  'update-downloaded': [event: Event, releaseNotes: string, releaseName: string, releaseDate: Date, updateURL: string]
}> & {
  getFeedURL(): string
  setFeedURL(options: { url: string; headers?: Record<string, string>; serverType?: 'json' | 'default' }): void
  checkForUpdates(): void
  quitAndInstall(): void
}

/** Collects no crash reports. */
export declare const crashReporter: {
  start(options?: Record<string, any>): void
  getLastCrashReport(): null
  getUploadedReports(): never[]
  getUploadToServer(): boolean
  setUploadToServer(uploadToServer: boolean): void
  addExtraParameter(key: string, value: string): void
  removeExtraParameter(key: string): void
  getParameters(): Record<string, string>
}

export interface DesktopCapturerSource {
  id: string
  name: string
  display_id: string
  thumbnail: NativeImage
  appIcon: NativeImage | null
}
export declare const desktopCapturer: {
  getSources(options: { types: ('screen' | 'window')[]; thumbnailSize?: Size; fetchWindowIcons?: boolean }): Promise<DesktopCapturerSource[]>
  isDisplayMediaSystemPickerAvailable(): false
}

/** Macs no longer have a Touch Bar: the classes keep their options and show nothing. */
export declare class TouchBar extends EventEmitter {
  constructor(options: { items?: TouchBarItem[]; escapeItem?: TouchBarItem | null })
  items: TouchBarItem[]
  escapeItem: TouchBarItem | null
  static TouchBarButton: typeof TouchBarItem
  static TouchBarColorPicker: typeof TouchBarItem
  static TouchBarGroup: typeof TouchBarItem
  static TouchBarLabel: typeof TouchBarItem
  static TouchBarPopover: typeof TouchBarItem
  static TouchBarSlider: typeof TouchBarItem
  static TouchBarSpacer: typeof TouchBarItem
  static TouchBarSegmentedControl: typeof TouchBarItem
  static TouchBarScrubber: typeof TouchBarItem
  static TouchBarOtherItemsProxy: typeof TouchBarItem
}

export declare class TouchBarItem extends EventEmitter {
  constructor(options?: Record<string, any>)
  [option: string]: any
}

/** Shows nothing. */
export declare class ShareMenu {
  constructor(sharingItem: { texts?: string[]; urls?: string[]; filePaths?: string[] })
  popup(options?: PopupOptions): void
  closePopup(window?: BrowserWindow): void
}

/** Shows no image. */
export declare class ImageView extends View {
  setImage(image: NativeImage): void
}

/** There are no service workers in `BrowserWindow` pages, so there are no instances. */
export declare class ServiceWorkerMain {
  readonly ipc: null
  readonly scope: string
  readonly scriptURL: string
  readonly versionId: number
  isDestroyed(): boolean
  send(channel: string, ...args: any[]): void
  startTask(): { end(): void }
}

export declare const pushNotifications: EventEmitter & {
  /** Rejects: the app has no push entitlement. */
  registerForAPNSNotifications(): Promise<string>
  unregisterForAPNSNotifications(): void
}

/** No App Store purchases: payments are not possible and no products exist. */
export declare const inAppPurchase: EventEmitter & {
  canMakePayments(): false
  getReceiptURL(): string
  purchaseProduct(productID: string, opts?: number | { quantity?: number; username?: string }): Promise<false>
  getProducts(productIDs: string[]): Promise<[]>
  restoreCompletedTransactions(): void
  finishAllTransactions(): void
  finishTransactionByDate(date: string): void
}

/** Throws: shared textures are not supported. */
export declare const sharedTexture: {
  importSharedTexture(options: object): never
  sendSharedTexture(options: object, ...args: any[]): Promise<never>
}

export declare class ClipboardItem {
  constructor(items: Record<string, string | Blob | PromiseLike<string | Blob>>)
  readonly types: string[]
  getType(type: string): Promise<Blob>
}

declare const omapp: {
  app: typeof app
  BaseWindow: typeof BaseWindow
  BrowserWindow: typeof BrowserWindow
  View: typeof View
  WebContentsView: typeof WebContentsView
  webContents: typeof webContents
  serve: typeof serve
  Glob: typeof Glob
  contextBridge: typeof contextBridge
  ipcMain: typeof ipcMain
  ipcRenderer: typeof ipcRenderer
  MessageChannelMain: typeof MessageChannelMain
  MessagePortMain: typeof MessagePortMain
  clipboard: typeof clipboard
  shell: typeof shell
  dialog: typeof dialog
  nativeTheme: typeof nativeTheme
  safeStorage: typeof safeStorage
  Notification: typeof Notification
  Menu: typeof Menu
  MenuItem: typeof MenuItem
  Tray: typeof Tray
  globalShortcut: typeof globalShortcut
  session: typeof session
  powerMonitor: typeof powerMonitor
  screen: typeof screen
  powerSaveBlocker: typeof powerSaveBlocker
  systemPreferences: typeof systemPreferences
  webUtils: typeof webUtils
  net: typeof net
  nativeImage: typeof nativeImage
  protocol: typeof protocol
  webFrame: typeof webFrame
  autoUpdater: typeof autoUpdater
  desktopCapturer: typeof desktopCapturer
  crashReporter: typeof crashReporter
  ClipboardItem: typeof ClipboardItem
  utilityProcess: typeof utilityProcess
  terminal: typeof terminal
  TouchBar: typeof TouchBar
  ShareMenu: typeof ShareMenu
  ImageView: typeof ImageView
  ServiceWorkerMain: typeof ServiceWorkerMain
  pushNotifications: typeof pushNotifications
  inAppPurchase: typeof inAppPurchase
  sharedTexture: typeof sharedTexture
}
export default omapp
