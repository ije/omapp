'use strict';
(() => {
  if (typeof WebAssembly === 'undefined') return;
  const { compile, instantiate } = WebAssembly;
  const responseBytes = async source => {
    const response = await source;
    if (!(response instanceof Response)) throw new TypeError('Expected a Response');
    if (!/^[\t ]*application\/wasm[\t ]*$/i.test(response.headers.get('content-type'))) throw new TypeError('Expected application/wasm');
    if (!response.ok || !['default', 'basic', 'cors'].includes(response.type)) throw new TypeError('Invalid WebAssembly response');
    return response.arrayBuffer();
  };
  // These read the whole response first.
  Object.assign(WebAssembly, {
    // The engine reads the imports at once. The standard reads them after the module is compiled.
    async instantiate(source, imports = undefined, options = undefined) {
      if (imports !== undefined && Object(imports) !== imports) throw new TypeError('WebAssembly.instantiate(): Argument 1 must be an object');
      const compiled = source instanceof WebAssembly.Module, module = compiled ? source : await compile(source, options);
      const instance = await Promise.resolve().then(() => instantiate(module, imports));
      return compiled ? instance : { module, instance };
    },
    async compileStreaming(source, options = undefined) { return compile(await responseBytes(source), options); },
    async instantiateStreaming(source, imports = undefined, options = undefined) { return WebAssembly.instantiate(await responseBytes(source), imports, options); },
  });
})();
