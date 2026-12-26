// Loads the modules of files on disk, for `import()`, `require()` and `module.registerHooks()` at run time.
globalThis.__omappNodeLoader = ({ Module, fs, path, url: { fileURLToPath, pathToFileURL }, isBuiltin, builtin, bundled }) => {
  const importConditions = ['node', 'import', 'module-sync', 'node-addons'], requireConditions = ['node', 'require', 'module-sync', 'node-addons'];
  const fail = (Type, code, message) => Object.assign(new Type(message), { code });
  const importer = parent => parent === undefined ? '' : ` imported from ${/^file:/.test(parent) ? fileURLToPath(parent) : parent}`;
  const kind = file => { const stat = fs.statSync(file, { throwIfNoEntry: false }); return stat?.isFile() ? 1 : stat?.isDirectory() ? 2 : 0; };
  const manifest = folder => { try { return JSON.parse(fs.readFileSync(path.join(folder, 'package.json'), 'utf8')); } catch (error) { if (error.code === 'ENOENT' || error.code === 'ENOTDIR') return; throw error; } };
  // The nearest package.json of a file and its folder.
  const scope = file => {
    for (let folder = path.dirname(file); path.basename(folder) !== 'node_modules'; folder = path.dirname(folder)) {
      const data = manifest(folder);
      if (data) return { folder, data };
      if (path.dirname(folder) === folder) break;
    }
  };
  // A target of `exports` or `imports`: a string, conditions or a list of them.
  const pick = (target, star, conditions) => {
    if (typeof target === 'string') return target.replaceAll('*', () => star);
    if (Array.isArray(target)) { for (const item of target) { const found = pick(item, star, conditions); if (found) return found; } return null; }
    if (target) for (const key of Object.keys(target)) if (key === 'default' || conditions.includes(key)) { const found = pick(target[key], star, conditions); if (found !== undefined) return found; }
    return target === null ? null : undefined;
  };
  const match = (table, key, conditions) => {
    if (Object.hasOwn(table, key) && !key.includes('*')) return pick(table[key], '', conditions);
    let best, star;
    for (const name of Object.keys(table)) {
      const [before, after] = name.split('*');
      if (after === undefined || !key.startsWith(before) || !key.endsWith(after) || key.length < name.length || best && before.length <= best.indexOf('*')) continue;
      best = name; star = key.slice(before.length, key.length - after.length);
    }
    return best && pick(table[best], star, conditions);
  };
  const extensions = file => ['', '.js', '.json', '.node'].map(extension => file + extension).find(file => kind(file) === 1);
  const folderMain = folder => { const main = manifest(folder)?.main; return main && (extensions(path.join(folder, main)) ?? extensions(path.join(folder, main, 'index'))) || extensions(path.join(folder, 'index')); };
  const fromPackage = (specifier, from, conditions, find, parentURL) => {
    const own = scope(from);
    if (specifier[0] === '#') {
      const target = own?.data.imports && match(own.data.imports, specifier, conditions);
      if (!target) throw fail(TypeError, 'ERR_PACKAGE_IMPORT_NOT_DEFINED', `Package import specifier "${specifier}" is not defined${own ? ` in package ${path.join(own.folder, 'package.json')}` : ''}${importer(parentURL)}`);
      return target.startsWith('./') ? path.join(own.folder, target) : isBuiltin(target) ? target : fromPackage(target, path.join(own.folder, 'package.json'), conditions, find, parentURL);
    }
    const name = specifier.split('/', specifier[0] === '@' ? 2 : 1).join('/'), sub = '.' + specifier.slice(name.length);
    for (const folder of [...own?.data.name === name && own.data.exports ? [own.folder] : [], ...Module._nodeModulePaths(path.dirname(from)).map(folder => path.join(folder, name))]) {
      if (kind(folder) !== 2) continue;
      const { exports } = manifest(folder) ?? {};
      if (exports === undefined || exports === null) { const found = find(sub === '.' ? folder : path.join(folder, sub), sub === '.'); if (found) return found; continue; }
      const table = typeof exports === 'string' || Array.isArray(exports) || !Object.keys(exports)[0]?.startsWith('.') ? { '.': exports } : exports;
      const target = match(table, sub, conditions);
      if (!target) throw fail(Error, 'ERR_PACKAGE_PATH_NOT_EXPORTED', `${sub === '.' ? 'No "exports" main defined' : `Package subpath '${sub}' is not defined by "exports"`} in ${path.join(folder, 'package.json')}${importer(parentURL)}`);
      return path.join(folder, target);
    }
  };
  const formats = { '.mjs': 'module', '.cjs': 'commonjs', '.json': 'json', '.node': 'addon' };
  const formatOf = file => path.extname(file) === '.js' ? { module: 'module', commonjs: 'commonjs' }[scope(file)?.data.type] ?? null : formats[path.extname(file)];
  const resolved = (file, query = '') => { const format = formatOf(file); return { url: pathToFileURL(file).href + query, ...format !== undefined && { format } }; };
  const resolveImport = (specifier, { parentURL, conditions = importConditions }) => {
    if (isBuiltin(specifier)) return { url: 'node:' + specifier.replace(/^node:/, ''), format: 'builtin' };
    const relative = /^(?:\.{0,2}\/|\.{1,2}$)/.test(specifier), url = relative ? URL.parse(specifier, parentURL) : URL.parse(specifier);
    if (url && url.protocol !== 'file:') return { url: url.href };
    if (!url && relative) throw fail(TypeError, 'ERR_UNSUPPORTED_RESOLVE_REQUEST', `Failed to resolve module specifier "${specifier}" from "${parentURL}"`);
    if (!url && !/^file:/.test(parentURL)) throw fail(Error, 'ERR_MODULE_NOT_FOUND', `Cannot find package '${specifier}'${importer(parentURL)}`);
    const file = url ? fileURLToPath(url) : fromPackage(specifier, fileURLToPath(parentURL), conditions, (file, main) => main ? folderMain(file) : file, parentURL);
    if (file === undefined) throw fail(Error, 'ERR_MODULE_NOT_FOUND', `Cannot find package '${specifier}'${importer(parentURL)}`);
    if (isBuiltin(file)) return { url: 'node:' + file.replace(/^node:/, ''), format: 'builtin' };
    if (bundled(file)) return { url: pathToFileURL(file).href, format: 'commonjs' };
    const type = kind(file);
    if (type === 2) throw fail(Error, 'ERR_UNSUPPORTED_DIR_IMPORT', `Directory import '${file}' is not supported resolving ES modules${importer(parentURL)}`);
    if (!type) throw Object.assign(fail(Error, 'ERR_MODULE_NOT_FOUND', `Cannot find module '${file}'${importer(parentURL)}`), { url: pathToFileURL(file).href });
    return resolved(fs.realpathSync(file), url ? url.search + url.hash : '');
  };
  const resolveRequire = (specifier, { parentURL, conditions = requireConditions }) => {
    if (isBuiltin(specifier)) return { url: 'node:' + specifier.replace(/^node:/, ''), format: 'builtin' };
    const from = parentURL && fileURLToPath(parentURL), any = file => extensions(file) ?? (kind(file) === 2 ? folderMain(file) : undefined);
    const file = /^file:/.test(specifier) ? any(fileURLToPath(specifier)) : /^\.{1,2}(?:[\\/]|$)/.test(specifier) || path.isAbsolute(specifier) ? any(path.resolve(from ? path.dirname(from) : '', specifier)) : from && fromPackage(specifier, from, conditions, any, parentURL);
    if (!file) throw fail(Error, 'MODULE_NOT_FOUND', `Cannot find module '${specifier}'${from ? `\nRequire stack:\n- ${from}` : ''}`);
    return isBuiltin(file) ? { url: 'node:' + file.replace(/^node:/, ''), format: 'builtin' } : resolved(fs.realpathSync(file));
  };
  const defaultLoad = (url, { format }) => {
    if (/^node:/.test(url)) return { format: 'builtin', source: null };
    const file = fileURLToPath(url);
    if (bundled(file)) return { format: 'commonjs', source: null };
    format ??= formatOf(file);
    if (format === undefined) {
      if (path.extname(file)) throw fail(TypeError, 'ERR_UNKNOWN_FILE_EXTENSION', `Unknown file extension "${path.extname(file)}" for ${file}`);
      format = null;
    }
    const source = format === 'addon' ? null : fs.readFileSync(file);
    return { format: format ?? (scan(String(source)).module ? 'module' : 'commonjs'), source };
  };

  // The last hooks run first. Each one can call the hook before it, and the first one calls the loader itself.
  const hooks = [];
  const chain = (name, last, input, context) => {
    const next = (index, input, context) => {
      while (index >= 0 && !hooks[index][name]) index--;
      if (index < 0) return last(input, context);
      const result = hooks[index][name](input, context, (value = input, change) => next(index - 1, value, { ...context, ...change }));
      if (Object(result) !== result) throw fail(TypeError, 'ERR_INVALID_RETURN_VALUE', `Expected an object to be returned from the "${name}" hook but got ${result === null ? 'null' : typeof result}.`);
      return result;
    };
    return next(hooks.length - 1, input, context);
  };
  // The formats and the import attributes of the URLs that the resolve hooks gave.
  const known = new Map();
  const resolve = (specifier, parentURL, importAttributes = {}) => {
    const { url, format } = chain('resolve', resolveImport, specifier, { parentURL, importAttributes, conditions: importConditions });
    known.set(url, { format, importAttributes });
    return url;
  };

  // Finds the module syntax of a script: `module` tells whether it has some, and `edits` has the positions of the
  // specifiers and of the `import` words of `import()`.
  const gap = String.raw`(?:\s|\/\*[^]*?\*\/|\/\/.*)*`, braces = String.raw`\{(?:\/\*[^]*?\*\/|\/\/.*|"[^"\n]*"|'[^'\n]*'|[^}"'/])*\}`, string = String.raw`("(?:[^"\\\n]|\\[^])*"|'(?:[^'\\\n]|\\[^])*')`;
  const importFrom = new RegExp(`import(?![\\w$])${gap}(?:(?:${braces}|\\/\\*[^]*?\\*\\/|\\/\\/.*|[^"'(){}=;:./])+?(?<![\\w$])from${gap})?${string}`, 'yd');
  const exportFrom = new RegExp(`export${gap}(?:\\*(?:${gap}as${gap}(?:[\\w$\\u0080-\\uffff]+|${string}))?|${braces})${gap}from${gap}${string}`, 'yd');
  const word = /[\w$\u0080-\uffff\\]+/y, regex = /\/(?![*/])(?:[^\\/[\n]|\\.|\[(?:[^\]\\\n]|\\.)*\])+\/[a-z]*/y, blank = new RegExp(gap, 'y');
  const at = (pattern, source, index) => { pattern.lastIndex = index; return pattern.exec(source); };
  // After these words, `/` starts a regular expression.
  const operators = new Set(['return', 'typeof', 'instanceof', 'in', 'of', 'new', 'delete', 'void', 'throw', 'case', 'do', 'else', 'yield', 'await', 'default', 'extends']);
  const scan = source => {
    source = source.replace(/^#!/, '//');
    const edits = [], stack = [];
    let module = false, value = false, last = '', i = 0;
    const text = () => {
      for (; i < source.length; i++) {
        if (source[i] === '\\') i++;
        else if (source[i] === '`') { i++; value = true; last = '`'; return; }
        else if (source[i] === '$' && source[i + 1] === '{') { i += 2; stack.push({ template: true }); value = false; last = '{'; return; }
      }
    };
    while (i < source.length) {
      const c = source[i];
      if (c <= ' ' || c === '\u2028' || c === '\u2029' || c === '\ufeff' || c === '\u00a0') { i++; continue; }
      if (c === '/' && (source[i + 1] === '/' || source[i + 1] === '*')) { i = at(blank, source, i)[0].length + i; continue; }
      if (c === '"' || c === "'") { for (i++; i < source.length && source[i] !== c; i++) if (source[i] === '\\') i++; i++; value = true; last = c; continue; }
      if (c === '`') { i++; text(); continue; }
      if (c === '/' && !value) { const found = at(regex, source, i); if (found) { i += found[0].length; value = true; last = '/'; continue; } }
      const name = at(word, source, i)?.[0];
      if (name) {
        const property = last === '.' && source.slice(i - 3, i) !== '...';
        if (!property && (name === 'import' || name === 'export')) {
          const next = source[i + name.length + at(blank, source, i + name.length)[0].length], from = at(name === 'import' ? importFrom : exportFrom, source, i);
          if (name === 'import' && next === '(') stack.importAt = i;
          else if (from) {
            const [start, end] = from.indices.at(-1);
            module = true;
            edits.push({ start, end, specifier: from.at(-1), attributes: /^\s*with\s*\{\s*(?:type|["']type["'])\s*:\s*["'](\w+)["']/.exec(source.slice(end, end + 200))?.[1] });
            i = end; value = true; last = '"';
            continue;
          } else if (next !== ':' && next !== '(' && next !== ',' && next !== '}' && next !== '=') module = true;
        }
        i += name.length; value = property || !operators.has(name); last = name;
        continue;
      }
      if (c === '(') { stack.push({ control: /^(?:if|while|for|with)$/.test(last), importAt: stack.importAt }); stack.importAt = undefined; value = false; }
      else if (c === '{' || c === '[') { stack.push({}); value = false; }
      else if (c === ')' || c === ']' || c === '}') {
        const open = stack.pop();
        if (open?.template) { i++; text(); continue; }
        // `import(x) {` is a method with that name.
        if (open?.importAt !== undefined && source[i + 1 + at(blank, source, i + 1)[0].length] !== '{') edits.push({ start: open.importAt, end: open.importAt + 6 });
        value = c === ']' || c === ')' && !open?.control;
      } else if ((c === '+' || c === '-') && source[i + 1] === c) i++;
      else value = false;
      last = c; i++;
    }
    return { module, edits: edits.sort((a, b) => a.start - b.start) };
  };

  const helpers = Symbol.for('omapp.module'), onDisk = url => /^(?:file|node):/.test(url);
  Object.defineProperty(Module, helpers, { value: {
    meta(meta) {
      const parent = meta.url;
      if (/^file:/.test(parent)) { meta.filename = fileURLToPath(parent); meta.dirname = path.dirname(meta.filename); }
      meta.resolve = specifier => resolve(String(specifier), parent);
      return async (specifier, options) => { const url = resolve(`${specifier}`, parent, options?.with); return options === undefined || onDisk(url) ? import(url) : import(url, options); };
    },
    value: url => values.get(url),
  } });
  const values = new Map();
  // The ES module that the engine compiles for a URL.
  const toModule = url => {
    if (!known.has(url)) resolve(url);
    const { format, source } = chain('load', defaultLoad, url, { ...known.get(url), conditions: importConditions });
    const code = source === undefined || source === null ? '' : typeof source === 'string' ? source : new TextDecoder().decode(source);
    if (format === 'module') {
      let output = `const $omappImport=process.getBuiltinModule("node:module")[Symbol.for("omapp.module")].meta(import.meta);`, position = 0;
      const text = code.replace(/^#!/, '//');
      for (const { start, end, specifier, attributes } of scan(code).edits) {
        const target = specifier && resolve((0, eval)(specifier), url, attributes ? { type: attributes } : {});
        output += text.slice(position, start) + (target ? JSON.stringify(target) : '$omappImport');
        position = end;
        // This loader makes a script of each file, so the engine must not parse it as JSON.
        if (attributes && onDisk(target)) position += /^\s*with\s*\{[^}]*\}/.exec(text.slice(end))[0].length;
      }
      return output + text.slice(position);
    }
    let value;
    if (format === 'builtin') value = builtin(url.slice(5));
    else if (format === 'json') value = JSON.parse(code.replace(/^\uFEFF/, ''));
    else if (format === 'commonjs' || format === 'addon') value = requireFile(fileURLToPath(url), undefined, format, source);
    else throw fail(TypeError, 'ERR_UNKNOWN_MODULE_FORMAT', `Unknown module format: ${format} for URL ${url}`);
    values.set(url, value);
    // As in Node.js, `default` is `module.exports`, and the other exports are its properties.
    const names = format === 'json' || value === null || typeof value !== 'object' && typeof value !== 'function' ? [] : Object.keys(value).filter(name => name !== 'default' && name.isWellFormed());
    return `const value=process.getBuiltinModule("node:module")[Symbol.for("omapp.module")].value(${JSON.stringify(url)});export default value;${names.map((name, index) => `const _${index}=value[${JSON.stringify(name)}];`).join('')}export{${names.map((name, index) => `_${index} as ${JSON.stringify(name)}`)}};`;
  };
  const requireFile = (filename, parent, format, source, main) => {
    if (Module._cache[filename]) return Module._cache[filename].exports;
    if (bundled(filename)) return Module._load(filename, null, false);
    if (!format) ({ format, source } = chain('load', defaultLoad, pathToFileURL(filename).href, { format: formatOf(filename), importAttributes: {}, conditions: requireConditions }));
    if (format === 'module') throw fail(Error, 'ERR_REQUIRE_ESM', `require() of ES Module ${filename} is not supported. Use import() instead`);
    const module = Module._cache[filename] = new Module(filename, parent);
    if (main) { process.mainModule = module; module.id = '.'; }
    try {
      // A custom `Module._extensions` function reads the file itself.
      if (format === 'commonjs' && hooks.length && source !== null && source !== undefined) {
        module.filename = filename; module.paths = Module._nodeModulePaths(path.dirname(filename));
        module._compile(typeof source === 'string' ? source : new TextDecoder().decode(source), filename);
        module.loaded = true;
      } else module.load(filename);
    } catch (error) { delete Module._cache[filename]; throw error; }
    return module.exports;
  };
  return {
    toModule,
    requireFile,
    // Runs the script of the command line.
    runMain(file) {
      file = fileURLToPath(chain('resolve', resolveRequire, path.resolve(file), { parentURL: undefined, importAttributes: undefined, conditions: importConditions }).url);
      process.argv[1] = file;
      const url = pathToFileURL(file).href, { format, source } = chain('load', defaultLoad, url, { format: formatOf(file), importAttributes: {}, conditions: importConditions });
      if (format === 'module') import(url);
      else requireFile(file, null, format, source, true);
    },
    // The file, or the name of the built-in module, that `require()` loads.
    resolveRequire(request, parent) {
      const { url } = chain('resolve', resolveRequire, request, { parentURL: parent?.filename ? pathToFileURL(parent.filename).href : undefined, importAttributes: undefined, conditions: requireConditions });
      return /^file:/.test(url) ? fileURLToPath(url) : url;
    },
    registerHooks({ resolve, load } = {}) {
      for (const [name, hook] of [['resolve', resolve], ['load', load]]) if (hook !== undefined && typeof hook !== 'function') throw fail(TypeError, 'ERR_INVALID_ARG_TYPE', `The "hooks.${name}" property must be of type function. Received ${hook === null ? 'null' : typeof hook}`);
      const entry = { resolve, load };
      hooks.push(entry);
      return { deregister() { const index = hooks.indexOf(entry); if (index >= 0) hooks.splice(index, 1); } };
    },
  };
};
