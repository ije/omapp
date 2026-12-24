globalThis.__omappPty = (call, each, EventEmitter) => {
  const sessions = new Map();
  const size = (cols, rows) => { if (!(cols > 0 && rows > 0 && cols < Infinity && rows < Infinity)) throw new Error('resizing must be done using positive cols and rows'); };
  class Terminal extends EventEmitter {
    #id; #file; #data; #paused = false;
    constructor(file = 'sh', args = [], options = {}) {
      super();
      if (typeof args === 'string') throw new Error('args as a string is not supported on unix.');
      const { cols = 80, rows = 24, encoding = 'utf8', handleFlowControl = false, flowControlPause = '\x13', flowControlResume = '\x11' } = options ?? {}, source = options?.env ?? process.env, env = {};
      size(cols, rows);
      // Like node-pty, a terminal starts where the app is now, with the environment it has now.
      const cwd = options?.cwd ?? process.cwd();
      for (const [name, value] of Object.entries(source)) if (value !== undefined) env[name] = String(value);
      if (source === process.env) for (const name of ['TMUX', 'TMUX_PANE', 'STY', 'WINDOW', 'WINDOWID', 'TERMCAP', 'COLUMNS', 'LINES']) delete env[name];
      env.PWD = cwd;
      env.TERM = options?.name || env.TERM || 'xterm';
      const { id, pid, fd, pty } = call('pty.spawn', file, args.map(String), { cols, rows, cwd, env, raw: encoding !== 'utf8' });
      this.#id = id;
      this.#file = file;
      this.#data = data => {
        if (this.destroyed) return;
        if (typeof data !== 'string') { data = Buffer.from(data.buffer, data.byteOffset, data.byteLength); if (encoding !== null) data = data.toString(encoding); }
        this.emit('data', data);
      };
      Object.assign(this, { pid, fd, ptsName: pty, cols, rows, handleFlowControl, flowControlPause, flowControlResume, destroyed: false });
      sessions.set(id, this);
      this.context = each.context();
    }
    get process() { return this.fd < 0 ? this.#file : call('pty.process', this.#id) || this.#file; }
    get idle() { return this.#paused && this.fd < 0; }
    onData = fn => { this.on('data', fn); return { dispose: () => { this.off('data', fn); } }; };
    onExit = fn => { const listener = (exitCode, signal) => fn({ exitCode, signal }); this.on('exit', listener); return { dispose: () => { this.off('exit', listener); } }; };
    write(data) {
      if (this.handleFlowControl) { if (data === this.flowControlPause) return this.pause(); if (data === this.flowControlResume) return this.resume(); }
      if (this.fd >= 0) call('pty.write', this.#id, data);
    }
    resize(cols, rows, pixels) {
      size(cols, rows);
      if (this.fd < 0) return;
      call('pty.resize', this.#id, cols, rows, pixels?.width ?? 0, pixels?.height ?? 0);
      this.cols = cols;
      this.rows = rows;
    }
    getForegroundProcessGroup() { return this.fd < 0 ? null : call('pty.group', this.#id); }
    clear() {}
    pause() { if (!this.#paused) { this.#paused = true; if (sessions.has(this.#id)) call('pty.pause', this.#id, true); } }
    resume() { if (this.#paused) { this.#paused = false; if (sessions.has(this.#id)) call('pty.pause', this.#id, false); } }
    kill(signal = 'SIGHUP') { if (this.fd >= 0) call('pty.kill', this.#id, signal); }
    destroy() { if (this.destroyed) return; this.kill(); this.destroyed = true; this.resume(); }
    _event({ type, data, exitCode, signal }) {
      if (type === 'data') this.#data(data);
      else if (type === 'close') sessions.delete(this.#id);
      else { this.fd = -1; try { this.emit('close'); } finally { this.emit('exit', exitCode, signal); } }
    }
  }
  const spawn = (file, args, options) => new Terminal(file, args, options);
  const poll = () => { if (sessions.size) each(call('pty.poll'), event => sessions.get(event.id)?._event(event), event => sessions.get(event.id)?.context); };
  // The output of a terminal that ended while paused waits for resume(), but does not keep the process alive.
  poll.pending = () => { for (const terminal of sessions.values()) if (!terminal.idle) return true; return false; };
  return { api: { spawn, fork: spawn, createTerminal: spawn }, poll };
};
