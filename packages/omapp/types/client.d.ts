/// <reference types="node" />

interface ImportMetaEnv {
  readonly MODE: 'development' | 'production'
  readonly DEV: boolean
  readonly PROD: boolean
  readonly SSR: false
  readonly BASE_URL: string
  /** Values of `env` in package.json. */
  readonly [key: string]: any
}

interface ImportMeta {
  readonly env: ImportMetaEnv
  /** Maps each matching file to its URL at build time. */
  glob(pattern: string, options?: { eager?: boolean; query?: string; import?: string }): Record<string, string>
}

declare namespace NodeJS {
  interface ProcessEnv {
    readonly NODE_ENV?: ImportMetaEnv['MODE']
  }
  interface ProcessVersions {
    readonly omapp: string
    readonly electron: string
  }
  interface Process {
    /** The folder that contains the app bundle, or the project folder in development. */
    readonly resourcesPath: string
    /** `browser` in main, `renderer` in preload scripts. */
    readonly type: 'browser' | 'renderer' | 'utility'
    /** In a process from `utilityProcess.fork()`. */
    readonly parentPort?: import('node:events').EventEmitter<{ message: [event: { data: any; ports: [] }] }> & { postMessage(message: any): void }
  }
}

// Empty so these resolve without the DOM lib. They merge with the DOM types.
interface Worker {}
interface SharedWorker {}

// Empty so the terminal types resolve without the DOM lib.
interface HTMLElement {}

/** A record of the program status protocol (OSC 7501). The record of the program itself has an empty `id`. */
interface TerminalProgramStatus {
  /** `build/test` is a child of `build`. */
  readonly id: string
  readonly state: 'idle' | 'working' | 'done' | 'blocked' | 'error'
  /** What a blocked program needs. */
  readonly kind: 'permission' | 'question' | 'auth' | null
  /** 0 to 100, or `null` when the program gave no percentage. */
  readonly progress: number | null
  /** A stable name of the program, like `cargo`. A record without one takes it from its parent. */
  readonly app: string
  readonly title: string
  readonly message: string
}

interface TerminalSessionEventMap {
  /** The program ended. */
  exit: Event & { readonly exitCode: number | null; readonly signal: string | null }
  /**
   * Input for the program of a session that has no program: keys, pastes, mouse and wheel reports, and answers of
   * the terminal. `reply` is `true` for data that the user did not cause: the answers to queries, one event for each
   * answer, and the reports of the focus, the size and the color scheme.
   */
  data: Event & { readonly data: string; readonly reply: boolean }
  /** The grid size, the available space or the cell size changed. */
  resize: Event
  /** `scrollRow` changed: the user or a call scrolled, or output added rows. One event for each call or task. */
  scroll: Event
  /** `alternateScreen` changed. */
  screenchange: Event
  /** `selection` changed. Output that only moves the selected rows gives no event. */
  selectionchange: Event
  titlechange: Event
  cwdchange: Event
  bell: Event
  /** `programStatus` changed. */
  statuschange: Event
  /** The program copied text with OSC 52. The clipboard does not change unless the app writes the text. */
  copy: Event & { readonly text: string }
  /** A click on a link of the program (OSC 8). Nothing opens unless the app opens the URL. */
  link: Event & Pick<MouseEvent, 'shiftKey' | 'ctrlKey' | 'altKey' | 'metaKey'> & { readonly url: string }
  /** The input queue of the program is full, so input was not sent. */
  error: Event & { readonly message: string }
  /** The session ended: `close()` was called. */
  close: Event
}

/** A match of `find()`. Columns and rows count from 0, and rows from the top of the scrollback. */
interface TerminalMatch {
  readonly start: { readonly x: number; readonly y: number }
  /** The last cell of the match. */
  readonly end: { readonly x: number; readonly y: number }
  /** The index of the match in all matches, from the top of the scrollback. */
  readonly index: number
  readonly count: number
}

/** An image file that the program names in Kitty graphics. */
interface TerminalImageFileRequest {
  /** `temporary-file` asks to delete the file after the read, which the app does when it reads the file. */
  readonly medium: 'file' | 'temporary-file' | 'shared-memory'
  /** The path from the program, without any check, or the name of the shared memory. It can be on another computer. */
  readonly path: string
  /** The part of the file to return: `length` bytes from `offset`, or all after it without a length. */
  readonly offset: number
  readonly length: number | undefined
  /** Aborts when the time is over or the session closes. */
  readonly signal: AbortSignal
}

type TerminalImageFileAnswer = ArrayBuffer | ArrayBufferView | boolean | null | undefined

/** A cell. The column `x` and the row `y` count from 0, and rows from the top of the scrollback. */
interface TerminalPosition {
  readonly x: number
  readonly y: number
}

/** Cells of a row with the same style, from column `start` up to `end`, not included. */
interface TerminalStyleRun {
  readonly start: number
  readonly end: number
  readonly bold: boolean
  readonly italic: boolean
  readonly dim: boolean
  readonly blink: boolean
  readonly inverse: boolean
  readonly invisible: boolean
  readonly strikethrough: boolean
  readonly overline: boolean
  readonly underline: 'none' | 'single' | 'double' | 'curly' | 'dotted' | 'dashed'
  /** A color as `0xRRGGBB`, also for a color of the palette, or `null` for the default color. */
  readonly foreground: number | null
  readonly background: number | null
  /** `null` is the color of the text. */
  readonly underlineColor: number | null
}

/** A row of the terminal. */
interface TerminalRow {
  /** The text up to the last cell that the program wrote. An empty cell before it is a space. */
  readonly text: string
  /** The count of columns that `text` takes. */
  readonly length: number
  /** The row continues the row above, which was too long. */
  readonly wrapped: boolean
  /** The column of each UTF-16 unit of `text`, or `null` when unit `n` is in column `n`. */
  readonly columns: readonly number[] | null
  /** With the `styles` option: the cells that don't have the default style. */
  readonly styles?: readonly TerminalStyleRun[]
}

/** The modes that the program set. */
interface TerminalModes {
  /** DECCKM (`CSI ? 1 h`). */
  readonly applicationCursor: boolean
  /** DECKPAM (`ESC =`). */
  readonly applicationKeypad: boolean
  /** `CSI ? 2004 h`. */
  readonly bracketedPaste: boolean
  /** `CSI ? 1004 h`. */
  readonly focusReporting: boolean
  /** IRM (`CSI 4 h`). */
  readonly insert: boolean
  /** DECOM (`CSI ? 6 h`). */
  readonly origin: boolean
  /** DECAWM (`CSI ? 7 h`). */
  readonly wraparound: boolean
  /** `CSI ? 45 h`. */
  readonly reverseWraparound: boolean
  /** The program holds the screen (`CSI ? 2026 h`). The element draws nothing new until it ends, or for 1 s at most. */
  readonly synchronizedOutput: boolean
  /** The wheel sends arrow keys on the alternate screen (`CSI ? 1007 h`). */
  readonly alternateScroll: boolean
  /** `CSI ? 2031 h`. */
  readonly colorSchemeReporting: boolean
  /** The mouse events that the program gets: `CSI ? 9 h`, `1000`, `1002` or `1003`. */
  readonly mouseTracking: 'none' | 'x10' | 'vt200' | 'drag' | 'any'
  /** `CSI ? 1005 h`, `1015`, `1006` or `1016`. */
  readonly mouseEncoding: 'default' | 'utf8' | 'urxvt' | 'sgr' | 'sgr-pixels'
  /** DECTCEM (`CSI ? 25 h`). */
  readonly cursorVisible: boolean
  /** The flags of the Kitty keyboard protocol, or 0. */
  readonly kittyKeyboard: number
}

/** Cells that `decorate()` draws in another way. */
interface TerminalDecorationRange {
  /** The first cell and the last cell, both included. The range can have more than one row. */
  readonly start: TerminalPosition
  readonly end: TerminalPosition
  /** CSS colors without transparency. */
  readonly color?: string
  readonly background?: string
  /** `true` has the color of the text. */
  readonly underline?: boolean | string
}

interface TerminalDecoration {
  /** Replaces the ranges. */
  update(ranges: Iterable<TerminalDecorationRange>): void
  dispose(): void
}

/** A row that keeps its place in the text. */
interface TerminalTrackedRow {
  /** Where the row is now, or `null` when the scrollback dropped it, the screen cleared it or the session closed. */
  readonly row: number | null
  dispose(): void
}

/**
 * A terminal with its program. A preload script creates it with `new terminal.Session()` from `omapp`
 * and gives it to the page, where a `<terminal>` element shows it. The page and the preload script have
 * their own object for the same session.
 *
 * In a session that never had a program (`manual`), a call that causes events gives them to the listeners of its own
 * page or preload script before it returns, in order: after `output(data)`, the answers to the queries in `data` had
 * their `data` events. The same is true for the keys and the mouse. A call in such a listener returns first, and its
 * events come after the ones before. The other side gets the events in its next task, as do both sides for sessions with
 * a program, and for the native wheel, the scroll bar and the size of a new frame.
 */
interface TerminalSession extends EventTarget {
  /** Calls on a closed session throw. */
  readonly closed: boolean
  /** The size of the grid: 80 by 24, then the size of the element as of its last frame, or the size of `resize()`. */
  readonly cols: number
  readonly rows: number
  /**
   * The cells that have room in the element. In the page that shows the session they come from the current layout, also
   * before the first frame and in a hidden window. An element without a box (`display: none`) keeps its last values.
   */
  readonly availableCols: number
  readonly availableRows: number
  /** The size of a cell in CSS pixels, from the same layout. It can have a fraction. */
  readonly cellSize: { readonly width: number; readonly height: number }
  /**
   * Sets the size of the grid at once, also without an element or a frame, and keeps it when the box of the element
   * changes. The element cuts off a larger grid. Without arguments, the grid fits the element again, at once.
   */
  resize(cols: number, rows: number): void
  resize(): void
  /** Limit the displayed grid for a shared PTY. Omit a limit or use 0 to fit that axis. `resize(cols, rows)` ignores it. */
  setGridLimit(cols?: number, rows?: number): void
  /** The cursor in the grid. The style is the one in the last frame: from the program, or else from the CSS. */
  readonly cursor: { readonly x: number; readonly y: number; readonly visible: boolean; readonly style: 'block' | 'bar' | 'underline' }
  /**
   * The cell of the grid where an input method shows the text that it composes, or `null` for the cursor. Set it for
   * a program that draws a cursor of its own and leaves the real one at another place.
   */
  compositionCell: { readonly x: number; readonly y: number } | null
  /** The process ID of the program, or `null` when no program runs. */
  readonly pid: number | null
  /** The process in the foreground, like `vim` in a shell. */
  readonly process: { readonly pid: number; readonly name: string } | null
  /** The directory that the shell reports, or else the directory of the foreground process. */
  readonly cwd: string
  /** The title that the program sets. */
  readonly title: string
  /** The records that programs report with OSC 7501. */
  readonly programStatus: readonly TerminalProgramStatus[]
  /** A full-screen program like `vim` uses the alternate screen. */
  readonly alternateScreen: boolean
  /** The viewport is at the bottom of the screen. */
  readonly atBottom: boolean
  /** The first row of the viewport, as in `scrollToRow()`. */
  readonly scrollRow: number
  /** The count of rows of the active screen with its scrollback. The grid is the last `rows` of them. */
  readonly totalRows: number
  readonly modes: TerminalModes
  /**
   * The answer to a device attributes query (DA1): the level and then the features, so `[1, 2]` answers `CSI ? 1 ; 2 c`.
   * `null` is the default answer, which does not name Sixel (`4`). To answer another query in the page, drop its `data` event, which has `reply: true`.
   */
  deviceAttributes: readonly number[] | null
  /**
   * The most rows that the scrollback keeps, or `null` for no limit of rows. The terminal drops blocks of rows, so it
   * can keep some hundred more. It replaces the default limit of bytes, but not one from the `scrollback` option.
   */
  scrollbackLines: number | null
  /** Keys, `input()` and `paste()` scroll to the bottom. The default is `true`. */
  scrollOnInput: boolean
  /**
   * The terminal shows images: Kitty graphics, Sixel and the inline images of iTerm2. The default is `true`. `false`
   * removes the images and gives no answers to queries for them. To say that Sixel works, set `4` in
   * `deviceAttributes`, for example `[62, 4, 22]`.
   */
  inlineImages: boolean
  /**
   * Decides about Kitty graphics that name a file or shared memory (`t=f`, `t=t` and `t=s`). Without a function, the
   * program gets an error: the terminal reads no file by itself. The function returns the bytes of the asked part of
   * the file, or `null` to refuse it. In a preload script it can return `true`, and then the terminal reads the file.
   * It can return a promise. The output after the image waits for the answer, 5 seconds at most, and an error or no
   * answer refuses the file. The page and the preload script share one place: the function that was set last answers.
   */
  readImageFile: ((request: TerminalImageFileRequest) => TerminalImageFileAnswer | Promise<TerminalImageFileAnswer>) | null
  /** The characters that end a word for a double click, usually with the space, or `null` for the default ones. */
  wordSeparators: string | null
  /** The selected cells, inclusive, from the top of the scrollback. */
  readonly selection: Pick<TerminalMatch, 'start' | 'end'> | null
  /** All text, with the scrollback. */
  readonly text: string
  readonly selectedText: string
  /**
   * Preload only. Starts a program and ends the one before it. A string is a command line for the login
   * shell, an array is the program and its arguments, and without a command it is the login shell. Returns
   * the process ID.
   */
  spawn(command?: string | string[] | null, options?: { cwd?: string; env?: Record<string, string> }): number
  /** Sends a signal to the program. The default is `SIGHUP`. On Windows `SIGINT` is Ctrl+C, `SIGHUP` closes the console, and the others end the program. */
  kill(signal?: 'SIGHUP' | 'SIGINT' | 'SIGQUIT' | 'SIGKILL' | 'SIGTERM'): void
  /** Sends input to the program, as if the user typed it. */
  input(data: string | ArrayBuffer | ArrayBufferView): void
  /** Sends text to the program as a paste. */
  paste(text: string): void
  /**
   * Shows output on the screen, as if the program wrote it. With `replay` it is old output: the terminal gives no
   * answers, no `bell` and no `copy` events, and at most one `titlechange`, `cwdchange` and `statuschange`.
   */
  output(data: string | ArrayBuffer | ArrayBufferView, options?: { replay?: boolean }): void
  /**
   * Reads the rows from `start` up to `end`, not included, from the top of the scrollback. As in `Array.slice()`, a
   * negative number counts from the end, so `readRows(-session.rows)` is the grid. The time depends only on the count
   * of rows. The screen `normal` is the one with the scrollback also while the alternate screen is active. The first
   * read of it after new output then copies the terminal, which takes some milliseconds for each MB of scrollback.
   */
  readRows(start?: number, end?: number, options?: { styles?: boolean; screen?: 'active' | 'normal' }): TerminalRow[]
  /**
   * Returns output that restores the terminal in a new session of the same size: both screens, `scrollback` rows at
   * most (all by default), the modes, the cursor and the colors that the program changed. It has no images of any
   * protocol, and their cells are empty. It also has no prompts, tab stops, title or directory. Show it with `output(text, { replay: true })`.
   */
  serialize(options?: { scrollback?: number }): string
  /** The link of the program (OSC 8) in a cell, with its first and its last cell. */
  linkAt(x: number, row: number): { readonly url: string; readonly start: TerminalPosition; readonly end: TerminalPosition } | null
  /** Follows a row of the active screen while the scrollback drops rows. Returns `null` when the row is not there. */
  track(row: number): TerminalTrackedRow | null
  /**
   * Draws ranges of the active screen with other colors or an underline, without the selection, like the matches of a
   * search. They follow their text, and a later range is on top. Throws for a color that is not valid.
   */
  decorate(ranges: Iterable<TerminalDecorationRange>): TerminalDecoration
  /**
   * Turns the wheel by rows, down when positive: it scrolls, or goes to a program that tracks the mouse, at the place
   * of `event`. Parts of a row add up. To change the speed, cancel the `wheel` event of the element and call this.
   */
  wheel(rows: number, event?: Partial<Pick<MouseEvent, 'clientX' | 'clientY' | 'shiftKey' | 'ctrlKey' | 'altKey' | 'metaKey'>>): void
  /** Clears the screen and the scrollback. */
  reset(): void
  selectAll(): void
  clearSelection(): void
  scrollToTop(): void
  scrollToBottom(): void
  /** Scrolls down by rows, or up when `count` is negative. */
  scrollLines(count: number): void
  /** Scrolls so that a row, counted from the top of the scrollback, is the first row of the screen. */
  scrollToRow(row: number): void
  /** The rows where a shell prompt starts, from the top of the scrollback. The shell must mark its prompts with OSC 133. */
  readonly prompts: readonly number[]
  /** Scrolls to the prompt `count` prompts down, or up when it is negative. The default is the prompt above. */
  scrollToPrompt(count?: number): void
  /**
   * Searches the screen and the scrollback, selects the next match after the last one, or the one before it
   * with `backwards`, and scrolls to it. The search goes around at the end. A new search can match at the
   * start of the last match. Returns `null` and clears the selection when nothing matches.
   */
  find(text: string, options?: { caseSensitive?: boolean; regex?: boolean; backwards?: boolean }): TerminalMatch | null
  /** All matches of `find()` without a change of the selection, from the top of the scrollback, for `decorate()`. */
  findAll(text: string, options?: { caseSensitive?: boolean; regex?: boolean }): { readonly start: TerminalPosition; readonly end: TerminalPosition }[]
  /** Ends the program and the session. */
  close(): void
  addEventListener<K extends keyof TerminalSessionEventMap>(type: K, listener: (this: TerminalSession, event: TerminalSessionEventMap[K]) => any, options?: boolean | AddEventListenerOptions): void
  addEventListener(type: string, listener: ((event: Event) => any) | { handleEvent(event: Event): any }, options?: boolean | AddEventListenerOptions): void
  removeEventListener<K extends keyof TerminalSessionEventMap>(type: K, listener: (this: TerminalSession, event: TerminalSessionEventMap[K]) => any, options?: boolean | EventListenerOptions): void
  removeEventListener(type: string, listener: ((event: Event) => any) | { handleEvent(event: Event): any }, options?: boolean | EventListenerOptions): void
}

/**
 * A `<terminal>` element. It needs the `terminal` feature. A cell is `1ch` wide and `1lh` tall, and the
 * `-terminal-*` properties set the 16 colors, the bold text, the cursor and the least contrast.
 */
interface HTMLTerminalElement extends HTMLElement {
  /**
   * The session that the element shows. Without one, the element is an empty box. A session shows in one
   * element, and it stays open when its element leaves the document.
   */
  session: TerminalSession | null
}

/** The image of `capturePage()` of a `<webview>`. */
interface WebviewImage {
  isEmpty(): boolean
  getSize(): { width: number; height: number }
  getAspectRatio(): number
  toDataURL(): string
  toPNG(): Uint8Array
}

/**
 * macOS. A `<webview>` element, in a window with `webPreferences.webviewTag`. The methods throw while the element has
 * no web contents, before `did-attach`.
 */
interface HTMLWebViewElement extends HTMLElement {
  src: string
  partition: string
  /** A path from `import preload from './guest.ts?guest'`. */
  preload: string
  useragent: string
  webpreferences: string
  httpreferrer: string
  allowpopups: boolean
  nodeintegration: boolean
  plugins: boolean
  disablewebsecurity: boolean
  getWebContentsId(): number
  loadURL(url: string): Promise<void>
  getURL(): string
  getTitle(): string
  isLoading(): boolean
  isLoadingMainFrame(): boolean
  isCrashed(): boolean
  reload(): void
  reloadIgnoringCache(): void
  stop(): void
  canGoBack(): boolean
  canGoForward(): boolean
  goBack(): void
  goForward(): void
  getUserAgent(): string
  setUserAgent(userAgent: string): void
  /** The result is a JSON value. */
  executeJavaScript(code: string): Promise<any>
  insertCSS(css: string): Promise<string>
  removeInsertedCSS(key: string): Promise<void>
  insertText(text: string): Promise<void>
  /** Sends JSON values to the preload of the guest. */
  send(channel: string, ...args: any[]): Promise<void>
  /** Gives the `requestId` of the `found-in-page` event. */
  findInPage(text: string, options?: { forward?: boolean; findNext?: boolean; matchCase?: boolean }): number
  stopFindInPage(action: 'clearSelection' | 'keepSelection' | 'activateSelection'): void
  capturePage(rect?: { x: number; y: number; width: number; height: number }): Promise<WebviewImage>
  getZoomFactor(): number
  setZoomFactor(factor: number): void
  getZoomLevel(): number
  setZoomLevel(level: number): void
  setAudioMuted(muted: boolean): void
  isAudioMuted(): boolean
  isCurrentlyAudible(): boolean
  openDevTools(): void
  closeDevTools(): void
  isDevToolsOpened(): boolean
  downloadURL(url: string): void
  undo(): void
  redo(): void
  cut(): void
  copy(): void
  paste(): void
  pasteAndMatchStyle(): void
  delete(): void
  selectAll(): void
  unselect(): void
  replace(text: string): void
  scrollToTop(): void
  scrollToBottom(): void
  centerSelection(): void
  addEventListener<K extends keyof HTMLWebViewElementEventMap>(type: K, listener: (this: HTMLWebViewElement, event: HTMLWebViewElementEventMap[K]) => any, options?: boolean | AddEventListenerOptions): void
  addEventListener(type: string, listener: EventListenerOrEventListenerObject, options?: boolean | AddEventListenerOptions): void
  removeEventListener<K extends keyof HTMLWebViewElementEventMap>(type: K, listener: (this: HTMLWebViewElement, event: HTMLWebViewElementEventMap[K]) => any, options?: boolean | EventListenerOptions): void
  removeEventListener(type: string, listener: EventListenerOrEventListenerObject, options?: boolean | EventListenerOptions): void
}

interface WebviewNavigation extends Event {
  readonly url: string
  readonly isInPlace: boolean
  readonly isMainFrame: boolean
  readonly frameProcessId: number
  readonly frameRoutingId: number
}

interface HTMLWebViewElementEventMap extends Omit<HTMLElementEventMap, 'focus' | 'blur'> {
  'did-attach': Event
  'load-commit': Event & { readonly url: string; readonly isMainFrame: boolean }
  'dom-ready': Event
  'will-navigate': Event & { readonly url: string }
  'did-start-navigation': WebviewNavigation
  'did-redirect-navigation': WebviewNavigation
  'did-navigate': Event & { readonly url: string; readonly httpResponseCode: number; readonly httpStatusText: string }
  'did-navigate-in-page': Event & { readonly url: string; readonly isMainFrame: boolean; readonly frameProcessId: number; readonly frameRoutingId: number }
  'did-start-loading': Event
  'did-stop-loading': Event
  'did-finish-load': Event
  'did-fail-load': Event & { readonly errorCode: number; readonly errorDescription: string; readonly validatedURL: string; readonly isMainFrame: boolean }
  'page-title-updated': Event & { readonly title: string; readonly explicitSet: boolean }
  'page-favicon-updated': Event & { readonly favicons: string[] }
  'found-in-page': Event & { readonly result: { requestId: number; activeMatchOrdinal: number; matches: number; selectionArea: { x: number; y: number; width: number; height: number }; finalUpdate: boolean } }
  'ipc-message': Event & { readonly channel: string; readonly args: any[] }
  /** `level` is 0 for debug, 1 for info, 2 for a warning and 3 for an error. */
  'console-message': Event & { readonly level: number; readonly message: string; readonly line: number; readonly sourceId: string }
  'render-process-gone': Event & { readonly details: { reason: string; exitCode: number } }
  destroyed: Event
  focus: Event
  blur: Event
}

interface HTMLElementTagNameMap {
  terminal: HTMLTerminalElement
  webview: HTMLWebViewElement
}

/** The last drawing of a drawable element of a canvas, from `captureElementImage()`. It can go to a worker. */
interface ElementImage {
  close(): void
}

interface CanvasPaintEvent extends Event {
  /** The drawable elements that look different since the last `paint` event. */
  readonly changedElements: readonly Element[]
}

interface ElementGeometryUpdateEvent extends Event {
  readonly elements: readonly Element[]
}

interface UpdateElementGeometryOptions {
  /** Keeps the place of the element in the hit order. Without it, the element comes above the others. */
  preserveHitTestOrder?: boolean
  /** The part of the canvas that shows the element, in CSS pixels of the canvas. */
  canvasClip?: DOMRectInit
  /** From the border box of the element to the content box of the canvas, in CSS pixels. */
  canvasTransform?: DOMMatrixInit
}

/**
 * HTML in canvas (https://github.com/WICG/html-in-canvas). A canvas with `content="drawable"` lays out its
 * children, and the page draws the ones with a `drawable` attribute in a `paint` event.
 */
interface HTMLCanvasElement {
  content: 'fallback' | 'drawable'
  /** Fires after a frame in which a drawable element changed, and after `requestPaint()`. */
  onpaint: ((this: HTMLCanvasElement, event: CanvasPaintEvent) => any) | null
  /** Fires after an `OffscreenCanvas` of this canvas placed its elements. */
  onelementgeometryupdate: ((this: HTMLCanvasElement, event: ElementGeometryUpdateEvent) => any) | null
  /** Fires one `paint` event after the next frame. */
  requestPaint(): void
  captureElementImage(element: Element): ElementImage
  /** Tells the page where the canvas drew an element, so the element takes the pointer there. */
  updateElementGeometry(element: Element | ElementImage, options?: UpdateElementGeometryOptions): void
  clearElementGeometry(element: Element | ElementImage): void
  getElementTransform(element: Element): DOMMatrix
  /** The size of an element in pixels of the canvas, as `drawElementImage()` draws it without a size. */
  getElementImageDefaultSize(element: Element | ElementImage): { width: number; height: number }
}

interface OffscreenCanvas {
  updateElementGeometry(element: Element | ElementImage, options?: UpdateElementGeometryOptions): void
  clearElementGeometry(element: Element | ElementImage): void
  getElementImageDefaultSize(element: Element | ElementImage): { width: number; height: number }
}

interface DrawElementImageOptions {
  /** Draws the element without a change of its geometry. */
  preserveElementGeometry?: boolean
}

interface CanvasDrawElementImage {
  /** Draws the last drawing of a drawable element. The source rectangle is in CSS pixels of the element. */
  drawElementImage(element: Element | ElementImage, dx: number, dy: number, options?: DrawElementImageOptions): void
  drawElementImage(element: Element | ElementImage, dx: number, dy: number, dwidth: number, dheight: number, options?: DrawElementImageOptions): void
  drawElementImage(element: Element | ElementImage, sx: number, sy: number, swidth: number, sheight: number, dx: number, dy: number, options?: DrawElementImageOptions): void
  drawElementImage(element: Element | ElementImage, sx: number, sy: number, swidth: number, sheight: number, dx: number, dy: number, dwidth: number, dheight: number, options?: DrawElementImageOptions): void
}

interface CanvasRenderingContext2D extends CanvasDrawElementImage {}
interface OffscreenCanvasRenderingContext2D extends CanvasDrawElementImage {}

interface GPUQueue {
  /** Draws a drawable element of a canvas, or a part of it, as large as `size`. */
  drawElementImageToTexture(
    source: { source: Element | ElementImage; sourceX?: number; sourceY?: number; sourceWidth?: number; sourceHeight?: number },
    destination: { texture: GPUTexture; size?: [number, number] | { width: number; height: number }; premultipliedAlpha?: boolean; [key: string]: any },
  ): void
}

interface HTMLElementEventMap {
  paint: CanvasPaintEvent
  elementgeometryupdate: ElementGeometryUpdateEvent
}

declare module '*?raw' {
  const text: string
  export default text
}

declare module '*?url' {
  const url: string
  export default url
}

declare module '*?worker' {
  const WorkerClass: new (options?: { name?: string }) => Worker
  export default WorkerClass
}

/** The path of a bundled preload script for a `<webview>`. */
declare module '*?guest' {
  const path: string
  export default path
}

declare module '*?sharedworker' {
  const SharedWorkerClass: new (options?: { name?: string }) => SharedWorker
  export default SharedWorkerClass
}

/**
 * In pages, the import also adds the sheet to the page.
 * With `with { type: 'css' }`, the value is a `CSSStyleSheet` that the page does not have until a script adopts it.
 */
declare module '*.css' {
  const css: string
  export default css
}

declare module '*.html' {
  const html: string
  export default html
}

/** Needs `with { type: 'text' }`. */
declare module '*.txt' {
  const text: string
  export default text
}

declare module '*.node' {
  const addon: any
  export default addon
}

declare module '*.png' { const url: string; export default url }
declare module '*.jpg' { const url: string; export default url }
declare module '*.jpeg' { const url: string; export default url }
declare module '*.gif' { const url: string; export default url }
declare module '*.webp' { const url: string; export default url }
declare module '*.avif' { const url: string; export default url }
declare module '*.bmp' { const url: string; export default url }
declare module '*.ico' { const url: string; export default url }
declare module '*.svg' { const url: string; export default url }
declare module '*.ttf' { const url: string; export default url }
declare module '*.otf' { const url: string; export default url }
declare module '*.woff' { const url: string; export default url }
declare module '*.woff2' { const url: string; export default url }
declare module '*.mp4' { const url: string; export default url }
declare module '*.m4v' { const url: string; export default url }
declare module '*.m4a' { const url: string; export default url }
declare module '*.mov' { const url: string; export default url }
declare module '*.webm' { const url: string; export default url }
declare module '*.mkv' { const url: string; export default url }
declare module '*.ogg' { const url: string; export default url }
declare module '*.oga' { const url: string; export default url }
declare module '*.ogv' { const url: string; export default url }
declare module '*.opus' { const url: string; export default url }
declare module '*.mp3' { const url: string; export default url }
declare module '*.wav' { const url: string; export default url }
declare module '*.flac' { const url: string; export default url }
declare module '*.aac' { const url: string; export default url }
declare module '*.wasm' { const url: string; export default url }
declare module '*.glb' { const url: string; export default url }
declare module '*.bcmap' { const url: string; export default url }
declare module '*.pfb' { const url: string; export default url }

declare module 'node:ffi' {
  type FFIType =
    | 'void' | 'bool' | 'char' | 'pointer' | 'ptr' | 'string' | 'str' | 'buffer' | 'arraybuffer' | 'function'
    | 'int8' | 'uint8' | 'int16' | 'uint16' | 'int32' | 'uint32' | 'int64' | 'uint64' | 'float32' | 'float64'
    | 'i8' | 'u8' | 'i16' | 'u16' | 'i32' | 'u32' | 'i64' | 'u64' | 'f32' | 'f64' | 'float' | 'double'

  interface FunctionDefinition {
    arguments?: FFIType[]
    /** Defaults to `void`. */
    return?: FFIType
  }

  /** 64-bit integers and pointers are bigints. */
  type ForeignFunction = ((...args: any[]) => any) & { readonly pointer: bigint }

  class DynamicLibrary implements Disposable {
    /** `null` opens the running process. */
    constructor(path: string | null)
    readonly path: string | null
    readonly functions: Record<string, ForeignFunction>
    readonly symbols: Record<string, bigint>
    close(): void
    getFunction(name: string, definition?: FunctionDefinition): ForeignFunction
    getFunctions(definitions?: Record<string, FunctionDefinition>): Record<string, ForeignFunction>
    getSymbol(name: string): bigint
    getSymbols(): Record<string, bigint>
    registerCallback(definition: FunctionDefinition, fn: (...args: any[]) => any): bigint
    registerCallback(fn: (...args: any[]) => any): bigint
    unregisterCallback(address: bigint): void
    refCallback(address: bigint): void
    unrefCallback(address: bigint): void
    [Symbol.dispose](): void
  }

  const suffix: string
  const types: {
    readonly VOID: 'void'; readonly POINTER: 'pointer'; readonly BUFFER: 'buffer'; readonly ARRAY_BUFFER: 'arraybuffer'; readonly FUNCTION: 'function'
    readonly BOOL: 'bool'; readonly CHAR: 'char'; readonly STRING: 'string'; readonly FLOAT: 'float'; readonly DOUBLE: 'double'
    readonly INT_8: 'int8'; readonly UINT_8: 'uint8'; readonly INT_16: 'int16'; readonly UINT_16: 'uint16'; readonly INT_32: 'int32'; readonly UINT_32: 'uint32'
    readonly INT_64: 'int64'; readonly UINT_64: 'uint64'; readonly FLOAT_32: 'float32'; readonly FLOAT_64: 'float64'
  }

  function dlopen(path: string | null, definitions?: Record<string, FunctionDefinition>): { lib: DynamicLibrary; functions: Record<string, ForeignFunction> } & Disposable
  function dlclose(lib: DynamicLibrary): void
  function dlsym(lib: DynamicLibrary, name: string): bigint
  function getRawPointer(source: ArrayBuffer | ArrayBufferView): bigint
  function toArrayBuffer(address: bigint, size: number, copy?: boolean): ArrayBuffer
  function toBuffer(address: bigint, size: number, copy?: boolean): Uint8Array
  /** Reads a NUL-terminated UTF-8 string. */
  function toString(address: bigint): string
  function exportString(value: string, address: bigint, size: number, encoding?: 'utf8' | 'utf16le' | 'latin1'): void
  function exportBuffer(source: Uint8Array, address: bigint, size: number): void
  function exportArrayBuffer(source: ArrayBuffer, address: bigint, size: number): void
  function exportArrayBufferView(source: ArrayBufferView, address: bigint, size: number): void
  /** Throws, as there is no libuv loop. */
  function getCurrentEventLoop(): never

  function getInt8(address: bigint, offset?: number): number
  function getUint8(address: bigint, offset?: number): number
  function getInt16(address: bigint, offset?: number): number
  function getUint16(address: bigint, offset?: number): number
  function getInt32(address: bigint, offset?: number): number
  function getUint32(address: bigint, offset?: number): number
  function getInt64(address: bigint, offset?: number): bigint
  function getUint64(address: bigint, offset?: number): bigint
  function getFloat32(address: bigint, offset?: number): number
  function getFloat64(address: bigint, offset?: number): number
  function setInt8(address: bigint, offset: number, value: number): void
  function setUint8(address: bigint, offset: number, value: number): void
  function setInt16(address: bigint, offset: number, value: number): void
  function setUint16(address: bigint, offset: number, value: number): void
  function setInt32(address: bigint, offset: number, value: number): void
  function setUint32(address: bigint, offset: number, value: number): void
  function setInt64(address: bigint, offset: number, value: bigint): void
  function setUint64(address: bigint, offset: number, value: bigint): void
  function setFloat32(address: bigint, offset: number, value: number): void
  function setFloat64(address: bigint, offset: number, value: number): void
}
