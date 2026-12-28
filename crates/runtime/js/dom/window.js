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
// The HTML rules for parsing integers and floating-point numbers. NaN is an error.
const int = text => {
  if (text == null) return NaN;
  let at = 0,
    code = text.charCodeAt(0);
  while (code === 32 || (code >= 9 && code <= 13 && code !== 11)) code = text.charCodeAt(++at);
  const sign = code === 45 ? -1 : 1;
  if (code === 43 || code === 45) code = text.charCodeAt(++at);
  if (!(code >= 48 && code <= 57)) return NaN;
  let value = 0;
  for (; code >= 48 && code <= 57; code = text.charCodeAt(++at)) value = value * 10 + code - 48;
  return sign * value + 0;
};
const float = text => {
  const match = /^[\t\n\f\r ]*([-+]?(?:\d+(?:\.\d*)?|\.\d+)(?:[eE][-+]?\d+)?)/.exec(text ?? ''),
    value = match ? +match[1] : NaN;
  return Number.isFinite(value) ? value + 0 : NaN;
};
const htmlTypes = new Map([
  ['canvas', HTMLCanvasElement],
  ['img', HTMLImageElement],
  ['video', HTMLVideoElement],
  ['audio', HTMLAudioElement],
  ['track', HTMLTrackElement],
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
  UList: 'ul',
  Unknown: ''
})) {
  const key = 'HTML' + name + 'Element',
    Type = (globalThis[key] = { [key]: class extends HTMLElement {} }[key]);
  for (const tag of tags.split(' ')) if (tag) htmlTypes.set(tag, Type);
}
// In a page worker, `globalThis` is not the global object here, see `pageWorker`.
const {
  HTMLDataListElement, HTMLLinkElement, HTMLMeterElement, HTMLProgressElement, HTMLScriptElement, HTMLStyleElement,
  HTMLTableCellElement, HTMLTableElement, HTMLTableRowElement, HTMLTableSectionElement, HTMLUnknownElement
} = globalThis;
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
for (const tag of ['a', 'area', 'link'])
  Object.defineProperty(htmlTypes.get(tag).prototype, 'relList', {
    configurable: true,
    get() {
      return (this._relList ??= new DOMTokenList(this, 'rel'));
    }
  });
{
  // Reflected content attributes of the HTML standard, by one tag of each class. A name is `idl`,
  // `idl=attribute` or `idl:kind`, and the attribute is the lowercase IDL name by default. Kinds: none
  // string, `n` string with null as "", `u` URL, `a` form action URL, `b` boolean, `e` enum (key in `enums`),
  // `l` long, `L` long that is not negative, `U` unsigned long, `P` unsigned long above zero, `F` the same
  // with fallback, `C` clamped unsigned long (`default,min,max`), `d` double, `D` double above zero. A number
  // after the kind is the default.
  const table = [
    ['', 'title lang accessKey inert:b autofocus:b dir:edir enterKeyHint:ehint'],
    ['', 'inputMode:emode'],
    ['a', 'href:u target download ping rel hreflang type referrerPolicy:ereferrer coords charset name rev'],
    ['a', 'shape'],
    ['area', 'href:u alt coords shape target download ping rel hreflang type referrerPolicy:ereferrer'],
    ['area', 'noHref:b'],
    ['audio video', 'src:u crossOrigin:ecors preload:epreload autoplay:b loop:b controls:b'],
    ['audio video', 'defaultMuted=muted:b loading:eloading'],
    ['base', 'href:u target'],
    ['blockquote ins', 'cite:u'],
    ['body', 'text:n link:n vLink:n aLink:n bgColor:n background'],
    ['br', 'clear'],
    ['button', 'disabled:b formAction:a formEnctype:eformEnctype formMethod:eformMethod formNoValidate:b'],
    ['button', 'formTarget name value'],
    ['caption div h1 legend p', 'align'],
    ['col tbody tr td', 'align ch=char chOff=charoff vAlign'],
    ['col', 'span:C1,1,1000 width'],
    ['data', 'value'],
    ['details', 'open:b name'],
    ['dialog', 'open:b'],
    ['dir dl menu ul', 'compact:b'],
    ['embed', 'src:u type width height align name'],
    ['fieldset', 'disabled:b name'],
    ['font', 'color:n face size'],
    ['form', 'acceptCharset=accept-charset action:a autocomplete:eautocomplete enctype:eenctype'],
    ['form', 'encoding=enctype:eenctype method:emethod name noValidate:b target rel'],
    ['frame iframe', 'src:u name scrolling frameBorder longDesc:u marginHeight:n marginWidth:n'],
    ['frame', 'noResize:b'],
    ['frameset', 'cols rows'],
    ['hr', 'align color noShade:b size width'],
    ['html', 'version'],
    ['iframe', 'srcdoc allow allowFullscreen:b width height referrerPolicy:ereferrer loading:eimgLoading'],
    ['iframe', 'align'],
    ['img', 'alt src:u srcset sizes crossOrigin:ecors useMap isMap:b referrerPolicy:ereferrer'],
    ['img', 'decoding:edecoding loading:eimgLoading fetchPriority:epriority name lowsrc:u align hspace:U'],
    ['img', 'vspace:U longDesc:u border:n'],
    ['input', 'accept alt autocomplete defaultChecked=checked:b dirName disabled:b formAction:a formTarget'],
    ['input', 'formEnctype:eformEnctype formMethod:eformMethod formNoValidate:b height:U width:U max min'],
    ['input', 'maxLength:L minLength:L multiple:b name pattern placeholder readOnly:b required:b size:P20'],
    ['input', 'src:u step switch:b defaultValue=value align useMap'],
    ['label', 'htmlFor=for'],
    ['li', 'value:l type'],
    ['link', 'href:u crossOrigin:ecors rel as:eas media integrity hreflang type referrerPolicy:ereferrer'],
    ['link', 'fetchPriority:epriority disabled:b sizes imageSrcset imageSizes charset rev target'],
    ['map output slot', 'name'],
    ['marquee', 'behavior:ebehavior bgColor direction:edirection height hspace:U scrollAmount:U6'],
    ['marquee', 'scrollDelay:U85 trueSpeed:b vspace:U width'],
    ['meta', 'name httpEquiv=http-equiv content media scheme'],
    ['object', 'data:u type name useMap width height align archive code declare:b hspace:U standby vspace:U'],
    ['object', 'codeBase:u codeType border:n'],
    ['ol', 'reversed:b start:l1 type compact:b'],
    ['optgroup', 'disabled:b label'],
    ['option', 'disabled:b defaultSelected=selected:b'],
    ['param', 'name value type valueType'],
    ['pre', 'width:l'],
    ['progress', 'max:D1 value:d'],
    ['script', 'src:u type noModule:b async:b defer:b crossOrigin:ecors integrity referrerPolicy:ereferrer'],
    ['script', 'fetchPriority:epriority charset event htmlFor=for'],
    ['select', 'autocomplete disabled:b multiple:b name required:b size:U'],
    ['source', 'src:u type srcset sizes media width:U height:U'],
    ['style', 'media type'],
    ['table', 'align border frame rules summary width bgColor:n cellPadding:n cellSpacing:n'],
    ['td', 'colSpan:C1,1,1000 rowSpan:C1,0,65534 headers scope:escope abbr axis height width noWrap:b'],
    ['td tr', 'bgColor:n'],
    ['textarea', 'autocomplete cols:F20 dirName disabled:b maxLength:L minLength:L name placeholder'],
    ['textarea', 'readOnly:b required:b rows:F2 wrap'],
    ['time del', 'dateTime'],
    ['track', 'kind:ekind src:u srclang label default:b'],
    ['ul', 'type'],
    ['video', 'width:U height:U poster:u playsInline:b']
  ];
  // Keywords, then the missing value default and the invalid value default. `!` is null for a nullable value.
  const forms = 'application/x-www-form-urlencoded multipart/form-data text/plain',
    enums = {
      dir: 'ltr rtl auto',
      hint: 'enter done go next previous search send',
      mode: 'none text tel url email numeric decimal search',
      referrer:
        'no-referrer no-referrer-when-downgrade same-origin origin strict-origin origin-when-cross-origin ' +
        'strict-origin-when-cross-origin unsafe-url',
      cors: 'anonymous use-credentials|!|anonymous',
      priority: 'high low auto|auto',
      loading: 'lazy eager|eager',
      imgLoading: 'lazy eager|auto',
      decoding: 'sync async auto|auto',
      preload: 'none metadata auto|metadata|auto',
      kind: 'subtitles captions descriptions chapters metadata|subtitles|metadata',
      formEnctype: forms + '||application/x-www-form-urlencoded',
      formMethod: 'get post dialog||get',
      enctype: forms + '|application/x-www-form-urlencoded',
      method: 'get post dialog|get',
      autocomplete: 'on off|on',
      scope: 'row col rowgroup colgroup',
      behavior: 'scroll slide alternate|scroll',
      direction: 'up right down left|left',
      as:
        'fetch audio audioworklet document embed font image json manifest object paintworklet report ' +
        'script serviceworker sharedworker style track video worker xslt'
    };
  for (const key in enums) {
    const [keywords, missing = '', invalid = missing] = enums[key].split('|');
    enums[key] = [keywords.split(' '), missing === '!' ? null : missing, invalid];
  }
  const format = /^(\w+)(?:=([\w-]+))?(?::(\w)(.*))?$/;
  for (const [tags, names] of table)
    for (const tag of tags.split(' ')) {
      // As in browsers, a `setAttribute` method set on the element itself is not used.
      const proto = tag ? htmlTypes.get(tag).prototype : HTMLElement.prototype;
      for (const token of names.split(' ')) {
        const [, name, attr = name.toLowerCase(), kind = '', arg] = format.exec(token),
          [fallback = kind === 'L' ? -1 : kind === 'P' || kind === 'F' ? 1 : 0, min, max] = arg
            ? arg.split(',').map(Number)
            : [],
          least = kind === 'l' ? -2147483648 : kind === 'P' || kind === 'F' ? 1 : 0;
        let descriptor;
        if (kind === 'b')
          descriptor = {
            get() {
              return this._m.attrs.has(attr);
            },
            set(value) {
              if (value) proto.setAttribute.call(this, attr, '');
              else proto.removeAttribute.call(this, attr);
            }
          };
        else if (kind === 'e') {
          const [keywords, missing, invalid] = enums[arg];
          descriptor = {
            get() {
              const value = this._m.attrs.get(attr);
              if (value === undefined) return missing;
              const lower = value.toLowerCase();
              // `toLowerCase()` maps the Kelvin sign to `k`, but keywords ignore only ASCII case.
              return keywords.includes(lower) && !value.includes('\u212a') ? lower : invalid;
            },
            set(value) {
              if (missing === null && value == null) proto.removeAttribute.call(this, attr);
              else proto.setAttribute.call(this, attr, value);
            }
          };
        } else if (kind === 'd' || kind === 'D')
          descriptor = {
            get() {
              const value = float(this._m.attrs.get(attr));
              return value > 0 || (kind === 'd' && !Number.isNaN(value)) ? value : fallback;
            },
            set(value) {
              value = +value;
              if (!Number.isFinite(value)) throw new TypeError('The provided double value is non-finite.');
              if (kind === 'd' || value > 0) proto.setAttribute.call(this, attr, value);
            }
          };
        else if (kind && 'lLUPFC'.includes(kind))
          descriptor = {
            get() {
              const value = int(this._m.attrs.get(attr));
              return kind === 'C'
                ? value >= 0
                  ? Math.min(Math.max(value, min), max)
                  : fallback
                : value >= least && value <= 2147483647
                  ? value
                  : fallback;
            },
            set(value) {
              if (kind === 'l' || kind === 'L') {
                value |= 0;
                if (value < least) throw new DOMException('The value is negative', 'IndexSizeError');
              } else if ((value >>>= 0) < least || value > 2147483647) {
                if (kind === 'P' && !value) throw new DOMException('The value is zero', 'IndexSizeError');
                value = fallback;
              }
              proto.setAttribute.call(this, attr, value);
            }
          };
        else
          descriptor = {
            get() {
              const value = this._m.attrs.get(attr);
              return kind === 'a' && !value
                ? docView.URL
                : value === undefined || kind === '' || kind === 'n'
                  ? (value ?? '')
                  : resolved(value);
            },
            set(value) {
              proto.setAttribute.call(this, attr, kind === 'n' && value === null ? '' : value);
            }
          };
        descriptor.configurable = descriptor.enumerable = true;
        Object.defineProperty(proto, name, descriptor);
      }
    }
  // As in Chrome, `off` gives `none`, `on` and invalid values give `sentences`.
  Object.defineProperty(HTMLElement.prototype, 'autocapitalize', {
    configurable: true,
    enumerable: true,
    get() {
      const value = this._m.attrs.get('autocapitalize')?.toLowerCase();
      if (!value) return '';
      return value === 'off' || value === 'none' ? 'none' : value === 'words' || value === 'characters' ? value : 'sentences';
    },
    set(value) {
      HTMLElement.prototype.setAttribute.call(this, 'autocapitalize', value);
    }
  });
  for (const tag of ['a', 'title', 'script'])
    Object.defineProperty(htmlTypes.get(tag).prototype, 'text', {
      configurable: true,
      enumerable: true,
      get() {
        return this.textContent;
      },
      set(value) {
        this.textContent = value;
      }
    });
  // As in the HTML standard, `max` is at least `min`, the others stay between them, and `high` is at least `low`.
  for (const name of ['value', 'min', 'max', 'low', 'high', 'optimum'])
    Object.defineProperty(HTMLMeterElement.prototype, name, {
      configurable: true,
      enumerable: true,
      get() {
        const number = (attr, fallback) => {
            const value = float(this._m.attrs.get(attr));
            return Number.isNaN(value) ? fallback : value;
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
      },
      set(value) {
        value = +value;
        if (!Number.isFinite(value)) throw new TypeError('The provided double value is non-finite.');
        this.setAttribute(name, value);
      }
    });
  const { labels } = Object.getOwnPropertyDescriptors(constraints);
  Object.defineProperty(HTMLMeterElement.prototype, 'labels', labels);
  Object.defineProperty(HTMLProgressElement.prototype, 'labels', labels);
  Object.defineProperties(
    HTMLProgressElement.prototype,
    Object.getOwnPropertyDescriptors({
      get position() {
        return this.hasAttribute('value') ? Math.min(Math.max(this.value, 0), this.max) / this.max : -1;
      }
    })
  );
  Object.defineProperties(
    HTMLOutputElement.prototype,
    Object.getOwnPropertyDescriptors({
      get htmlFor() {
        return (this._htmlFor ??= new DOMTokenList(this, 'for'));
      },
      set htmlFor(value) {
        this.htmlFor.value = value;
      }
    })
  );
  Object.defineProperties(
    HTMLDataListElement.prototype,
    Object.getOwnPropertyDescriptors({
      get options() {
        return live(this, 'options', HTMLCollection, () => all(this._m, rec => rec.tag === 'option'), {
          root: this._m,
          tags: ['option']
        });
      }
    })
  );
  for (const [name, attr] of [
    ['fgColor', 'text'],
    ['linkColor', 'link'],
    ['vlinkColor', 'vlink'],
    ['alinkColor', 'alink'],
    ['bgColor', 'bgcolor']
  ])
    Object.defineProperty(Document.prototype, name, {
      configurable: true,
      enumerable: true,
      get() {
        const body = this.body;
        return (body?.localName === 'body' && body._m.attrs.get(attr)) || '';
      },
      set(value) {
        const body = this.body;
        if (body?.localName === 'body') body.setAttribute(attr, value === null ? '' : value);
      }
    });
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
    const row = docView.createElement('tr');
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
    kids(table, tag)[0] ?? table.insertBefore(docView.createElement(tag), before?.() ?? null);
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
          docView.createElement('tbody'),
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
          : this.appendChild(docView.createElement('tbody')).appendChild(docView.createElement('tr'));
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
        const cell = docView.createElement('td');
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
namedDoc = document;
// `location` is unforgeable in Chrome, so no name hides it.
namedSkip = new Set([...Object.getOwnPropertyNames(document), 'nodeType', 'nodeName', 'location']);
docView = { host: null };
document._view = docView;
for (const key of [
  'body', 'head', 'documentElement', 'scrollingElement', 'baseURI', 'URL', 'implementation', 'fullscreen',
  'fullscreenElement', 'exitFullscreen', 'createElement', 'createElementNS', 'createTextNode', 'createComment',
  'createDocumentFragment', 'createRange', 'createTreeWalker', 'caretRangeFromPoint', 'getElementById',
  'querySelector', 'querySelectorAll', 'getRootNode', 'parentNode', 'contains'
]) {
  let at = Document.prototype, own;
  while (!(own = Object.getOwnPropertyDescriptor(at, key))) at = Object.getPrototypeOf(at);
  Object.defineProperty(
    docView,
    key,
    own.get
      ? { get: own.get.bind(document) }
      : { value: (...args) => Document.prototype[key].apply(document, args) }
  );
}
if (namedPending) {
  namedLoaded(namedPending);
  namedPending = null;
}
// Named access on the window, as in Chrome: Rust gives the global object of a page an empty prototype above a proxy,
// and these traps of the proxy find elements by id, and embeds, forms, images, objects and iframes by name, after all
// other properties of the chain.
const windowNames = internal.windowNames;
delete internal.windowNames;
if (windowNames) {
  // The elements that `window[key]` gives, or the window of the first iframe with this name.
  const windowItems = key => {
    const at = docNames.get(key),
      found = ids.has(key) ? idsWithin(records[0], key) : [];
    for (const rec of Array.isArray(at) ? at : at ? [at] : []) {
      if (rec.attrs.get('name') !== key) continue;
      if (rec.tag !== 'iframe') found.includes(rec) || found.push(rec);
      else if (of(rec).contentWindow) return of(rec).contentWindow;
    }
    return found;
  };
  const windowNamed = key => {
    const found = windowItems(key);
    if (!Array.isArray(found)) return found;
    if (found.length < 2) return found.length ? of(found[0]) : undefined;
    return live(namedDoc, '\0window ' + key, HTMLCollection, () => {
      const now = windowItems(key);
      return Array.isArray(now) ? treeOrder(now) : [];
    });
  };
  Object.assign(windowNames, {
    has: (target, key) =>
      key in target || ((docNames.has(key) || ids.has(key)) && windowNamed(key) !== undefined),
    get: (target, key, receiver) =>
      (docNames.has(key) || ids.has(key)) && !(key in target)
        ? windowNamed(key)
        : Reflect.get(target, key, receiver),
    getOwnPropertyDescriptor(target, key) {
      const value = (docNames.has(key) || ids.has(key)) && !(key in target) ? windowNamed(key) : undefined;
      return value === undefined ? undefined : { value, writable: true, enumerable: false, configurable: true };
    },
    defineProperty: () => false,
    deleteProperty: () => false,
    setPrototypeOf: () => false,
    preventExtensions: () => false
  });
}
globalThis.window = globalThis.self = globalThis.top = globalThis.parent = globalThis.frames = globalThis;
// A worker has its own `name` and `close()`.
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
for (const name of ['focus', 'blur', 'print']) globalThis[name] = { [name]() {} }[name];
globalThis.stop = function stop() { internal.__omappStopNavigation(); };
internal.__omappResetFocus = () => {
  const target = [...document.querySelectorAll('[autofocus]')].find(focusable);
  if (target) target.focus({ preventScroll: true });
  else {
    active?.blur();
    if (!active) navStart = null;
  }
};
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
internal.__omappGlobalListeners = [globalThis.addEventListener, globalThis.removeEventListener];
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
  AudioWorklet,
  AudioWorkletNode,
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
  MediaStreamAudioSourceNode,
  AnalyserNode,
  ScriptProcessorNode,
  MediaDevices,
  MediaDeviceInfo,
  MediaStream,
  MediaStreamTrack,
  MediaRecorder,
  OverconstrainedError,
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
  DOMStringMap,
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
  HTMLTrackElement,
  TextTrack,
  TextTrackList,
  TextTrackCue,
  TextTrackCueList,
  VTTCue,
  TrackEvent,
  HTMLTemplateElement,
  Document,
  DocumentFragment,
  TreeWalker,
  NodeIterator,
  XMLSerializer,
  Range,
  Selection,
  DOMRect,
  DOMRectReadOnly,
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
  TextEvent,
  Touch,
  TouchList,
  TouchEvent,
  DeviceMotionEvent,
  DeviceOrientationEvent,
  CanvasRenderingContext2D,
  ImageData,
  DataTransfer,
  FileList,
  ClipboardEvent,
  DragEvent,
  StaticRange,
  DOMImplementation,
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
  CSSScopeRule,
  CSSFunctionRule,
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
// Only scripts created through the DOM are eligible. Scripts parsed from HTML fragments stay inert.
if (scriptsEnabled) {
  const evaluate = globalThis.eval;
  HTMLScriptElement.prototype._loadScript = function () {
    if (!this._m.dynamicScript || !this.hasAttribute('src') || !inPage(this._m) || this.noModule) return;
    const type = this.type.trim().toLowerCase();
    if (type && !/^(application|text)\/(java|ecma)script$/.test(type)) return;
    this._m.dynamicScript = false;
    const url = this.src;
    (async () => {
      if (this.integrity || !(url.startsWith('app://') || remoteScripts && /^https?:\/\//i.test(url))) throw new TypeError('Unsupported script source');
      const response = await fetch(url, { credentials: this.crossOrigin === 'anonymous' ? 'same-origin' : 'include' });
      if (!response.ok || !/^(application|text)\/(x-)?(java|ecma)script\b/i.test(response.headers.get('content-type') ?? ''))
        throw new TypeError('Expected a JavaScript response');
      const source = await response.text();
      const previous = currentScript;
      currentScript = this;
      try { evaluate(source + '\n//# sourceURL=' + url); }
      catch (error) { reportError(error); }
      finally { currentScript = previous; }
      dispatch(this, new Event('load'));
    })().catch(() => dispatch(this, new Event('error')));
  };
  HTMLScriptElement.prototype.setAttribute = function (name, value) {
    HTMLElement.prototype.setAttribute.call(this, name, value);
    if (String(name).toLowerCase() === 'src') this._loadScript();
  };
}
// A stylesheet link loads a sheet of the build, a local file, a sheet of a `protocol.handle()`
// scheme, or a remote sheet with the httpImport feature. With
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
      const response = await internal.__omappLoad(url, 'stylesheet'),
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
// `omapp dev` swaps the text of changed sheets: page `<style>` and `<link>` elements that the parser made, by node,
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
    const sheet = docView.createElement('style');
    sheet.textContent = text;
    docView.head.append(sheet);
    modules.set(file, sheet);
    return text;
  };
}
Object.defineProperty(Node.prototype, 'baseURI', {
  configurable: true,
  get() {
    return (this.ownerDocument ?? docView).baseURI;
  }
});
globalThis.Option = function Option(text = '', value, defaultSelected = false, selected = false) {
  const option = docView.createElement('option');
  if (text !== '') option.text = text;
  if (value !== undefined) option.value = value;
  option.defaultSelected = defaultSelected;
  option.selected = selected;
  return option;
};
const handler = (target, name) => internal.__omappHandlers(target, [name]);
const globalHandlers =
  'abort auxclick beforeinput beforematch beforetoggle blur cancel canplay canplaythrough change click close command contentvisibilityautostatechange contextlost contextmenu contextrestored copy cuechange cut dblclick drag dragend dragenter dragleave dragover dragstart drop durationchange emptied ended error focus formdata input invalid keydown keypress keyup load loadeddata loadedmetadata loadstart mousedown mouseenter mouseleave mousemove mouseout mouseover mouseup paste pause play playing progress ratechange reset resize scroll scrollend scrollsnapchange scrollsnapchanging securitypolicyviolation seeked seeking select selectionchange selectstart slotchange stalled submit suspend timeupdate toggle volumechange waiting wheel mousewheel animationstart animationiteration animationend animationcancel transitionrun transitionstart transitionend transitioncancel webkitAnimationStart webkitAnimationIteration webkitAnimationEnd webkitTransitionEnd gotpointercapture lostpointercapture pointerdown pointermove pointerrawupdate pointerup pointercancel pointerover pointerout pointerenter pointerleave'.split(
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
      /^(HTML|SVG|DOM|Node|Text|Comment|Attr|Range|Selection|Tree|Mutation|Resize|Intersection|Validity|Static|XML|CSS|ShadowRoot|Custom|Image|Canvas|Font|Media|Data|Clipboard|Drag|Composition|Input|Focus|Keyboard|Mouse|Pointer|Wheel|UI|Toggle|Command|Submit|Offscreen|Screen|ElementImage|FileList|Highlight|Touch)/.test(
        name
      ) ||
      (Type.name === name && /^[A-Z]/.test(name))) &&
    !Object.hasOwn(Type.prototype, Symbol.toStringTag)
  )
    Object.defineProperty(Type.prototype, Symbol.toStringTag, {
      configurable: true,
      value: name === 'HTMLDocument' ? 'Document' : name
    });
Object.defineProperty(globalThis, Symbol.toStringTag, { configurable: true, value: 'Window' });
// The empty prototype of the window is `Window.prototype`, so `window instanceof Window` works as in browsers.
{
  const proto = Object.getPrototypeOf(globalThis);
  function Window() {
    throw new TypeError('Illegal constructor');
  }
  if (proto !== Object.prototype) {
    Object.defineProperty(Window, 'prototype', { value: proto, writable: false });
    Object.defineProperty(proto, 'constructor', { configurable: true, writable: true, value: Window });
    Object.defineProperty(globalThis, 'Window', { configurable: true, writable: true, value: Window });
  }
}
// The legacy members of the window, with the values of a Chrome window that is not a popup.
class BarProp {
  get visible() {
    return true;
  }
}
class External {
  AddSearchProvider() {}
  IsSearchProviderInstalled() {}
}
for (const [name, value] of Object.entries({
  locationbar: new BarProp(),
  menubar: new BarProp(),
  personalbar: new BarProp(),
  scrollbars: new BarProp(),
  statusbar: new BarProp(),
  toolbar: new BarProp(),
  external: new External(),
  status: '',
  length: 0,
  frameElement: null,
  originAgentCluster: false,
  clientInformation: navigator,
  captureEvents() {},
  releaseEvents() {}
}))
  if (!Object.hasOwn(globalThis, name))
    Object.defineProperty(globalThis, name, { configurable: true, enumerable: true, writable: true, value });
Object.assign(globalThis, { BarProp, External });
Object.defineProperty(globalThis, 'webkitURL', { value: URL, writable: true, configurable: true });
internal.__omappScript = node => {
  currentScript = node ?? null;
};
internal.__omappLoaded = () => {
  readyState = 'interactive';
  const interactive = performance.now();
  // As in Chrome, the fragment of the URL shows its target when the page is parsed.
  let hash = location.hash.slice(1);
  try { hash = decodeURIComponent(hash); } catch {}
  const target = hash && docView.getElementById(hash);
  if (target) {
    document._reveal(target);
    document._target(target);
  }
  if (!internal.__omappRestoreScroll() && target) target.scrollIntoView();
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
      internal.__omappTimingEnd(navigation, (navigation.loadEventEnd = performance.now()));
      dispatch(globalThis, trusted(new PageTransitionEvent('pageshow')));
    }, 0)
  );
};
internal.__omappPaintTiming = (first, contentful, ago) => {
  const at = performance.now() - ago;
  if (first) internal.__omappTiming('paint', 'first-paint', at);
  if (contentful) internal.__omappTiming('paint', 'first-contentful-paint', at);
};
Object.defineProperty(globalThis, 'event', {
  configurable: true,
  enumerable: true,
  get: () => currentEvent,
  set(value) {
    Object.defineProperty(globalThis, 'event', { value, writable: true, enumerable: true, configurable: true });
  }
});
internal.__omappWindowEvent = value => {
  const outer = currentEvent;
  currentEvent = value;
  return outer;
};
// The messages of a page worker and the connections of a shared worker are trusted events of its global object.
internal.__omappGlobalEvent = event => dispatch(globalThis, trusted(event));
// As in Chrome, the second argument is a target origin and a transfer list follows it, or it is an options object.
// A message for another origin is dropped.
globalThis.postMessage ??= {
  postMessage(message, options = undefined, transfer = undefined) {
    if (!arguments.length)
      throw new TypeError("Failed to execute 'postMessage' on 'Window': 1 argument required, but only 0 present.");
    const legacy = arguments.length > 2 || (options != null && typeof options !== 'object' && typeof options !== 'function');
    const target = legacy ? `${options}` : `${options?.targetOrigin ?? '/'}`,
      origin = location.origin;
    let allowed = target === '*' || target === '/' || target === origin;
    if (!allowed)
      try {
        // As for `location.origin`, all app: URLs have one origin.
        const url = new URL(target);
        allowed = (url.protocol === 'app:' ? 'app://app' : url.protocol === 'file:' ? 'file://' : url.origin) === origin;
      } catch {
        throw new DOMException(`Invalid target origin '${target}' in a call to 'postMessage'.`, 'SyntaxError');
      }
    const data = structuredClone(message, { transfer: legacy ? transfer : options?.transfer }),
      ports = internal.__omappClonedPorts();
    if (allowed)
      setTimeout(() =>
        dispatch(globalThis, trusted(internal.__omappMessage('message', { data, ports, origin, source: globalThis })))
      );
  }
}.postMessage;
const idleCallbacks = new Map();
let idleId = 0,
  idleDeadline = -1,
  idleNext = 0,
  idleTimer;
const invokeIdle = (id, deadline) => {
  const entry = idleCallbacks.get(id);
  if (!entry) return;
  idleCallbacks.delete(id);
  if (!idleCallbacks.size) internal.__omappIdle = null;
  const [callback, timer] = entry;
  if (timer !== undefined) clearTimeout(timer);
  const outer = idleDeadline;
  idleDeadline = deadline;
  try {
    callback({ didTimeout: deadline === 0, timeRemaining: () => Math.max(0, deadline - performance.now()) });
  } catch (error) {
    report(error);
  }
  idleDeadline = outer;
};
// Stop the poll of the event loop, and start it again after the wait.
const pauseIdle = wait => {
  internal.__omappIdle = null;
  idleTimer ??= setTimeout(() => {
    idleTimer = undefined;
    if (idleCallbacks.size) internal.__omappIdle = runIdle;
  }, wait);
  return false;
};
const runIdle = delay => {
  if (host('dom.workWaiting')) return false;
  const now = performance.now(),
    late = now - lastFrame - frameGap;
  if (now < idleNext) return pauseIdle(idleNext - now);
  let deadline = now + (delay < 0 ? 50 : Math.min(delay, 50));
  // A frame that is 100 ms late does not come, as in a hidden window. Then the idle period has its full length.
  if (frameRequested && late < 100) {
    // A late frame starts the next idle period. Don't poll while waiting for it.
    if (late >= 0) return pauseIdle(100 - late);
    deadline = Math.min(deadline, lastFrame + frameGap);
  }
  invokeIdle(idleCallbacks.keys().next().value, deadline);
  return true;
};
globalThis.requestIdleCallback = (callback, options) => {
  if (typeof callback !== 'function') throw new TypeError('Expected an idle callback');
  const id = ++idleId, timeout = Number(options?.timeout);
  const timer = timeout > 0 ? setTimeout(() => invokeIdle(id, 0), timeout) : undefined;
  idleCallbacks.set(id, [callback, timer]);
  // As in Chrome, a callback that an idle callback requests runs in the next idle period.
  if (idleDeadline >= 0) idleNext = Math.max(idleNext, idleDeadline);
  internal.__omappIdle = runIdle;
  return id;
};
globalThis.cancelIdleCallback = id => {
  const timer = idleCallbacks.get(id)?.[1];
  if (timer !== undefined) clearTimeout(timer);
  idleCallbacks.delete(id);
  if (!idleCallbacks.size) internal.__omappIdle = null;
};
globalThis.Image = function Image(width, height) {
  const image = docView.createElement('img');
  if (width !== undefined) image.width = width;
  if (height !== undefined) image.height = height;
  return image;
};
