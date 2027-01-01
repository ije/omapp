use omapp_runtime::{
  dom::Document, engine::LightJs, engine::Role, host::Host, host::context::JsContext, render::Page,
};
use std::{
  cell::RefCell,
  rc::Rc,
  sync::Arc,
  time::{Duration, Instant},
};

#[test]
fn canvas_identity_and_webgl_errors() {
  omapp_runtime::host::context::expose_hooks();
  let host = Rc::new(RefCell::new(Host::default()));
  host.borrow().store.borrow_mut().pages.insert(
    1,
    Page {
      doc: Document::parse("<html><body><canvas id='parsed'></canvas></body></html>"),
      dirty: false,
      ..Default::default()
    },
  );
  let engine = JsContext::new(LightJs::load().unwrap(), host, Role::Renderer(1)).unwrap();
  engine.eval(r#"
        const parsed = document.getElementById('parsed');
        const canvas = document.createElementNS('http://www.w3.org/1999/xhtml', 'canvas');
        document.body.appendChild(canvas);
        if (!(parsed instanceof HTMLCanvasElement) || !(canvas instanceof HTMLCanvasElement)) throw Error('Canvas wrapper missing');
        if (canvas.width !== 300 || canvas.height !== 150) throw Error('Invalid canvas defaults');
        canvas.width = 64; canvas.height = 32; canvas.style.width = '128px';
        if (canvas.width !== 64 || canvas.height !== 32) throw Error('Canvas sizing failed');
        if (canvas.getContext('webgpu') !== canvas.getContext('webgpu')) throw Error('Context identity changed');
        // As in browsers without WebGL, the context is null, so pages can fall back.
        for (const type of ['webgl', 'webgl2', 'experimental-webgl', 'experimental-webgl2']) {
            if (canvas.getContext(type) !== null) throw Error(type + ' was accepted');
        }
        let unconfigured = false;
        try { canvas.getContext('webgpu').getCurrentTexture(); } catch { unconfigured = true; }
        if (!unconfigured || canvas.getContext('unknown') !== null) throw Error('Invalid context handling');
        if (typeof __omappGPU !== 'undefined' || typeof __omappNative !== 'undefined' || typeof process !== 'undefined') throw Error('Host bridge leaked');
        let delta = 0, released = false;
        canvas.addEventListener('pointerdown', e => canvas.setPointerCapture(e.pointerId));
        canvas.addEventListener('pointermove', e => { if (e.target !== canvas) throw Error('Capture target changed'); delta = e.clientX; });
        canvas.addEventListener('lostpointercapture', () => { released = true; });
        __omappDispatch('pointerdown', [canvas._id], { pointerId: 1, clientX: 10, buttons: 1 });
        __omappDispatch('pointermove', [], { pointerId: 1, clientX: 200, buttons: 1 });
        if (delta !== 200 || !canvas.hasPointerCapture(1)) throw Error('Pointer capture failed');
        __omappDispatch('pointerup', [], { pointerId: 1, buttons: 0 });
        if (!released || canvas.hasPointerCapture(1)) throw Error('Pointer capture was not released');
        if (__omappDispatch('pointermove', [], { pointerId: 1, clientX: 300, buttons: 0 }) !== false) throw Error('Released pointer was still captured');
    "#, "canvas-test").unwrap();
}

fn page(html: &str) -> Option<(Rc<RefCell<Host>>, JsContext)> {
  page_on(html, true)
}

fn page_on(html: &str, virtual_gpu: bool) -> Option<(Rc<RefCell<Host>>, JsContext)> {
  let host = Rc::new(RefCell::new(Host::default()));
  host.borrow().store.borrow_mut().pages.insert(
    1,
    Page {
      doc: Document::parse(html),
      dirty: false,
      ..Default::default()
    },
  );
  let engine = JsContext::new(LightJs::load().unwrap(), host.clone(), Role::Renderer(1)).unwrap();
  // Without a GPU adapter, the test is skipped.
  let gpu = host
    .borrow()
    .store
    .borrow_mut()
    .graphics
    .entry(1)
    .or_default()
    .call("adapter", b"[{}]");
  let gpu = gpu.unwrap();
  if gpu.is_null() {
    eprintln!("Skipped: no GPU adapter");
    return None;
  }
  // The VirtIO GPU of a virtual machine reads back wrong pixels. Chrome gives no adapter on it.
  if !virtual_gpu
    && gpu["info"]["description"]
      .as_str()
      .is_some_and(|name| name.contains("VirtIO"))
  {
    eprintln!("Skipped: virtual GPU");
    return None;
  }
  Some((host, engine))
}

fn wait(engine: &JsContext, ready: &str) -> String {
  for _ in 0..5000 {
    let value = engine.eval(ready, "gpu-test").unwrap();
    if value != "pending" {
      return value;
    }
    engine.tick().unwrap();
    std::thread::sleep(Duration::from_millis(1));
  }
  panic!("GPU work did not finish: {ready}");
}

fn present(host: &RefCell<Host>, node: usize) -> Arc<renderer::RenderImage> {
  for _ in 0..5000 {
    if let Some(image) = host
      .borrow()
      .store
      .borrow_mut()
      .graphics
      .get_mut(&1)
      .unwrap()
      .image(node, 100)
      .unwrap()
    {
      return image;
    }
    std::thread::sleep(Duration::from_millis(1));
  }
  panic!("Canvas was not presented");
}

#[test]
fn bitmaps_upload_and_offscreen_canvases_draw() {
  let (wake, woken) = std::sync::mpsc::channel();
  omapp_runtime::engine::Waker::install(move || {
    let _ = wake.send(());
  });
  let Some((host, engine)) = page_on(
    "<html><body><canvas id='shown' width='4' height='4'></canvas></body></html>",
    false,
  ) else {
    return;
  };
  engine.eval(r#"
        globalThis.result = 'pending';
        const same = (actual, expected, name) => { actual = JSON.stringify(actual); expected = JSON.stringify(expected); if (actual !== expected) throw Error(name + ': ' + actual + ' is not ' + expected); };
        const clear = (context, device, color) => {
          const encoder = device.createCommandEncoder();
          encoder.beginRenderPass({ colorAttachments: [{ view: context.getCurrentTexture().createView(), loadOp: 'clear', storeOp: 'store', clearValue: color }] }).end();
          device.queue.submit([encoder.finish()]);
        };
        (async () => {
          const device = await (await navigator.gpu.requestAdapter()).requestDevice();
          const data = new ImageData(new Uint8ClampedArray([255,0,0,255, 0,255,0,255, 0,0,255,255, 255,255,255,128]), 2, 2);
          const read = async (texture, bytesPerRow) => {
            const buffer = device.createBuffer({ size: 256 * 2, usage: GPUBufferUsage.COPY_DST | GPUBufferUsage.MAP_READ });
            const encoder = device.createCommandEncoder();
            encoder.copyTextureToBuffer({ texture }, { buffer, bytesPerRow: 256 }, [2, 2]);
            device.queue.submit([encoder.finish()]);
            await buffer.mapAsync(GPUMapMode.READ);
            const bytes = new Uint8Array(buffer.getMappedRange());
            return [...bytes.subarray(0, 8), ...bytes.subarray(256, 264)];
          };
          for (const [format, expected] of [
            ['rgba8unorm', [255,0,0,255, 0,255,0,255, 0,0,255,255, 255,255,255,128]],
            ['bgra8unorm', [0,0,255,255, 0,255,0,255, 255,0,0,255, 255,255,255,128]],
          ]) {
            const texture = device.createTexture({ size: [2, 2], format, usage: GPUTextureUsage.COPY_DST | GPUTextureUsage.COPY_SRC | GPUTextureUsage.RENDER_ATTACHMENT });
            device.queue.copyExternalImageToTexture({ source: await createImageBitmap(data) }, { texture }, [2, 2]);
            same(await read(texture), expected, format);
          }
          const flipped = device.createTexture({ size: [2, 2], format: 'rgba8unorm', usage: GPUTextureUsage.COPY_DST | GPUTextureUsage.COPY_SRC | GPUTextureUsage.RENDER_ATTACHMENT });
          device.queue.copyExternalImageToTexture({ source: data, flipY: true }, { texture: flipped, premultipliedAlpha: true }, { width: 2, height: 2 });
          same(await read(flipped), [0,0,255,255, 128,128,128,128, 255,0,0,255, 0,255,0,255], 'flip and premultiply');
          let rejected = false;
          try { device.queue.copyExternalImageToTexture({ source: data }, { texture: device.createTexture({ size: [2, 2], format: 'r8unorm', usage: GPUTextureUsage.COPY_DST | GPUTextureUsage.RENDER_ATTACHMENT }) }, [2, 2]); } catch (error) { rejected = error instanceof TypeError; }
          same(rejected, true, 'other formats');

          const canvas = new OffscreenCanvas(2, 2), context = canvas.getContext('webgpu');
          same(context instanceof GPUCanvasContext && context.canvas === canvas, true, 'context');
          context.configure({ device, format: 'bgra8unorm', alphaMode: 'premultiplied' });
          clear(context, device, [1, 0, 0, 1]);
          const bitmap = canvas.transferToImageBitmap();
          const pixel = source => { const reader = new OffscreenCanvas(2, 2), reading = reader.getContext('2d'); reading.drawImage(source, 0, 0); return [...reading.getImageData(1, 1, 1, 1).data]; };
          same(pixel(bitmap), [255, 0, 0, 255], 'WebGPU bitmap');
          clear(context, device, [0, 1, 0, 1]);
          same(pixel(canvas), [0, 255, 0, 255], 'drawImage of a WebGPU canvas');
          same((await canvas.convertToBlob()).type, 'image/png', 'WebGPU blob');
          const element = document.createElement('canvas'); element.width = element.height = 2;
          const own = element.getContext('webgpu'); own.configure({ device, format: 'rgba8unorm', alphaMode: 'premultiplied' });
          clear(own, device, [0, 0, 1, 1]);
          same(pixel(element), [0, 0, 255, 255], 'drawImage of a WebGPU element');

          const shown = document.getElementById('shown'), offscreen = shown.transferControlToOffscreen();
          const worker = new Worker('data:text/javascript,' + encodeURIComponent(`onmessage = async ({ data }) => {
            const device = await (await navigator.gpu.requestAdapter()).requestDevice();
            const context = data.getContext('webgpu'); context.configure({ device, format: navigator.gpu.getPreferredCanvasFormat(), alphaMode: 'premultiplied' });
            const encoder = device.createCommandEncoder();
            encoder.beginRenderPass({ colorAttachments: [{ view: context.getCurrentTexture().createView(), loadOp: 'clear', storeOp: 'store', clearValue: [1, 1, 0, 1] }] }).end();
            device.queue.submit([encoder.finish()]);
          };`));
          worker.onerror = event => { result = 'worker: ' + event.message; };
          worker.postMessage(offscreen, [offscreen]);
          const reader = new OffscreenCanvas(4, 4), reading = reader.getContext('2d');
          for (let i = 0; i < 5000; i++) {
            reading.clearRect(0, 0, 4, 4); reading.drawImage(shown, 0, 0);
            if (reading.getImageData(3, 3, 1, 1).data[3]) break;
            await new Promise(resolve => setTimeout(resolve, 2));
          }
          same([...reading.getImageData(3, 3, 1, 1).data], [255, 255, 0, 255], 'WebGPU in a worker');
          await worker.terminate();
        })().then(() => { if (result === 'pending') result = 'ok'; }, error => { result = error + '\n' + error.stack; });
    "#, "gpu-test").unwrap();
  let started = Instant::now();
  loop {
    let value = engine.eval("result", "gpu-test").unwrap();
    if value != "pending" {
      assert_eq!(value, "ok");
      break;
    }
    let _ = woken.recv_timeout(Duration::from_millis(2));
    engine.tick().unwrap();
    assert!(
      started.elapsed() < Duration::from_secs(30),
      "GPU work did not finish"
    );
  }
  drop(host);
}

#[test]
fn a_null_bind_group_clears_its_slot() {
  let Some((_host, engine)) =
    page("<html><body><canvas id='canvas' width='4' height='4'></canvas></body></html>")
  else {
    return;
  };
  engine
    .eval(
      r#"(async () => {
  const device = await (await navigator.gpu.requestAdapter()).requestDevice();
  const context = document.getElementById('canvas').getContext('webgpu');
  device.pushErrorScope('validation');
  context.configure({ device, format: 'bgra8unorm' });
  const encoder = device.createCommandEncoder();
  const view = context.getCurrentTexture().createView();
  const passes = [encoder.beginRenderPass({ colorAttachments: [{ view, loadOp: 'clear', storeOp: 'store' }] })];
  passes[0].setBindGroup(1, null); passes[0].end();
  passes.push(encoder.beginComputePass());
  passes[1].setBindGroup(1, null); passes[1].end();
  device.queue.submit([encoder.finish()]);
  const error = await device.popErrorScope();
  globalThis.gpuTestResult = error ? error.message : 'ok';
})().catch(error => { globalThis.gpuTestResult = String(error); })"#,
      "gpu-test",
    )
    .unwrap();
  assert_eq!(wait(&engine, "globalThis.gpuTestResult ?? 'pending'"), "ok");
}

#[test]
fn canvas_textures_take_the_view_formats_of_the_context() {
  let Some((_host, engine)) =
    page("<html><body><canvas id='canvas' width='4' height='4'></canvas></body></html>")
  else {
    return;
  };
  engine
    .eval(
      r#"(async () => {
  const device = await (await navigator.gpu.requestAdapter()).requestDevice();
  const context = document.getElementById('canvas').getContext('webgpu');
  device.pushErrorScope('validation');
  context.configure({ device, format: 'bgra8unorm', viewFormats: ['bgra8unorm-srgb'] });
  context.getCurrentTexture().createView({ format: 'bgra8unorm-srgb' });
  const error = await device.popErrorScope();
  globalThis.gpuTestResult = error ? error.message : 'ok';
})().catch(error => { globalThis.gpuTestResult = String(error); })"#,
      "gpu-test",
    )
    .unwrap();
  assert_eq!(wait(&engine, "globalThis.gpuTestResult ?? 'pending'"), "ok");
}

#[test]
fn renders_pixels_and_runs_compute() {
  let Some((host, engine)) =
    page("<html><body><canvas id='canvas' width='64' height='64'></canvas></body></html>")
  else {
    return;
  };
  engine.eval(include_str!("webgpu.js"), "gpu-test").unwrap();
  assert_eq!(wait(&engine, "globalThis.gpuTestResult ?? 'pending'"), "ok");
  let broken: usize = engine
    .eval("brokenCanvas", "gpu-test")
    .unwrap()
    .parse()
    .unwrap();
  assert!(
    host
      .borrow()
      .store
      .borrow_mut()
      .graphics
      .get_mut(&1)
      .unwrap()
      .image(broken, 0)
      .unwrap()
      .is_none()
  );
  let node = host.borrow().store.borrow().pages[&1]
    .doc
    .nodes
    .iter()
    .position(|n| n.tag == "canvas")
    .unwrap();
  let image = present(&host, node);
  let pixels = image.bytes();
  assert_eq!(
    &pixels[(32 * 64 + 32) * 4..(32 * 64 + 32) * 4 + 4],
    &[0, 0, 255, 255]
  );
  assert_eq!(&pixels[0..4], &[0, 0, 0, 255]);
  engine
    .eval(
      "canvas.width = 16; canvas.height = 8; context.getCurrentTexture();",
      "resize",
    )
    .unwrap();
  assert_eq!(present(&host, node).bytes().len(), 16 * 8 * 4);
}

#[test]
fn map_async_and_work_done_resolve_without_blocking_the_tick() {
  let Some((_host, engine)) = page_on("<body></body>", false) else {
    return;
  };
  engine.eval(r#"(async () => {
        const adapter = await navigator.gpu.requestAdapter(), device = await adapter.requestDevice();
        globalThis.software = adapter.isFallbackAdapter;
        const output = device.createBuffer({ size: 4, usage: GPUBufferUsage.STORAGE | GPUBufferUsage.COPY_SRC });
        const readback = device.createBuffer({ size: 4, usage: GPUBufferUsage.COPY_DST | GPUBufferUsage.MAP_READ });
        const pipeline = device.createComputePipeline({ layout: 'auto', compute: { module: device.createShaderModule({ code: `
            @group(0) @binding(0) var<storage, read_write> out: array<u32>;
            @compute @workgroup_size(1) fn main() { var v = 1u; for (var i = 0u; i < 4000000u; i++) { v = v * 1664525u + 1013904223u; } out[0] = v; }
        ` }), entryPoint: 'main' } });
        const encoder = device.createCommandEncoder();
        const pass = encoder.beginComputePass();
        pass.setPipeline(pipeline);
        pass.setBindGroup(0, device.createBindGroup({ layout: pipeline.getBindGroupLayout(0), entries: [{ binding: 0, resource: { buffer: output } }] }));
        pass.dispatchWorkgroups(1); pass.end();
        encoder.copyBufferToBuffer(output, 0, readback, 0, 4);
        device.queue.submit([encoder.finish()]);
        const started = performance.now();
        const mapped = readback.mapAsync(GPUMapMode.READ).then(() => {
            globalThis.mapped = performance.now() - started;
            let v = 1; for (let i = 0; i < 4000000; i++) v = (Math.imul(v, 1664525) + 1013904223) >>> 0;
            if (new Uint32Array(readback.getMappedRange())[0] !== v) throw Error('Wrong compute result');
        });
        const done = device.queue.onSubmittedWorkDone().then(() => { globalThis.done = true; });
        globalThis.issued = performance.now() - started;
        globalThis.state = readback.mapState;
        await Promise.all([mapped, done]);
        const aborted = device.createBuffer({ size: 4, usage: GPUBufferUsage.MAP_READ });
        const abort = aborted.mapAsync(GPUMapMode.READ).then(() => 'mapped', error => error.name);
        aborted.unmap();
        if (await abort !== 'AbortError' || aborted.mapState !== 'unmapped') throw Error('Unmap did not abort the mapping');
        await aborted.mapAsync(GPUMapMode.READ);
        aborted.unmap();
        const staged = device.createBuffer({ size: 16, usage: GPUBufferUsage.MAP_WRITE | GPUBufferUsage.COPY_SRC, mappedAtCreation: true });
        new Uint8Array(staged.getMappedRange()).fill(7);
        staged.unmap();
        await staged.mapAsync(GPUMapMode.WRITE, 8, 8);
        const kept = new Uint8Array(staged.getMappedRange(8, 8));
        if (kept[0] !== 7) throw Error('A write mapping lost the buffer content');
        kept[0] = 9;
        staged.unmap();
        const copy = device.createBuffer({ size: 16, usage: GPUBufferUsage.COPY_DST | GPUBufferUsage.MAP_READ });
        const copier = device.createCommandEncoder();
        copier.copyBufferToBuffer(staged, 0, copy, 0, 16);
        device.queue.submit([copier.finish()]);
        await copy.mapAsync(GPUMapMode.READ);
        const copied = new Uint8Array(copy.getMappedRange());
        if (String([copied[0], copied[8], copied[9]]) !== '7,9,7') throw Error('Wrong written bytes: ' + copied);
        copy.unmap();
        globalThis.gpuTestResult = 'ok';
    })().catch(error => { globalThis.gpuTestResult = String(error); });"#, "gpu-test").unwrap();
  assert_eq!(engine.eval("state", "gpu-test").unwrap(), "pending");
  let tick = Instant::now();
  engine.tick().unwrap();
  let tick = tick.elapsed().as_secs_f64() * 1000.;
  assert_eq!(wait(&engine, "globalThis.gpuTestResult ?? 'pending'"), "ok");
  let issued: f64 = engine.eval("issued", "gpu-test").unwrap().parse().unwrap();
  let mapped: f64 = engine.eval("mapped", "gpu-test").unwrap().parse().unwrap();
  assert_eq!(engine.eval("done", "gpu-test").unwrap(), "true");
  // A software adapter runs the pass on the CPU inside `submit()`.
  assert!(
    engine.eval("software", "gpu-test").unwrap() == "true" || issued + tick < mapped / 2.,
    "mapAsync blocked: issued in {issued:.1} ms, tick {tick:.1} ms, mapped after {mapped:.1} ms"
  );
  // The device waits for device.lost, but a tick calls `gpu.poll` only when the GPU has results.
  let calls = renderer::perf::names()
    .split(' ')
    .position(|name| name == "HostCalls")
    .unwrap();
  renderer::perf::take();
  for _ in 0..5 {
    engine.tick().unwrap();
  }
  assert_eq!(renderer::perf::take()[calls], 0);
}

#[test]
fn bundles_offsets_viewport_and_scissor_reach_the_gpu() {
  let Some((_host, engine)) = page_on("<body></body>", false) else {
    return;
  };
  engine.eval(r#"(async () => {
        const device = await (await navigator.gpu.requestAdapter()).requestDevice();
        const shader = device.createShaderModule({ code: `
            @group(0) @binding(0) var<uniform> color: vec4f;
            @vertex fn vs(@location(0) p: vec2f) -> @builtin(position) vec4f { return vec4f(p, 0, 1); }
            @fragment fn fs() -> @location(0) vec4f { return color; }` });
        const layout = device.createBindGroupLayout({ entries: [{ binding: 0, visibility: GPUShaderStage.FRAGMENT, buffer: { hasDynamicOffset: true } }] });
        const pipeline = device.createRenderPipeline({ layout: device.createPipelineLayout({ bindGroupLayouts: [layout] }),
            vertex: { module: shader, entryPoint: 'vs', buffers: [{ arrayStride: 8, attributes: [{ format: 'float32x2', offset: 0, shaderLocation: 0 }] }] },
            fragment: { module: shader, entryPoint: 'fs', targets: [{ format: 'rgba8unorm', blend: { color: { srcFactor: 'constant', dstFactor: 'zero' }, alpha: { srcFactor: 'one', dstFactor: 'zero' } } }] } });
        const buffer = (usage, data) => { const buffer = device.createBuffer({ size: Math.max(data.byteLength, 16), usage: usage | GPUBufferUsage.COPY_DST }); device.queue.writeBuffer(buffer, 0, data); return buffer; };
        const uniforms = buffer(GPUBufferUsage.UNIFORM, new Float32Array(128).fill(1, 64, 68).fill(0, 64, 65).fill(0.5, 66, 67));
        const group = device.createBindGroup({ layout, entries: [{ binding: 0, resource: { buffer: uniforms, size: 16 } }] });
        const bundler = device.createRenderBundleEncoder({ colorFormats: ['rgba8unorm'] });
        bundler.setPipeline(pipeline);
        bundler.setBindGroup(0, group, new Uint32Array([0, 256]), 1, 1);
        bundler.setVertexBuffer(0, buffer(GPUBufferUsage.VERTEX, new Float32Array([-1, -1, 1, -1, 1, 1, -1, 1])));
        bundler.setIndexBuffer(buffer(GPUBufferUsage.INDEX, new Uint16Array([0, 1, 2, 0, 2, 3, 0, 0])), 'uint16', 0, 12);
        bundler.pushDebugGroup('bundle'); bundler.drawIndexed(6); bundler.popDebugGroup();
        const bundle = bundler.finish();
        const texture = device.createTexture({ size: [4, 4], format: 'rgba8unorm', usage: GPUTextureUsage.RENDER_ATTACHMENT | GPUTextureUsage.COPY_SRC });
        const readback = device.createBuffer({ size: 256 * 4, usage: GPUBufferUsage.COPY_DST | GPUBufferUsage.MAP_READ });
        const encoder = device.createCommandEncoder();
        encoder.pushDebugGroup('frame');
        const pass = encoder.beginRenderPass({ colorAttachments: [{ view: texture.createView(), loadOp: 'clear', storeOp: 'store', clearValue: [0, 0, 0, 1] }] });
        pass.setViewport(0, 0, 2, 4, 0, 1); pass.setScissorRect(0, 0, 2, 2); pass.setBlendConstant({ r: 1, g: 0.5, b: 1, a: 1 });
        pass.insertDebugMarker('draw'); pass.executeBundles([bundle]); pass.end();
        encoder.popDebugGroup();
        encoder.copyTextureToBuffer({ texture }, { buffer: readback, bytesPerRow: 256 }, [4, 4]);
        device.pushErrorScope('validation');
        device.queue.submit([encoder.finish()]);
        const error = await device.popErrorScope();
        if (error) throw error;
        await readback.mapAsync(GPUMapMode.READ);
        const bytes = new Uint8Array(readback.getMappedRange()), pixel = (x, y) => String(bytes.subarray(y * 256 + x * 4, y * 256 + x * 4 + 4));
        // The blend constant halves the green of the second uniform: (0, 1, 0.5, 1).
        const pixels = [pixel(0, 0), pixel(1, 1), pixel(3, 0), pixel(0, 3)];
        if (String(pixels) !== String(['0,128,128,255', '0,128,128,255', '0,0,0,255', '0,0,0,255'])) throw Error('Wrong pixels: ' + JSON.stringify(pixels));
        globalThis.gpuTestResult = 'ok';
    })().catch(error => { globalThis.gpuTestResult = String(error); });"#, "gpu-test").unwrap();
  assert_eq!(wait(&engine, "globalThis.gpuTestResult ?? 'pending'"), "ok");
}

#[test]
fn static_canvas_stops_presenting_when_idle() {
  let Some((host, engine)) =
    page("<body><canvas id='canvas' width='32' height='32'></canvas></body>")
  else {
    return;
  };
  engine.eval(r#"(async () => {
        const device = await (await navigator.gpu.requestAdapter()).requestDevice();
        const context = document.getElementById('canvas').getContext('webgpu');
        context.configure({ device, format: 'rgba8unorm' });
        const encoder = device.createCommandEncoder();
        encoder.beginRenderPass({ colorAttachments: [{ view: context.getCurrentTexture().createView(), clearValue: [0, 1, 0, 1], loadOp: 'clear', storeOp: 'store' }] }).end();
        device.queue.submit([encoder.finish()]);
        globalThis.gpuTestResult = 'ok';
    })().catch(error => { globalThis.gpuTestResult = String(error); });"#, "gpu-test").unwrap();
  assert_eq!(wait(&engine, "globalThis.gpuTestResult ?? 'pending'"), "ok");
  let node = host.borrow().store.borrow().pages[&1]
    .doc
    .nodes
    .iter()
    .position(|n| n.tag == "canvas")
    .unwrap();
  let image = present(&host, node);
  assert_eq!(&image.bytes()[..4], &[0, 255, 0, 255]);
  host
    .borrow()
    .store
    .borrow_mut()
    .pages
    .get_mut(&1)
    .unwrap()
    .dirty = false;
  std::thread::sleep(Duration::from_millis(20));
  // After a collection the engine asks for no wake of its own.
  engine.collect_garbage();
  for _ in 0..3 {
    assert_eq!(engine.tick().unwrap(), -1);
    let host = host.borrow();
    let mut state = host.store.borrow_mut();
    let gpu = state.graphics.get_mut(&1).unwrap();
    assert!(!gpu.presented());
    assert_eq!(gpu.image(node, 0).unwrap().unwrap().id, image.id);
    assert!(!state.pages[&1].dirty);
    assert!(!state.pages[&1].state.frame_requested);
  }
}

#[test]
fn float_canvases_occlusion_queries_and_video_textures() {
  let Some((host, engine)) = page_on(
    "<body><canvas id='canvas' width='4' height='4'></canvas></body>",
    false,
  ) else {
    return;
  };
  let media = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/media/");
  let media = url::Url::from_directory_path(media).unwrap();
  host.borrow().store.borrow_mut().state(1).base = Some(media.clone());
  engine
    .eval(
      // WebGPU on Linux has no `texture_external`.
      &format!(
        "globalThis.mediaUrl = '{media}clip.mp4'; globalThis.videoTextures = {}",
        cfg!(not(target_os = "linux"))
      ),
      "gpu-test",
    )
    .unwrap();
  engine.eval(r#"
        globalThis.gpuTestResult = 'pending';
        const same = (actual, expected, name) => { actual = JSON.stringify(actual); expected = JSON.stringify(expected); if (actual !== expected) throw Error(name + ': ' + actual + ' is not ' + expected); };
        const video = document.createElement('video'); video.muted = true; video.src = mediaUrl;
        (async () => {
          const device = await (await navigator.gpu.requestAdapter()).requestDevice();
          const context = document.getElementById('canvas').getContext('webgpu');
          let rejected = '';
          try { context.configure({ device, format: 'rgba16float', colorSpace: 'rec2020' }); } catch (error) { rejected = error.name; }
          same(rejected, 'TypeError', 'unknown color space');
          context.configure({ device, format: 'rgba16float', colorSpace: 'display-p3', toneMapping: { mode: 'extended' } });
          same([context.getConfiguration().colorSpace, context.getConfiguration().toneMapping], ['display-p3', { mode: 'extended' }], 'configuration');
          const shader = device.createShaderModule({ code: `
              @vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f { return vec4f(vec2f(f32(i & 1u) * 4 - 1, f32(i >> 1u) * 4 - 1), 0, 1); }
              @fragment fn solid() -> @location(0) vec4f { return vec4f(1); }` });
          const pipeline = (entryPoint, format, module = shader) => device.createRenderPipeline({ layout: 'auto', vertex: { module: shader, entryPoint: 'vs' }, fragment: { module, entryPoint, targets: [{ format }] } });
          const target = format => device.createTexture({ size: [4, 4], format, usage: GPUTextureUsage.RENDER_ATTACHMENT | GPUTextureUsage.COPY_SRC });
          const read = async (encoder, texture) => {
            const buffer = device.createBuffer({ size: 256 * 4, usage: GPUBufferUsage.COPY_DST | GPUBufferUsage.MAP_READ });
            encoder.copyTextureToBuffer({ texture }, { buffer, bytesPerRow: 256 }, [4, 4]);
            device.queue.submit([encoder.finish()]);
            await buffer.mapAsync(GPUMapMode.READ);
            return buffer.getMappedRange();
          };
          const pass = (encoder, texture, more = {}) => encoder.beginRenderPass({ colorAttachments: [{ view: texture.createView(), loadOp: 'clear', storeOp: 'store', clearValue: [2, 0.5, -1, 1] }], ...more });

          const canvas = context.getCurrentTexture(), encoder = device.createCommandEncoder();
          pass(encoder, canvas).end();
          device.queue.submit([encoder.finish()]);

          const queries = device.createQuerySet({ type: 'occlusion', count: 2 });
          same([queries.type, queries.count, queries instanceof GPUQuerySet], ['occlusion', 2, true], 'query set');
          const counter = device.createCommandEncoder(), counted = pass(counter, target('rgba8unorm'), { occlusionQuerySet: queries });
          counted.setPipeline(pipeline('solid', 'rgba8unorm'));
          counted.beginOcclusionQuery(0); counted.draw(3); counted.endOcclusionQuery();
          counted.beginOcclusionQuery(1); counted.endOcclusionQuery();
          counted.end();
          const results = device.createBuffer({ size: 16, usage: GPUBufferUsage.QUERY_RESOLVE | GPUBufferUsage.COPY_SRC });
          const copy = device.createBuffer({ size: 16, usage: GPUBufferUsage.COPY_DST | GPUBufferUsage.MAP_READ });
          counter.resolveQuerySet(queries, 0, 2, results, 0);
          counter.copyBufferToBuffer(results, 0, copy, 0, 16);
          device.queue.submit([counter.finish()]);
          await copy.mapAsync(GPUMapMode.READ);
          const [drawn, empty] = new BigUint64Array(copy.getMappedRange());
          if (!(drawn > 0n) || empty !== 0n) throw Error('Wrong occlusion counts: ' + [drawn, empty]);
          queries.destroy();

          if (videoTextures) {
            await new Promise((resolve, reject) => { if (video.readyState >= 2) resolve(); else { video.onloadeddata = resolve; video.onerror = () => reject(video.error); } });
            const frame = device.importExternalTexture({ source: video });
            same(frame instanceof GPUExternalTexture, true, 'external texture');
            const external = device.createShaderModule({ code: `
                @group(0) @binding(0) var frame: texture_external;
                @fragment fn sample() -> @location(0) vec4f { return textureLoad(frame, vec2u(0, 0)); }` });
            const sampler = pipeline('sample', 'rgba8unorm', external), output = target('rgba8unorm'), drawer = device.createCommandEncoder(), draw = pass(drawer, output);
            draw.setPipeline(sampler);
            draw.setBindGroup(0, device.createBindGroup({ layout: sampler.getBindGroupLayout(0), entries: [{ binding: 0, resource: frame }] }));
            draw.draw(3); draw.end();
            const pixel = [...new Uint8Array(await read(drawer, output), 0, 4)];
            if (pixel.some((value, index) => Math.abs(value - [224, 128, 32, 255][index]) > 6)) throw Error('Wrong video pixel: ' + pixel);
            const thrown = [new OffscreenCanvas(1, 1), document.createElement('video')].map(source => { try { device.importExternalTexture({ source }); } catch (error) { return error.name; } });
            same(thrown, ['TypeError', 'OperationError'], 'other sources and empty videos');
          }
          rejected = '';
          try { device.createQuerySet({ type: 'timestamp', count: 1 }); } catch (error) { rejected = error.name; }
          same(rejected, 'TypeError', 'timestamp queries');
          const adapter = await navigator.gpu.requestAdapter();
          if (adapter.features.has('timestamp-query')) {
            const timed = await adapter.requestDevice({ requiredFeatures: ['timestamp-query'] });
            const stamps = timed.createQuerySet({ type: 'timestamp', count: 2 });
            const encoder = timed.createCommandEncoder();
            // wgpu on Metal writes 0 for compute pass timestamps, so this times a render pass that draws.
            const texture = timed.createTexture({ size: [64, 64], format: 'rgba8unorm', usage: GPUTextureUsage.RENDER_ATTACHMENT });
            const timedPass = encoder.beginRenderPass({ colorAttachments: [{ view: texture.createView(), loadOp: 'clear', storeOp: 'store' }], timestampWrites: { querySet: stamps, beginningOfPassWriteIndex: 0, endOfPassWriteIndex: 1 } });
            const module = timed.createShaderModule({ code: `
                @vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f { return vec4f(vec2f(f32(i & 1u) * 4 - 1, f32(i >> 1u) * 4 - 1), 0, 1); }
                @fragment fn fs() -> @location(0) vec4f { return vec4f(1); }` });
            timedPass.setPipeline(timed.createRenderPipeline({ layout: 'auto', vertex: { module }, fragment: { module, targets: [{ format: 'rgba8unorm' }] } }));
            timedPass.draw(3); timedPass.end();
            const resolved = timed.createBuffer({ size: 16, usage: GPUBufferUsage.QUERY_RESOLVE | GPUBufferUsage.COPY_SRC });
            const copy = timed.createBuffer({ size: 16, usage: GPUBufferUsage.COPY_DST | GPUBufferUsage.MAP_READ });
            encoder.resolveQuerySet(stamps, 0, 2, resolved, 0);
            encoder.copyBufferToBuffer(resolved, 0, copy, 0, 16);
            timed.queue.submit([encoder.finish()]);
            await copy.mapAsync(GPUMapMode.READ);
            const [begin, end] = new BigUint64Array(copy.getMappedRange());
            // Metal can skip a sample of a pass and give 0.
            if (begin && end && !(begin > 0n && end >= begin && end - begin < 1000000000n)) throw Error('Wrong timestamps: ' + [begin, end]);
            timed.destroy();
          }
          const other = await (await navigator.gpu.requestAdapter()).requestDevice();
          const mapped = other.createBuffer({ size: 4, usage: GPUBufferUsage.COPY_SRC, mappedAtCreation: true }), range = mapped.getMappedRange();
          const owned = [mapped, other.createTexture({ size: [1, 1], format: 'rgba8unorm', usage: GPUTextureUsage.COPY_DST }), other.createQuerySet({ type: 'occlusion', count: 1 })];
          other.destroy();
          // As in Chrome, objects of a destroyed device take destroy() without an error.
          for (const object of owned) object.destroy();
          same([range.detached, mapped.mapState], [true, 'unmapped'], 'mapped buffer of a destroyed device');
          same(await other.lost.then(info => [info instanceof GPUDeviceLostInfo, info.reason]), [true, 'destroyed'], 'device.lost');
          globalThis.gpuTestResult = 'ok';
        })().catch(error => { globalThis.gpuTestResult = String(error) + '\n' + error.stack; });
    "#, "gpu-test").unwrap();
  let started = Instant::now();
  while engine.eval("gpuTestResult", "gpu-test").unwrap() == "pending" {
    engine.tick().unwrap();
    std::thread::sleep(Duration::from_millis(2));
    assert!(
      started.elapsed() < Duration::from_secs(30),
      "GPU work did not finish"
    );
  }
  assert_eq!(engine.eval("gpuTestResult", "gpu-test").unwrap(), "ok");
  let node = host.borrow().store.borrow().pages[&1]
    .doc
    .nodes
    .iter()
    .position(|n| n.tag == "canvas")
    .unwrap();
  // The float canvas clamps (2, 0.5, -1) to 0..1 and shows BGRA bytes.
  assert_eq!(&present(&host, node).bytes()[..4], &[0, 128, 255, 255]);
}
