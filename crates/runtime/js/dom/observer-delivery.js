internal.__omappLayout = () => {
  if (active) {
    observing = true;
    const lost = !focusable(active);
    observing = false;
    if (lost) active.blur();
  }
  if (parsedWebviews) {
    for (const rec of parsedWebviews) if (!rec.ref && records[rec.id] === rec) of(rec);
    parsedWebviews = null;
  }
  for (const ref of webviewRefs) {
    const view = ref.deref();
    if (!view) {
      webviewRefs.delete(ref);
      continue;
    }
    // Only views in the page tree show, not those in other documents or in parsed template contents.
    let rec = view._m;
    while ((rec.up ?? rec.host) && rec.tag !== 'template') rec = rec.up ?? rec.host;
    if (rec !== records[0]) {
      if (view._guest !== null) {
        attachedWebviews.delete(view._guest);
        call('dom.open', 'webview', 'detach', view._guest, null);
        view._guest = null;
        view._bounds = '';
      }
      continue;
    }
    const src = view.getAttribute('src');
    if (view._guest === null) {
      const guest = call('dom.open', 'webview', 'attach', null, {
        src: src ?? '',
        partition: view.partition
      });
      if (guest === null) {
        webviewRefs.delete(ref);
        continue;
      }
      view._guest = guest;
      view._src = src;
      attachedWebviews.set(guest, view);
      view.dispatchEvent(new Event('did-attach'));
    } else if (src !== view._src) {
      view._src = src;
      if (src) view.loadURL(src).catch(() => {});
    }
    const rect = view.getBoundingClientRect(),
      bounds = {
        x: Math.round(rect.x),
        y: Math.round(rect.y),
        width: Math.round(rect.width),
        height: Math.round(rect.height)
      };
    const visible = bounds.width > 0 && bounds.height > 0 && getComputedStyle(view).visibility !== 'hidden',
      key = `${bounds.x},${bounds.y},${bounds.width},${bounds.height},${visible}`;
    if (key !== view._bounds) {
      view._bounds = key;
      call('dom.open', 'webview', 'bounds', view._guest, { bounds, visible });
    }
  }
  for (const event of call('dom.scrollEvents')) {
    // The last item can list `content-visibility: auto` boxes, each with whether it skips its contents now.
    if (event.skips) {
      for (const [id, skipped] of event.skips)
        wrap(id)?.dispatchEvent(
          new ContentVisibilityAutoStateChangeEvent('contentvisibilityautostatechange', {
            bubbles: true,
            skipped
          })
        );
      continue;
    }
    const [id, kind, block, inline] = event,
      node = wrap(id);
    if (!node) continue;
    if (kind === 2 || kind === 3) {
      const event = new SnapEvent(snapTargets, kind === 3 ? 'scrollsnapchange' : 'scrollsnapchanging', {
        bubbles: !id
      });
      snapTargets.set(
        event,
        [block, inline].map(area => (area === null ? null : wrap(area)))
      );
      node.dispatchEvent(event);
      continue;
    }
    if (kind === 4) {
      node.dispatchEvent(new Event('scrollend', { bubbles: !id }));
      continue;
    }
    hoverVersion = -1;
    node.dispatchEvent(new Event('scroll', { bubbles: !id }));
  }
  internal.__omappMediaChanged();
  if (!(
    hoverCheck ||
    !last ||
    !hovered ||
    (hoverVersion === version && (press || (hoverLayout === moves[0] && !geometry[0]))) ||
    (press && !pointerCapture)
  ))
    hoverCheck = setTimeout(checkHover, 100);
};
// As in the HTML rendering steps, resize observers run after the layout of a frame and before its paint. A callback
// that changes the page lays it out again, and then only boxes deeper than the shallowest one that got an entry get
// theirs in this frame. Intersection observers then take the last layout, and their callbacks run in a task.
// Sizes change only with the DOM, a layout, bounds or styles, so an unchanged key skips all resize targets.
let observedDepth = 0,
  intersectionTask = false,
  resizeSeen = '';
// As in Chrome, the depth counts the target too, so a removed target is deeper than the start of a frame.
const depthOf = node => {
  let depth = 1;
  for (let rec = node._m.up; rec; rec = rec.up) depth++;
  return depth;
};
internal.__omappObserve = first => {
  if (!resizeObservers.size && !intersectionObservers.size) {
    host('dom.observe', false);
    return false;
  }
  if (first) observedDepth = 0;
  layout();
  const laidAt = geometry[2],
    changedAt = version;
  for (;;) {
    const batches = [],
      seen = version + ':' + geometry[2] + ':' + moves[0] + ':' + moves[1] + ':' + moves[2];
    let shallowest = Infinity,
      skipped = false;
    observing = true;
    try {
      if (seen !== resizeSeen) {
        for (const ref of resizeObservers) {
          const observer = ref.deref();
          if (!observer) {
            resizeObservers.delete(ref);
            continue;
          }
          const entries = [];
          for (const [key, previous] of observer.targets) {
            const target = key.deref();
            if (!target) {
              observer.targets.delete(key);
              continue;
            }
            // Besides the border box, a content box reads its own styles, the width of the parent for percentages
            // and the scroll range for scroll bars. The mirror has the bounds of a transformed box, so Rust counts a
            // new layout size of it as a style change. An SVG element measures its bounding box.
            const id = target._id,
              i = 4 + id * 8,
              mark = marks[id],
              shown = i < limit && !(mark & 16) && (target._placed === version || target.isConnected);
            let at = -1,
              across = 0,
              down = 0,
              parent = 0,
              rangeX = 0,
              rangeY = 0;
            if (shown) {
              target._placed = version;
              const j = 4 + (target._m.up?.id ?? limit) * 8;
              at = stamps[id] + (mark & 128) * 2;
              if (!(mark & 128) || target instanceof SVGElement) {
                across = geometry[i + 2];
                down = geometry[i + 3];
              }
              if (j < limit) parent = geometry[j + 2];
              if (mark & 2) {
                rangeX = geometry[i + 6];
                rangeY = geometry[i + 7];
              }
            }
            if (
              previous?.[0] === at &&
              previous[1] === across &&
              previous[2] === down &&
              previous[3] === parent &&
              previous[4] === rangeX &&
              previous[5] === rangeY
            )
              continue;
            let [
                ,
                ,
                clientWidth,
                clientHeight,
                top,
                right,
                bottom,
                left,
                borderWidth,
                borderHeight,
                ,
                ,
                inline
              ] = client(target),
              width = Math.max(0, clientWidth - left - right),
              height = Math.max(0, clientHeight - top - bottom);
            // As in Chrome, an SVG element other than `<svg>` reports its bounding box, and a non-replaced inline box nothing.
            if (target instanceof SVGElement && !(target instanceof SVGSVGElement)) {
              const box = target.getBBox?.() ?? { width: 0, height: 0 };
              top = left = 0;
              borderWidth = width = box.width;
              borderHeight = height = box.height;
            } else if (!atomicTags.test(target.localName)) {
              if (inline) top = left = borderWidth = borderHeight = width = height = 0;
            }
            // An atomic inline box like `<math>` has no client box, so its content box comes from its border box.
            else if (!clientWidth && !clientHeight && (borderWidth || borderHeight)) {
              const s = getComputedStyle(target),
                side = name => parseFloat(s['padding' + name]) + parseFloat(s['border' + name + 'Width']);
              left = parseFloat(s.paddingLeft);
              top = parseFloat(s.paddingTop);
              width = Math.max(0, borderWidth - side('Left') - side('Right'));
              height = Math.max(0, borderHeight - side('Top') - side('Bottom'));
            }
            const z = zoomOf(target);
            if (z !== 1)
              [top, left, borderWidth, borderHeight, width, height] = [
                top,
                left,
                borderWidth,
                borderHeight,
                width,
                height
              ].map(value => value / z);
            // Sizes are in 1/64 pixels, like Chrome's layout units, so float noise reports no change.
            const unit = value => Math.round(value * 64) / 64;
            [borderWidth, borderHeight, width, height] = [borderWidth, borderHeight, width, height].map(unit);
            const value =
              observer._boxes?.get(target) === 'border-box'
                ? borderWidth + ':' + borderHeight
                : width + ':' + height;
            if (value !== previous?.[6]) {
              const depth = depthOf(target);
              if (depth <= observedDepth) {
                skipped = true;
                continue;
              }
              shallowest = Math.min(shallowest, depth);
              entries.push(
                new ResizeObserverEntry(
                  entryToken,
                  target,
                  new DOMRect(left, top, width, height),
                  [new ResizeObserverSize(entryToken, borderWidth, borderHeight)],
                  [new ResizeObserverSize(entryToken, width, height)],
                  [
                    new ResizeObserverSize(
                      entryToken,
                      Math.round(width * z * devicePixelRatio),
                      Math.round(height * z * devicePixelRatio)
                    )
                  ]
                )
              );
            }
            observer.targets.set(key, [at, across, down, parent, rangeX, rangeY, value]);
          }
          if (entries.length) batches.push([observer, entries]);
        }
      }
    } finally {
      observing = false;
    }
    if (!batches.length) {
      if (!skipped) resizeSeen = seen;
      // The skipped boxes get their entries in the next frame.
      if (skipped) {
        const event = new ErrorEvent('error', {
          cancelable: true,
          message: 'ResizeObserver loop completed with undelivered notifications.'
        });
        dispatch(globalThis, event);
        if (!event.defaultPrevented) console.error(event.message);
        host('dom.observe', true);
      }
      break;
    }
    for (const [observer, entries] of batches) {
      try {
        observer.callback.call(observer, entries, observer);
      } catch (error) {
        report(error);
      }
      drainMicrotasks?.();
    }
    observedDepth = shallowest;
    flush();
    if (version !== changedAt || geometry[2] !== laidAt) return true;
  }
  if (!intersectionObservers.size) return false;
  call('dom.layout', false, true);
  const m = layout();
  let viewport,
    queued = false;
  for (const ref of intersectionObservers) {
    const observer = ref.deref();
    if (!observer) {
      intersectionObservers.delete(ref);
      continue;
    }
    observing = true;
    try {
      const root =
        observer.root == null || observer.root.nodeType === 9
          ? new DOMRect(0, 0, ...(viewport ??= host('dom.viewport')))
          : observer.root.getBoundingClientRect();
      const [mt, mr, mb, ml] = observer._margins,
        top = mt[1] ? (mt[0] * root.height) / 100 : mt[0],
        right = mr[1] ? (mr[0] * root.width) / 100 : mr[0],
        bottom = mb[1] ? (mb[0] * root.height) / 100 : mb[0],
        left = ml[1] ? (ml[0] * root.width) / 100 : ml[0],
        stop = observer.root?._m;
      const rootBounds = new DOMRect(
          root.x - left,
          root.y - top,
          root.width + left + right,
          root.height + top + bottom
        ),
        rl = rootBounds.left,
        rt = rootBounds.top,
        rr = rootBounds.right,
        rb = rootBounds.bottom;
      for (const [key, previous] of observer.targets) {
        const target = key.deref();
        if (!target) {
          observer.targets.delete(key);
          continue;
        }
        const i = 4 + target._id * 8,
          inside = i < limit && (marks[target._id] & 17) === 1,
          bx = inside ? m[i] : 0,
          by = inside ? m[i + 1] : 0,
          bw = inside ? m[i + 2] : 0,
          bh = inside ? m[i + 3] : 0;
        let x = Math.max(bx, rl),
          y = Math.max(by, rt),
          r = Math.min(bx + bw, rr),
          b = Math.min(by + bh, rb);
        for (let rec = target._m.up; rec && rec.tag[0] !== '#' && rec !== stop; rec = rec.up) {
          if (marks[rec.id] & 4) {
            const j = 4 + rec.id * 8;
            x = Math.max(x, m[j]);
            y = Math.max(y, m[j + 1]);
            r = Math.min(r, m[j] + m[j + 2]);
            b = Math.min(b, m[j + 1] + m[j + 3]);
          }
        }
        const isIntersecting = inside && target.isConnected && r >= x && b >= y,
          area = bw * bh,
          ratio = isIntersecting ? (area ? (Math.max(0, r - x) * Math.max(0, b - y)) / area : 1) : 0;
        let changed = previous === null || previous.isIntersecting !== isIntersecting;
        for (let k = 0; !changed && k < observer.thresholds.length; k++)
          changed = previous.ratio < observer.thresholds[k] !== ratio < observer.thresholds[k];
        if (changed) {
          queued = true;
          observer.records.push(
            new IntersectionObserverEntry(
              entryToken,
              performance.now(),
              target,
              rootBounds,
              new DOMRect(bx, by, bw, bh),
              new DOMRect(x, y, Math.max(0, r - x), Math.max(0, b - y)),
              isIntersecting,
              ratio
            )
          );
        }
        if (previous === null) observer.targets.set(key, { ratio, isIntersecting });
        else {
          previous.ratio = ratio;
          previous.isIntersecting = isIntersecting;
        }
      }
    } catch (error) {
      report(error);
    } finally {
      observing = false;
    }
  }
  if (queued && !intersectionTask) {
    intersectionTask = true;
    setTimeout(() => {
      intersectionTask = false;
      for (const ref of intersectionObservers) {
        const observer = ref.deref(),
          entries = observer?.takeRecords();
        if (entries?.length)
          try {
            observer.callback.call(observer, entries, observer);
          } catch (error) {
            report(error);
          }
      }
    });
  }
  return false;
};
