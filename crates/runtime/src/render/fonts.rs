use crate::css::{sheet::parser::FONT_FORMATS, sheet::parser::FONT_TECHS};
use std::collections::HashMap;

// The `local()` and `url()` sources of an `@font-face`.
pub(crate) type Sources = Vec<(&'static str, String)>;

pub(crate) fn sources(src: &str) -> Sources {
  crate::css::value::tokens::components(src, ',')
    .into_iter()
    .filter_map(|part| {
      let (function, rest) = part.trim().split_once('(')?;
      if function.trim().eq_ignore_ascii_case("local") {
        let rest = rest.trim_start();
        let value = match rest.as_bytes().first()? {
          &quote @ (b'"' | b'\'') => {
            crate::css::selector::unescape(&rest[1..], |c| c == quote as char).0
          }
          _ => crate::css::selector::unescape(rest, |c| c == ')')
            .0
            .trim()
            .to_owned(),
        };
        return Some(("local", value));
      }
      let mut input = cssparser::Parser::new(part);
      let url = input.expect_url().ok()?;
      let start = input.position();
      while input.next().is_ok() {}
      let hints = input.slice_from(start).to_ascii_lowercase();
      let known = |function: &str, known: &[&str], all: bool| {
        hints.split_once(function).is_none_or(|(_, tail)| {
          let mut items = tail.split(')').next().unwrap_or("").split(',').map(|item| {
            let item = item.trim().trim_matches(['"', '\'']);
            known.contains(&item.strip_suffix("-variations").unwrap_or(item))
          });
          if all {
            items.all(|known| known)
          } else {
            items.any(|known| known)
          }
        })
      };
      (known("format(", &FONT_FORMATS, false) && known("tech(", FONT_TECHS, true))
        .then(|| ("url", url.to_string()))
    })
    .collect()
}

pub(crate) type Face = (
  String,
  String,
  Option<String>,
  &'static str,
  [Option<String>; 3],
);

pub(crate) fn ranges(text: &str) -> Vec<[u32; 2]> {
  text
    .split(',')
    .filter_map(|range| {
      let range = range.trim().strip_prefix(['U', 'u'])?.strip_prefix('+')?;
      let (low, high) = range.split_once('-').unwrap_or((range, range));
      let hex = |text: &str, any: u32| {
        text.chars().try_fold(0u32, |value, c| {
          let digit = if c == '?' { Some(any) } else { c.to_digit(16) };
          value.checked_mul(16)?.checked_add(digit?)
        })
      };
      let (low, high) = (hex(low, 0)?, hex(high, 15)?);
      (low <= high && low <= 0x10ffff).then_some([low, high.min(0x10ffff)])
    })
    .collect()
}

/// The descriptors of an `@font-face` for face matching. Without one, the font says.
pub(crate) fn rules(
  range: Option<&str>,
  [weight, style, stretch]: [Option<&str>; 3],
) -> renderer::FaceRules {
  let pair = |value: Option<&str>, one: &dyn Fn(&str) -> Option<f32>| {
    // FontFace accepts unchecked descriptors. A NaN bound makes clamp panic.
    let finite = |part| one(part).filter(|n| n.is_finite());
    let mut values = value.unwrap_or("").split_ascii_whitespace().map(finite);
    match (values.next().flatten(), values.next().flatten()) {
      (Some(a), Some(b)) => Some([a.min(b), a.max(b)]),
      (Some(a), None) => Some([a; 2]),
      _ => None,
    }
  };
  let ranges = ranges(range.unwrap_or(""));
  renderer::FaceRules {
    weight: pair(weight, &|value| match value {
      "normal" => Some(400.),
      "bold" => Some(700.),
      value => value.parse().ok(),
    }),
    style: match style {
      Some("normal") => Some(renderer::FontStyle::Normal),
      Some(style) if style.starts_with("italic") => Some(renderer::FontStyle::Italic),
      Some(style) if style.starts_with("oblique") => Some(renderer::FontStyle::Oblique),
      _ => None,
    },
    stretch: pair(stretch, &crate::style::stretch),
    ranges: match ranges[..] {
      [[0, 0x10ffff]] => Vec::new(),
      _ => ranges,
    },
  }
}

// The `@font-face` rules of the last load: the sheets they come from, their sources and statuses, and the document
// revision whose text chose the ranged faces.
#[derive(Default)]
pub(crate) struct Faces {
  pub(crate) sheets: Vec<std::rc::Rc<crate::css::sheet::Stylesheet>>,
  pub(crate) list: Vec<(Sources, crate::css::sheet::FontFace, &'static str)>,
  pub(crate) revision: u64,
  // The viewport and the native theme that the `@media` blocks of the faces matched.
  pub(crate) media: ([f32; 2], u32),
}

// The downloads that ended since the last load of the faces.
pub(crate) type Downloads =
  std::sync::Arc<std::sync::Mutex<Vec<(String, Result<Vec<u8>, String>)>>>;

impl Fonts {
  // Whether a download of a remote face ended, so the faces load again.
  pub(crate) fn downloaded(&self) -> bool {
    !self.fetched.is_empty()
      && !(self.downloads.lock())
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .is_empty()
  }
}

#[derive(Default)]
pub struct Fonts {
  pub(crate) aliases: HashMap<String, String>,
  // A loaded file gives the text system its name and SVG its original face.
  pub(crate) files: HashMap<String, Option<(String, usvg::fontdb::FaceInfo)>>,
  // The remote files that download, and with their bytes the ones that no face took yet.
  pub(crate) fetched: HashMap<String, Option<Result<Vec<u8>, String>>>,
  pub(crate) downloads: Downloads,
  // The rules whose faces were added, at their places.
  pub(crate) placed: Vec<Option<crate::css::sheet::FontFace>>,
  pub(crate) loads: u32,
  // The families that got faces since the last frame.
  pub(crate) families: Vec<String>,
  pub(crate) faces: Faces,
  pub(crate) text: (u64, Vec<u64>),
  pub(crate) system: Option<std::rc::Rc<renderer::TextSystem>>,
  // The faces for the text of inline SVG.
  pub(crate) svg: crate::render::raster::svg::WebFaces,
  // The same faces with the places of their rules.
  pub(crate) svg_faces: Vec<(usize, usvg::fontdb::FaceInfo)>,
  // The families of the faces that `FontFace` objects added.
  pub(crate) scripted: Vec<String>,
  pub(crate) owner: Owner,
}

// Tells the faces of this page from those of other pages, as windows share their fonts.
pub(crate) struct Owner(pub(crate) usize);

impl Default for Owner {
  fn default() -> Self {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    Self(NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
  }
}

// The window keeps its fonts for the next page, so the faces of this page leave, and their files go.
impl Drop for Fonts {
  fn drop(&mut self) {
    let Some(system) = self.system.take() else {
      return;
    };
    for (index, face) in self.placed.iter().enumerate() {
      if let Some(face) = face {
        system.remove_face(&face.family, index, self.owner.0);
      }
    }
    for family in &self.scripted {
      system.remove_face(family, usize::MAX, self.owner.0);
    }
    for (name, _) in self.files.values().flatten() {
      system.release_font(name);
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn weights_and_stretches_that_are_no_numbers_leave_the_font_to_say() {
    for text in ["NaN", "nan", "inf"] {
      let stretch = format!("{text}%");
      let rules = rules(None, [Some(text), None, Some(&stretch)]);
      assert_eq!((rules.weight, rules.stretch), (None, None), "{text}");
    }
    let rules = rules(None, [Some("NaN"), None, Some("NaN%")]);
    let system = renderer::TextSystem::new();
    let font = include_bytes!("../../tests/fonts/test.woff2");
    let mut state = crate::render::page::PageState::default();
    state.fonts.system = Some(std::rc::Rc::new(system));
    state
      .add_font("Brand", font.to_vec(), rules, usize::MAX)
      .unwrap();
    let system = state.fonts.system.as_ref().unwrap();
    system.face(&renderer::Font::new("Brand"));
  }

  // A window shows one page after another, so a page that goes takes its faces along.
  #[test]
  fn the_faces_of_a_page_leave_the_window_with_it() {
    let system = std::rc::Rc::new(renderer::TextSystem::new());
    let fonts = std::path::PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fonts"));
    let assets = HashMap::from([("test.woff2".to_owned(), fonts.join("test.woff2"))]);
    for _ in 0..3 {
      let mut doc = crate::dom::Document::parse(
        "<style>@font-face { font-family: Brand; src: url(test.woff2) }</style><p>AB</p>",
      );
      let mut state = crate::render::page::PageState::default();
      state.fonts.system = Some(system.clone());
      state.pixel_ratio = 1.;
      state.base = url::Url::parse("app:///index.html").ok();
      state.restyle(&mut doc, [800., 600.]);
      assert!(state.load_fonts(&doc, &assets));
      assert!(system.families().iter().any(|family| family == "Brand"));
      drop(state);
      assert!(!system.families().iter().any(|family| family == "Brand"));
    }
  }

  // Windows load the same rules, so one that closes, or reloads, leaves the faces of the others.
  #[test]
  fn a_page_that_goes_leaves_the_same_faces_of_other_pages() {
    let system = std::rc::Rc::new(renderer::TextSystem::new());
    let fonts = std::path::PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fonts"));
    let assets = HashMap::from([("test.woff2".to_owned(), fonts.join("test.woff2"))]);
    let page = || {
      let mut doc = crate::dom::Document::parse(
        "<style>@font-face { font-family: Brand; src: url(test.woff2) }</style><p>AB</p>",
      );
      let mut state = crate::render::page::PageState::default();
      state.fonts.system = Some(system.clone());
      state.pixel_ratio = 1.;
      state.base = url::Url::parse("app:///index.html").ok();
      state.restyle(&mut doc, [800., 600.]);
      assert!(state.load_fonts(&doc, &assets));
      state
    };
    let width = |state: &crate::render::page::PageState| {
      let line = crate::render::raster::canvas::text::line(
        &system,
        &state.fonts.aliases,
        "10px Brand",
        "AB",
        [0.; 2],
        false,
      );
      line.0.width
    };
    let (first, second) = (page(), page());
    let shown = width(&first);
    drop(second);
    assert_eq!(width(&first), shown);
    // A reload adds the faces of the new page before the old page goes.
    let reloaded = page();
    drop(first);
    assert_eq!(width(&reloaded), shown);
    let aliases = reloaded.fonts.aliases.clone();
    drop(reloaded);
    let line = crate::render::raster::canvas::text::line(
      &system,
      &aliases,
      "10px Brand",
      "AB",
      [0.; 2],
      false,
    );
    assert_ne!(line.0.width, shown, "the last page took the face along");
  }

  #[test]
  fn ranges_past_the_last_code_point_are_invalid() {
    assert_eq!(
      ranges("U+110000, U+10FFFF-1FFFFF, U+4??, U+0-10FFFF"),
      [[0x10ffff, 0x10ffff], [0x400, 0x4ff], [0, 0x10ffff]]
    );
  }

  #[test]
  fn sources_skip_unsupported_formats_and_techs() {
    let src = r#"local("Inter Regular"), url(a.woff2) format("woff2"), url('b.eot') format("embedded-opentype"),
            url(c.svg#c) format(svg), url(d.ttf) format("truetype") tech(color-COLRv1),
            url(e.woff2) format("woff2-variations"), URL(f.otf) tech(variations, features-opentype),
            url("g).woff") format(woff), local(Arial   Bold), url(h.otc) format(collection)"#;
    assert_eq!(
      sources(src),
      [
        ("local", "Inter Regular"),
        ("url", "a.woff2"),
        ("url", "e.woff2"),
        ("url", "f.otf"),
        ("url", "g).woff"),
        ("local", "Arial   Bold"),
        ("url", "h.otc"),
      ]
      .map(|(kind, value)| (kind, value.to_owned()))
    );
  }
}
