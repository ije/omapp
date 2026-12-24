use super::{FontId, FontPalette, Fonts, GlyphId};
use crate::Color;
use std::rc::Rc;

/// COLR v0 layers are ordinary outlines. Paint them with the same mask atlas as plain text.
pub struct ColorLayers {
  bases: Box<[[u8; 6]]>,
  layers: Box<[[u8; 4]]>,
  palettes: [Box<[[u8; 4]]>; 3],
}

fn short(data: &[u8], at: usize) -> Option<usize> {
  Some(u16::from_be_bytes(data.get(at..at + 2)?.try_into().ok()?) as usize)
}

fn offset(data: &[u8], at: usize) -> Option<usize> {
  Some(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?) as usize)
}

impl ColorLayers {
  pub(super) fn parse(colr: &[u8], cpal: &[u8]) -> Option<Self> {
    let count = short(colr, 2)?;
    if count == 0 {
      return None;
    }
    let bases = colr
      .get(offset(colr, 4)?..)?
      .as_chunks::<6>()
      .0
      .get(..count)?;
    let layers = colr
      .get(offset(colr, 8)?..)?
      .as_chunks::<4>()
      .0
      .get(..short(colr, 12)?)?;
    let entries = short(cpal, 2)?;
    let count = short(cpal, 4)?;
    let colors = cpal
      .get(offset(cpal, 8)?..)?
      .as_chunks::<4>()
      .0
      .get(..short(cpal, 6)?)?;
    let indices = cpal.get(12..12 + count * 2)?;
    let types = (short(cpal, 0)? >= 1)
      .then(|| offset(cpal, 12 + indices.len()))
      .flatten()
      .filter(|&at| at != 0);
    let palette = |flag| {
      let index = types
        .and_then(|at| {
          (0..count).find(|i| offset(cpal, at + 4 * i).is_some_and(|flags| flags & flag != 0))
        })
        .unwrap_or(0);
      let start = short(indices, index * 2)?;
      colors.get(start..start + entries).map(Box::from)
    };
    Some(Self {
      bases: bases.into(),
      layers: layers.into(),
      palettes: [palette(0)?, palette(1)?, palette(2)?],
    })
  }

  fn base(&self, id: GlyphId) -> Option<&[u8; 6]> {
    let i = self
      .bases
      .binary_search_by_key(&id, |b| u16::from_be_bytes([b[0], b[1]]))
      .ok()?;
    self.bases.get(i)
  }

  pub fn glyph(
    &self,
    id: GlyphId,
    palette: FontPalette,
    foreground: Color,
  ) -> Option<impl Iterator<Item = (GlyphId, Color)> + '_> {
    let base = self.base(id)?;
    let start = short(base, 2)?;
    let count = short(base, 4)?;
    let layers = self.layers.get(start..start + count)?;
    let colors = &self.palettes[palette as usize];
    Some(layers.iter().map(move |&[a, b, c, d]| {
      // 0xffff takes the text color.
      let index = u16::from_be_bytes([c, d]);
      let color = colors
        .get(index as usize)
        .map_or(foreground, |&[b, g, r, a]| {
          Color::hex(u32::from_be_bytes([r, g, b, a]))
        });
      (u16::from_be_bytes([a, b]), color)
    }))
  }
}

impl Fonts {
  pub fn color_layers(&self, font: FontId) -> Option<Rc<ColorLayers>> {
    self.backend.color_layers(font)
  }
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
pub(super) struct ColorFont {
  pub layers: Rc<ColorLayers>,
  pub font: harfrust::Font,
  features: Box<[harfrust::Feature]>,
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
impl ColorFont {
  pub fn new(bytes: std::sync::Arc<dyn AsRef<[u8]> + Send + Sync>) -> Option<Self> {
    let face = read_fonts::FontRef::from_index(bytes.as_ref().as_ref(), 0).ok()?;
    let table = |tag| {
      face
        .table_data(harfrust::Tag::new(tag))
        .map(|t| t.as_bytes())
    };
    let layers = ColorLayers::parse(table(b"COLR")?, table(b"CPAL")?)?;
    Some(Self {
      layers: Rc::new(layers),
      font: harfrust::Font::new(bytes, 0)?,
      features: Box::default(),
    })
  }

  pub fn instance(&self, axes: &[([u8; 4], f32)], settings: &super::Features) -> Self {
    use harfrust::{Feature, Tag};
    let features = settings.iter().filter_map(|(tag, value)| {
      let tag = Tag::new(tag.as_bytes().try_into().ok()?);
      Some(Feature::new(tag, *value, ..))
    });
    let variations = axes
      .iter()
      .map(|(tag, value)| (harfrust::Tag::new(tag), *value));
    Self {
      layers: self.layers.clone(),
      font: self.font.instance_builder().variations(variations).build(),
      features: features.collect(),
    }
  }

  // Splitting at spaces or punctuation loses substitutions and offsets across words.
  // Leave bidi and font fallback to the platform.
  pub fn shape(
    &self,
    text: &str,
    span: &super::Span,
    font_size: crate::Pixels,
  ) -> Option<super::Line> {
    use super::{Glyph, Line};
    use crate::px;
    use harfrust::{Buffer, ShapeOptions, ShaperFont};

    if text.contains(['\n', '\r']) || super::reorders(text) {
      return None;
    }
    let mut buffer = Buffer::new();
    buffer.push_str(text);
    buffer.guess_segment_properties();
    harfrust::shape(
      &ShaperFont::new(&self.font),
      &mut buffer,
      ShapeOptions::new().features(&self.features),
    )
    .ok()?;
    let scale = span.size.0 / self.font.units_per_em().max(1) as f32;
    let mut pen = 0i64;
    let mut glyphs = Vec::with_capacity(buffer.glyph_infos().len());
    for (info, pos) in buffer.glyph_infos().iter().zip(buffer.glyph_positions()) {
      if info.glyph_id == 0 {
        return None;
      }
      let id = u16::try_from(info.glyph_id).ok()?;
      glyphs.push(Glyph {
        font: span.font,
        size: span.size,
        id,
        index: info.cluster,
        x: px((pen + i64::from(pos.x_offset)) as f32 * scale),
        y: px(-(pos.y_offset as f32) * scale),
        emoji: self.layers.base(id).is_some(),
      });
      pen += i64::from(pos.x_advance);
    }
    Some(Line {
      font_size,
      len: text.len(),
      width: px(pen as f32 * scale),
      glyphs,
      ..Line::default()
    })
  }
}
