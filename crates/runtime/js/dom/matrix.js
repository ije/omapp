const matrixFields = [
    'm11',
    'm12',
    'm13',
    'm14',
    'm21',
    'm22',
    'm23',
    'm24',
    'm31',
    'm32',
    'm33',
    'm34',
    'm41',
    'm42',
    'm43',
    'm44'
  ],
  plane = [0, 1, 4, 5, 12, 13];
const flat2D = m =>
  m[2] === 0 &&
  m[3] === 0 &&
  m[6] === 0 &&
  m[7] === 0 &&
  m[8] === 0 &&
  m[9] === 0 &&
  m[10] === 1 &&
  m[11] === 0 &&
  m[14] === 0 &&
  m[15] === 1;
// As in Chrome, multiples of 45 degrees are exact, and the rest is reduced to 0 to 45 degrees first.
const sinCos = degrees => {
  if (!(Math.abs(degrees) < 9e7)) {
    const r = (degrees % 360) * (Math.PI / 180);
    return [Math.sin(r), Math.cos(r)];
  }
  const half = Math.SQRT1_2;
  let octant = Math.trunc(degrees / 45);
  if (octant === degrees / 45)
    return [
      [0, 1],
      [half, half],
      [1, 0],
      [half, -half],
      [0, -1],
      [-half, -half],
      [-1, 0],
      [-half, half]
    ][octant & 7];
  if (degrees < 0) octant--;
  degrees -= octant * 45;
  if (octant & 1) degrees = 45 - degrees;
  const r = degrees * (Math.PI / 180);
  let s = Math.sin(r),
    c = Math.cos(r);
  if ((octant + 1) & 2) [s, c] = [c, s];
  if (octant & 4) s = -s;
  if ((octant + 2) & 4) c = -c;
  return [s, c];
};
// A transform list as in CSS, through the parser of the CSS Typed OM. As in Chrome, relative lengths fail.
const parseTransform = text => {
  if (text === '' || /^\s*none\s*$/i.test(text)) return new DOMMatrix();
  try {
    return typed().classes.CSSStyleValue.parse('transform', text).toMatrix();
  } catch {
    throw new DOMException(`Failed to parse '${text}'`, 'SyntaxError');
  }
};
class DOMMatrixReadOnly {
  constructor(init) {
    if ((init !== undefined && typeof init?.[Symbol.iterator] !== 'function') || typeof init === 'string') {
      init = String(init);
      const match = /^\s*matrix(?:3d)?\(([^)]*)\)\s*$/.exec(init);
      if (!match) {
        const parsed = parseTransform(init);
        this._m = parsed._m;
        this._2d = parsed._2d;
        return;
      }
      init = match[1].split(',');
      if (
        (init.length !== 6 && init.length !== 16) ||
        !init.every(v => /^\s*[-+]?(\d+\.?\d*|\.\d+)(e[-+]?\d+)?\s*$/i.test(v))
      )
        throw new DOMException(`Failed to parse '${match[0].trim()}'`, 'SyntaxError');
    }
    const v = init === undefined ? [1, 0, 0, 1, 0, 0] : Array.from(init, Number);
    if (v.length === 6) {
      this._m = [v[0], v[1], 0, 0, v[2], v[3], 0, 0, 0, 0, 1, 0, v[4], v[5], 0, 1];
      this._2d = true;
    } else if (v.length === 16) {
      this._m = v;
      this._2d = false;
    } else throw new TypeError('A matrix needs 6 or 16 values');
  }
  static fromMatrix(init = {}) {
    const read = init instanceof DOMMatrixReadOnly,
      m = read
        ? init._m
        : matrixFields.map((name, i) => {
            const alias = 'abcdef'[plane.indexOf(i)],
              value = init[name],
              short = alias && init[alias];
            if (value !== undefined && short !== undefined && +value !== +short && (+value === +value || +short === +short))
              throw new TypeError('Property mismatch on matrix initialization');
            return +(value ?? short ?? +(i % 5 === 0));
          });
    if (!read && init.is2D && !flat2D(m)) throw new TypeError('The is2D member is true but the matrix is 3D');
    return Object.assign(new this(m), { _2d: read ? init._2d : (init.is2D ?? flat2D(m)) });
  }
  static fromFloat32Array(array) {
    return new this(array);
  }
  static fromFloat64Array(array) {
    return new this(array);
  }
  get is2D() {
    return this._2d;
  }
  get isIdentity() {
    return this._m.every((v, i) => v === +(i % 5 === 0));
  }
  transformPoint(point = {}) {
    const m = this._m,
      { x = 0, y = 0, z = 0, w = 1 } = point;
    return new DOMPoint(
      m[0] * x + m[4] * y + m[8] * z + m[12] * w,
      m[1] * x + m[5] * y + m[9] * z + m[13] * w,
      m[2] * x + m[6] * y + m[10] * z + m[14] * w,
      m[3] * x + m[7] * y + m[11] * z + m[15] * w
    );
  }
  scaleNonUniform(x = 1, y = 1) {
    return DOMMatrix.fromMatrix(this).scaleSelf(x, y, 1);
  }
  flipX() {
    return this.multiply(new DOMMatrix([-1, 0, 0, 1, 0, 0]));
  }
  flipY() {
    return this.multiply(new DOMMatrix([1, 0, 0, -1, 0, 0]));
  }
  toFloat32Array() {
    return new Float32Array(this._m);
  }
  toFloat64Array() {
    return new Float64Array(this._m);
  }
  toString() {
    const m = this._m;
    if (!m.every(Number.isFinite))
      throw new DOMException('DOMMatrix cannot be serialized with NaN or Infinity values', 'InvalidStateError');
    return this._2d ? `matrix(${plane.map(i => m[i]).join(', ')})` : `matrix3d(${m.join(', ')})`;
  }
  toJSON() {
    const json = {};
    for (const name of [...'abcdef', ...matrixFields, 'is2D', 'isIdentity']) json[name] = this[name];
    return json;
  }
}
class DOMMatrix extends DOMMatrixReadOnly {
  multiplySelf(other) {
    const b = other instanceof DOMMatrixReadOnly ? other : DOMMatrix.fromMatrix(other);
    return this._mul(b._m, b._2d);
  }
  _mul(m, flat) {
    const a = this._m,
      out = new Array(16);
    for (let i = 0; i < 16; i++) {
      const r = i & 3,
        c = i & 12;
      out[i] = a[r] * m[c] + a[4 + r] * m[c + 1] + a[8 + r] * m[c + 2] + a[12 + r] * m[c + 3];
    }
    this._m = out;
    this._2d &&= flat;
    return this;
  }
  preMultiplySelf(other) {
    const matrix = DOMMatrix.fromMatrix(other).multiplySelf(this);
    this._m = matrix._m;
    this._2d = matrix._2d;
    return this;
  }
  translateSelf(x = 0, y = 0, z = 0) {
    return this._mul([1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, Number(x), Number(y), Number(z), 1], z === 0);
  }
  scaleSelf(x = 1, y = x, z = 1, ox = 0, oy = 0, oz = 0) {
    return this.translateSelf(ox, oy, oz)
      ._mul([Number(x), 0, 0, 0, 0, Number(y), 0, 0, 0, 0, Number(z), 0, 0, 0, 0, 1], z === 1)
      .translateSelf(-ox, -oy, -oz);
  }
  scale3dSelf(scale = 1, ox = 0, oy = 0, oz = 0) {
    return this.scaleSelf(scale, scale, scale, ox, oy, oz);
  }
  rotateAxisAngleSelf(x = 0, y = 0, z = 0, angle = 0) {
    [x, y, z, angle] = [+x, +y, +z, +angle];
    if (x || y) this._2d = false;
    const [s, c] = sinCos(angle),
      square = x * x + y * y + z * z;
    if ((s === 0 && c === 1) || !square) return this;
    if (square !== 1) {
      const k = 1 / Math.sqrt(square);
      [x, y, z] = [x * k, y * k, z * k];
    }
    // The rotations about one axis are exact, as in Chrome.
    if (z === 1) return this._mul([c, s, 0, 0, -s, c, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1], true);
    if (y === 1) return this._mul([c, 0, -s, 0, 0, 1, 0, 0, s, 0, c, 0, 0, 0, 0, 1], false);
    if (x === 1) return this._mul([1, 0, 0, 0, 0, c, s, 0, 0, -s, c, 0, 0, 0, 0, 1], false);
    const t = 1 - c;
    const m = [
      t * x * x + c,
      t * x * y + s * z,
      t * x * z - s * y,
      0,
      t * x * y - s * z,
      t * y * y + c,
      t * y * z + s * x,
      0,
      t * x * z + s * y,
      t * y * z - s * x,
      t * z * z + c,
      0,
      0,
      0,
      0,
      1
    ];
    return this._mul(m, true);
  }
  // As in Chrome, a zero angle does nothing.
  rotateSelf(x = 0, y, z) {
    if (y === undefined && z === undefined) [x, y, z] = [0, 0, x];
    if (+z) this.rotateAxisAngleSelf(0, 0, 1, z);
    if (+y) this.rotateAxisAngleSelf(0, 1, 0, y);
    if (+x) this.rotateAxisAngleSelf(1, 0, 0, x);
    return this;
  }
  rotateFromVectorSelf(x = 0, y = 0) {
    return this.rotateAxisAngleSelf(0, 0, 1, x || y ? Math.atan2(y, x) * (180 / Math.PI) : 0);
  }
  setMatrixValue(text) {
    const parsed = parseTransform(String(text));
    this._m = parsed._m;
    this._2d = parsed._2d;
    return this;
  }
  skewXSelf(angle = 0) {
    return this.multiplySelf(new DOMMatrix([1, 0, Math.tan(angle * (Math.PI / 180)), 1, 0, 0]));
  }
  skewYSelf(angle = 0) {
    return this.multiplySelf(new DOMMatrix([1, Math.tan(angle * (Math.PI / 180)), 0, 1, 0, 0]));
  }
  invertSelf() {
    const m = this._m,
      out = [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1],
      work = [...m];
    for (let col = 0; col < 4; col++) {
      let pivot = col;
      for (let row = col + 1; row < 4; row++)
        if (Math.abs(work[col * 4 + row]) > Math.abs(work[col * 4 + pivot])) pivot = row;
      const value = work[col * 4 + pivot];
      if (!value || !Number.isFinite(value)) {
        this._m = m.map(() => NaN);
        this._2d = false;
        return this;
      }
      for (const array of [work, out])
        for (let k = 0; k < 4; k++) {
          const top = array[k * 4 + pivot];
          array[k * 4 + pivot] = array[k * 4 + col];
          array[k * 4 + col] = top / value;
        }
      for (let row = 0; row < 4; row++) {
        const factor = work[col * 4 + row];
        if (row !== col && factor)
          for (const array of [work, out])
            for (let k = 0; k < 4; k++) array[k * 4 + row] -= factor * array[k * 4 + col];
      }
    }
    this._m = out;
    return this;
  }
}
for (const [name, self] of [
  ['multiply', 'multiplySelf'],
  ['translate', 'translateSelf'],
  ['scale', 'scaleSelf'],
  ['scale3d', 'scale3dSelf'],
  ['rotate', 'rotateSelf'],
  ['rotateAxisAngle', 'rotateAxisAngleSelf'],
  ['rotateFromVector', 'rotateFromVectorSelf'],
  ['skewX', 'skewXSelf'],
  ['skewY', 'skewYSelf'],
  ['inverse', 'invertSelf']
])
  DOMMatrixReadOnly.prototype[name] = function (...args) {
    return DOMMatrix.fromMatrix(this)[self](...args);
  };
for (const [i, name] of [...matrixFields.entries(), ...[...'abcdef'].map((name, i) => [plane[i], name])]) {
  Object.defineProperty(DOMMatrixReadOnly.prototype, name, {
    configurable: true,
    enumerable: true,
    get() {
      return this._m[i];
    }
  });
  Object.defineProperty(DOMMatrix.prototype, name, {
    configurable: true,
    enumerable: true,
    get() {
      return this._m[i];
    },
    set(value) {
      this._m[i] = +value;
      if (!plane.includes(i) && +value !== +(i % 5 === 0)) this._2d = false;
    }
  });
}
class DOMPointReadOnly {
  constructor(x = 0, y = 0, z = 0, w = 1) {
    this._p = [+x, +y, +z, +w];
  }
  static fromPoint(point = {}) {
    return new this(point.x, point.y, point.z, point.w);
  }
  matrixTransform(matrix) {
    return DOMMatrixReadOnly.fromMatrix(matrix).transformPoint(this);
  }
  toJSON() {
    const { x, y, z, w } = this;
    return { x, y, z, w };
  }
}
class DOMPoint extends DOMPointReadOnly {}
for (const [i, name] of ['x', 'y', 'z', 'w'].entries()) {
  Object.defineProperty(DOMPointReadOnly.prototype, name, {
    configurable: true,
    enumerable: true,
    get() {
      return this._p[i];
    }
  });
  Object.defineProperty(DOMPoint.prototype, name, {
    configurable: true,
    enumerable: true,
    get() {
      return this._p[i];
    },
    set(value) {
      this._p[i] = +value;
    }
  });
}
class DOMQuad {
  constructor(p1 = {}, p2 = {}, p3 = {}, p4 = {}) {
    this._points = [p1, p2, p3, p4].map(point => DOMPoint.fromPoint(point));
  }
  static fromRect({ x = 0, y = 0, width = 0, height = 0 } = {}) {
    return new this({ x, y }, { x: x + width, y }, { x: x + width, y: y + height }, { x, y: y + height });
  }
  static fromQuad(quad = {}) {
    return new this(quad.p1, quad.p2, quad.p3, quad.p4);
  }
  getBounds() {
    const xs = this._points.map(point => point.x),
      ys = this._points.map(point => point.y),
      x = Math.min(...xs),
      y = Math.min(...ys);
    return new DOMRect(x, y, Math.max(...xs) - x, Math.max(...ys) - y);
  }
  toJSON() {
    const { p1, p2, p3, p4 } = this;
    return { p1, p2, p3, p4 };
  }
}
for (const [i, name] of ['p1', 'p2', 'p3', 'p4'].entries())
  Object.defineProperty(DOMQuad.prototype, name, {
    configurable: true,
    enumerable: true,
    get() {
      return this._points[i];
    }
  });
