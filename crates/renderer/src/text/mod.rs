mod adjust;
mod bidi;
mod breaks;
mod cache;
mod caps;
mod color;
mod draw;
mod hyphen;
mod intercept;
mod line;
mod paragraph;
mod raster;
mod style;
mod web;

#[cfg(target_os = "linux")]
mod liang;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "windows")]
pub(crate) mod windows;
#[cfg(target_os = "linux")]
use linux as sys;
#[cfg(target_os = "linux")]
pub use linux::InstalledFace;
#[cfg(target_os = "macos")]
use macos as sys;
#[cfg(target_os = "windows")]
use windows as sys;

pub use bidi::{Embedding, InlineEdges, reorders, right_to_left};
pub use breaks::{Indent, RowHeight, Wrapping};
pub use cache::Span;
pub use draw::TextCanvas;
pub use hyphen::*;
#[cfg(target_os = "macos")]
pub use macos::{fallback_file, font_files};

pub use line::*;
pub use paragraph::*;
pub use style::*;
pub use web::FaceRules;

use crate::{Pixels, Rect, Size, px};
use adjust::ADJUSTED;
use breaks::Banded;

use cache::Cache;
use rustc_hash::{FxHashMap, FxHashSet};
use std::{
  cell::{Cell, RefCell},
  hash::{Hash, Hasher},
  mem,
  ops::Range,
  rc::Rc,
};

pub type SharedString = Rc<str>;

#[derive(Default, PartialEq)]
pub struct FloatBands {
  pub rows: Vec<[f32; 4]>,
  pub clearance: Vec<(u32, f32, u8)>,
}

pub const SUBPIXEL_STEPS: u8 = 4;

/// Dense from 0, never reused.
pub type FontId = u32;

pub type GlyphId = u16;

/// CSS weight, 1 to 1000.
pub type FontWeight = f32;

pub type Features = Rc<[(String, u32)]>;

/// Axis tags and values, sorted by tag. `wght` here wins over `weight`.
pub type Variations = Rc<[([u8; 4], f32)]>;

#[derive(Clone, PartialEq)]
pub struct Font {
  /// The family, then the families for glyphs it lacks, one per line. Windows uses only the first.
  pub family: Rc<str>,
  pub features: Features,
  pub variations: Variations,
  /// `opsz` for faces with that axis, from `font-optical-sizing: auto`: the font size in CSS pixels.
  pub optical_size: Option<f32>,
  pub weight: FontWeight,
  pub style: FontStyle,
  /// `font-synthesis`: whether a face may get a synthetic bold, a synthetic slant, and synthetic small capitals.
  pub synthesis: [bool; 3],
  /// `font-stretch`: 1 is normal.
  pub stretch: f32,
  /// Whether an added face gets a synthetic bold and slant, which its rules say.
  pub synthetic: [Option<bool>; 2],
  pub caps: Caps,
  pub size_adjust: Option<SizeAdjust>,
}

thread_local! {
    // One shared name, so fonts of the default family compare by pointer in `face`.
    pub(crate) static SYSTEM_UI_FONT: Rc<str> = ".SystemUIFont".into();
}

impl Font {
  pub fn new(family: impl Into<Rc<str>>) -> Self {
    Self {
      family: family.into(),
      features: Features::default(),
      variations: Variations::default(),
      optical_size: None,
      weight: 400.,
      style: FontStyle::Normal,
      synthesis: [true; 3],
      stretch: 1.,
      synthetic: [None; 2],
      caps: Caps::Normal,
      size_adjust: None,
    }
  }
}

impl Default for Font {
  fn default() -> Self {
    Self::new(SYSTEM_UI_FONT.with(Rc::clone))
  }
}

// Fonts key maps, and a weight is a float.
impl Eq for Font {}

impl Hash for Font {
  fn hash<H: Hasher>(&self, state: &mut H) {
    (
      &self.family,
      &self.features,
      self.weight.to_bits(),
      self.style,
      self.optical_size.map(f32::to_bits),
      self.synthesis,
      self.stretch.to_bits(),
      self.synthetic,
      self.caps,
      self
        .size_adjust
        .map(|adjust| (adjust.metric, adjust.value.to_bits())),
    )
      .hash(state);
    for (tag, value) in self.variations.iter() {
      (tag, value.to_bits()).hash(state);
    }
  }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlyphRaster {
  pub font: FontId,
  pub glyph: GlyphId,
  pub size: Pixels,
  pub scale: f32,
  pub subpixel: u8,
  pub emoji: bool,
  pub dilation: u8,
  /// The width of a line along the outline, in CSS pixels, for `-webkit-text-stroke` and `strokeText()`. 0 fills.
  pub stroke: f32,
  pub join: Join,
}

/// How the stroke of a glyph joins its segments. A miter is cut at its limit, in stroke widths.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Join {
  Miter(f32),
  Round,
  Bevel,
}

impl Join {
  /// The joins of `-webkit-text-stroke`, as in Skia.
  pub const TEXT: Self = Self::Miter(4.);

  /// How far the stroke reaches past the outline, in stroke widths.
  pub fn reach(self) -> f32 {
    match self {
      Self::Miter(limit) => limit.max(1.) / 2.,
      _ => 0.5,
    }
  }
}

impl Eq for GlyphRaster {}

impl Hash for GlyphRaster {
  fn hash<H: Hasher>(&self, state: &mut H) {
    let join = match self.join {
      Join::Miter(limit) => limit,
      Join::Round => -1.,
      Join::Bevel => -2.,
    };
    let bits = [self.size.0, self.scale, self.stroke, join].map(f32::to_bits);
    (
      self.font,
      self.glyph,
      bits,
      [self.subpixel, self.dilation],
      self.emoji,
    )
      .hash(state);
  }
}

// The place a raster shows at, its size, and its bytes.
pub(crate) type Raster<B> = (Rect<i32>, Size<i32>, B);

// Larger glyphs raster at a smaller scale.
pub(crate) const MAX_GLYPH_SIDE: i32 = 2048;

/// In em units. `descent` is negative.
#[derive(Clone, Copy)]
pub struct FaceMetrics {
  pub ascent: f32,
  pub descent: f32,
  pub line_gap: f32,
  pub cap_height: f32,
  pub x_height: f32,
  pub bounds: Rect<f32>,
  pub em_ascent: f32,
  pub tall: bool,
}

/// Skia's skew for a synthetic slant.
#[cfg(not(target_os = "windows"))]
pub(crate) const SKEW: f32 = 0.25;

/// The width of the line that Skia strokes around outlines for a synthetic bold, in CSS pixels: 1/24 of the size
/// up to 9px, 1/32 from 36px. Like Chromium, the size is in device pixels, so the line is thinner at 2x.
#[cfg(not(target_os = "windows"))]
pub(crate) fn embolden(size: f32, scale: f32) -> f32 {
  let device = size * scale;
  let t = ((device - 9.) / 27.).clamp(0., 1.);
  size * (1. / 24. + t * (1. / 32. - 1. / 24.))
}

const STAND_INS: [&str; 6] = [
  "Helvetica",
  "Segoe UI",
  "Noto Sans",
  "DejaVu Sans",
  "Ubuntu",
  "Arial",
];

type Coverage = (u128, FxHashMap<char, bool>);
type Owned = (Rc<dyn std::any::Any>, FontId);

#[derive(Default)]
pub struct Fonts {
  // Backends are called from one thread at a time.
  backend: sys::TextSystem,
  resolved: RefCell<FxHashMap<Font, Option<FontId>>>,
  // Hashing a whole `Font` costs more than a shaping cache lookup, so recent fonts match by pointer first.
  recent: RefCell<Vec<(Font, FontId)>>,
  // The faces of the style objects in `face_of`, by address. Each entry holds its object, so no other object takes
  // the address.
  styled: RefCell<FxHashMap<usize, Owned>>,
  /// The oldest of `recent`.
  next: Cell<usize>,
  metrics: RefCell<Vec<Option<FaceMetrics>>>,
  // The ASCII glyphs of each face as bits (all set until known), and the other chars asked so far.
  coverage: RefCell<FxHashMap<FontId, Coverage>>,
  // The tags of the features of each face that were asked for.
  substitutions: RefCell<Vec<(FontId, Vec<[u8; 4]>)>>,
  /// The faces with a `font-size-adjust`, and the scales of their sizes.
  adjusted: RefCell<Vec<(FontId, f32)>>,
  /// The places where words can break, by language. Cleared when it has many words.
  syllables: RefCell<hyphen::Syllables>,
  intercepts: RefCell<FxHashMap<intercept::Key, Option<[f32; 2]>>>,
  /// The faces that the app added.
  web: RefCell<Vec<web::WebFace>>,
  sources: RefCell<Vec<(Font, Option<Rc<web::Sources>>)>>,
  loaded: Cell<usize>,
  /// The holds of the app on each font, by backend name. A font that no face uses and the app released goes.
  held: RefCell<FxHashMap<String, usize>>,
  /// The fonts by the hash and length of their bytes, so pages that load one file share its font and faces.
  files: RefCell<FxHashMap<(u64, usize), String>>,
  /// The faces of fonts that went. Text laid out before draws no glyphs with them.
  gone: RefCell<FxHashSet<FontId>>,
  /// An added face has a `unicode-range`.
  segmented: Cell<bool>,
  generation: Cell<usize>,
  // Counts the clears that make the font ids of laid-out text invalid. An added face keeps them.
  cleared: Cell<usize>,
}

impl Fonts {
  pub(crate) fn generation(&self) -> usize {
    self.generation.get()
  }

  pub(crate) fn cleared(&self) -> usize {
    self.cleared.get()
  }

  pub(crate) fn shape(&self, text: &str, font_size: Pixels, spans: &[Span]) -> Line {
    self.backend.shape(text, font_size, spans)
  }

  pub fn families(&self) -> Vec<String> {
    let mut names = self.backend.families();
    names.retain(|name| !name.starts_with('\u{2}'));
    names.extend((self.web.borrow().iter()).map(|face| face.family.to_string()));
    names.sort_unstable();
    names.dedup();
    names
  }

  pub fn face(&self, font: &Font) -> FontId {
    let same = |kept: &Font| {
      kept.weight == font.weight
        && kept.style == font.style
        // Fonts of styles have their own empty lists, so compare values. `Rc` checks the address first.
        && kept.family == font.family
        && kept.features == font.features
        && kept.variations == font.variations
        && kept.optical_size == font.optical_size
        && kept.synthesis == font.synthesis
        && kept.stretch == font.stretch
        && kept.synthetic == font.synthetic
        && kept.caps == font.caps
        && kept.size_adjust == font.size_adjust
    };
    if let Some(&(_, id)) = self.recent.borrow().iter().find(|(kept, _)| same(kept)) {
      return id;
    }
    let known = self.resolved.borrow().get(font).copied();
    if let Some(Some(id)) = known {
      let mut recent = self.recent.borrow_mut();
      let next = self.next.replace((self.next.get() + 1) % 8);
      match recent.get_mut(next) {
        Some(entry) => *entry = (font.clone(), id),
        None => recent.push((font.clone(), id)),
      }
      return id;
    }
    self.find(font)
  }

  /// The face of the font of `owner`, a style object that always gives the same font, which `font` makes.
  pub fn face_of<T: 'static>(&self, owner: &Rc<T>, font: impl FnOnce() -> Font) -> FontId {
    let key = Rc::as_ptr(owner) as usize;
    if let Some(&(_, id)) = self.styled.borrow().get(&key) {
      return id;
    }
    let id = self.face(&font());
    let mut styled = self.styled.borrow_mut();
    if styled.len() >= 1024 {
      styled.clear();
    }
    styled.insert(key, (owner.clone(), id));
    id
  }

  #[cold]
  #[inline(never)]
  fn find(&self, font: &Font) -> FontId {
    let find = |wanted: &Font| {
      let known = self.resolved.borrow().get(wanted).copied();
      known.unwrap_or_else(|| {
        let id = self.backend.font(wanted);
        self.resolved.borrow_mut().insert(wanted.clone(), id);
        id
      })
    };
    let web = self.web_font(font);
    let request = web.as_ref().unwrap_or(font);
    let id = if let Some(adjust) = font.size_adjust {
      let base = self.face(&Font {
        size_adjust: None,
        ..font.clone()
      });
      Some(self.adjust(base, adjust))
    } else {
      find(request)
    }
    .or_else(|| {
      STAND_INS.iter().find_map(|family| {
        find(&Font {
          family: (*family).into(),
          ..font.clone()
        })
      })
    })
    .unwrap_or(0);
    let mut resolved = self.resolved.borrow_mut();
    // An animation of a weight or an axis asks for a new font in each frame. The backend keeps its faces.
    if resolved.len() >= 1024 {
      resolved.clear();
    }
    resolved.insert(font.clone(), Some(id));
    id
  }

  /// In em units: multiply by the font size.
  pub fn metrics(&self, font: FontId) -> FaceMetrics {
    if font & ADJUSTED != 0 {
      let (base, scale) = self.unadjusted(font);
      return self.metrics(base).scale(scale);
    }
    let at = font as usize;
    if let Some(Some(metrics)) = self.metrics.borrow().get(at) {
      return *metrics;
    }
    let metrics = self.backend.metrics(font);
    let mut all = self.metrics.borrow_mut();
    if all.len() <= at {
      all.resize(at + 1, None);
    }
    all[at] = Some(metrics);
    metrics
  }

  /// Whether `font` has a glyph for `ch`, kept per face. Callers that test many chars test ASCII with
  /// `ascii_glyphs`.
  pub fn covers(&self, font: FontId, ch: char) -> bool {
    let font = self.unadjusted(font).0;
    if ch.is_ascii() {
      return self.ascii_glyphs(font) >> (ch as u32) & 1 == 1;
    }
    *(self.coverage.borrow_mut())
      .entry(font)
      .or_insert((u128::MAX, FxHashMap::default()))
      .1
      .entry(ch)
      .or_insert_with(|| self.backend.glyph(font, ch).is_some())
  }

  /// A bit for each ASCII char that `font` has a glyph for.
  pub fn ascii_glyphs(&self, font: FontId) -> u128 {
    let font = self.unadjusted(font).0;
    let mut coverage = self.coverage.borrow_mut();
    let (ascii, _) = coverage
      .entry(font)
      .or_insert((u128::MAX, FxHashMap::default()));
    if *ascii == u128::MAX {
      *ascii = (0..127u8).fold(0, |bits, byte| {
        bits | u128::from(self.backend.glyph(font, char::from(byte)).is_some()) << byte
      });
    }
    *ascii
  }

  pub fn glyph_box(&self, font: FontId, size: Pixels) -> Rect<Pixels> {
    (self.metrics(font).bounds * size.0).map(px)
  }

  pub fn advance(&self, font: FontId, size: Pixels, ch: char) -> Option<Pixels> {
    let (font, scale) = self.unadjusted(font);
    let glyph = self.backend.glyph(font, ch)?;
    Some(px(self.backend.advance(font, glyph) * size.0 * scale))
  }

  /// Rounded, as browsers build line boxes.
  pub fn line_metrics(&self, font: FontId, size: Pixels) -> [Pixels; 3] {
    let metrics = self.metrics(font);
    let [ascent, descent, gap] =
      [metrics.ascent, -metrics.descent, metrics.line_gap].map(|value| (value * size.0).round());
    // Like WebKit, the classic Mac faces get 15% more ascent.
    let extra = if metrics.tall {
      ((ascent + descent) * 0.15).round()
    } else {
      0.
    };
    [px(ascent + extra), px(descent), px(gap)]
  }

  pub fn baseline(&self, font: FontId, size: Pixels, line_height: Pixels, scale: f32) -> Pixels {
    let [ascent, descent, _] = self.line_metrics(font, size * scale);
    (((line_height * scale - ascent - descent) / 2.).floor() + ascent) / scale
  }

  /// `[left, right, top, bottom]`, y up.
  pub fn glyph_bounds(&self, font: FontId, glyph: GlyphId, size: Pixels) -> Option<[f32; 4]> {
    self
      .backend
      .ink(font, glyph, size.0)
      .filter(|[left, right, top, bottom]| right > left && top > bottom)
  }
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
impl Font {
  fn axis(&self, tag: [u8; 4], weight: f32, min: f32, max: f32) -> Option<f32> {
    let set = self.variations.iter().find(|(name, _)| *name == tag);
    let value = set.map(|&(_, value)| value).or(match &tag {
      b"wght" => Some(weight),
      b"opsz" => self.optical_size,
      _ => None,
    })?;
    Some(axis_value(tag, value, min, max))
  }
}

/// The value of a variation axis that makes a face. Each value makes a face, so values that look the same
/// share one: whole numbers for `wght` and `wdth`, and 256 steps on other axes.
pub(crate) fn axis_value(tag: [u8; 4], value: f32, min: f32, max: f32) -> f32 {
  match &tag {
    b"wght" | b"wdth" => value.round(),
    _ if max > min => min + ((value - min) * 256. / (max - min)).round() * (max - min) / 256.,
    _ => value,
  }
  // A bad font can have `min` above `max`, where `clamp` panics.
  .max(min)
  .min(max)
}

// CSS stretch for the nine OpenType width classes, from ultra-condensed to ultra-expanded.
const STRETCHES: [f32; 9] = [0.5, 0.625, 0.75, 0.875, 1., 1.125, 1.25, 1.5, 2.];

fn nearest_value(
  values: impl Iterator<Item = f32> + Clone,
  wanted: f32,
  down: bool,
) -> Option<f32> {
  let below = values
    .clone()
    .filter(|&value| value <= wanted)
    .reduce(f32::max);
  let above = values.filter(|&value| value >= wanted).reduce(f32::min);
  if down {
    below.or(above)
  } else {
    above.or(below)
  }
}

pub(crate) fn best(
  faces: &[(f32, FontStyle, f32)],
  weight: f32,
  style: FontStyle,
  stretch: f32,
) -> Option<usize> {
  let mut set: Vec<usize> = (0..faces.len()).collect();
  let stretch = nearest_value(set.iter().map(|&at| faces[at].2), stretch, stretch <= 1.)?;
  set.retain(|&at| faces[at].2 == stretch);
  let order = match style {
    FontStyle::Italic => [FontStyle::Italic, FontStyle::Oblique, FontStyle::Normal],
    FontStyle::Oblique => [FontStyle::Oblique, FontStyle::Italic, FontStyle::Normal],
    FontStyle::Normal => [FontStyle::Normal, FontStyle::Oblique, FontStyle::Italic],
  };
  let style = order
    .into_iter()
    .find(|style| set.iter().any(|&at| faces[at].1 == *style))?;
  set.retain(|&at| faces[at].1 == style);
  let weights = set.iter().map(|&at| faces[at].0);
  let has = |value: f32| weights.clone().any(|weight| weight == value);
  let chosen = if has(weight) {
    weight
  } else if (400. ..450.).contains(&weight) && has(500.) {
    500.
  } else if (450. ..=500.).contains(&weight) && has(400.) {
    400.
  } else {
    nearest_value(weights.clone(), weight, weight <= 500.)?
  };
  set.into_iter().find(|&at| faces[at].0 == chosen)
}

pub fn warm(lists: Vec<Vec<String>>) {
  if !lists.is_empty() {
    sys::TextSystem::warm(lists);
  }
}

#[derive(Default)]
pub struct TextSystem {
  fonts: Rc<Fonts>,
  cache: Cache,
  // Shaped lines keep their font ids, so they stay when a face is added and go only when ids change.
  cleared: Cell<usize>,
  spans: Cell<Vec<Span>>,
  // Fonts with letter spacing and their faces without optional ligatures, with the font generation.
  spaced: RefCell<Vec<(usize, Font, FontId)>>,
  /// Device pixels per CSS pixel, or 0 without a window.
  pub(crate) scale: Cell<f32>,
  /// The floats beside the text box that layout measures now, `[top, bottom, left, right]` in its content box.
  floats: RefCell<Option<Rc<FloatBands>>>,
  float_probe: Cell<Option<(usize, [f32; 4])>>,
}

impl std::ops::Deref for TextSystem {
  type Target = Fonts;
  fn deref(&self) -> &Fonts {
    &self.fonts
  }
}

impl TextSystem {
  pub fn new() -> Self {
    Self::default()
  }

  #[cfg(target_os = "linux")]
  pub fn generics() -> &'static [(&'static str, String)] {
    linux::TextSystem::generics()
  }

  #[cfg(target_os = "linux")]
  pub fn installed() -> impl Iterator<Item = InstalledFace> {
    linux::TextSystem::installed()
  }

  pub(crate) fn for_window(&self) -> Self {
    Self {
      cleared: Cell::new(self.fonts.cleared()),
      fonts: self.fonts.clone(),
      cache: Cache::default(),
      spans: Cell::default(),
      spaced: RefCell::default(),
      scale: Cell::default(),
      floats: Default::default(),
      float_probe: Default::default(),
    }
  }

  pub(crate) fn cache_bytes(&self) -> [u64; 2] {
    self.cache.bytes()
  }

  fn cache(&self) -> &Cache {
    let now = self.fonts.cleared();
    if self.cleared.replace(now) != now {
      self.cache.clear();
    }
    &self.cache
  }

  /// Text that `f` measures or lays out runs beside `floats`, `[top, bottom, left, right]` in its content box.
  pub fn beside<R>(&self, floats: Option<Rc<FloatBands>>, f: impl FnOnce() -> R) -> R {
    let previous = self.floats.replace(floats);
    let result = f();
    self.floats.replace(previous);
    result
  }

  pub(crate) fn probe_float(&self, at: usize, layout: impl FnOnce()) -> [f32; 4] {
    let prior = self.float_probe.replace(Some((at, [0.; 4])));
    layout();
    self.float_probe.replace(prior).unwrap().1
  }

  pub fn wants_float_position(&self) -> bool {
    self.float_probe.get().is_some()
  }

  pub fn float_position(
    &self,
    lines: &[TextLine],
    width: Pixels,
    indent: Indent,
    height: Pixels,
    extents: &[[Pixels; 2]],
  ) {
    let Some((at, _)) = self.float_probe.get() else {
      return;
    };
    let mut pos = 0;
    let mut index = 0;
    let mut top = 0.;
    for (hard, line) in lines.iter().enumerate() {
      let logical = line.logical();
      for row in 0..line.rows() {
        let end = pos + line.row_index(row + 1);
        let [above, below] = extents.get(index).copied().unwrap_or_default();
        let h = f32::from(height + above + below);
        let [left, right, y] = line.shifts.get(row).copied().unwrap_or([0., 0., top]);
        top = y + h;
        index += 1;
        if end < at && (hard + 1 != lines.len() || row + 1 != line.rows()) {
          continue;
        }
        let span = line.row_glyphs(row);
        let glyphs = &logical.glyphs[span.clone()];
        let after = glyphs.partition_point(|glyph| pos + (glyph.index as usize) < at);
        let x = logical
          .glyphs
          .get(span.start + after)
          .map_or(logical.width, |glyph| glyph.x);
        let start = glyphs.first().map_or(x, |glyph| glyph.x);
        let free =
          f32::from(width - indent.of(hard)[usize::from(row > 0)] - (x - start)) - left - right;
        self
          .float_probe
          .set(Some((at, [y, h, free, f32::from(x - start)])));
        return;
      }
      pos += line.len() + 1;
    }
  }

  pub(crate) fn has_floats(&self) -> bool {
    self.floats.borrow().is_some()
  }

  /// The floats of `beside`.
  pub fn floats(&self) -> Option<Rc<FloatBands>> {
    self.floats.borrow().clone()
  }

  pub(crate) fn end_frame(&self) {
    self.cache.end_frame();
  }

  /// Runs split where their paint changes, so ligatures do not form across a color change.
  #[inline(never)]
  fn spans(&self, runs: &[(usize, &TextRun)], font_size: Pixels) -> Vec<Span> {
    let mut spans = self.spans.take();
    spans.clear();
    let mut last: Option<(&TextRun, FontId)> = None;
    for &(len, run) in runs {
      let repaint = last.is_none_or(|(last, _)| {
        last.color != run.color
          || last.underline != run.underline
          || last.strikethrough != run.strikethrough
          || last.overline != run.overline
          || last.background_color != run.background_color
      });
      let spaced = run.letter_spacing != Pixels::ZERO;
      let font = match last {
        Some((last, id))
          if last.font == run.font && (last.letter_spacing != Pixels::ZERO) == spaced =>
        {
          id
        }
        // Like Chrome, letter spacing turns off the optional ligatures.
        _ if spaced => {
          let generation = self.fonts.generation();
          let known = (self.spaced.borrow().iter())
            .find(|(at, font, _)| *at == generation && *font == run.font)
            .map(|&(_, _, id)| id);
          known.unwrap_or_else(|| {
            let id = self.face(&Font {
              features: (run.font.features.iter().cloned())
                .chain(["liga", "clig", "dlig", "hlig", "calt"].map(|tag| (tag.to_owned(), 0)))
                .collect(),
              ..run.font.clone()
            });
            let mut list = self.spaced.borrow_mut();
            if list.len() >= 8 {
              list.remove(0);
            }
            list.push((self.fonts.generation(), run.font.clone(), id));
            id
          })
        }
        _ => self.face(&run.font),
      };
      last = Some((run, font));
      let (font, scale) = self.unadjusted(font);
      let size = run.font_size.unwrap_or(font_size) * scale;
      if let Some(span) = spans.last_mut()
        && !repaint
        && span.font == font
        && span.size == size
        && span.letter_spacing == run.letter_spacing
        && span.word_spacing == run.word_spacing
        && span.nowrap == run.nowrap
        && span.inset[1] == Pixels::ZERO
        && run.inset[0] == Pixels::ZERO
      {
        span.len += len;
        span.inset[1] = run.inset[1];
        continue;
      }
      spans.push(Span {
        len,
        font,
        size,
        letter_spacing: run.letter_spacing,
        word_spacing: run.word_spacing,
        inset: run.inset,
        nowrap: run.nowrap,
      });
    }
    spans
  }

  pub fn shape_line(&self, text: &str, font_size: Pixels, run: &TextRun) -> TextLine {
    debug_assert!(
      !text.contains('\n'),
      "shape_line takes text without newlines"
    );
    let runs = std::slice::from_ref(run);
    let lines = self.shape_text(text, font_size, runs, &Wrapping::default());
    lines.into_iter().next().unwrap_or_default()
  }

  /// Like Chromium, a tab reaches the next multiple of `tab-size` spaces from the line start, or the one after
  /// when that is closer than half a space.
  fn tab_stops(
    &self,
    line: &Line,
    text: &str,
    pieces: &[(usize, &TextRun)],
    font_size: Pixels,
  ) -> Rc<Line> {
    let mut tabbed = line.clone();
    let mut shift = px(0.);
    // The run of the last tab: its text, and the space and the stop of its tabs.
    let mut run: Option<(Range<usize>, Pixels, Pixels)> = None;
    for at in 0..tabbed.glyphs.len() {
      tabbed.glyphs[at].x += shift;
      let glyph = tabbed.glyphs[at];
      let index = glyph.index as usize;
      if text.as_bytes().get(index) != Some(&b'\t') {
        continue;
      }
      if run
        .as_ref()
        .is_none_or(|(range, ..)| !range.contains(&index))
      {
        let mut start = 0;
        let found = pieces.iter().find(|&&(len, _)| {
          start += len;
          start > index
        });
        run = found.map(|&(len, run)| {
          let size = run.font_size.unwrap_or(font_size);
          let space = self
            .advance(self.face(&run.font), size, ' ')
            .unwrap_or(size * 0.25)
            + run.letter_spacing
            + run.word_spacing;
          let stop = if run.tab_size < 0. {
            px(-run.tab_size)
          } else {
            space * run.tab_size
          };
          (start - len..start, space, stop)
        });
      }
      let Some((_, space, stop)) = run.clone().filter(|(.., stop)| *stop > px(0.)) else {
        continue;
      };
      let end = tabbed.glyphs.get(at + 1).map_or(line.width, |next| next.x) + shift;
      let mut next = stop * ((glyph.x / stop).floor() + 1.);
      if next - glyph.x < space * 0.5 {
        next += stop;
      }
      shift += next - end;
    }
    tabbed.width += shift;
    Rc::new(tabbed)
  }

  pub fn shape_text(
    &self,
    text: &str,
    font_size: Pixels,
    runs: &[TextRun],
    wrapping: &Wrapping,
  ) -> Vec<TextLine> {
    self.shape_beside(text, font_size, runs, wrapping, None, None)
  }

  /// Like `shape_text`, with rows beside the floats of `floats` (see `Banded`).
  pub fn shape_beside<'a>(
    &self,
    text: &str,
    font_size: Pixels,
    runs: &[TextRun],
    wrapping: &Wrapping,
    floats: Option<(&'a FloatBands, f32)>,
    height: Option<(&'a mut RowHeight<'a>, [f32; 2])>,
  ) -> Vec<TextLine> {
    let (height, carry) = height.map_or((None, [0.; 2]), |(f, c)| (Some(f), c));
    let mut banded = floats.map(|(bands, line)| Banded::new(bands, line, height, carry));
    let mut cursor = RunCursor {
      runs,
      at: 0,
      used: 0,
    };
    let mut pieces = Vec::new();
    let (mut rows, mut lines) = (0, Vec::new());
    for (index, source) in text.split('\n').enumerate() {
      if wrapping.width.is_some() && rows > 0 && wrapping.max_lines.is_some_and(|max| rows >= max) {
        break;
      }
      pieces.clear();
      cursor.take(source.len(), |len, run| pieces.push((len, run)));
      let split = self.segments(source, &pieces);
      let mut segments = Vec::new();
      let pieces = match &split {
        Some(runs) => {
          segments.extend(runs.iter().map(|run| (run.len, run)));
          &segments
        }
        None => &pieces,
      };
      let cased = self.capitals(source, pieces, font_size);
      let mut parts = Vec::new();
      let (source, pieces) = match &cased {
        Some((text, runs)) => {
          parts.extend(runs.iter().map(|run| (run.len, run)));
          (&**text, &parts)
        }
        None => (source, pieces),
      };
      let spans = self.spans(pieces, font_size);
      let wrap = wrapping.width.map(|width| Wrapping {
        width: Some(width),
        max_lines: wrapping.max_lines.map(|max| max.saturating_sub(rows)),
        indent: wrapping.indent.line(index),
        ..*wrapping
      });
      let alone = banded.is_none();
      let found = self.cache().get(
        self,
        source,
        font_size,
        &spans,
        pieces,
        wrap.as_ref().filter(|_| alone),
      );
      let (line, mut breaks) = (&found.shown, found.breaks);
      // Breaks beside floats are new each time, so their visual line is too.
      let arranged = (alone || wrap.is_none()).then(|| found.arranged.clone());
      let mut shifts = Rc::default();
      if let Some(wrap) = wrap.filter(|_| !alone) {
        let mut end = 0;
        let nowrap: Vec<_> = spans
          .iter()
          .filter_map(|span| {
            let start = end;
            end += span.len;
            span.nowrap.then_some(start..end)
          })
          .collect();
        breaks = breaks::breaks_beside(
          line,
          &found.text,
          &wrap,
          &nowrap,
          found.hyphens.as_deref().unwrap_or_default(),
          banded.as_mut(),
        )
        .into();
        if let Some(banded) = banded.as_mut() {
          shifts = mem::take(&mut banded.rows).into();
        }
      } else if let Some(banded) = banded.as_mut() {
        let mut from = 0;
        shifts = breaks
          .iter()
          .map(|&at| at as usize)
          .chain([line.glyphs.len()])
          .map(|to| {
            let height = banded.height.as_mut().map_or(banded.line, |measure| {
              measure(line, from..to, banded.offset, &mut banded.carry)
            });
            let [left, right] = banded.edges(banded.y, height).0;
            let y = banded.y;
            banded.y += height;
            from = to;
            [left, right, y]
          })
          .collect();
      }
      self.spans.set(spans);
      rows += breaks.len() + 1;
      // The newline takes one byte of the runs.
      let mut clear = 0;
      cursor.take(1, |_, run| clear = run.clear);
      if let Some(band) = banded.as_mut() {
        if clear != 0 {
          band.clear(clear, band.offset + source.len());
        }
        band.offset += source.len() + 1;
      }
      let mut line = TextLine {
        line: found.shown,
        breaks,
        wrap: wrapping.width,
        text: found.text,
        looks: looks(pieces.iter().copied()),
        shifts,
        extra: found.hyphens.map(|hyphens| {
          Rc::new(Extra {
            hyphens: Some(hyphens),
            ..Extra::default()
          })
        }),
      };
      line.arrange(bidi::base(source, pieces), pieces, arranged.as_ref());
      lines.push(line);
    }
    lines
  }
}

struct RunCursor<'a> {
  runs: &'a [TextRun],
  at: usize,
  used: usize,
}

impl<'a> RunCursor<'a> {
  fn take(&mut self, mut len: usize, mut piece: impl FnMut(usize, &'a TextRun)) {
    while len > 0
      && let Some(run) = self.runs.get(self.at)
    {
      let part = len.min(run.len - self.used);
      if part > 0 {
        piece(part, run);
      }
      (self.used, len) = (self.used + part, len - part);
      if self.used == run.len {
        (self.at, self.used) = (self.at + 1, 0);
      }
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn exact_font_widths_win_before_wider_or_narrower_faces() {
    let faces = STRETCHES.map(|width| (400., FontStyle::Normal, width));
    for (index, width) in STRETCHES.into_iter().enumerate() {
      assert_eq!(best(&faces, 400., FontStyle::Normal, width), Some(index));
    }
    assert_eq!(best(&faces, 400., FontStyle::Normal, 1.15), Some(6));
    assert_eq!(best(&faces, 400., FontStyle::Normal, 0.85), Some(2));
  }

  #[test]
  fn metrics_scale_and_stand_ins_cover_missing_families() {
    let text = TextSystem::new();
    let helvetica = text.face(&Font::new("Helvetica"));
    let missing = text.face(&Font::new("No Such Family h2o"));
    assert!(missing == helvetica);
    let [ascent, descent, _] = text.line_metrics(helvetica, px(16.));
    assert!(ascent > descent && descent > px(0.));
    let metrics = text.metrics(helvetica);
    assert!(
      metrics.x_height > 0.4 && metrics.cap_height > metrics.x_height && metrics.descent < 0.
    );
    assert!(
      text
        .advance(helvetica, px(16.), '0')
        .is_some_and(|width| width > px(5.))
    );
  }

  #[test]
  fn styles_keep_their_faces_until_the_faces_change() {
    let text = TextSystem::new();
    let style = Rc::new(1u8);
    let plain = text.face(&Font::new("Helvetica"));
    let bold = Font {
      weight: 700.,
      ..Font::new("Helvetica")
    };
    assert_eq!(text.face_of(&style, || Font::new("Helvetica")), plain);
    // The kept face answers without the font.
    assert_eq!(text.face_of(&style, || unreachable!()), plain);
    text.styled.borrow_mut().clear();
    assert_ne!(text.face_of(&style, || bold), plain);
  }

  #[test]
  fn faces_follow_requests_and_recent_requests_skip_hashing() {
    let text = TextSystem::new();
    let regular = Font::new("Helvetica");
    let bold = Font {
      weight: 700.,
      ..regular.clone()
    };
    let (plain, heavy) = (text.face(&regular), text.face(&bold));
    assert!(plain != heavy && text.face(&regular) == plain && text.face(&bold) == heavy);
    let recent = text.recent.borrow();
    assert!(
      recent
        .iter()
        .any(|(kept, id)| Rc::ptr_eq(&kept.family, &regular.family) && *id == plain)
    );
    // The baseline snaps to device pixels at the scale.
    let baseline = text.baseline(plain, px(16.), px(20.), 2.);
    assert!(baseline > px(10.) && baseline < px(20.) && (baseline.0 * 2.).fract() == 0.);
  }

  #[test]
  fn weight_and_variation_animations_keep_a_bounded_count_of_fonts() {
    let text = TextSystem::new();
    let start = text.face(&Font::default());
    let mut last = start;
    // Three runs of 1,000 frames from 100 to 900, each at other times, and one of a variation axis.
    for offset in [0., 0.13, 0.29] {
      for frame in 0..1000 {
        let weight = 100. + offset + frame as f32 * 0.8;
        last = last.max(text.face(&Font {
          weight,
          ..Font::default()
        }));
        last = last.max(text.face(&Font {
          variations: [(*b"wdth", 50. + offset + frame as f32 * 0.05)].into(),
          ..Font::default()
        }));
      }
    }
    let resolved = text.resolved.borrow().len();
    assert!(
      resolved <= 1024 && last - start <= 1200,
      "{resolved} {}",
      last - start
    );
  }

  #[test]
  #[cfg(target_os = "linux")]
  fn direction_marks_come_before_the_glyph_at_their_place() {
    let text = TextSystem::new();
    let font = text.face(&Font::default());
    let marked = "\u{202e}\u{5e2}\u{5d1}\u{5e8}\u{5d9}\u{5ea}\u{202c}";
    let span = Span {
      len: marked.len(),
      font,
      size: px(40.),
      letter_spacing: px(0.),
      word_spacing: px(0.),
      inset: [px(0.); 2],
      nowrap: false,
    };
    let line = text.shape(marked, px(40.), &[span]);
    let letters = (line.glyphs.iter()).filter(|glyph| (3..13).contains(&glyph.index));
    let places: Vec<f32> = letters.map(|glyph| glyph.x.0).collect();
    assert!(
      places.len() == 5 && places.is_sorted_by(|a, b| a < b),
      "{places:?}"
    );
    let last = line.glyphs.iter().position(|glyph| glyph.index == 11);
    assert_eq!(
      last,
      Some(1),
      "the mark at the end is before the last letter"
    );
  }

  #[test]
  #[cfg(target_os = "macos")]
  fn classic_mac_faces_get_taller_line_boxes() {
    let text = TextSystem::new();
    for (family, tall) in [
      ("Helvetica", true),
      ("Times", true),
      ("Menlo", false),
      ("Georgia", false),
    ] {
      let id = text.face(&Font::new(family));
      let metrics = text.metrics(id);
      let [ascent, descent, _] = text.line_metrics(id, px(20.));
      let plain = (metrics.ascent * 20.).round();
      let extra = if tall {
        ((plain + descent.0) * 0.15).round()
      } else {
        0.
      };
      assert!(
        metrics.tall == tall && ascent.0 == plain + extra,
        "{family}"
      );
    }
  }
}
