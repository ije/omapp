class ScreenOrientation extends EventTarget {
  get angle() {
    return 0;
  }
  get type() {
    const [width, height] = host('dom.screen');
    return width < height ? 'portrait-primary' : 'landscape-primary';
  }
  lock() {
    return Promise.reject(new DOMException('The screen orientation cannot be locked', 'NotSupportedError'));
  }
  unlock() {}
}
class Screen extends EventTarget {
  orientation = new ScreenOrientation();
  get colorDepth() {
    return 24;
  }
  get pixelDepth() {
    return 24;
  }
}
for (const [index, name] of [
  'width',
  'height',
  'availLeft',
  'availTop',
  'availWidth',
  'availHeight'
].entries())
  Object.defineProperty(Screen.prototype, name, {
    configurable: true,
    enumerable: true,
    get: () => host('dom.screen')[index]
  });
globalThis.screen = new Screen();
for (const [index, names] of [
  [6, 'screenX screenLeft'],
  [7, 'screenY screenTop'],
  [8, 'outerWidth'],
  [9, 'outerHeight']
])
  for (const name of names.split(' '))
    Object.defineProperty(globalThis, name, {
      configurable: true,
      enumerable: true,
      get: () => host('dom.screen')[index]
    });
const htmlTypes = new Map([
  ['canvas', HTMLCanvasElement],
  ['img', HTMLImageElement],
  ['video', HTMLVideoElement],
  ['audio', HTMLAudioElement],
  ['slot', HTMLSlotElement],
  ['input', HTMLInputElement],
  ['textarea', HTMLTextAreaElement],
  ['template', HTMLTemplateElement],
  ['select', HTMLSelectElement],
  ['option', HTMLOptionElement],
  ['optgroup', HTMLOptGroupElement],
  ['button', HTMLButtonElement],
  ['fieldset', HTMLFieldSetElement],
  ['output', HTMLOutputElement],
  ['form', HTMLFormElement],
  ['dialog', HTMLDialogElement],
  ['details', HTMLDetailsElement],
  ['label', HTMLLabelElement]
]);
for (const [name, tags] of Object.entries({
  Anchor: 'a',
  Area: 'area',
  Base: 'base',
  Body: 'body',
  BR: 'br',
  Data: 'data',
  DataList: 'datalist',
  Div: 'div',
  DList: 'dl',
  Embed: 'embed',
  Head: 'head',
  Heading: 'h1 h2 h3 h4 h5 h6',
  HR: 'hr',
  Html: 'html',
  IFrame: 'iframe',
  Legend: 'legend',
  LI: 'li',
  Link: 'link',
  Menu: 'menu',
  Meta: 'meta',
  Meter: 'meter',
  Mod: 'ins del',
  Object: 'object',
  OList: 'ol',
  Paragraph: 'p',
  Picture: 'picture',
  Pre: 'pre listing xmp',
  Map: 'map',
  Param: 'param',
  Frame: 'frame',
  FrameSet: 'frameset',
  Marquee: 'marquee',
  Font: 'font',
  Directory: 'dir',
  Progress: 'progress',
  Quote: 'blockquote q',
  Script: 'script',
  Source: 'source',
  Span: 'span',
  Style: 'style',
  Table: 'table',
  TableCaption: 'caption',
  TableCell: 'td th',
  TableCol: 'col colgroup',
  TableRow: 'tr',
  TableSection: 'tbody tfoot thead',
  Time: 'time',
  Title: 'title',
  Track: 'track',
  UList: 'ul',
  Unknown: ''
})) {
  const key = 'HTML' + name + 'Element',
    Type = (globalThis[key] = { [key]: class extends HTMLElement {} }[key]);
  for (const tag of tags.split(' ')) if (tag) htmlTypes.set(tag, Type);
}
// Known tags without their own class. Other tags without a hyphen are `HTMLUnknownElement`. MathML is plain
// `HTMLElement` here.
for (const tag of (
  'abbr address article aside b bdi bdo cite code dd dfn dt em figcaption figure footer header hgroup i kbd main ' +
  'mark nav noscript rp rt ruby s samp search section small strong sub summary sup u var wbr acronym basefont big ' +
  'center nobr noembed noframes plaintext rb rtc strike tt math mi mo mn ms mtext mrow mfrac msqrt mroot msub msup ' +
  'msubsup munder mover munderover mtable mtr mtd mspace mpadded mphantom menclose merror mmultiscripts ' +
  'mprescripts semantics annotation mstyle maction'
).split(' '))
  htmlTypes.set(tag, HTMLElement);
for (const [tags, name] of [
  ['a area link base', 'href'],
  ['img script iframe embed source track audio video input', 'src'],
  ['object', 'data'],
  ['blockquote q ins del', 'cite']
])
  for (const tag of tags.split(' '))
    Object.defineProperty(htmlTypes.get(tag).prototype, name, {
      configurable: true,
      get() {
        const value = this.getAttribute(name);
        return value === null ? '' : resolved(value);
      },
      set(value) {
        this.setAttribute(name, value);
      }
    });
for (const key of [
  'protocol',
  'host',
  'hostname',
  'port',
  'pathname',
  'search',
  'hash',
  'origin',
  'username',
  'password'
])
  for (const tag of ['a', 'area'])
    Object.defineProperty(htmlTypes.get(tag).prototype, key, {
      configurable: true,
      get() {
        try {
          return new URL(this.href)[key];
        } catch {
          return key === 'protocol' ? ':' : '';
        }
      },
      set(value) {
        try {
          const url = new URL(this.href);
          url[key] = value;
          this.href = url.href;
        } catch {}
      }
    });
for (const tag of ['a', 'area'])
  Object.defineProperty(htmlTypes.get(tag).prototype, 'toString', {
    configurable: true,
    writable: true,
    value() {
      return this.href;
    }
  });
for (const [tags, names] of [
  ['a area link', 'rel'],
  ['a area', 'target download'],
  ['a link script', 'type'],
  ['link', 'media hreflang'],
  ['meta', 'name content']
])
  for (const tag of tags.split(' '))
    for (const name of names.split(' '))
      Object.defineProperty(htmlTypes.get(tag).prototype, name, {
        configurable: true,
        get() {
          return this.getAttribute(name) ?? '';
        },
        set(value) {
          this.setAttribute(name, value);
        }
      });
for (const tag of ['a', 'area', 'link'])
  Object.defineProperty(htmlTypes.get(tag).prototype, 'relList', {
    configurable: true,
    get() {
      return (this._relList ??= new DOMTokenList(this, 'rel'));
    }
  });
{
  // Reflected IDL attributes: `prop` or `prop=default` per kind; the attribute is the lowercase name.
  const define = (tags, names, make) => {
    for (const tag of tags ? tags.split(' ') : [''])
      for (const entry of names.split(' ')) {
        const [name, fallback] = entry.split('='),
          attr = name.toLowerCase();
        Object.defineProperty(tag ? htmlTypes.get(tag).prototype : HTMLElement.prototype, name, {
          configurable: true,
          enumerable: true,
          ...make(attr, fallback)
        });
      }
  };
  const string = (attr, fallback = '') => ({
    get() {
      return this.getAttribute(attr) ?? fallback;
    },
    set(value) {
      this.setAttribute(attr, value);
    }
  });
  // `least` is the smallest valid value: a smaller one reads as the default, and setting one throws.
  const long = least => (attr, fallback) => ({
    get() {
      const value = parseInt(this.getAttribute(attr), 10);
      return value >= least ? value : +fallback;
    },
    set(value) {
      value = Math.trunc(Number(value)) || 0;
      if (value < least) throw new DOMException(`The value is less than ${least}`, 'IndexSizeError');
      this.setAttribute(attr, value);
    }
  });
  const double = (attr, fallback) => ({
    get() {
      const value = parseFloat(this.getAttribute(attr));
      return Number.isFinite(value) ? value : +fallback;
    },
    set(value) {
      this.setAttribute(attr, Number(value));
    }
  });
  // A span clamps to `most`, and a value outside 0 to 2^31 - 1 stores the default, as in Chrome.
  const span = (least, most) => (attr, fallback) => ({
    get() {
      const value = parseInt(this.getAttribute(attr), 10);
      return value >= least ? Math.min(value, most) : +fallback;
    },
    set(value) {
      value = Number(value) >>> 0;
      this.setAttribute(attr, value > 2147483647 ? fallback : value);
    }
  });
  const color = attr => ({
    get() {
      return this.getAttribute(attr) ?? '';
    },
    set(value) {
      this.setAttribute(attr, value === null ? '' : value);
    }
  });
  const boolean = attr => ({
    get() {
      return this.hasAttribute(attr);
    },
    set(value) {
      this.toggleAttribute(attr, !!value);
    }
  });
  // `invalid` is the default of a value that is not a keyword, when it is not the default of a missing value.
  const keyword =
    (values, invalid) =>
    (attr, fallback = '') => ({
      get() {
        const value = this.getAttribute(attr)?.toLowerCase();
        return values.includes(value) ? value : value === undefined ? fallback : (invalid ?? fallback);
      },
      set(value) {
        this.setAttribute(attr, value);
      }
    });
  define('', 'accessKey autocapitalize', string);
  define('', 'enterKeyHint', keyword(['enter', 'done', 'go', 'next', 'previous', 'search', 'send']));
  define('', 'inputMode', keyword(['none', 'text', 'tel', 'url', 'email', 'numeric', 'decimal', 'search']));
  define('', 'dir', keyword(['ltr', 'rtl', 'auto']));
  define('a area', 'hreflang ping', string);
  define('a title script', 'text', () => ({
    get() {
      return this.textContent;
    },
    set(value) {
      this.textContent = value;
    }
  }));
  define(
    'a area img iframe link script',
    'referrerPolicy',
    keyword([
      'no-referrer',
      'no-referrer-when-downgrade',
      'same-origin',
      'origin',
      'strict-origin',
      'origin-when-cross-origin',
      'strict-origin-when-cross-origin',
      'unsafe-url'
    ])
  );
  define('img link script', 'fetchPriority=auto', keyword(['high', 'low']));
  define('button input', 'formMethod', keyword(['get', 'post', 'dialog'], 'get'));
  define(
    'button input',
    'formEnctype',
    keyword(
      ['application/x-www-form-urlencoded', 'multipart/form-data', 'text/plain'],
      'application/x-www-form-urlencoded'
    )
  );
  define('button input', 'formTarget', string);
  define('button input', 'formAction', attr => ({
    get() {
      const value = this.getAttribute(attr);
      return value ? resolved(value) : document.URL;
    },
    set(value) {
      this.setAttribute(attr, value);
    }
  }));
  define(
    'track',
    'kind=subtitles',
    keyword(['subtitles', 'captions', 'descriptions', 'chapters', 'metadata'])
  );
  define('area', 'shape', string);
  define('img', 'alt sizes srcset useMap', string);
  define('source', 'srcset sizes media type', string);
  define('img', 'isMap', boolean);
  define('img', 'loading=auto', keyword(['lazy', 'eager']));
  define('img', 'decoding=auto', keyword(['sync', 'async']));
  define('img script link video audio', 'crossOrigin', attr => ({
    get() {
      const value = this.getAttribute(attr);
      return value === null
        ? null
        : value.toLowerCase() === 'use-credentials'
          ? 'use-credentials'
          : 'anonymous';
    },
    set(value) {
      if (value === null) this.removeAttribute(attr);
      else this.setAttribute(attr, value);
    }
  }));
  define('input textarea', 'maxLength=-1 minLength=-1', long(0));
  define('input', 'size=20', long(1));
  define('textarea', 'rows=2 cols=20', long(1));
  define('textarea', 'placeholder wrap autocomplete', string);
  define('input', 'placeholder', string);
  define('a embed iframe img object slot details', 'name', string);
  define('embed object ol ul li style', 'type', string);
  define('button fieldset input link optgroup option select textarea', 'disabled', boolean);
  define('input textarea', 'readOnly', boolean);
  define('input select', 'multiple', boolean);
  define('input select textarea', 'required', boolean);
  define('form', 'noValidate', boolean);
  define('button input', 'formNoValidate', boolean);
  define('td th', 'colSpan=1', span(1, 1000));
  define('td th', 'rowSpan=1', span(0, 65534));
  define('td th', 'headers scope abbr', string);
  define('td th', 'width height align vAlign axis', string);
  define('td th', 'noWrap', boolean);
  define('table', 'width align border frame rules summary', string);
  define('td th tr table', 'bgColor', color);
  define('table', 'cellPadding cellSpacing', color);
  define('td th tr tbody thead tfoot col colgroup', 'ch chOff', attr =>
    string(attr === 'ch' ? 'char' : 'charoff')
  );
  define('tr tbody thead tfoot col colgroup', 'align vAlign', string);
  define('col colgroup', 'width', string);
  define('col colgroup', 'span=1', span(1, 1000));
  define('ol', 'start=1', long(-Infinity));
  define('ol', 'reversed', boolean);
  define('li', 'value=0', long(-Infinity));
  define('progress', 'max=1 value=0', double);
  // As in the HTML standard, `max` is at least `min`, the others stay between them, and `high` is at least `low`.
  const meter = (element, name) => {
    const number = (attr, fallback) => {
        const value = parseFloat(element.getAttribute(attr));
        return Number.isFinite(value) ? value : fallback;
      },
      min = number('min', 0),
      max = Math.max(min, number('max', 1)),
      clamp = (value, least = min) => Math.min(max, Math.max(least, value)),
      low = clamp(number('low', min));
    return name === 'min'
      ? min
      : name === 'max'
        ? max
        : name === 'low'
          ? low
          : name === 'high'
            ? clamp(number('high', max), low)
            : clamp(number(name, name === 'value' ? 0 : (min + max) / 2));
  };
  define('meter', 'value min max low high optimum', attr => ({
    get() {
      return meter(this, attr);
    },
    set(value) {
      value = Number(value);
      if (!Number.isFinite(value)) throw new TypeError('The provided double value is non-finite.');
      this.setAttribute(attr, value);
    }
  }));
  const { labels } = Object.getOwnPropertyDescriptors(constraints);
  define('meter progress', 'labels', () => labels);
  define('output', 'htmlFor', () => ({
    get() {
      return (this._htmlFor ??= new DOMTokenList(this, 'for'));
    },
    set(value) {
      this.htmlFor.value = value;
    }
  }));
  define('datalist', 'options', () => ({
    get() {
      return live(
        this,
        'options',
        HTMLCollection,
        () => all(this._m, rec => rec.tag === 'option'),
        { root: this._m, tags: ['option'] }
      );
    }
  }));
  define('script', 'async defer noModule', boolean);
  define('script', 'charset integrity', string);
  define('style', 'media', string);
  define('link', 'integrity sizes', string);
  define(
    'link',
    'as',
    keyword([
      'fetch',
      'audio',
      'audioworklet',
      'document',
      'embed',
      'font',
      'image',
      'manifest',
      'object',
      'paintworklet',
      'report',
      'script',
      'serviceworker',
      'sharedworker',
      'style',
      'track',
      'video',
      'worker',
      'xslt',
      'json'
    ])
  );
  define('iframe', 'name allow srcdoc', string);
  define('details', 'name', string);
  define('iframe', 'allowFullscreen', boolean);
  // `draggable`, `spellcheck` and `translate` are true/false keywords with defaults that depend on the element.
  Object.defineProperties(HTMLElement.prototype, {
    draggable: {
      configurable: true,
      enumerable: true,
      get() {
        const value = this.getAttribute('draggable')?.toLowerCase();
        return (
          value === 'true' ||
          (value !== 'false' &&
            (this.localName === 'img' || (this.localName === 'a' && this.hasAttribute('href'))))
        );
      },
      set(value) {
        this.setAttribute('draggable', !!value);
      }
    },
    spellcheck: {
      configurable: true,
      enumerable: true,
      get() {
        for (let node = this; node; node = node.parentElement) {
          const value = node.getAttribute('spellcheck')?.toLowerCase();
          if (value === '' || value === 'true') return true;
          if (value === 'false') return false;
        }
        return true;
      },
      set(value) {
        this.setAttribute('spellcheck', !!value);
      }
    },
    translate: {
      configurable: true,
      enumerable: true,
      get() {
        for (let node = this; node; node = node.parentElement) {
          const value = node.getAttribute('translate')?.toLowerCase();
          if (value === '' || value === 'yes') return true;
          if (value === 'no') return false;
        }
        return true;
      },
      set(value) {
        this.setAttribute('translate', value ? 'yes' : 'no');
      }
    },
    hidden: {
      configurable: true,
      enumerable: true,
      get() {
        const value = this.getAttribute('hidden');
        return value === null ? false : value.toLowerCase() === 'until-found' ? 'until-found' : true;
      },
      set(value) {
        if (!value) this.removeAttribute('hidden');
        else
          this.setAttribute(
            'hidden',
            typeof value === 'string' && value.toLowerCase() === 'until-found' ? 'until-found' : ''
          );
      }
    },
    nonce: {
      configurable: true,
      enumerable: true,
      get() {
        return this._nonce ?? this.getAttribute('nonce') ?? '';
      },
      set(value) {
        this._nonce = String(value);
      }
    }
  });
  define('progress', 'position', () => ({
    get() {
      return this.hasAttribute('value') ? Math.min(Math.max(this.value, 0), this.max) / this.max : -1;
    }
  }));
  Object.defineProperty(Document.prototype, 'dir', {
    configurable: true,
    get() {
      return this.documentElement?.dir ?? '';
    },
    set(value) {
      if (this.documentElement) this.documentElement.dir = value;
    }
  });
}
{
  const kids = (el, ...tags) => el._m.kids.filter(kid => tags.includes(kid.tag)).map(of);
  const rows = el =>
    kids(el, 'tr', 'thead', 'tbody', 'tfoot').flatMap(child =>
      child.localName === 'tr' ? [child] : kids(child, 'tr')
    );
  const insertRow = (section, index, all = kids(section, 'tr')) => {
    if (index < -1 || index > all.length) throw new DOMException('Row index out of range', 'IndexSizeError');
    const row = document.createElement('tr');
    return index === -1 || index === all.length
      ? (all.at(-1)?.parentNode ?? section).appendChild(row)
      : (all[index].before(row) ?? row);
  };
  const remove = (list, index) => {
    const item = list.at(index);
    if (!item || index < -1 || index >= list.length)
      throw new DOMException('Index out of range', 'IndexSizeError');
    item.remove();
  };
  const section = (table, tag, before) =>
    kids(table, tag)[0] ?? table.insertBefore(document.createElement(tag), before?.() ?? null);
  Object.defineProperties(
    HTMLTableElement.prototype,
    Object.getOwnPropertyDescriptors({
      get caption() {
        return kids(this, 'caption')[0] ?? null;
      },
      get tHead() {
        return kids(this, 'thead')[0] ?? null;
      },
      get tFoot() {
        return kids(this, 'tfoot')[0] ?? null;
      },
      get tBodies() {
        return live(this, 'tBodies', HTMLCollection, () => kids(this, 'tbody'), {
          root: this._m,
          tags: ['tbody']
        });
      },
      get rows() {
        return live(this, 'rows', HTMLCollection, () => rows(this), {
          root: this._m,
          tags: ['tr', 'thead', 'tbody', 'tfoot']
        });
      },
      createCaption() {
        return section(this, 'caption', () => this.firstChild);
      },
      createTHead() {
        return section(this, 'thead', () => kids(this, 'tbody', 'tfoot', 'tr')[0]);
      },
      createTFoot() {
        return section(this, 'tfoot');
      },
      createTBody() {
        return this.insertBefore(
          document.createElement('tbody'),
          kids(this, 'tbody').at(-1)?.nextSibling ?? null
        );
      },
      deleteCaption() {
        this.caption?.remove();
      },
      deleteTHead() {
        this.tHead?.remove();
      },
      deleteTFoot() {
        this.tFoot?.remove();
      },
      insertRow(index = -1) {
        const all = rows(this);
        return all.length || kids(this, 'tbody').length
          ? insertRow(kids(this, 'tbody').at(-1) ?? this, index, all)
          : this.appendChild(document.createElement('tbody')).appendChild(document.createElement('tr'));
      },
      deleteRow(index) {
        remove(rows(this), index);
      }
    })
  );
  Object.defineProperties(
    HTMLTableSectionElement.prototype,
    Object.getOwnPropertyDescriptors({
      get rows() {
        return live(this, 'rows', HTMLCollection, () => kids(this, 'tr'), { root: this._m, tags: ['tr'] });
      },
      insertRow(index = -1) {
        return insertRow(this, index);
      },
      deleteRow(index) {
        remove(kids(this, 'tr'), index);
      }
    })
  );
  Object.defineProperties(
    HTMLTableRowElement.prototype,
    Object.getOwnPropertyDescriptors({
      get cells() {
        return live(this, 'cells', HTMLCollection, () => kids(this, 'td', 'th'), {
          root: this._m,
          tags: ['td', 'th']
        });
      },
      get rowIndex() {
        const table = this.closest('table');
        return table ? rows(table).indexOf(this) : -1;
      },
      get sectionRowIndex() {
        return this.parentNode ? kids(this.parentNode, 'tr').indexOf(this) : -1;
      },
      insertCell(index = -1) {
        const cells = kids(this, 'td', 'th');
        if (index < -1 || index > cells.length)
          throw new DOMException('Cell index out of range', 'IndexSizeError');
        const cell = document.createElement('td');
        return index === -1 || index === cells.length
          ? this.appendChild(cell)
          : this.insertBefore(cell, cells[index]);
      },
      deleteCell(index) {
        remove(kids(this, 'td', 'th'), index);
      }
    })
  );
  Object.defineProperty(HTMLTableCellElement.prototype, 'cellIndex', {
    get() {
      return this.parentNode ? kids(this.parentNode, 'td', 'th').indexOf(this) : -1;
    },
    configurable: true
  });
}
load(json(call('dom.tree', 0)));
const document = (globalThis.document = wrap(0));
globalThis.window = globalThis.self = globalThis.top = globalThis.parent = globalThis.frames = globalThis;
// A shared worker runs this script after it sets its own `name` and `close()`.
let windowName = '';
if (!Object.hasOwn(globalThis, 'name'))
  Object.defineProperty(globalThis, 'name', {
    get: () => windowName,
    set: value => void (windowName = String(value)),
    enumerable: true,
    configurable: true
  });
Object.defineProperties(globalThis, {
  isSecureContext: { value: true, enumerable: true, configurable: true },
  origin: {
    get: () => location.origin,
    set: value => Object.defineProperty(globalThis, 'origin', { value, writable: true, enumerable: true, configurable: true }),
    enumerable: true,
    configurable: true
  },
  closed: { get: () => false, enumerable: true, configurable: true },
  opener: { value: null, writable: true, enumerable: true, configurable: true }
});
for (const name of ['focus', 'blur', 'print', 'stop']) globalThis[name] = { [name]() {} }[name];
if (!Object.hasOwn(globalThis, 'close'))
  globalThis.close = function close() {
    call('dom.open', 'close', 0);
  };
selection = new Selection();
attachDeclarative();
for (const name of ['addEventListener', 'removeEventListener', 'dispatchEvent'])
  globalThis[name] = Node.prototype[name].bind(globalThis);
// Other windows wake this one with `storage` events only while it has a listener for them.
const listen = globalThis.addEventListener,
  unlisten = globalThis.removeEventListener;
let storing = false;
const storage = () => {
  const on = (events.get(globalThis)?.get('storage')?.length ?? 0) > 0;
  if (on !== storing) host('web.storage.local.listen', (storing = on));
};
globalThis.addEventListener = function addEventListener(name, fn, options) {
  listen(name, fn, options);
  if (String(name) === 'storage') {
    storage();
    options?.signal?.addEventListener?.('abort', storage, { once: true });
  }
};
globalThis.removeEventListener = function removeEventListener(name, fn, options) {
  unlisten(name, fn, options);
  if (String(name) === 'storage') storage();
};
Object.assign(globalThis, {
  CSSPositionTryRule,
  CSSPositionTryDescriptors,
  ContentVisibilityAutoStateChangeEvent,
  SnapEvent,
  ElementImage,
  CanvasPaintEvent,
  ElementGeometryUpdateEvent,
  ImageBitmap,
  ImageBitmapRenderingContext,
  OffscreenCanvas,
  OffscreenCanvasRenderingContext2D,
  Screen,
  ScreenOrientation,
  CanvasGradient,
  Path2D,
  CanvasPattern,
  DOMMatrix,
  DOMMatrixReadOnly,
  DOMPoint,
  DOMPointReadOnly,
  DOMQuad,
  TextMetrics,
  AudioContext,
  OfflineAudioContext,
  AudioNode,
  AudioParam,
  AudioScheduledSourceNode,
  GainNode,
  BiquadFilterNode,
  OscillatorNode,
  PeriodicWave,
  AudioBuffer,
  AudioBufferSourceNode,
  AudioDestinationNode,
  Node,
  CharacterData,
  Text,
  Comment,
  DocumentType,
  Attr,
  NamedNodeMap,
  NodeList,
  HTMLCollection,
  DOMTokenList,
  Element,
  HTMLElement,
  SVGElement,
  SVGSVGElement,
  SVGAnimatedString,
  HTMLSlotElement,
  HTMLInputElement,
  HTMLTextAreaElement,
  HTMLSelectElement,
  HTMLOptionElement,
  HTMLOptGroupElement,
  HTMLOptionsCollection,
  HTMLButtonElement,
  HTMLFieldSetElement,
  HTMLOutputElement,
  HTMLFormElement,
  HTMLFormControlsCollection,
  HTMLDialogElement,
  HTMLDetailsElement,
  HTMLLabelElement,
  ValidityState,
  DOMRectList,
  WheelEvent,
  ToggleEvent,
  CommandEvent,
  SubmitEvent,
  HTMLDocument: Document,
  HTMLImageElement,
  HTMLCanvasElement,
  HTMLMediaElement,
  HTMLVideoElement,
  HTMLAudioElement,
  Audio,
  MediaError,
  TimeRanges,
  HTMLTemplateElement,
  Document,
  DocumentFragment,
  TreeWalker,
  NodeIterator,
  XMLSerializer,
  Range,
  Selection,
  DOMRect,
  DOMRectReadOnly: DOMRect,
  MutationObserver,
  MutationRecord,
  ResizeObserver,
  ResizeObserverEntry,
  ResizeObserverSize,
  IntersectionObserver,
  IntersectionObserverEntry,
  UIEvent,
  MouseEvent,
  PointerEvent,
  KeyboardEvent,
  FocusEvent,
  InputEvent,
  CompositionEvent,
  CanvasRenderingContext2D,
  ImageData,
  DataTransfer,
  FileList,
  ClipboardEvent,
  DragEvent,
  StaticRange,
  customElements,
  CustomElementRegistry,
  ShadowRoot,
  CSSStyleSheet,
  DOMParser,
  CSS,
  StyleSheet,
  StyleSheetList,
  MediaList,
  CSSRule,
  CSSRuleList,
  CSSGroupingRule,
  CSSStyleRule,
  CSSMediaRule,
  CSSSupportsRule,
  CSSContainerRule,
  CSSLayerBlockRule,
  CSSLayerStatementRule,
  CSSKeyframesRule,
  CSSKeyframeRule,
  CSSFontFaceRule,
  CSSPropertyRule,
  CSSImportRule,
  CSSStyleDeclaration,
  AnimationEvent,
  BeforeUnloadEvent,
  CustomStateSet,
  Highlight,
  HighlightRegistry,
  XMLDocument,
  CDATASection,
  ProcessingInstruction,
  ElementInternals,
  FormDataEvent,
  HashChangeEvent,
  PageTransitionEvent,
  PopStateEvent,
  RadioNodeList,
  StorageEvent,
  TransitionEvent
});
Object.defineProperty(ShadowRoot.prototype, 'adoptedStyleSheets', adoptedProperty);
Object.defineProperty(Document.prototype, 'adoptedStyleSheets', adoptedProperty);
Object.defineProperty(Document.prototype, 'styleSheets', {
  configurable: true,
  get() {
    return styleSheetsOf(this);
  }
});
const ownSheet = node => {
  let inert = !node.isConnected;
  for (let rec = node._m.up; rec && !inert; rec = rec.up)
    inert = rec.tag === 'template' || rec.tag === 'noscript';
  return inert ? (node._sheet = null) : (node._sheet ??= new CSSStyleSheet({}, node));
};
Object.defineProperty(HTMLStyleElement.prototype, 'sheet', {
  configurable: true,
  get() {
    return ownSheet(this);
  }
});
// A stylesheet link loads a sheet of the build, a local file, or a remote sheet with the httpImport feature. With
// `keep`, a link that has a sheet keeps it.
HTMLLinkElement.prototype._loadSheet = function (keep = false) {
  // A detached link loads nothing, but drops the sheet of its old `href`, so it loads the new one when it joins.
  if (!this.isConnected) {
    if (!keep) call('dom.link', this._id, null);
    return;
  }
  const href = this.getAttribute('href'),
    rel = this.getAttribute('rel') ?? '';
  // As in Chrome, a link that stops being a stylesheet drops its sheet, but its load still fires its event.
  if (!href || !/(^|\s)stylesheet(\s|$)/i.test(rel) || /(^|\s)alternate(\s|$)/i.test(rel)) {
    call('dom.link', this._id, null);
    return;
  }
  const load = (this._sheetLoad = {}),
    url = resolved(href),
    current = () => load === this._sheetLoad && this.isConnected;
  (async () => {
    let done = call('dom.link', this._id, url, null, keep);
    if (done?.request !== undefined) done = await new Promise(resolve => decodes.set(done.request, resolve));
    else if (done === 'remote') {
      const response = await fetch(url),
        text = response.ok && (await response.text());
      done = text !== false && current() && call('dom.link', this._id, url, text);
    }
    return done;
  })()
    .catch(() => false)
    .then(done => {
      if (keep) this._pageSheet ??= url;
      if (current()) this._sheetUrl = done ? url : null;
      this._linked = undefined;
      this._sheet = null;
      setTimeout(() => {
        if (current()) dispatch(this, new Event(done ? 'load' : 'error'));
      });
    });
};
HTMLLinkElement.prototype.setAttribute = function (name, value) {
  HTMLElement.prototype.setAttribute.call(this, name, value);
  if (name === 'href' || name === 'rel') this._loadSheet();
};
HTMLLinkElement.prototype.removeAttribute = function (name) {
  HTMLElement.prototype.removeAttribute.call(this, name);
  if (name === 'href' || name === 'rel') this._loadSheet();
};
Object.defineProperty(HTMLLinkElement.prototype, 'sheet', {
  configurable: true,
  get() {
    return /(^|\s)stylesheet(\s|$)/i.test(this.getAttribute('rel') ?? '') &&
      (this._linked ??= call('dom.css', this._id) !== null)
      ? ownSheet(this)
      : null;
  }
});
// `omapp run` swaps the text of changed sheets: page `<style>` and `<link>` elements that the parser made, by node,
// and CSS modules by file. The hook returns false when a sheet is gone, and the page reloads.
if (internal.__omappDev) {
  const parsed = new Map(),
    modules = new Map();
  for (const rec of records) if (rec?.tag === 'style' || rec?.tag === 'link') parsed.set(rec.id, rec);
  // A sheet of a `<link>` is kept by URL: every link that shows it takes the new text, also later ones.
  const linkSwap = (url, text, own) => {
    const links = [...document.querySelectorAll('link')].filter(
      link => link._sheetUrl === url || (link === own && link._sheetUrl === undefined)
    );
    call(
      'dom.linkSwap',
      url,
      text,
      links.map(link => link._id)
    );
    for (const link of links) {
      link._linked = undefined;
      link._sheet = null;
    }
  };
  internal.__omappSheets = list =>
    list.every(([key, text]) => {
      if (typeof key === 'string' && key.startsWith('sheet-')) {
        linkSwap(resolved('/' + key.slice(6)), text);
        return true;
      }
      const rec = typeof key === 'number' ? parsed.get(key) : modules.get(key)?._m;
      if (!rec || (typeof key === 'number' && records[key] !== rec) || !of(rec).isConnected) return false;
      if (rec.tag === 'style') of(rec).textContent = text;
      else linkSwap(of(rec)._pageSheet ?? resolved(rec.attrs.get('href') ?? ''), text, of(rec));
      return true;
    });
  internal.__omappStyle = ([file, text]) => {
    const sheet = document.createElement('style');
    sheet.textContent = text;
    document.head.append(sheet);
    modules.set(file, sheet);
    return text;
  };
}
Object.defineProperty(Node.prototype, 'baseURI', {
  configurable: true,
  get() {
    return document.baseURI;
  }
});
globalThis.Option = function Option(text = '', value, defaultSelected = false, selected = false) {
  const option = document.createElement('option');
  if (text !== '') option.text = text;
  if (value !== undefined) option.value = value;
  option.defaultSelected = defaultSelected;
  option.selected = selected;
  return option;
};
const handler = (target, name) => internal.__omappHandlers(target, [name]);
const globalHandlers =
  'abort auxclick beforeinput beforematch beforetoggle blur cancel canplay canplaythrough change click close command contentvisibilityautostatechange contextlost contextmenu contextrestored copy cuechange cut dblclick drag dragend dragenter dragleave dragover dragstart drop durationchange emptied ended error focus formdata input invalid keydown keypress keyup load loadeddata loadedmetadata loadstart mousedown mouseenter mouseleave mousemove mouseout mouseover mouseup paste pause play playing progress ratechange reset resize scroll scrollend scrollsnapchange scrollsnapchanging securitypolicyviolation seeked seeking select selectionchange selectstart slotchange stalled submit suspend timeupdate toggle volumechange waiting wheel animationstart animationiteration animationend animationcancel transitionrun transitionstart transitionend transitioncancel gotpointercapture lostpointercapture pointerdown pointermove pointerrawupdate pointerup pointercancel pointerover pointerout pointerenter pointerleave'.split(
    ' '
  );
for (const name of globalHandlers)
  for (const target of [HTMLElement.prototype, SVGElement.prototype, Document.prototype])
    handler(target, name);
handler(Document.prototype, 'readystatechange');
handler(Document.prototype, 'visibilitychange');
handler(Screen.prototype, 'change');
handler(ScreenOrientation.prototype, 'change');
handler(HTMLCanvasElement.prototype, 'paint');
handler(HTMLCanvasElement.prototype, 'elementgeometryupdate');
for (const name of ['fullscreenchange', 'fullscreenerror'])
  for (const target of [Element.prototype, Document.prototype]) handler(target, name);
for (const name of [
  ...globalHandlers,
  ...'afterprint beforeprint beforeunload hashchange languagechange message messageerror offline online pagehide pageshow popstate rejectionhandled storage unhandledrejection unload'.split(
    ' '
  )
])
  if (!Object.hasOwn(globalThis, 'on' + name)) handler(globalThis, name);
for (const [name, Type] of Object.entries(globalThis))
  if (
    typeof Type === 'function' &&
    Type.prototype &&
    (Type.prototype instanceof Node ||
      Type === Event ||
      Type.prototype instanceof Event ||
      /^(HTML|SVG|DOM|Node|Text|Comment|Attr|Range|Selection|Tree|Mutation|Resize|Intersection|Validity|Static|XML|CSS|ShadowRoot|Custom|Image|Canvas|Font|Media|Data|Clipboard|Drag|Composition|Input|Focus|Keyboard|Mouse|Pointer|Wheel|UI|Toggle|Command|Submit|Offscreen|Screen|ElementImage|FileList|Highlight)/.test(
        name
      )) &&
    !Object.hasOwn(Type.prototype, Symbol.toStringTag)
  )
    Object.defineProperty(Type.prototype, Symbol.toStringTag, {
      configurable: true,
      value: name === 'HTMLDocument' ? 'Document' : name
    });
Object.defineProperty(globalThis, Symbol.toStringTag, { configurable: true, value: 'Window' });
internal.__omappScript = node => {
  currentScript = node ?? null;
};
internal.__omappLoaded = () => {
  readyState = 'interactive';
  const interactive = performance.now();
  // As in Chrome, the fragment of the URL shows its target when the page is parsed.
  const target = location.hash.length > 1 && document.getElementById(decodeURIComponent(location.hash.slice(1)));
  if (target) {
    document._reveal(target);
    document._target(target);
    target.scrollIntoView();
  }
  dispatch(document, trusted(new Event('readystatechange')));
  dispatch(document, trusted(new Event('DOMContentLoaded', { bubbles: true })));
  // The page comes from app files, so the request and response times are the start of the navigation.
  const navigation = internal.__omappTiming('navigation', location.href, 0, {
    initiatorType: 'navigation',
    type: 'navigate',
    redirectCount: 0,
    unloadEventStart: 0,
    unloadEventEnd: 0,
    domInteractive: interactive,
    domContentLoadedEventStart: interactive,
    domContentLoadedEventEnd: performance.now(),
    domComplete: 0,
    loadEventStart: 0,
    loadEventEnd: 0,
    responseStatus: 200,
    responseEnd: 0
  });
  // Like Chrome, the first focusable `autofocus` element takes focus after the parse, unless a script moved the focus.
  setTimeout(() => {
    if (!active) [...document.querySelectorAll('[autofocus]')].find(focusable)?.focus();
  }, 0);
  const images = [];
  find(document._m, rec => {
    if (rec.tag === 'img') {
      const loading = rec.ref?.deref()?._loading;
      if (loading) images.push(loading.catch(() => {}));
    }
    return false;
  });
  Promise.all(images).then(() =>
    setTimeout(() => {
      readyState = 'complete';
      navigation.domComplete = navigation.loadEventStart = performance.now();
      dispatch(document, trusted(new Event('readystatechange')));
      dispatch(globalThis, new Event('load'));
      navigation._end((navigation.loadEventEnd = performance.now()));
      dispatch(globalThis, trusted(new PageTransitionEvent('pageshow')));
    }, 0)
  );
};
internal.__omappPaintTiming = (name, ago) => internal.__omappTiming('paint', name, performance.now() - ago);
globalThis.postMessage ??= (message, options, transfer) => {
  const data = structuredClone(message, {
    transfer: Array.isArray(options) ? options : (transfer ?? options?.transfer)
  });
  setTimeout(() =>
    dispatch(
      globalThis,
      trusted(new MessageEvent('message', { data, origin: location.origin, source: globalThis }))
    )
  );
};
// There is no camera, microphone or screen capture, so feature checks find no devices and do not throw.
{
  const token = Symbol();
  const unsupported = () => Promise.reject(new DOMException('Media capture is not supported', 'NotSupportedError'));
  class MediaDevices extends EventTarget {
    constructor(key) {
      if (key !== token) throw new TypeError('Illegal constructor');
      super();
    }
    enumerateDevices() {
      return Promise.resolve([]);
    }
    getSupportedConstraints() {
      return {};
    }
    getUserMedia() {
      return unsupported();
    }
    getDisplayMedia() {
      return unsupported();
    }
  }
  internal.__omappHandlers(MediaDevices.prototype, ['devicechange']);
  Object.defineProperty(navigator, 'mediaDevices', { value: new MediaDevices(token), enumerable: true, configurable: true });
  globalThis.MediaDevices = MediaDevices;
}
// As in Chrome, an idle period lasts until the next frame while the page animates, else 50 ms. Callbacks that wait
// longer than their timeout run at once.
const idleCallbacks = new Map();
let idleId = 0,
  idleTimer;
const runIdle = () => {
  idleTimer = undefined;
  const now = performance.now(),
    deadline =
      frameRequested || animationFrames.size
        ? lastFrame + Math.max(1, Math.ceil((now - lastFrame) / frameGap)) * frameGap
        : now + 50;
  for (const [id, [callback, timeout]] of [...idleCallbacks]) {
    const late = performance.now() >= timeout;
    if (!late && performance.now() >= deadline) continue;
    idleCallbacks.delete(id);
    try {
      callback({ didTimeout: late, timeRemaining: () => (late ? 0 : Math.max(0, deadline - performance.now())) });
    } catch (error) {
      report(error);
    }
  }
  if (idleCallbacks.size) idleTimer ??= setTimeout(runIdle, Math.max(1, deadline - performance.now()));
};
globalThis.requestIdleCallback = (callback, options) => {
  if (typeof callback !== 'function') throw new TypeError('Expected an idle callback');
  const id = ++idleId,
    timeout = Number(options?.timeout) > 0 ? performance.now() + Number(options.timeout) : Infinity;
  idleCallbacks.set(id, [callback, timeout]);
  idleTimer ??= setTimeout(runIdle, 0);
  return id;
};
globalThis.cancelIdleCallback = id => idleCallbacks.delete(id);
globalThis.Image = function Image(width, height) {
  const image = document.createElement('img');
  if (width !== undefined) image.width = width;
  if (height !== undefined) image.height = height;
  return image;
};
