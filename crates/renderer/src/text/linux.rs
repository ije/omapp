use super::color::{ColorFont, ColorLayers};
use super::intercept::{Segment, intercept};
use crate::{
  Color, Pixels, Rect, Size, point, px, size,
  text::{
    FaceMetrics, Features, Font, FontId, FontStyle, Glyph, GlyphId, GlyphRaster, Line, Span, best,
  },
};
use anyhow::{Context as _, Result, bail};
use cosmic_text::{
  Attrs, AttrsList, Ellipsize, Family, FontFeatures, FontSystem, Hinting, LayoutLine, Metrics,
  ShapeBuffer, ShapeLine, Shaping, Wrap, fontdb,
};
use rustc_hash::FxHashMap;
use std::{
  cell::RefCell,
  path::{Path, PathBuf},
  rc::Rc,
  sync::{Arc, LazyLock, Once},
};
use swash::{
  scale::{Render, ScaleContext, Source, StrikeWith, image::Content},
  tag_from_bytes,
  zeno::{Format, Vector},
};

pub(crate) struct TextSystem(RefCell<Shelf>);

/// An installed face: its file and index in it, its family names and PostScript name, its style (0 normal,
/// 1 italic, 2 oblique), weight and stretch (1 to 9), and whether it is monospaced.
pub type InstalledFace = (
  &'static Path,
  u32,
  Vec<&'static str>,
  &'static str,
  [u16; 3],
  bool,
);

// The locale, the fonts, and the families that fontconfig picks for the generic names, as Chrome asks it.
// Without `fc-match`, the families of cosmic-text and the lists of the style stay.
// `system-ui` is the interface font of the desktop, like "Adwaita Sans 11", when the desktop has the setting.
// The last part is the order of fontconfig for characters that no family of a style has: each family with a
// face of it. It is the sorted list of the locale, without a family, as Chrome asks it.
type Installed = (
  String,
  fontdb::Database,
  Vec<(&'static str, String)>,
  Vec<(String, fontdb::ID)>,
);
static INSTALLED: LazyLock<Installed> = LazyLock::new(|| {
  let locale = ["LC_ALL", "LC_CTYPE", "LANG"].iter().find_map(|name| {
    let value = std::env::var(name).ok()?;
    let tag = value.split(['.', '@']).next()?.replace('_', "-");
    (!matches!(tag.as_str(), "" | "C" | "POSIX")).then_some(tag)
  });
  let locale = locale.unwrap_or_else(|| "en-US".into());
  let asked = ["sans-serif", "serif", "monospace", "system-ui", "order"].map(|generic| {
    let mut ask = std::process::Command::new("fc-match");
    if generic == "order" {
      ask.args(["-s", "-f", "%{family[0]}\n"]);
      ask.arg(format!(":lang={locale}:scalable=true"));
    } else {
      ask.args(["-f", "%{family[0]}", generic]);
    }
    if generic == "system-ui" {
      ask = std::process::Command::new("gsettings");
      ask.args(["get", "org.gnome.desktop.interface", "font-name"]);
    }
    ask.stdin(std::process::Stdio::null());
    ask.stderr(std::process::Stdio::null());
    (generic, ask.stdout(std::process::Stdio::piped()).spawn())
  });
  // Reading the names of all installed faces takes about 400 ms when the files are not in memory, so a file
  // keeps them. Each line is a folder or a font file with its change time and size, or a face of the file before
  // it. Warning: a font folder that `fonts.conf` adds outside the usual ones shows only after another change.
  let stamp = |path: &Path| {
    std::fs::metadata(path).map_or((0, 0), |file| {
      let changed = file.modified().ok();
      let since = changed.and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok());
      (since.map_or(0, |since| since.as_nanos()), file.len())
    })
  };
  let home = std::env::var_os("HOME").map(PathBuf::from);
  let cache = std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from);
  let cache = cache.or_else(|| Some(home.as_ref()?.join(".cache")));
  let cache = cache.map(|folder| folder.join("omapp/fonts-1"));
  let kept = cache
    .as_ref()
    .and_then(|file| std::fs::read_to_string(file).ok());
  let styles = [
    fontdb::Style::Normal,
    fontdb::Style::Italic,
    fontdb::Style::Oblique,
  ];
  let stretches = {
    use fontdb::Stretch::*;
    [
      UltraCondensed,
      ExtraCondensed,
      Condensed,
      SemiCondensed,
      Normal,
      SemiExpanded,
      Expanded,
      ExtraExpanded,
      UltraExpanded,
    ]
  };
  let mut db = fontdb::Database::new();
  let fresh = kept.is_some_and(|kept| {
    let mut file = PathBuf::new();
    kept.lines().all(|line| {
      let mut fields = line.split('\t');
      let number = |fields: &mut std::str::Split<'_, char>| {
        fields.next().and_then(|field| field.parse::<u128>().ok())
      };
      match line.as_bytes().first() {
        Some(b'/') => {
          file = PathBuf::from(fields.next().unwrap_or_default());
          let (changed, size) = stamp(&file);
          number(&mut fields).zip(number(&mut fields)) == Some((changed, size.into()))
        }
        _ => {
          let [
            Some(index),
            Some(style),
            Some(weight),
            Some(stretch),
            Some(mono),
          ] = [(); 5].map(|()| number(&mut fields))
          else {
            return false;
          };
          let stretch = stretches[(stretch as usize).clamp(1, 9) - 1];
          let post_script_name = fields.next().unwrap_or_default().to_owned();
          let english = fontdb::Language::English_UnitedStates;
          db.push_face_info(fontdb::FaceInfo {
            id: fontdb::ID::dummy(),
            source: fontdb::Source::File(file.clone()),
            index: index as u32,
            families: fields.map(|name| (name.to_owned(), english)).collect(),
            post_script_name,
            style: styles[(style as usize).min(2)],
            weight: fontdb::Weight(weight as u16),
            stretch,
            monospaced: mono == 1,
          });
          true
        }
      }
    })
  });
  if !fresh {
    db = fontdb::Database::new();
    db.load_system_fonts();
    let roots = ["/usr/share/fonts", "/usr/local/share/fonts"].map(PathBuf::from);
    let own = home
      .iter()
      .flat_map(|home| [home.join(".fonts"), home.join(".local/share/fonts")]);
    let mut folders: std::collections::BTreeSet<PathBuf> = roots.into_iter().chain(own).collect();
    let mut lines = String::new();
    let mut last = None;
    for face in db.faces() {
      let fontdb::Source::File(file) = &face.source else {
        continue;
      };
      if last != Some(file) {
        // A new folder changes the folder around it, up to the one of all fonts.
        let mut around = file.parent();
        while let Some(folder) = around.filter(|folder| folders.insert(folder.to_path_buf())) {
          let top = folder
            .file_name()
            .is_some_and(|name| name == "fonts" || name == ".fonts");
          around = folder.parent().filter(|_| !top);
        }
        let (changed, size) = stamp(file);
        lines += &format!("{}\t{changed}\t{size}\n", file.display());
        last = Some(file);
      }
      let style = styles
        .iter()
        .position(|style| *style == face.style)
        .unwrap_or(0);
      let (weight, stretch, mono) = (
        face.weight.0,
        face.stretch.to_number(),
        u8::from(face.monospaced),
      );
      lines += &format!(
        "{}\t{style}\t{weight}\t{stretch}\t{mono}\t{}",
        face.index, face.post_script_name
      );
      for (name, _) in &face.families {
        lines += "\t";
        lines += name;
      }
      lines += "\n";
    }
    let mut text = String::new();
    for folder in &folders {
      let (changed, size) = stamp(folder);
      text += &format!("{}\t{changed}\t{size}\n", folder.display());
    }
    text += &lines;
    // A name with a tab or a line end, or a path that is not text, can't be kept.
    let plain = text.lines().count() == folders.len() + lines.lines().count()
      && !text.contains('\u{fffd}')
      && db.faces().all(|face| {
        let names = face.families.iter().map(|(name, _)| name);
        !names
          .chain([&face.post_script_name])
          .any(|name| name.contains('\t'))
      });
    if let Some(cache) = cache.filter(|_| plain) {
      let part = cache.with_extension(std::process::id().to_string());
      let _ = std::fs::create_dir_all(cache.parent().unwrap_or(&cache));
      if std::fs::write(&part, text).is_ok() {
        let _ = std::fs::rename(&part, &cache);
      }
    }
  }
  // The families of cosmic-text, for a system without `fc-match`.
  db.set_monospace_family("Noto Sans Mono");
  db.set_sans_serif_family("Open Sans");
  db.set_serif_family("DejaVu Serif");
  let (mut generics, mut order) = (Vec::new(), Vec::<(String, fontdb::ID)>::new());
  for (generic, asked) in asked {
    let answer = asked.and_then(|asked| asked.wait_with_output());
    let Ok(answer) = answer.map(|answer| String::from_utf8_lossy(&answer.stdout).into_owned())
    else {
      continue;
    };
    if generic == "order" {
      for family in answer.lines() {
        let named = |face: &&fontdb::FaceInfo| face.families.iter().any(|(name, _)| name == family);
        if !order.iter().any(|(kept, _)| kept == family)
          && let Some(face) = db.faces().find(named)
        {
          order.push((family.to_owned(), face.id));
        }
      }
      continue;
    }
    // The setting has style words and a size after the family, so words leave its end until a family is left.
    let mut family = answer.trim().trim_matches('\'');
    let installed =
      |family: &str| (db.faces()).any(|face| face.families.iter().any(|(name, _)| *name == family));
    while generic == "system-ui" && !family.is_empty() && !installed(family) {
      family = family
        .rsplit_once(' ')
        .map_or("", |(family, _)| family)
        .trim_end_matches(',');
    }
    if family.is_empty() || !installed(family) {
      continue;
    }
    match generic {
      "sans-serif" => db.set_sans_serif_family(family),
      "serif" => db.set_serif_family(family),
      "monospace" => db.set_monospace_family(family),
      _ => {}
    }
    generics.push((generic, family.to_owned()));
  }
  (locale, db, generics, order)
});

#[derive(Default)]
struct Library(Option<Box<FontSystem>>);

impl Library {
  fn get(&mut self) -> &mut FontSystem {
    self.0.get_or_insert_with(|| {
      let (locale, db, ..) = &*INSTALLED;
      Box::new(FontSystem::new_with_locale_and_db(
        locale.clone(),
        db.clone(),
      ))
    })
  }
}

struct Face {
  font: Arc<cosmic_text::Font>,
  family: String,
  style: fontdb::Style,
  stretch: fontdb::Stretch,
  weight: fontdb::Weight,
  features: FontFeatures,
  coords: Vec<i16>,
  axes: Vec<([u8; 4], f32)>,
  color: bool,
  layered: Option<ColorFont>,
  // Like Chrome, a face without the asked bold or slant draws its glyphs emboldened or skewed.
  synthetic: [bool; 2],
  // What the style asked for, with the other families of its list after the first line.
  request: Font,
  // The faces of these other families, which are loaded when the face lacks a glyph.
  rest: Option<Vec<FontId>>,
}

/// Face, weight, features, axis value bits, the synthetic bold and slant, and the family list.
type FaceKey = (
  fontdb::ID,
  u16,
  Features,
  Vec<([u8; 4], u32)>,
  [bool; 2],
  Rc<str>,
);

struct Shelf {
  library: Library,
  faces: Vec<Face>,
  known: FxHashMap<FaceKey, FontId>,
  added: FxHashMap<fontdb::ID, Option<ColorFont>>,
  scaler: ScaleContext,
  scratch: ShapeBuffer,
  lines: Vec<LayoutLine>,
  // The glyphs of the words of plain text by font and size, which other text with these words copies.
  words: FxHashMap<(FontId, u32, u32), FxHashMap<Box<str>, Word>>,
  digits: FxHashMap<(FontId, u32, u32), DigitTable>,
  // The place in the order of fontconfig of the first family with a character.
  fallbacks: FxHashMap<char, Option<usize>>,
  // The faces of these families for a face that lacks characters.
  fallback_faces: FxHashMap<(FontId, usize), Option<FontId>>,
  counted: usize,
  // The raster that `raster_bounds` made, which `rasterize` usually asks for next.
  last: Option<(GlyphRaster, Option<swash::scale::image::Image>)>,
  // The hyphenation patterns of each language that was asked for, `None` when the system has none.
  patterns: Vec<(Box<str>, Option<super::liang::Patterns>)>,
}

impl Default for TextSystem {
  fn default() -> Self {
    static SCAN: Once = Once::new();
    SCAN.call_once(|| {
      let _ = std::thread::Builder::new()
        .name("omapp-fonts".into())
        .spawn(|| LazyLock::force(&INSTALLED));
    });
    Self(RefCell::new(Shelf {
      library: Library::default(),
      faces: Vec::new(),
      known: FxHashMap::default(),
      added: FxHashMap::default(),
      scaler: ScaleContext::new(),
      scratch: ShapeBuffer::default(),
      lines: Vec::new(),
      words: FxHashMap::default(),
      digits: FxHashMap::default(),
      fallbacks: FxHashMap::default(),
      fallback_faces: FxHashMap::default(),
      counted: 0,
      last: None,
      patterns: Vec::new(),
    }))
  }
}

fn read_i16(table: &[u8], at: usize) -> Option<f32> {
  Some(f32::from(i16::from_be_bytes(
    table.get(at..at + 2)?.try_into().ok()?,
  )))
}

enum DigitTable {
  // Digit words shaped so far.
  Counting(u32),
  // The glyph and width of each digit.
  Plain(Box<([Glyph; 10], [Pixels; 10])>),
  Shaped,
}

#[derive(Clone)]
struct Word {
  glyphs: Rc<[Glyph]>,
  width: Pixels,
}

impl Shelf {
  fn face(
    &mut self,
    id: fontdb::ID,
    weight: f32,
    font: &Font,
    synthetic: [bool; 2],
  ) -> Option<FontId> {
    // The `wght` axis takes whole numbers, so the key does too: else a weight animation makes two faces per step.
    let weight = weight.round();
    let system = self.library.get();
    let data = system.get_font(id, fontdb::Weight(weight as u16))?;
    let mut axes = Vec::new();
    for axis in data.as_swash().variations() {
      let tag = axis.tag().to_be_bytes();
      if let Some(value) = font.axis(tag, weight, axis.min_value(), axis.max_value()) {
        axes.push((tag, value));
      }
    }
    let bits = axes.iter().map(|&(tag, value)| (tag, value.to_bits()));
    let key = (
      id,
      weight as u16,
      font.features.clone(),
      bits.collect(),
      synthetic,
      font.family.clone(),
    );
    if let Some(&known) = self.known.get(&key) {
      return Some(known);
    }
    let info = system.db().face(id)?;
    let (family, style, stretch, fixed) = (
      info.families.first()?.0.clone(),
      info.style,
      info.stretch,
      info.weight,
    );
    let features = &font.features;
    let request = font.clone();
    let font = data;
    let swash = font.as_swash();
    let wght = axes
      .iter()
      .find(|(tag, _)| tag == b"wght")
      .map(|&(_, value)| value);
    let coords = swash
      .variations()
      .normalized_coords(
        axes
          .iter()
          .map(|(tag, value)| (tag_from_bytes(tag), *value)),
      )
      .collect();
    let color =
      swash.table(tag_from_bytes(b"COLR")).is_some() || swash.color_strikes().next().is_some();
    let mut settings = FontFeatures::new();
    for (tag, value) in features.iter() {
      if let Ok(tag) = <[u8; 4]>::try_from(tag.as_bytes()) {
        settings.set(cosmic_text::FeatureTag::new(&tag), *value);
      }
    }
    let layered = self
      .added
      .get(&id)
      .and_then(Option::as_ref)
      .map(|base| base.instance(&axes, features));
    let face = FontId::try_from(self.faces.len()).ok()?;
    self.faces.push(Face {
      weight: fontdb::Weight(wght.map_or(fixed.0, |value| value as u16)),
      font,
      family,
      style,
      stretch,
      features: settings,
      coords,
      axes,
      color,
      layered,
      synthetic,
      request,
      rest: None,
    });
    self.known.insert(key, face);
    Some(face)
  }

  // The face of `family` that fits the weight, style and stretch of `font` best.
  fn pick(&mut self, family: &str, font: &Font) -> Option<FontId> {
    let shelf = self;
    let db = shelf.library.get().db();
    let family = match family {
      ".SystemUIFont" => {
        let desktop = INSTALLED
          .2
          .iter()
          .find(|(generic, _)| *generic == "system-ui");
        desktop.map_or_else(
          || db.family_name(&Family::SansSerif).to_owned(),
          |(_, family)| family.clone(),
        )
      }
      name => name.to_owned(),
    };
    let mut faces: Vec<_> = db
      .faces()
      .filter(|face| {
        face
          .families
          .iter()
          .any(|(name, _)| name.eq_ignore_ascii_case(&family))
      })
      .map(|face| face.id)
      .collect();
    // A family that the app added hides the installed one of the same name.
    if faces.iter().any(|id| shelf.added.contains_key(id)) {
      faces.retain(|id| shelf.added.contains_key(id));
    }
    let traits: Vec<_> = faces
      .iter()
      .filter_map(|&id| {
        let face = db.face(id)?;
        let range = db.with_face_data(id, |data, index| {
          let axis = swash::FontRef::from_index(data, index as usize)?
            .variations()
            .find_by_tag(tag_from_bytes(b"wght"))?;
          Some((axis.min_value(), axis.max_value()))
        });
        let weight = match range.flatten() {
          Some((low, high)) => font.weight.clamp(low, high),
          None => f32::from(face.weight.0),
        };
        Some((
          weight,
          match face.style {
            fontdb::Style::Normal => FontStyle::Normal,
            fontdb::Style::Italic => FontStyle::Italic,
            fontdb::Style::Oblique => FontStyle::Oblique,
          },
          super::STRETCHES[usize::from(face.stretch.to_number()) - 1],
        ))
      })
      .collect();
    let at = best(&traits, font.weight, font.style, font.stretch)?;
    let (weight, style, _) = traits[at];
    let [bold, oblique] = font.synthetic;
    let synthetic = [
      bold.unwrap_or(font.synthesis[0] && font.weight >= 600. && weight < 600.),
      oblique.unwrap_or(
        font.synthesis[1] && font.style != FontStyle::Normal && style != FontStyle::Italic,
      ),
    ];
    shelf.face(faces[at], weight, font, synthetic)
  }

  fn render(&mut self, glyph: &GlyphRaster) -> Option<swash::scale::image::Image> {
    let face = self.faces.get(glyph.font as usize)?;
    let swash = face.font.as_swash();
    let mut builder = self
      .scaler
      .builder(swash)
      .size(glyph.size.0 * glyph.scale)
      .hint(true);
    builder = builder.variations(
      face
        .axes
        .iter()
        .map(|(tag, value)| (tag_from_bytes(tag), *value)),
    );
    let mut scaler = builder.build();
    let sources: &[Source] = match glyph.emoji {
      true => &[
        Source::ColorOutline(0),
        Source::ColorBitmap(StrikeWith::BestFit),
        Source::Outline,
      ],
      false => &[Source::Bitmap(StrikeWith::ExactSize), Source::Outline],
    };
    let shift = f32::from(glyph.subpixel) / f32::from(crate::SUBPIXEL_STEPS);
    // Bitmaps have no outline to stroke.
    let stroked = glyph.stroke > 0.;
    let mut render = Render::new(if stroked { &[Source::Outline] } else { sources });
    if stroked {
      use swash::zeno::Join as Joint;
      let mut stroke = swash::zeno::Stroke::new(glyph.stroke * glyph.scale);
      match glyph.join {
        super::Join::Miter(limit) => stroke.join(Joint::Miter).miter_limit(limit),
        super::Join::Round => stroke.join(Joint::Round),
        super::Join::Bevel => stroke.join(Joint::Bevel),
      };
      render.style(stroke);
    } else if face.synthetic[0] {
      // swash moves each side by the strength. Skia's line adds half its width to each side.
      render.embolden(super::embolden(glyph.size.0, glyph.scale) * glyph.scale / 2.);
    }
    if face.synthetic[1] {
      let skew = swash::zeno::Transform::new(1., 0., super::SKEW, 1., 0., 0.);
      render.transform(Some(skew));
    }
    render
      .format(Format::Alpha)
      .offset(Vector::new(shift, 0.))
      .render(&mut scaler, glyph.glyph)
  }

  // Appends after the glyphs already in `line`.
  fn paragraph(&mut self, text: &str, start: usize, end: usize, spans: &[Span], line: &mut Line) {
    if start == end {
      return;
    }
    // Like Chrome, printable ASCII in one font shapes by words and spaces, and copies the glyphs of words that it shaped
    // before.
    let mut at = 0;
    let span = spans.iter().find(|span| {
      at += span.len;
      at > start
    });
    if let Some(span) = span.filter(|span| at >= end && (span.font as usize) < self.faces.len())
      && text.as_bytes()[start..end]
        .iter()
        .all(|&byte| (b' '..=b'~').contains(&byte))
    {
      let key = (span.font, span.size.0.to_bits(), line.font_size.0.to_bits());
      let mut from = start;
      while from < end {
        let to = match text.as_bytes()[from] {
          b' ' => from + 1,
          _ => text[from..end].find(' ').map_or(end, |space| from + space),
        };
        self.word(key, *span, text, from, to, spans, line);
        from = to;
      }
      return;
    }
    self.shape_piece(text, start, end, spans, line);
  }

  #[allow(clippy::too_many_arguments)]
  fn word(
    &mut self,
    key: (FontId, u32, u32),
    span: Span,
    text: &str,
    from: usize,
    to: usize,
    spans: &[Span],
    line: &mut Line,
  ) {
    let piece = &text[from..to];
    let found = (self.words.get(&key))
      .and_then(|words| words.get(piece))
      .cloned()
      .or_else(|| {
        let digits = piece.len() > 1 && piece.bytes().all(|byte| byte.is_ascii_digit());
        digits
          .then(|| self.digits(key, span, line.font_size, piece))
          .flatten()
      });
    let word = match found {
      Some(word) => word,
      None => {
        let mut part = Line {
          len: to - from,
          font_size: line.font_size,
          ..Default::default()
        };
        self.shape_piece(text, from, to, spans, &mut part);
        let word = Word {
          glyphs: (part.glyphs.iter())
            .map(|glyph| Glyph {
              index: glyph.index - from as u32,
              ..*glyph
            })
            .collect(),
          width: part.width,
        };
        // Like the words of CoreText on macOS, a full cache starts again.
        self.counted += 1;
        if self.counted > 16384 {
          self.words.clear();
          self.counted = 0;
        }
        (self.words.entry(key).or_default()).insert(piece.into(), word.clone());
        word
      }
    };
    let pen = line.width;
    line.glyphs.extend(word.glyphs.iter().map(|glyph| Glyph {
      x: glyph.x + pen,
      index: glyph.index + from as u32,
      ..*glyph
    }));
    line.width += word.width;
  }

  // Numbers are mostly new words, so a face whose digits shape alone, as in all runs of three digits, puts them
  // together from the glyphs of single digits, as on macOS.
  fn digits(
    &mut self,
    key: (FontId, u32, u32),
    span: Span,
    font_size: Pixels,
    piece: &str,
  ) -> Option<Word> {
    let table = self.digits.entry(key).or_insert(DigitTable::Counting(0));
    if let DigitTable::Counting(misses) = table {
      *misses += 1;
      if *misses < 32 {
        return None;
      }
      let made = self.digit_table(span, font_size);
      self
        .digits
        .insert(key, made.map_or(DigitTable::Shaped, DigitTable::Plain));
    }
    let DigitTable::Plain(table) = self.digits.get(&key)? else {
      return None;
    };
    let (singles, widths) = &**table;
    let mut x = px(0.);
    let glyphs = (piece.bytes().enumerate())
      .map(|(at, byte)| {
        let digit = usize::from(byte - b'0');
        let glyph = Glyph {
          x: singles[digit].x + x,
          index: at as u32,
          ..singles[digit]
        };
        x += widths[digit];
        glyph
      })
      .collect();
    let word = Word { glyphs, width: x };
    #[cfg(debug_assertions)]
    {
      let mut part = Line {
        len: piece.len(),
        font_size,
        ..Default::default()
      };
      let spans = [Span {
        len: piece.len(),
        ..span
      }];
      self.shape_piece(piece, 0, piece.len(), &spans, &mut part);
      let same = |a: &Glyph, b: &Glyph| {
        (a.id, a.font, a.index) == (b.id, b.font, b.index) && (a.x.0 - b.x.0).abs() < 1e-3
      };
      assert!(
        part.glyphs.len() == word.glyphs.len()
          && part
            .glyphs
            .iter()
            .zip(word.glyphs.iter())
            .all(|(a, b)| same(a, b))
          && (part.width.0 - word.width.0).abs() < 1e-3,
        "digits of {piece:?} shape unlike the whole piece"
      );
    }
    Some(word)
  }

  fn digit_table(
    &mut self,
    span: Span,
    font_size: Pixels,
  ) -> Option<Box<([Glyph; 10], [Pixels; 10])>> {
    let mut shape = |text: &str| {
      let mut part = Line {
        len: text.len(),
        font_size,
        ..Default::default()
      };
      let spans = [Span {
        len: text.len(),
        ..span
      }];
      self.shape_piece(text, 0, text.len(), &spans, &mut part);
      part
    };
    let mut singles = Vec::with_capacity(10);
    let mut widths = [px(0.); 10];
    for (digit, width) in widths.iter_mut().enumerate() {
      let part = shape(&digit.to_string());
      let [glyph] = part.glyphs[..] else {
        return None;
      };
      if glyph.index != 0 {
        return None;
      }
      singles.push(glyph);
      *width = part.width;
    }
    // The least de Bruijn sequence of three digits: every run of three digits, once.
    let mut order = Vec::with_capacity(1002);
    let mut lyndon = vec![0u8];
    loop {
      if 3 % lyndon.len() == 0 {
        order.extend_from_slice(&lyndon);
      }
      let period = lyndon.len();
      while lyndon.len() < 3 {
        lyndon.push(lyndon[lyndon.len() - period]);
      }
      while lyndon.last() == Some(&9) {
        lyndon.pop();
      }
      match lyndon.last_mut() {
        Some(last) => *last += 1,
        None => break,
      }
    }
    order.extend([order[0], order[1]]);
    let text: String = order
      .iter()
      .map(|&digit| char::from(b'0' + digit))
      .collect();
    let part = shape(&text);
    if part.glyphs.len() != order.len() {
      return None;
    }
    let mut x = px(0.);
    for (at, (glyph, &digit)) in part.glyphs.iter().zip(&order).enumerate() {
      let single = &singles[usize::from(digit)];
      if (glyph.id, glyph.font, glyph.index, glyph.emoji)
        != (single.id, single.font, at as u32, single.emoji)
        || (glyph.x.0 - x.0 - single.x.0).abs() > 1e-3
        || (glyph.y.0 - single.y.0).abs() > 1e-3
      {
        return None;
      }
      x += widths[usize::from(digit)];
    }
    Some(Box::new((singles.try_into().ok()?, widths)))
  }

  fn shape_piece(&mut self, text: &str, start: usize, end: usize, spans: &[Span], line: &mut Line) {
    let mut attrs = AttrsList::new(&Attrs::new());
    let mut at = 0;
    for span in spans {
      let (from, to) = (at.max(start), (at + span.len).min(end));
      at += span.len;
      if from >= to {
        continue;
      }
      // Without installed fonts, the stand-in font of `Fonts` has no face.
      let Some(face) = self.faces.get(span.font as usize) else {
        continue;
      };
      // A glyph that the face lacks comes from the next family of the CSS list that has it, then from the first
      // family in the order of fontconfig that has it. Marks and joiners stay with the character before them.
      // What no such family has is left to the fallback by script.
      let lacks = |face: &Face, ch: char| ch >= ' ' && face.font.as_swash().charmap().map(ch) == 0;
      // The characters that the face lacks, with one lookup of its `cmap`.
      let gaps: Vec<bool> = {
        let map = face.font.as_swash().charmap();
        (text[from..to].chars())
          .map(|ch| ch >= ' ' && map.map(ch) == 0)
          .collect()
      };
      let listed = face.request.family.contains('\n');
      if listed && face.rest.is_none() && gaps.contains(&true) {
        let request = face.request.clone();
        let mut rest = Vec::new();
        for family in request.family.split('\n').skip(1) {
          let font = Font {
            family: family.into(),
            ..request.clone()
          };
          rest.extend(self.pick(family, &font));
        }
        self.faces[span.font as usize].rest = Some(rest);
      }
      let face = &self.faces[span.font as usize];
      let listed = |ch: char| {
        let rest = face.rest.iter().flatten();
        rest
          .copied()
          .find(|id| !lacks(&self.faces[*id as usize], ch))
      };
      let missing: Vec<char> = (text[from..to].chars().zip(&gaps))
        .filter(|&(ch, &gap)| gap && listed(ch).is_none())
        .map(|(ch, _)| ch)
        .collect();
      // Like Chrome, a fallback face also draws the later characters of the span that it has.
      let mut last = FxHashMap::<char, FontId>::default();
      let mut used = Vec::<FontId>::new();
      for ch in missing {
        if last.contains_key(&ch) {
          continue;
        }
        let has = |id: &&FontId| !lacks(&self.faces[**id as usize], ch);
        if let Some(face) = used.iter().find(has) {
          last.insert(ch, *face);
          continue;
        }
        let db = self.library.get().db_mut();
        let has = |(_, id): &(String, fontdb::ID)| {
          // A file maps once and stays mapped, like the faces that cosmic-text loads, so each char doesn't map
          // every fallback file again.
          // SAFETY: installed font files are not changed while the app runs.
          let data = unsafe { db.make_shared_face_data(*id) };
          data.is_some_and(|(data, index)| {
            let face = swash::FontRef::from_index((*data).as_ref(), index as usize);
            face.is_some_and(|face| face.charmap().map(ch) != 0)
          })
        };
        let order = &INSTALLED.3;
        let found = self.fallbacks.entry(ch);
        let Some(at) = *found.or_insert_with(|| order.iter().position(has)) else {
          continue;
        };
        let face = match self.fallback_faces.get(&(span.font, at)) {
          Some(face) => *face,
          None => {
            let family = &order[at].0;
            let font = Font {
              family: family.as_str().into(),
              ..self.faces[span.font as usize].request.clone()
            };
            let face = self.pick(family, &font);
            self.fallback_faces.insert((span.font, at), face);
            face
          }
        };
        if let Some(face) = face {
          last.insert(ch, face);
          used.push(face);
        }
      }
      let face = &self.faces[span.font as usize];
      let size = span.size.0;
      let mut run = (from, span.font);
      let mut chars = text[from..to].char_indices().zip(&gaps);
      loop {
        let (next, gap) = chars
          .next()
          .map_or((None, false), |(next, &gap)| (Some(next), gap));
        let wanted = match next {
          Some((_, ch)) if gap => {
            let joins = matches!(ch, '\u{200d}' | '\u{300}'..='\u{36f}' | '\u{fe00}'..='\u{fe0f}');
            let rest = face.rest.iter().flatten();
            let found = rest
              .copied()
              .find(|id| !lacks(&self.faces[*id as usize], ch));
            let found = found.or_else(|| last.get(&ch).copied());
            if joins {
              run.1
            } else {
              found.unwrap_or(span.font)
            }
          }
          Some((_, ch)) if ch < ' ' => run.1,
          _ => span.font,
        };
        let end = next.map_or(to, |(at, _)| from + at);
        if (next.is_none() || wanted != run.1) && end > run.0 {
          let face = &self.faces[run.1 as usize];
          attrs.add_span(
            run.0 - start..end - start,
            &Attrs::new()
              .metadata(run.1 as usize)
              .family(Family::Name(&face.family))
              .style(face.style)
              .stretch(face.stretch)
              .weight(face.weight)
              .font_features(face.features.clone())
              .metrics(Metrics::new(size, size)),
          );
        }
        if next.is_none() {
          break;
        }
        if wanted != run.1 {
          run = (end, wanted);
        }
      }
    }
    let piece = &text[start..end];
    let shaped = ShapeLine::new(self.library.get(), piece, &attrs, Shaping::Advanced, 4);
    let mut lines = std::mem::take(&mut self.lines);
    lines.clear();
    shaped.layout_to_buffer(
      &mut self.scratch,
      line.font_size.0,
      None,
      Wrap::None,
      Ellipsize::None,
      None,
      &mut lines,
      None,
      Hinting::Disabled,
    );
    if let Some(laid) = lines.first() {
      let pen = line.width;
      let first = line.glyphs.len();
      let mut places = Vec::new();
      for glyph in &laid.glyphs {
        // A variation selector that no font joined to its base can't be drawn.
        if piece[glyph.start..glyph.end]
          .chars()
          .all(|c| matches!(c, '\u{fe00}'..='\u{fe0f}' | '\u{e0100}'..='\u{e01ef}'))
        {
          continue;
        }
        let own = FontId::try_from(glyph.metadata).ok().filter(|&id| {
          self
            .faces
            .get(id as usize)
            .is_some_and(|face| face.font.id() == glyph.font_id)
        });
        let Some(font) = own.or_else(|| {
          self.face(
            glyph.font_id,
            f32::from(glyph.font_weight.0),
            &Font::default(),
            [false; 2],
          )
        }) else {
          continue;
        };
        // A face with color glyphs can also have plain ones, which take the color of the text. These are
        // the glyphs that swash draws in color: COLR version 0 layers and color bitmaps.
        let face = &self.faces[font as usize];
        let id = glyph.glyph_id;
        let swash = face.font.as_swash();
        let layers = || {
          let Some(colr) = swash.table(tag_from_bytes(b"COLR")) else {
            return false;
          };
          let read = |at: usize| Some(u16::from_be_bytes(colr.get(at..at + 2)?.try_into().ok()?));
          let base = colr
            .get(4..8)
            .map_or(0, |at| u32::from_be_bytes(at.try_into().unwrap()));
          let (mut low, mut high) = (0, read(2).unwrap_or(0) as usize);
          while low < high {
            let middle = (low + high) / 2;
            match read(base as usize + middle * 6) {
              Some(found) if found < id => low = middle + 1,
              Some(found) if found > id => high = middle,
              found => return found.is_some(),
            }
          }
          false
        };
        let emoji =
          face.color && (layers() || swash.color_strikes().any(|strike| strike.contains(id)));
        places.push((glyph.x, glyph.w > 0.));
        line.glyphs.push(Glyph {
          x: pen + px(glyph.x + glyph.font_size * glyph.x_offset),
          y: px(glyph.y - glyph.font_size * glyph.y_offset),
          size: px(glyph.font_size),
          font,
          index: (glyph.start + start) as u32,
          id: glyph.glyph_id,
          emoji,
        });
      }
      // cosmic-text gives right-to-left runs in text order. Lines keep glyphs in visual order, as CoreText
      // does, because wrapping and hit testing walk them by x. A glyph without a width, like a direction mark,
      // comes before the glyph at its place, whose advance is the way to the next glyph.
      let before = |a: &(f32, bool), b: &(f32, bool)| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1));
      if !places.is_sorted_by(|a, b| before(a, b).is_le()) {
        let mut order: Vec<usize> = (0..places.len()).collect();
        order.sort_by(|&a, &b| before(&places[a], &places[b]));
        let shaped = line.glyphs.split_off(first);
        line.glyphs.extend(order.into_iter().map(|at| shaped[at]));
      }
      line.width += px(laid.w);
    }
    self.lines = lines;
  }
}

impl TextSystem {
  /// Adds a face to `family`, as CSS groups faces by the family of their `@font-face`. Returns the family.
  pub fn add_font(&self, bytes: Vec<u8>, family: &str) -> Result<String> {
    let shelf = &mut *self.0.borrow_mut();
    // The family name is new, so no font id or shaped word changes.
    let db = shelf.library.get().db_mut();
    let bytes = Arc::new(bytes);
    let ids = db.load_font_source(fontdb::Source::Binary(bytes.clone()));
    let (&first, rest) = ids
      .split_first()
      .context("Unsupported or invalid font data")?;
    for &other in rest {
      db.remove_face(other);
    }
    let mut info = db
      .face(first)
      .context("Unsupported or invalid font data")?
      .clone();
    db.remove_face(first);
    info.families = vec![(family.to_owned(), fontdb::Language::English_UnitedStates)];
    let id = db.push_face_info(info);
    shelf.added.insert(id, ColorFont::new(bytes));
    Ok(family.to_owned())
  }

  /// Drops the fonts of `add_font` for `family`, and returns the ids of the faces that drew with them.
  pub fn remove_font(&self, family: &str) -> Vec<FontId> {
    let shelf = &mut *self.0.borrow_mut();
    let db = shelf.library.get().db_mut();
    let removed: Vec<_> = (shelf.added.keys().copied())
      .filter(|&id| {
        db.face(id)
          .is_some_and(|face| face.families.iter().any(|(name, _)| name == family))
      })
      .collect();
    if removed.is_empty() {
      return Vec::new();
    }
    shelf.added.retain(|id, _| !removed.contains(id));
    for &id in &removed {
      db.remove_face(id);
    }
    // cosmic-text keeps each font that it loaded, so a new font system lets these go.
    if let Some(system) = shelf.library.0.take() {
      let (locale, db) = system.into_locale_and_db();
      shelf.library.0 = Some(Box::new(FontSystem::new_with_locale_and_db(locale, db)));
    }
    let dead: Vec<FontId> = (shelf.faces.iter().enumerate())
      .filter(|(_, face)| removed.contains(&face.font.id()))
      .map(|(id, _)| id as FontId)
      .collect();
    let system = shelf.library.get();
    let stand_in = (system.db().faces())
      .map(|face| (face.id, face.weight))
      .find(|(id, _)| !shelf.added.contains_key(id));
    let Some(stand_in) = stand_in.and_then(|(id, weight)| system.get_font(id, weight)) else {
      return Vec::new();
    };
    // The faces stay as stand-ins, so their ids are never taken again.
    for &id in &dead {
      shelf.faces[id as usize].font = stand_in.clone();
      shelf.faces[id as usize].layered = None;
    }
    let gone = |id: &FontId| dead.binary_search(id).is_ok();
    for face in &mut shelf.faces {
      if face.rest.iter().flatten().any(gone) {
        face.rest = None;
      }
    }
    shelf.known.retain(|_, id| !gone(id));
    (shelf.fallback_faces).retain(|(id, _), face| !gone(id) && !face.as_ref().is_some_and(gone));
    shelf.words.retain(|(id, ..), _| !gone(id));
    shelf.digits.retain(|(id, ..), _| !gone(id));
    shelf.last = None;
    dead
  }

  // The installed faces, which SVG text draws with, so nothing reads the font files again.
  pub fn installed() -> impl Iterator<Item = InstalledFace> {
    INSTALLED.1.faces().filter_map(|face| {
      let fontdb::Source::File(file) = &face.source else {
        return None;
      };
      let families = face.families.iter().map(|(name, _)| name.as_str());
      Some((
        file.as_path(),
        face.index,
        families.collect(),
        face.post_script_name.as_str(),
        [face.style as u16, face.weight.0, face.stretch.to_number()],
        face.monospaced,
      ))
    })
  }

  // The family of each generic name that fontconfig answered for.
  pub fn generics() -> &'static [(&'static str, String)] {
    &INSTALLED.2
  }

  pub fn families(&self) -> Vec<String> {
    let mut shelf = self.0.borrow_mut();
    shelf
      .library
      .get()
      .db()
      .faces()
      .filter_map(|face| Some(face.families.first()?.0.clone()))
      .collect()
  }

  pub fn font(&self, font: &Font) -> Option<FontId> {
    let family = font.family.split('\n').next().unwrap_or_default();
    self.0.borrow_mut().pick(family, font)
  }

  pub fn metrics(&self, font: FontId) -> FaceMetrics {
    let shelf = &mut *self.0.borrow_mut();
    let Some(face) = shelf.faces.get(font as usize) else {
      return FaceMetrics {
        ascent: 0.8,
        descent: -0.2,
        line_gap: 0.,
        cap_height: 0.7,
        x_height: 0.5,
        bounds: Rect::new(point(0., -0.2), size(1., 1.)),
        em_ascent: 0.8,
        tall: false,
      };
    };
    let swash = face.font.as_swash();
    let metrics = swash.metrics(&face.coords);
    let em = f32::from(metrics.units_per_em.max(1));
    // Like FreeType in Chrome, a face without these OS/2 values (version 1, like DejaVu) measures its glyphs.
    let mut scaler = shelf
      .scaler
      .builder(swash)
      .size(1.)
      .variations(
        face
          .axes
          .iter()
          .map(|(tag, value)| (tag_from_bytes(tag), *value)),
      )
      .build();
    let mut measure = |value: f32, ch| match value {
      0. => scaler
        .scale_outline(swash.charmap().map(ch))
        .map_or(0., |outline| outline.bounds().max.y),
      value => value / em,
    };
    let (cap_height, x_height) = (
      measure(metrics.cap_height, 'H'),
      measure(metrics.x_height, 'x'),
    );
    let head = swash.table(tag_from_bytes(b"head"));
    let corner = |at| head.and_then(|head| read_i16(head, at)).unwrap_or(0.) / em;
    let [left, bottom, right, top] = [36, 38, 40, 42].map(corner);
    let typo = swash
      .table(tag_from_bytes(b"OS/2"))
      .and_then(|table| Some((read_i16(table, 68)?, read_i16(table, 70)?)))
      .filter(|(ascent, descent)| ascent - descent > 0.);
    FaceMetrics {
      ascent: metrics.ascent / em,
      descent: -metrics.descent / em,
      line_gap: metrics.leading / em,
      cap_height,
      x_height,
      bounds: Rect::new(point(left, bottom), size(right - left, top - bottom)),
      em_ascent: match typo {
        Some((ascent, descent)) => ascent / (ascent - descent),
        None => metrics.ascent / (metrics.ascent + metrics.descent).max(1.),
      },
      tall: false,
    }
  }

  pub fn substitutions(&self, font: FontId) -> (Vec<u8>, Vec<[u8; 4]>) {
    let shelf = self.0.borrow();
    let swash = shelf
      .faces
      .get(font as usize)
      .map(|face| face.font.as_swash());
    let table = swash.and_then(|swash| swash.table(tag_from_bytes(b"GSUB")));
    (table.map_or_else(Vec::new, <[u8]>::to_vec), Vec::new())
  }

  pub fn glyph(&self, font: FontId, ch: char) -> Option<GlyphId> {
    let shelf = self.0.borrow();
    let glyph = shelf
      .faces
      .get(font as usize)?
      .font
      .as_swash()
      .charmap()
      .map(ch);
    (glyph != 0).then_some(glyph)
  }

  pub fn advance(&self, font: FontId, glyph: GlyphId) -> f32 {
    let shelf = self.0.borrow();
    let Some(face) = shelf.faces.get(font as usize) else {
      return 0.;
    };
    let swash = face.font.as_swash();
    let em = f32::from(swash.metrics(&face.coords).units_per_em.max(1));
    swash.glyph_metrics(&face.coords).advance_width(glyph) / em
  }

  pub fn ink(&self, font: FontId, glyph: GlyphId, size: f32) -> Option<[f32; 4]> {
    let shelf = &mut *self.0.borrow_mut();
    let face = shelf.faces.get(font as usize)?;
    let mut builder = shelf.scaler.builder(face.font.as_swash()).size(size);
    builder = builder.variations(
      face
        .axes
        .iter()
        .map(|(tag, value)| (tag_from_bytes(tag), *value)),
    );
    let outline = builder.build().scale_outline(glyph)?;
    let bounds = outline.bounds();
    Some([bounds.min.x, bounds.max.x, bounds.max.y, bounds.min.y])
  }

  pub fn intercept(
    &self,
    font: FontId,
    glyph: GlyphId,
    size: f32,
    top: f32,
    bottom: f32,
  ) -> Option<[f32; 2]> {
    use swash::zeno::{Command, PathData};
    let shelf = &mut *self.0.borrow_mut();
    let face = shelf.faces.get(font as usize)?;
    let outline = (shelf.scaler.builder(face.font.as_swash()).size(size))
      .variations((face.axes.iter()).map(|(tag, value)| (tag_from_bytes(tag), *value)))
      .build()
      .scale_outline(glyph)?;
    let (mut start, mut at) = ([0.; 2], [0.; 2]);
    let segments = outline.path().commands().filter_map(move |command| {
      let point = |point: swash::zeno::Point| [point.x, -point.y];
      let from = at;
      match command {
        Command::MoveTo(to) => {
          (start, at) = (point(to), point(to));
          None
        }
        Command::LineTo(to) => {
          at = point(to);
          Some(Segment::Line([from, at]))
        }
        Command::QuadTo(control, to) => {
          at = point(to);
          Some(Segment::quad([from, point(control), at]))
        }
        Command::CurveTo(a, b, to) => {
          at = point(to);
          Some(Segment::Cubic([from, point(a), point(b), at]))
        }
        Command::Close => {
          at = start;
          Some(Segment::Line([from, at]))
        }
      }
    });
    intercept(segments, top, bottom)
  }

  pub fn color_layers(&self, font: FontId) -> Option<Rc<ColorLayers>> {
    let shelf = self.0.borrow();
    let face = shelf.faces.get(font as usize)?;
    Some(face.layered.as_ref()?.layers.clone())
  }

  pub fn shape(&self, text: &str, font_size: Pixels, spans: &[Span]) -> Line {
    let shelf = &mut *self.0.borrow_mut();
    if let [span] = spans
      && let Some(face) = shelf.faces.get(span.font as usize)
      && let Some(font) = &face.layered
      && let Some(line) = font.shape(text, span, font_size)
    {
      return line;
    }
    let mut line = Line {
      len: text.len(),
      font_size,
      ..Default::default()
    };
    // cosmic-text panics on paragraphs of different directions in one line, so each is shaped alone.
    let mut start = 0;
    for (at, ch) in text.char_indices() {
      if matches!(
        ch,
        '\n' | '\r' | '\u{1c}'..='\u{1e}' | '\u{85}' | '\u{2029}'
      ) {
        shelf.paragraph(text, start, at, spans, &mut line);
        start = at + ch.len_utf8();
        shelf.paragraph(text, at, start, spans, &mut line);
      }
    }
    shelf.paragraph(text, start, text.len(), spans, &mut line);
    line
  }

  pub fn raster_bounds(&self, glyph: &GlyphRaster) -> Result<Rect<i32>> {
    let shelf = &mut *self.0.borrow_mut();
    let image = shelf.render(glyph);
    let bounds = image
      .as_ref()
      .map(|image| image.placement)
      .filter(|place| place.width > 0 && place.height > 0)
      .map_or_else(Rect::default, |place| {
        Rect::new(
          point(place.left, -place.top),
          size(place.width as i32, place.height as i32),
        )
        .outset(1)
      });
    shelf.last = Some((*glyph, image));
    Ok(bounds)
  }

  pub fn rasterize(&self, glyph: &GlyphRaster, bounds: Rect<i32>) -> Result<(Size<i32>, Vec<u8>)> {
    if bounds.is_empty() {
      bail!("glyph bounds are empty");
    }
    let shelf = &mut *self.0.borrow_mut();
    let image = match shelf.last.take() {
      Some((kept, image)) if kept == *glyph => image,
      _ => shelf.render(glyph),
    }
    .context("the glyph has no outline or bitmap")?;
    let mut canvas = bounds.size;
    canvas.width += i32::from(glyph.subpixel > 0);
    let channels = if glyph.emoji { 4 } else { 1 };
    let (width, height) = (canvas.width as usize, canvas.height as usize);
    let mut pixels = vec![0u8; width * height * channels];
    let place = image.placement;
    let (dx, dy) = (place.left - bounds.origin.x, -place.top - bounds.origin.y);
    let color = image.content == Content::Color;
    let unpremultiply = matches!(image.source, Source::ColorOutline(_));
    for row in 0..place.height as i32 {
      let y = row + dy;
      if !(0..height as i32).contains(&y) {
        continue;
      }
      for column in 0..place.width as i32 {
        let x = column + dx;
        if !(0..width as i32).contains(&x) {
          continue;
        }
        let from = (row * place.width as i32 + column) as usize;
        let to = (y as usize * width + x as usize) * channels;
        match (glyph.emoji, color) {
          (false, false) => pixels[to] = image.data[from],
          (false, true) => pixels[to] = image.data[from * 4 + 3],
          (true, false) => pixels[to + 3] = image.data[from],
          (true, true) => {
            let [r, g, b, a] = image.data[from * 4..from * 4 + 4] else {
              continue;
            };
            let undo = |channel: u8| match unpremultiply && a > 0 {
              true => (u32::from(channel) * 255 / u32::from(a)).min(255) as u8,
              false => channel,
            };
            // Color pages hold BGRA.
            pixels[to..to + 4].copy_from_slice(&[undo(b), undo(g), undo(r), a]);
          }
        }
      }
    }
    Ok((canvas, pixels))
  }

  pub fn hyphenate(&self, word: &str, language: &str) -> Vec<usize> {
    // As in Chrome, a word of fewer than five letters stays whole.
    if word.chars().count() < 5 {
      return Vec::new();
    }
    let shelf = &mut *self.0.borrow_mut();
    let known = shelf
      .patterns
      .iter()
      .position(|(known, _)| **known == *language);
    let at = known.unwrap_or_else(|| {
      let patterns = super::liang::Patterns::load(language);
      shelf.patterns.push((language.into(), patterns));
      shelf.patterns.len() - 1
    });
    let patterns = shelf.patterns[at].1.as_ref();
    patterns
      .map(|patterns| patterns.breaks(word))
      .unwrap_or_default()
  }

  pub fn warm(_: Vec<Vec<String>>) {}

  pub fn dilation(&self, _: Color) -> u8 {
    0
  }
}
