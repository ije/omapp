use super::{RASTER_MAX, render_image};
use anyhow::{Context, Result};
use rustc_hash::FxHashSet;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};
use tiny_skia as skia;

type Fonts = (Arc<usvg::fontdb::Database>, FxHashSet<String>);
/// The web font faces of a page, which only its inline SVG sees.
pub type WebFaces = Arc<[usvg::fontdb::FaceInfo]>;

/// The database of the installed faces that SVG text loaded, with the keys of these loads.
fn fonts() -> MutexGuard<'static, Fonts> {
  static FONTS: LazyLock<Mutex<Fonts>> = LazyLock::new(Mutex::default);
  FONTS.lock().unwrap()
}

// The shared database after `load` added the installed faces of `key` to it, once.
fn installed(
  key: &str,
  load: impl FnOnce(&mut usvg::fontdb::Database),
) -> Arc<usvg::fontdb::Database> {
  let mut fonts = fonts();
  if fonts.1.insert(key.to_owned()) {
    load(Arc::make_mut(&mut fonts.0));
  }
  fonts.0.clone()
}

// The shared database with the web faces of a page.
fn with_faces(
  database: Arc<usvg::fontdb::Database>,
  faces: &WebFaces,
) -> Arc<usvg::fontdb::Database> {
  if faces.is_empty() {
    return database;
  }
  // The last joined database, as each copy of the shared one costs a copy of all its faces.
  type Joined = (
    std::sync::Weak<usvg::fontdb::Database>,
    std::sync::Weak<[usvg::fontdb::FaceInfo]>,
    Arc<usvg::fontdb::Database>,
  );
  static LAST: Mutex<Option<Joined>> = Mutex::new(None);
  let mut last = LAST
    .lock()
    .unwrap_or_else(std::sync::PoisonError::into_inner);
  if let Some((base, held, joined)) = &*last
    && base.ptr_eq(&Arc::downgrade(&database))
    && held.ptr_eq(&Arc::downgrade(faces))
  {
    return joined.clone();
  }
  let base = Arc::downgrade(&database);
  let mut joined = Arc::unwrap_or_clone(database);
  for face in faces.iter() {
    joined.push_face_info(face.clone());
  }
  let joined = Arc::new(joined);
  *last = Some((base, Arc::downgrade(faces), joined.clone()));
  joined
}

// Scanning all installed fonts takes about 20 ms on macOS, so SVG text loads the files of the families it
// asks for, and of the faces that CoreText finds for other characters.
#[cfg(target_os = "macos")]
struct MacFonts {
  db: Arc<usvg::fontdb::Database>,
  installed: usize,
  resolver: usvg::FontdbResolver,
}

#[cfg(target_os = "macos")]
impl MacFonts {
  fn update(&mut self, shared: Arc<usvg::fontdb::Database>) {
    if shared.len() <= self.installed {
      return;
    }
    // FontdbResolver numbers faces in order. Append new faces so earlier keys stay valid.
    let count = shared.len();
    if self.db.len() == self.installed {
      self.db = shared;
    } else {
      let db = Arc::make_mut(&mut self.db);
      for face in shared.faces().skip(self.installed) {
        db.push_face_info(face.clone());
      }
    }
    self.installed = count;
    let db = self.db.clone();
    self.resolver = usvg::FontdbResolver::new(move || db);
  }
}

#[cfg(target_os = "macos")]
struct FontResolver(Mutex<MacFonts>);

#[cfg(target_os = "macos")]
impl usvg::FontResolver for FontResolver {
  fn select_font(&self, font: &usvg::Font) -> Option<usvg::FontKey> {
    use usvg::{FontFamily, fontdb::Family};
    let mut state = self.0.lock().unwrap();
    // usvg falls back to the serif family.
    for family in font.families().iter().chain([&FontFamily::Serif]) {
      let name = match family {
        FontFamily::Named(name) => name,
        FontFamily::Serif => state.db.family_name(&Family::Serif),
        FontFamily::SansSerif => state.db.family_name(&Family::SansSerif),
        FontFamily::Cursive => state.db.family_name(&Family::Cursive),
        FontFamily::Fantasy => state.db.family_name(&Family::Fantasy),
        FontFamily::Monospace => state.db.family_name(&Family::Monospace),
      };
      let shared = installed(name, |db| {
        for file in renderer::font_files(name) {
          let _ = db.load_font_file(file);
        }
      });
      state.update(shared);
    }
    state.resolver.select_font(font)
  }

  fn select_fallback(
    &self,
    ch: char,
    font: &usvg::Font,
    used: &[usvg::FontKey],
  ) -> Option<usvg::FontKey> {
    let mut state = self.0.lock().unwrap();
    state.resolver.select_fallback(ch, font, used).or_else(|| {
      let face = state.db.faces().nth(used.first()?.0 as usize)?;
      let file = renderer::fallback_file(&face.families.first()?.0, ch)?;
      state.update(installed(&file.to_string_lossy(), |db| {
        let _ = db.load_font_file(&file);
      }));
      state.resolver.select_fallback(ch, font, used)
    })
  }

  fn load(&self, key: usvg::FontKey) -> Option<usvg::FontData> {
    self.0.lock().unwrap().resolver.load(key)
  }
}

pub fn svg(source: &str, width: u32, height: u32) -> Result<Arc<renderer::RenderImage>> {
  render_svg(
    &svg_tree(source, &WebFaces::default())?,
    width,
    height,
    None,
  )
}

// The image of `effects::gradient::gradient_svg`.
pub fn svg_gradient(
  (source, p3): (String, bool),
  width: u32,
  height: u32,
) -> Option<Arc<renderer::RenderImage>> {
  let image = svg(&source, width, height).ok()?;
  match p3 {
    true => Some(Arc::new(Arc::into_inner(image)?.display_p3())),
    false => Some(image),
  }
}

// usvg reads any file that an SVG names in an image. Page content must not reach files this way: a canvas
// hands their pixels to the page, and a UNC path sends the user's credentials to its host.
pub fn svg_resolvers<'a>() -> usvg::Resolvers<'a> {
  let mut resolvers = usvg::Resolvers::default();
  resolvers.image_href.resolve_string = Box::new(|_, _, _| None);
  resolvers
}

// Only inline SVG takes `faces`: an SVG image is a document of its own, without the web fonts of the page.
pub fn svg_tree(source: &str, faces: &WebFaces) -> Result<usvg::Tree> {
  let font;
  let mut resolvers = svg_resolvers();
  if source.contains("<text") {
    #[cfg(target_os = "macos")]
    {
      let shared = fonts().0.clone();
      let installed = shared.len();
      let db = with_faces(shared, faces);
      font = FontResolver(Mutex::new(MacFonts {
        db: db.clone(),
        installed,
        resolver: usvg::FontdbResolver::new(move || db),
      }));
    }
    #[cfg(not(target_os = "macos"))]
    {
      // Linux has the faces that the text system found, and the families that fontconfig picks.
      #[cfg(target_os = "linux")]
      let installed = installed("", |db| {
        use usvg::fontdb::{FaceInfo, ID, Language, Source, Stretch::*, Style, Weight};
        let stretches = [
          UltraCondensed,
          ExtraCondensed,
          Condensed,
          SemiCondensed,
          Normal,
          SemiExpanded,
          Expanded,
          ExtraExpanded,
          UltraExpanded,
        ];
        for (file, index, families, name, [style, weight, stretch], monospaced) in
          renderer::TextSystem::installed()
        {
          let english = Language::English_UnitedStates;
          db.push_face_info(FaceInfo {
            id: ID::dummy(),
            source: Source::File(file.to_owned()),
            index,
            families: (families.into_iter())
              .map(|family| (family.to_owned(), english))
              .collect(),
            post_script_name: name.to_owned(),
            style: [Style::Normal, Style::Italic, Style::Oblique][usize::from(style.min(2))],
            weight: Weight(weight),
            stretch: stretches[usize::from(stretch.clamp(1, 9)) - 1],
            monospaced,
          });
        }
        for (generic, family) in renderer::TextSystem::generics() {
          match *generic {
            "sans-serif" => db.set_sans_serif_family(family),
            "serif" => db.set_serif_family(family),
            "monospace" => db.set_monospace_family(family),
            _ => {}
          }
        }
      });
      #[cfg(not(target_os = "linux"))]
      let installed = installed("", usvg::fontdb::Database::load_system_fonts);
      let db = with_faces(installed, faces);
      font = usvg::FontdbResolver::new(move || db);
    }
    resolvers.font = &font;
  }
  Ok(usvg::Tree::from_str(
    source,
    &Default::default(),
    &resolvers,
  )?)
}

pub fn render_svg(
  tree: &usvg::Tree,
  width: u32,
  height: u32,
  transform: Option<([f32; 2], [f32; 6])>,
) -> Result<Arc<renderer::RenderImage>> {
  render_svg_at(tree, width, height, transform, [0; 2], [0.; 2])
}

pub fn render_svg_at(
  tree: &usvg::Tree,
  width: u32,
  height: u32,
  transform: Option<([f32; 2], [f32; 6])>,
  split: [u32; 2],
  origin: [f32; 2],
) -> Result<Arc<renderer::RenderImage>> {
  let mut low = Vec::new();
  let pixels = rasterize(
    tree,
    width,
    height,
    transform,
    Some(&mut low),
    split,
    origin,
  )?;
  if low.is_empty() {
    return Ok(render_image(&pixels, Vec::new()));
  }
  let (w, h) = (pixels.width(), pixels.height());
  let mut planes = pixels.take();
  planes.extend_from_slice(low.as_flattened());
  for p in planes.as_chunks_mut::<4>().0 {
    p.swap(0, 2);
  }
  Ok(Arc::new(renderer::RenderImage::new_precise(w, h, planes)))
}

/// The matrix of the viewport of an `<svg>` of `size` and the size of its user space.
pub(crate) fn viewport(
  aspect: Option<&str>,
  view_box: Option<[f32; 4]>,
  [width, height]: [f32; 2],
) -> ([f32; 6], [f32; 2]) {
  let Some([vx, vy, vw, vh]) = view_box else {
    return ([1., 0., 0., 1., 0., 0.], [width, height]);
  };
  let [mut a, mut d] = [width / vw, height / vh];
  let mut origin = [0.; 2];
  let aspect = aspect.map_or("", |v| v.trim());
  if !aspect.starts_with("none") {
    let scale = match aspect.ends_with("slice") {
      true => a.max(d),
      false => a.min(d),
    };
    let align = |min, max| match () {
      _ if aspect.contains(min) => 0.,
      _ if aspect.contains(max) => 1.,
      _ => 0.5,
    };
    origin = [
      (width - vw * scale) * align("xMin", "xMax"),
      (height - vh * scale) * align("YMin", "YMax"),
    ];
    [a, d] = [scale; 2];
  }
  (
    [a, 0., 0., d, origin[0] - vx * a, origin[1] - vy * d],
    [vw, vh],
  )
}

/// The fit and the matrix of `render_svg` for the `area` of a box of `size`, both in CSS pixels. The view box of an
/// SVG `image` keeps its ratio in the box. A file without a view box stretches, as in Chrome.
pub(crate) fn placement(
  tree: &usvg::Tree,
  image: Option<&str>,
  size: [f32; 2],
  area: [f32; 4],
  raster: [u32; 2],
) -> Option<([f32; 2], [f32; 6])> {
  let own = [tree.size().width(), tree.size().height()];
  let mut place = [size[0] / own[0], size[1] / own[1], 0., 0.];
  if let Some(source) = image
    && (place[0] / place[1] - 1.).abs() > 1e-3
    && let Ok(file) = usvg::roxmltree::Document::parse_with_options(
      source,
      usvg::roxmltree::ParsingOptions {
        allow_dtd: true,
        ..Default::default()
      },
    )
  {
    let root = file.root_element();
    let parts: Option<Vec<f32>> = root.attribute("viewBox").and_then(|value| {
      value
        .split(|c: char| c == ',' || c.is_ascii_whitespace())
        .filter(|part| !part.is_empty())
        .map(|part| part.parse().ok())
        .collect()
    });
    if let Some(view_box) = parts
      .and_then(|parts| <[f32; 4]>::try_from(parts).ok())
      .filter(|parts| parts[2] > 0. && parts[3] > 0.)
    {
      let [from, to] = [own, size]
        .map(|size| viewport(root.attribute("preserveAspectRatio"), Some(view_box), size).0);
      let [x, y] = [to[0] / from[0], to[3] / from[3]];
      place = [x, y, to[4] - from[4] * x, to[5] - from[5] * y];
    }
  }
  let [x, y, left, top] = place;
  if area == [0., 0., size[0], size[1]] && [x * own[0], y * own[1]] == size {
    return None;
  }
  let [kx, ky] = [raster[0] as f32 / area[2], raster[1] as f32 / area[3]];
  Some((
    [own[0] * x * kx, own[1] * y * ky],
    [1., 0., 0., 1., (left - area[0]) * kx, (top - area[1]) * ky],
  ))
}

/// Whether an SVG file has a width or a height of its own.
pub(crate) fn has_size(path: &std::path::Path) -> bool {
  (super::image::read(path).ok())
    .and_then(|bytes| String::from_utf8(bytes).ok())
    .is_some_and(|text| {
      let options = usvg::roxmltree::ParsingOptions {
        allow_dtd: true,
        ..Default::default()
      };
      usvg::roxmltree::Document::parse_with_options(&text, options).is_ok_and(|file| {
        ["width", "height"].iter().any(|side| {
          (file.root_element().attribute(*side)).is_some_and(|value| !value.contains('%'))
        })
      })
    })
}

/// The size of an SVG raster for a wanted size. A side can reach 8192 pixels, which all GPUs take, but the raster
/// holds no more pixels than a square of `RASTER_MAX`.
pub(crate) fn raster_size(size: [f32; 2]) -> [u32; 2] {
  let [width, height] = size.map(|side| side.ceil().clamp(1., 8192.));
  let fit = (RASTER_MAX as f32 / (width * height).sqrt()).min(1.);
  [width, height].map(|side| (side * fit).round().max(1.) as u32)
}

// Route all SVG rasterization here to enforce `raster_size`. Keep transforms in requested-size pixels.
pub fn svg_pixels(
  tree: &usvg::Tree,
  width: u32,
  height: u32,
  transform: Option<([f32; 2], [f32; 6])>,
) -> Result<skia::Pixmap> {
  rasterize(tree, width, height, transform, None, [0; 2], [0.; 2])
}

fn rasterize(
  tree: &usvg::Tree,
  width: u32,
  height: u32,
  transform: Option<([f32; 2], [f32; 6])>,
  fractions: Option<&mut Vec<[u8; 4]>>,
  split: [u32; 2],
  origin: [f32; 2],
) -> Result<skia::Pixmap> {
  let [width, height] = [width.max(1), height.max(1)];
  let [w, h] = raster_size([width as f32, height as f32]);
  let mut pixels = skia::Pixmap::new(w, h).context("Cannot allocate SVG image")?;
  let size = tree.size();
  let ([fit_width, fit_height], [a, b, c, d, e, f]) =
    transform.unwrap_or(([width as f32, height as f32], [1., 0., 0., 1., 0., 0.]));
  let ts = skia::Transform::from_scale(w as f32 / width as f32, h as f32 / height as f32)
    .pre_concat(skia::Transform::from_row(a, b, c, d, e, f))
    .pre_scale(fit_width / size.width(), fit_height / size.height());
  if split != [0; 2]
    && !tree.filters().is_empty()
    && let Some(low) = fractions
  {
    super::resvg::render_tiles(tree, ts, &mut pixels.as_mut(), low, split, origin);
  } else {
    super::resvg::render(tree, ts, &mut pixels.as_mut(), fractions, origin);
  }
  Ok(pixels)
}

/// The size, the content box, the element boxes and the painted area of an SVG tree.
pub type SvgGeometry = (
  [f32; 2],
  [f32; 4],
  Vec<(String, [f32; 4], [f32; 4])>,
  [f32; 4],
);

pub fn svg_boxes(tree: &usvg::Tree) -> SvgGeometry {
  let rect = |rect: usvg::Rect| [rect.x(), rect.y(), rect.width(), rect.height()];
  let mut boxes = Vec::new();
  // usvg applies the transform of a `<use>` twice in `abs_transform`, so canvas boxes come from the
  // relative transforms.
  let root = tree.root().abs_transform();
  let mut pending: Vec<_> = tree
    .root()
    .children()
    .iter()
    .map(|node| (node, root))
    .collect();
  while let Some((node, transform)) = pending.pop() {
    let transform = match node {
      usvg::Node::Group(group) => transform.pre_concat(group.transform()),
      _ => transform,
    };
    if !node.id().is_empty() {
      let bounds = node.bounding_box();
      let absolute = bounds
        .and_then(|bounds| bounds.transform(transform))
        .or_else(|| node.abs_bounding_box());
      boxes.push((
        node.id().to_owned(),
        absolute.map_or([0.; 4], rect),
        bounds.map_or([0.; 4], rect),
      ));
    }
    if let usvg::Node::Group(group) = node {
      pending.extend(group.children().iter().map(|child| (child, transform)));
    }
  }
  let content = match tree.root().children() {
    [usvg::Node::Group(group)] if group.id().is_empty() => group.bounding_box(),
    _ => tree.root().bounding_box(),
  };
  let painted = tree.root().abs_layer_bounding_box();
  (
    [tree.size().width(), tree.size().height()],
    content.map_or([0.; 4], rect),
    boxes,
    painted.map_or([0.; 4], |bounds| rect(bounds.to_rect())),
  )
}

pub fn svg_shape(source: &str) -> Option<([f32; 4], f32)> {
  type Shapes = std::collections::HashMap<String, Option<([f32; 4], f32)>>;
  thread_local! {
      static SHAPES: std::cell::RefCell<Shapes> = Default::default();
  }
  if let Some(shape) = SHAPES.with_borrow(|shapes| shapes.get(source).copied()) {
    return shape;
  }
  let shape = svg_tree(source, &WebFaces::default())
    .ok()
    .and_then(|tree| {
      let node = tree.node_by_id("omapp-shape")?;
      let rect = node.bounding_box()?;
      let length = match node {
        usvg::Node::Path(path) => {
          let (mut length, mut start, mut last) = (0., skia::Point::zero(), skia::Point::zero());
          let mut add = |from: skia::Point, to: skia::Point| {
            length += ((to.x - from.x).powi(2) + (to.y - from.y).powi(2)).sqrt()
          };
          for segment in path.data().segments() {
            match segment {
              skia::PathSegment::MoveTo(point) => (start, last) = (point, point),
              skia::PathSegment::LineTo(point) => {
                add(last, point);
                last = point;
              }
              skia::PathSegment::QuadTo(control, point) => {
                let mut from = last;
                for step in 1..=16 {
                  let t = step as f32 / 16.;
                  let u = 1. - t;
                  let to = skia::Point::from_xy(
                    u * u * last.x + 2. * u * t * control.x + t * t * point.x,
                    u * u * last.y + 2. * u * t * control.y + t * t * point.y,
                  );
                  add(from, to);
                  from = to;
                }
                last = point;
              }
              skia::PathSegment::CubicTo(first, second, point) => {
                let mut from = last;
                for step in 1..=16 {
                  let t = step as f32 / 16.;
                  let u = 1. - t;
                  let [a, b, c, d] = [u * u * u, 3. * u * u * t, 3. * u * t * t, t * t * t];
                  let to = skia::Point::from_xy(
                    a * last.x + b * first.x + c * second.x + d * point.x,
                    a * last.y + b * first.y + c * second.y + d * point.y,
                  );
                  add(from, to);
                  from = to;
                }
                last = point;
              }
              skia::PathSegment::Close => {
                add(last, start);
                last = start;
              }
            }
          }
          length
        }
        _ => 0.,
      };
      Some(([rect.x(), rect.y(), rect.width(), rect.height()], length))
    });
  SHAPES.with_borrow_mut(|shapes| {
    if shapes.len() >= 256 {
      shapes.clear();
    }
    shapes.insert(source.to_owned(), shape);
  });
  shape
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn svg_boxes_map_elements_to_canvas_and_own_coordinates() {
    let (size, content, boxes, _) = svg_boxes(&svg_tree(r##"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="100" viewBox="0 0 100 50"><rect id="r" x="10" y="5" width="30" height="20"/><g transform="translate(5 30)"><rect id="omapp-7" width="10" height="10"/></g></svg>"##, &WebFaces::default()).unwrap());
    assert_eq!(size, [200., 100.]);
    assert_eq!(content, [5., 5., 35., 35.]);
    let find = |name: &str| {
      boxes
        .iter()
        .find(|(id, ..)| id == name)
        .map(|(_, canvas, object)| (*canvas, *object))
    };
    assert_eq!(find("r"), Some(([20., 10., 60., 40.], [10., 5., 30., 20.])));
    assert_eq!(
      find("omapp-7"),
      Some(([10., 60., 20., 20.], [0., 0., 10., 10.]))
    );
    let (_, _, boxes, _) = svg_boxes(&svg_tree(r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100"><defs><rect id="s" width="10" height="10"/></defs><use id="u" href="#s" x="20" y="10" transform="scale(2)"/></svg>"##, &WebFaces::default()).unwrap());
    assert_eq!(
      boxes
        .iter()
        .find(|(id, ..)| id == "u")
        .map(|(_, canvas, _)| *canvas),
      Some([40., 20., 20., 20.])
    );
  }

  #[test]
  fn svg_filters_past_their_layer_draw() {
    let tree = svg_tree(r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 200"><filter id="f" filterUnits="userSpaceOnUse" x="0" y="0" width="200" height="2000"><feComposite in="SourceGraphic" in2="SourceGraphic" operator="arithmetic" k2="1"/></filter><rect x="20" y="20" width="160" height="160" fill="#2e8b57" filter="url(#f)"/></svg>"##, &WebFaces::default()).unwrap();
    let pixels = svg_pixels(&tree, 200, 200, None).unwrap();
    assert_eq!(pixels.pixel(100, 100).unwrap().alpha(), 255);
  }

  #[test]
  fn svg_boxes_keep_an_element_without_a_box() {
    let tree = svg_tree(
      r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10">
        <g id="empty"></g><rect id="r" x="1" y="2" width="3" height="4"/>
      </svg>"#,
      &WebFaces::default(),
    )
    .unwrap();
    let mut boxes = svg_boxes(&tree).2;
    boxes.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(
      boxes,
      [
        ("empty".to_owned(), [0.; 4], [0.; 4]),
        ("r".to_owned(), [1., 2., 3., 4.], [1., 2., 3., 4.])
      ]
    );
  }

  #[test]
  fn svg_tiles_share_a_filtered_layer_at_its_place() {
    // The gradient makes each tile draw the tree, and the layer of the color matrix comes from the first tile.
    let tree = svg_tree(
      r##"<svg xmlns="http://www.w3.org/2000/svg" width="1200" height="700">
        <linearGradient id="g"><stop stop-color="red"/><stop offset="1" stop-color="blue"/></linearGradient>
        <filter id="f"><feColorMatrix type="hueRotate" values="120"/></filter>
        <rect width="4" height="4" fill="url(#g)"/>
        <rect x="100" y="50" width="1000" height="600" fill="red" filter="url(#f)"/>
      </svg>"##,
      &WebFaces::default(),
    )
    .unwrap();
    let mut low = Vec::new();
    let pixels = rasterize(&tree, 1200, 700, None, Some(&mut low), [300, 200], [0.; 2]).unwrap();
    let at = |x, y| pixels.pixel(x, y).unwrap();
    let inside = at(100, 50);
    assert_eq!(inside.alpha(), 255);
    assert!(inside.green() > inside.red());
    // One point in each tile, and the pixels at both sides of the seams.
    for (x, y) in [
      (299, 199),
      (300, 200),
      (809, 709 - 510),
      (810, 200),
      (1099, 649),
      (500, 400),
    ] {
      assert_eq!(at(x, y), inside, "{x},{y}");
    }
    for (x, y) in [(99, 300), (1100, 300), (600, 49), (600, 650)] {
      assert_eq!(at(x, y).alpha(), 0, "{x},{y}");
    }
  }

  #[test]
  fn svg_rectangles_blend_premultiplied_channels_like_chrome() {
    let tree = svg_tree(
      r##"<svg xmlns="http://www.w3.org/2000/svg" width="3" height="1">
        <rect width="2" height="1" fill="#df3424"/>
        <rect x="1" width="2" height="1" fill="#1666dd" fill-opacity=".7"/>
      </svg>"##,
      &WebFaces::default(),
    )
    .unwrap();
    let pixels = svg_pixels(&tree, 3, 1, None).unwrap();
    assert_eq!(&pixels.data()[4..], &[82, 87, 165, 255, 15, 72, 155, 179]);
  }

  #[test]
  fn svg_blur_rounds_once_per_axis_like_chrome() {
    let tree = svg_tree(
      r##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32">
        <filter id="f" filterUnits="userSpaceOnUse" x="0" y="0" width="32" height="32">
          <feGaussianBlur stdDeviation="2.5 1"/>
        </filter>
        <rect x="8" y="8" width="16" height="16" filter="url(#f)"/>
      </svg>"##,
      &WebFaces::default(),
    )
    .unwrap();
    for (size, expected) in [
      (32, [71, 108, 147, 184, 85, 98, 169]),
      (64, [96, 117, 138, 159, 102, 81, 119]),
    ] {
      let pixels = svg_pixels(&tree, size, size, None).unwrap();
      let x = size / 4;
      let alpha = |u, v| pixels.pixel(u, v).unwrap().alpha();
      let edge = [x - 2, x - 1, x, x + 1].map(|u| alpha(u, x + 8));
      assert_eq!(edge, expected[..4]);
      assert_eq!(
        [alpha(x + 8, x - 1), alpha(x, x), alpha(x + 1, x + 1)],
        expected[4..]
      );
    }
  }

  #[test]
  fn svg_linear_blur_composites_over_color_before_rounding() {
    let tree = svg_tree(
      r##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32">
        <filter id="f" filterUnits="userSpaceOnUse" x="0" y="0" width="32" height="32">
          <feGaussianBlur stdDeviation="2.5"/>
        </filter>
        <rect width="32" height="32" fill="#787878"/>
        <rect x="8" width="16" height="32" fill="#df3424" filter="url(#f)"/>
      </svg>"##,
      &WebFaces::default(),
    )
    .unwrap();
    for (size, expected) in [(32, [164, 92, 85]), (64, [167, 89, 81])] {
      let pixels = svg_pixels(&tree, size, size, None).unwrap();
      let p = pixels.pixel(size / 4 - 1, size / 2).unwrap();
      assert_eq!([p.red(), p.green(), p.blue()], expected);
    }
  }

  #[test]
  fn svg_alpha_shadow_truncates_before_merging() {
    let tree = svg_tree(
      r##"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="2">
        <filter id="f" filterUnits="userSpaceOnUse" x="0" y="0" width="8" height="2" color-interpolation-filters="sRGB">
          <feGaussianBlur in="SourceAlpha" stdDeviation="1 0"/>
          <feOffset dx="2"/>
          <feComponentTransfer><feFuncA type="linear" slope=".7"/></feComponentTransfer>
          <feMerge><feMergeNode/><feMergeNode in="SourceGraphic"/></feMerge>
        </filter>
        <rect width="4" height="2" fill="red" filter="url(#f)"/>
      </svg>"##,
      &WebFaces::default(),
    )
    .unwrap();
    let pixels = svg_pixels(&tree, 8, 2, None).unwrap();
    assert_eq!(pixels.pixel(3, 0).unwrap().red(), 255);
    assert_eq!(
      [4, 5, 6, 7].map(|x| pixels.pixel(x, 0).unwrap().alpha()),
      [163, 119, 59, 14]
    );
  }

  #[test]
  fn svg_blur_skips_small_axes_in_device_pixels_like_chrome() {
    let tree = svg_tree(
      r##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32">
        <filter id="f" filterUnits="userSpaceOnUse" x="0" y="0" width="32" height="32">
          <feGaussianBlur stdDeviation=".797 .798"/>
        </filter>
        <rect x="8" y="8" width="16" height="16" filter="url(#f)"/>
      </svg>"##,
      &WebFaces::default(),
    )
    .unwrap();
    let pixels = svg_pixels(&tree, 32, 32, None).unwrap();
    assert_eq!(pixels.pixel(7, 16).unwrap().alpha(), 0);
    assert_eq!(pixels.pixel(8, 16).unwrap().alpha(), 255);
    assert!(pixels.pixel(16, 7).unwrap().alpha() > 0);
    let pixels = svg_pixels(&tree, 64, 64, None).unwrap();
    assert!(pixels.pixel(15, 32).unwrap().alpha() > 0);
  }

  #[test]
  fn svg_turbulence_samples_like_chrome_at_both_scales() {
    let tree = svg_tree(
      r##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32">
        <filter id="f" filterUnits="userSpaceOnUse" x="0" y="0" width="32" height="32">
          <feTurbulence type="fractalNoise" baseFrequency=".09" seed="33" numOctaves="3"/>
        </filter>
        <rect width="32" height="32" fill="white"/>
        <rect width="32" height="32" filter="url(#f)"/>
      </svg>"##,
      &WebFaces::default(),
    )
    .unwrap();
    for (size, rgb) in [(32, [228, 165, 218]), (64, [221, 219, 219])] {
      let pixels = svg_pixels(&tree, size, size, None).unwrap();
      let p = pixels.pixel(14, 18).unwrap();
      assert_eq!([p.red(), p.green(), p.blue()], rgb);
    }
  }

  #[test]
  fn svg_fractal_noise_keeps_the_frequency_at_lattice_boundaries() {
    let tree = svg_tree(
      r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="64">
        <filter id="f" filterUnits="userSpaceOnUse" x="0" y="0" width="100" height="64" color-interpolation-filters="sRGB">
          <feTurbulence type="fractalNoise" baseFrequency=".08 .12" numOctaves="3" seed="7"/>
        </filter>
        <rect width="100" height="64" fill="white"/>
        <rect width="100" height="64" filter="url(#f)"/>
      </svg>"##,
      &WebFaces::default(),
    )
    .unwrap();
    let pixels = svg_pixels(&tree, 100, 64, None).unwrap();
    let p = pixels.pixel(49, 24).unwrap();
    assert_eq!([p.red(), p.green(), p.blue()], [192; 3]);
  }

  #[test]
  fn svg_offset_moves_the_source_before_clipping() {
    let tree = svg_tree(
      r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="12">
        <filter id="f" filterUnits="userSpaceOnUse" x="10" y="0" width="6" height="12">
          <feOffset dx="8.25"/>
        </filter>
        <rect x="3" y="2" width="8" height="8" filter="url(#f)"/>
      </svg>"##,
      &WebFaces::default(),
    )
    .unwrap();
    let pixels = svg_pixels(&tree, 24, 12, None).unwrap();
    let alpha = |x| pixels.pixel(x, 6).unwrap().alpha();
    assert_eq!(alpha(10), 0);
    assert!(alpha(11).abs_diff(191) <= 1);
    assert_eq!(alpha(15), 255);
    assert_eq!(alpha(16), 0);
  }

  #[test]
  fn svg_half_pixel_offset_keeps_nested_filter_output() {
    let tree = svg_tree(
      r##"<svg xmlns="http://www.w3.org/2000/svg" width="50" height="50">
        <filter id="inner" filterUnits="userSpaceOnUse" x="5" y="5" width="40" height="40">
          <feOffset dx="9"/>
        </filter>
        <filter id="outer" filterUnits="userSpaceOnUse" x="0" y="0" width="50" height="50">
          <feOffset dx="1.5"/>
        </filter>
        <g filter="url(#outer)">
          <rect x="15" y="18" width="10" height="14" filter="url(#inner)"/>
        </g>
      </svg>"##,
      &WebFaces::default(),
    )
    .unwrap();
    let pixels = svg_pixels(&tree, 50, 50, None).unwrap();
    let alpha = |x| pixels.pixel(x, 25).unwrap().alpha();
    assert_eq!(alpha(25), 0);
    assert_eq!(alpha(26), 255);
    assert!(alpha(35).abs_diff(129) <= 1);
    assert_eq!(alpha(36), 0);
  }

  #[test]
  fn svg_displacement_samples_the_lower_pixel_on_ties() {
    let tree = svg_tree(
      r##"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8">
        <filter id="f" color-interpolation-filters="sRGB" filterUnits="userSpaceOnUse" x="0" y="0" width="8" height="8">
          <feFlood flood-color="red" result="map"/>
          <feDisplacementMap in="SourceGraphic" in2="map" scale="3" xChannelSelector="R" yChannelSelector="B"/>
        </filter>
        <rect x="4" y="2" width="1" height="1" filter="url(#f)"/>
      </svg>"##,
      &WebFaces::default(),
    )
    .unwrap();
    let pixels = svg_pixels(&tree, 8, 8, None).unwrap();
    assert_eq!(pixels.pixel(3, 4).unwrap().alpha(), 255);
    assert_eq!(pixels.pixel(2, 4).unwrap().alpha(), 0);
  }

  #[test]
  fn svg_lighting_samples_pixel_centers() {
    let tree = svg_tree(
      r##"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8">
        <filter id="f" color-interpolation-filters="sRGB">
          <feDiffuseLighting><fePointLight x="3.5" y="3.5" z="2"/></feDiffuseLighting>
        </filter>
        <rect width="8" height="8" filter="url(#f)"/>
      </svg>"##,
      &WebFaces::default(),
    )
    .unwrap();
    let pixels = svg_pixels(&tree, 8, 8, None).unwrap();
    assert_eq!(pixels.pixel(3, 3).unwrap().red(), 255);
    assert_eq!(pixels.pixel(2, 3), pixels.pixel(4, 3));
  }

  #[test]
  fn svg_clip_covers_each_overlapping_path() {
    let tree = svg_tree(
      r##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32">
        <clipPath id="clip"><circle cx="16" cy="16" r="14"/></clipPath>
        <g clip-path="url(#clip)">
          <rect width="32" height="32"/>
          <rect width="32" height="32"/>
        </g>
      </svg>"##,
      &WebFaces::default(),
    )
    .unwrap();
    for (size, x, y, alpha) in [(32, 19, 29, 199), (64, 37, 59, 99)] {
      let pixels = svg_pixels(&tree, size, size, None).unwrap();
      assert!(pixels.pixel(x, y).unwrap().alpha().abs_diff(alpha) <= 16);
    }
  }

  fn composited_pixel(tree: &usvg::Tree, scale: u32, x: u32, y: u32, bg: f32) -> [u8; 3] {
    composited_pixel_at(tree, scale, x, y, [bg; 3], [0.; 2], [0; 2])
  }

  fn composited_pixel_at(
    tree: &usvg::Tree,
    scale: u32,
    x: u32,
    y: u32,
    bg: [f32; 3],
    origin: [f32; 2],
    split: [u32; 2],
  ) -> [u8; 3] {
    let mut low = Vec::new();
    let size = tree.size().to_int_size();
    let pixels = rasterize(
      tree,
      size.width() * scale,
      size.height() * scale,
      None,
      Some(&mut low),
      split,
      origin,
    )
    .unwrap();
    let i = (y * pixels.width() + x) as usize;
    let high = pixels.data().as_chunks::<4>().0[i];
    let sample = |c: usize| {
      f32::from(high[c])
        + low.get(i).map_or(0., |v| {
          let covered = low.len() == pixels.pixels().len() && v[3] != 128;
          (f32::from(v[c]) - 128. + if covered && c < 3 { 0.5 } else { 0. }) / 256.
        })
        + low
          .get(i + pixels.pixels().len())
          .map_or(0., |tail| f32::from(tail[c]) / 65536.)
    };
    [0, 1, 2].map(|c| (sample(c) + bg[c] * (1. - sample(3) / 255.)).round() as u8)
  }

  #[test]
  fn svg_offset_keeps_fractional_edge_colors() {
    let tree = svg_tree(
      r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="64">
        <filter id="f" primitiveUnits="objectBoundingBox" color-interpolation-filters="sRGB">
          <feOffset dx=".15" dy="-.08"/>
        </filter>
        <g filter="url(#f)">
          <rect x="15" y="13" width="38" height="31" fill="#df3424"/>
          <rect x="36" y="22" width="41" height="30" fill="#1666dd" fill-opacity=".7"/>
        </g>
      </svg>"##,
      &WebFaces::default(),
    )
    .unwrap();
    assert_eq!(composited_pixel(&tree, 1, 24, 25, 255.), [232, 112, 101]);
    assert_eq!(composited_pixel(&tree, 1, 24, 25, 0.), [156, 36, 25]);
    assert_eq!(composited_pixel(&tree, 2, 92, 97, 255.), [130, 173, 237]);
  }

  #[test]
  fn svg_rotated_clip_keeps_edge_coverage_at_both_scales() {
    let tree = svg_tree(
      r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="64">
        <clipPath id="round"><circle cx="43" cy="30" r="14"/></clipPath>
        <filter id="f" filterUnits="userSpaceOnUse" x="0" y="0" width="100" height="64" color-interpolation-filters="sRGB">
          <feColorMatrix values="0 0 1 0 0  1 0 0 0 0  0 1 0 0 0  0 0 0 1 0"/>
        </filter>
        <g transform="rotate(28 50 32)" filter="url(#f)">
          <g clip-path="url(#round)">
            <rect x="15" y="13" width="38" height="31" fill="#df3424"/>
            <rect x="36" y="22" width="41" height="30" fill="#1666dd" fill-opacity=".7"/>
          </g>
        </g>
      </svg>"##,
      &WebFaces::default(),
    )
    .unwrap();
    for (scale, x, y, rgb) in [(1, 42, 12, [210, 249, 214]), (2, 80, 27, [135, 238, 144])] {
      assert_eq!(composited_pixel(&tree, scale, x, y, 255.), rgb);
    }
  }

  #[test]
  fn svg_rotated_offset_matches_full_precision_over_clear_and_painted_pixels() {
    let tree = svg_tree(
      r##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="24">
        <filter id="move"><feOffset dx="1" dy="1"/></filter>
        <rect width="16" height="24" fill="#df3424"/>
        <g transform="rotate(19 16 12)" filter="url(#move)">
          <rect x="3" y="3" width="24" height="16" fill="#1666dd" fill-opacity=".7"/>
        </g>
      </svg>"##,
      &WebFaces::default(),
    )
    .unwrap();
    let pixels = svg_pixels(&tree, 32, 24, None).unwrap();
    let mut low = Vec::new();
    let precise = rasterize(&tree, 32, 24, None, Some(&mut low), [0; 2], [0.; 2]).unwrap();
    assert_eq!(pixels.pixels(), precise.pixels());
    assert_ne!(low[12 * 32 + 20], [128; 4]);
  }

  #[test]
  fn svg_gradient_offset_rounds_like_full_precision() {
    let tree = svg_tree(
      r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="64">
        <filter id="move"><feOffset dx="4" dy="-1"/></filter>
        <linearGradient id="g" x2="1" y2=".7">
          <stop stop-color="#ca1f4b" stop-opacity=".04"/>
          <stop offset=".38" stop-color="#fdfcfb"/>
          <stop offset="1" stop-color="#1347ed" stop-opacity=".8"/>
        </linearGradient>
        <rect width="50" height="64" fill="#286784"/>
        <g transform="rotate(-29 50 32)" filter="url(#move)">
          <rect width="97" height="59" fill="url(#g)" fill-opacity=".65"/>
        </g>
      </svg>"##,
      &WebFaces::default(),
    )
    .unwrap();
    for (w, h) in [(100, 64), (200, 128)] {
      let pixels = svg_pixels(&tree, w, h, None).unwrap();
      let mut low = Vec::new();
      let precise = rasterize(&tree, w, h, None, Some(&mut low), [0; 2], [0.; 2]).unwrap();
      assert!(!low.is_empty());
      assert_eq!(pixels.pixels(), precise.pixels());
    }
  }

  fn rotated_gradient(space: &str, opacity: f32) -> usvg::Tree {
    svg_tree(
      &format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="64">
        <filter id="move" filterUnits="userSpaceOnUse" x="9" y="3" width="81" height="51">
          <feOffset dx="4" dy="-1"/>
        </filter>
        <filter id="blur" filterUnits="userSpaceOnUse" x="0" y="0" width="100" height="64" color-interpolation-filters="{space}">
          <feGaussianBlur stdDeviation="1.8"/>
        </filter>
        <linearGradient id="g" x2="1" y2=".7">
          <stop stop-color="#ca1f4b" stop-opacity=".4"/>
          <stop offset=".38" stop-color="#fdfcfb"/>
          <stop offset="1" stop-color="#1347ed" stop-opacity=".8"/>
        </linearGradient>
        <g transform="rotate(-10 50 32)" filter="url(#blur)">
          <g transform="rotate(-29 50 32)" filter="url(#move)">
            <rect width="97" height="59" fill="url(#g)" fill-opacity="{opacity}"/>
            <circle cx="43" cy="22" r="14" fill="#0c4f65" fill-opacity=".42"/>
          </g>
        </g>
      </svg>"##),
      &WebFaces::default(),
    )
    .unwrap()
  }

  #[test]
  fn svg_filtered_gradient_uses_the_tile_origin_in_both_axes() {
    let tree = rotated_gradient("linearRGB", 0.04);
    // Chrome at 2x on a black page, with the image crossing a tile edge.
    for (split, x, y, rgb) in [
      ([0, 0], 130, 30, [4, 6, 9]),
      ([111, 0], 130, 30, [5, 6, 9]),
      ([0, 0], 73, 93, [9, 9, 10]),
      ([0, 91], 73, 93, [8, 9, 10]),
    ] {
      let mut low = Vec::new();
      let pixels = rasterize(&tree, 200, 128, None, Some(&mut low), split, [0.; 2]).unwrap();
      let p = pixels.pixel(x, y).unwrap();
      assert_eq!([p.red(), p.green(), p.blue()], rgb);
      assert_eq!(low.len(), 2 * 200 * 128);
    }
  }

  #[test]
  fn svg_nested_gradient_samples_in_tile_coordinates() {
    // Chrome on black at 2x, first inline, then as an image one row below.
    for (space, opacity, x, split, point, rows) in [
      ("sRGB", 0.04, 0., 0, (79, 20), [[9, 16, 18], [9, 15, 18]]),
      (
        "sRGB",
        0.65,
        200.,
        0,
        (147, 13),
        [[58, 76, 137], [58, 77, 137]],
      ),
      (
        "sRGB",
        0.65,
        200.,
        0,
        (110, 108),
        [[66, 77, 113], [65, 77, 113]],
      ),
      ("linearRGB", 0.04, 400., 111, (127, 49), [[3, 6, 9]; 2]),
      (
        "linearRGB",
        0.65,
        90.,
        0,
        (104, 81),
        [[97, 109, 148], [98, 109, 148]],
      ),
    ] {
      let tree = rotated_gradient(space, opacity);
      for (y, expected) in [0., 128.].into_iter().zip(rows) {
        let mut low = Vec::new();
        let pixels = rasterize(&tree, 200, 128, None, Some(&mut low), [split, 0], [x, y]).unwrap();
        let pixel = pixels.pixel(point.0, point.1).unwrap();
        assert_eq!(
          [pixel.red(), pixel.green(), pixel.blue()],
          expected,
          "{space} at {x},{y}"
        );
      }
    }
  }

  #[test]
  fn svg_linear_gradient_preserves_fractional_color_and_alpha() {
    let tree = rotated_gradient("linearRGB", 0.65);
    let blue = [22., 128., 207.];
    // Chrome, inline and as an image one row below it, at 1x and 2x.
    for (scale, origin, x, y, bg, expected) in [
      (1, [300., 0.], 41, 25, blue, [88, 142, 178]),
      (1, [300., 0.], 66, 46, [136.; 3], [126, 137, 172]),
      (1, [300., 64.], 86, 31, blue, [27, 120, 213]),
      (1, [300., 64.], 27, 32, [255.; 3], [231, 226, 229]),
      (1, [300., 64.], 27, 32, [136.; 3], [190, 185, 188]),
      (2, [90., 0.], 64, 16, [136.; 3], [163, 161, 161]),
      (2, [90., 0.], 79, 127, [0.; 3], [119, 127, 151]),
      (2, [90., 0.], 79, 127, [136.; 3], [172, 180, 204]),
    ] {
      assert_eq!(
        composited_pixel_at(&tree, scale, x, y, bg, origin, [0; 2]),
        expected,
        "{scale}x at {x},{y}"
      );
    }
  }

  #[test]
  fn svg_rotated_gradient_blur_keeps_color_outside_the_filter_region() {
    let tree = rotated_gradient("sRGB", 0.65);
    for (scale, x, y, rgb) in [
      (1, 47, 0, [128, 133, 152]),
      (1, 2, 35, [60, 25, 34]),
      (1, 37, 20, [91, 120, 134]),
      (2, 94, 0, [120, 125, 142]),
      (2, 100, 64, [71, 102, 131]),
      (2, 136, 48, [63, 81, 138]),
    ] {
      assert_eq!(composited_pixel(&tree, scale, x, y, 0.), rgb);
    }
  }

  #[test]
  fn svg_offset_restores_the_opacity_layer_in_tile_coordinates() {
    let tree = svg_tree(
      r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="64">
        <filter id="move" filterUnits="userSpaceOnUse" x="0" y="0" width="100" height="64" color-interpolation-filters="sRGB">
          <feOffset dx="5" dy="2"/>
        </filter>
        <g transform="rotate(11 50 32)" filter="url(#move)">
          <g opacity=".45">
            <rect x="15" y="13" width="38" height="31" fill="#df3424"/>
            <rect x="36" y="22" width="41" height="30" fill="#1666dd" fill-opacity=".7"/>
            <rect x="57" y="13" width="18" height="14" fill="#17ad4f"/>
          </g>
        </g>
      </svg>"##,
      &WebFaces::default(),
    )
    .unwrap();
    for (y, bg, expected) in [(128., 0., [6, 32, 70]), (256., 120., [87, 113, 151])] {
      assert_eq!(
        composited_pixel_at(&tree, 2, 164, 61, [bg; 3], [400., y], [111, 0]),
        expected
      );
    }
  }

  #[test]
  fn svg_rotated_linear_blur_preserves_the_texel_fraction() {
    let tree = svg_tree(
      r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="64">
        <filter id="blur" filterUnits="userSpaceOnUse" x="0" y="0" width="100" height="64">
          <feGaussianBlur stdDeviation="2 1"/>
        </filter>
        <g transform="rotate(-15 50 32) translate(5 9) scale(.9 .75)" filter="url(#blur)">
          <rect x="15" y="13" width="38" height="31" fill="#df3424"/>
          <rect x="36" y="22" width="41" height="30" fill="#1666dd" fill-opacity=".7"/>
          <rect x="57" y="13" width="18" height="14" fill="#17ad4f"/>
        </g>
      </svg>"##,
      &WebFaces::default(),
    )
    .unwrap();
    for (scale, row, x, y, bg, expected) in [
      (1, 0., 73, 31, [255.; 3], [118, 166, 235]),
      (1, 128., 69, 22, [120.; 3], [31, 161, 112]),
      (2, 128., 70, 59, [0.; 3], [203, 61, 84]),
      (2, 256., 104, 51, [120.; 3], [79, 109, 174]),
      (2, 256., 35, 83, [120.; 3], [131, 113, 108]),
      (2, 384., 35, 54, [0., 136., 239.], [118, 93, 130]),
    ] {
      assert_eq!(
        composited_pixel_at(&tree, scale, x, y, bg, [0., row], [0; 2]),
        expected,
        "at {x},{y}"
      );
    }
  }

  #[test]
  fn svg_rotated_offset_inside_blur_clips_the_filtered_layer() {
    let tree = svg_tree(
      r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="64">
        <filter id="move"><feOffset dx="4" dy="3"/></filter>
        <filter id="blur" filterUnits="userSpaceOnUse" x="0" y="0" width="100" height="64" color-interpolation-filters="sRGB">
          <feGaussianBlur stdDeviation="2"/>
        </filter>
        <g transform="rotate(-12 50 32)" filter="url(#blur)">
          <g transform="rotate(19 50 32)" filter="url(#move)">
            <rect x="15" y="13" width="38" height="31" fill="#df3424"/>
            <rect x="36" y="22" width="41" height="30" fill="#1666dd" fill-opacity=".7"/>
            <rect x="57" y="13" width="18" height="14" fill="#17ad4f"/>
          </g>
        </g>
      </svg>"##,
      &WebFaces::default(),
    )
    .unwrap();
    assert_eq!(composited_pixel(&tree, 1, 73, 59, 255.), [218, 231, 250]);
    assert_eq!(composited_pixel(&tree, 2, 58, 27, 255.), [236, 138, 129]);
    assert_eq!(composited_pixel(&tree, 2, 136, 121, 255.), [248, 251, 254]);
    assert_eq!(
      composited_pixel_at(&tree, 2, 133, 36, [0., 136., 239.], [90., 384.], [0; 2]),
      [12, 155, 153]
    );

    // Chrome at 2x, on both sides of the tile boundary and along the lower clip.
    for (x, y, expected) in [
      (69, 25, [246, 198, 194]),
      (155, 80, [110, 160, 234]),
      (154, 117, [217, 230, 250]),
      (150, 118, [222, 233, 250]),
    ] {
      assert_eq!(
        composited_pixel_at(&tree, 2, x, y, [255.; 3], [400., 128.], [111, 0]),
        expected,
        "at {x},{y}"
      );
    }
  }

  #[test]
  fn svg_wide_skew_filter_keeps_both_sides_of_a_rounding_boundary() {
    let tree = svg_tree(
      r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="64">
        <filter id="matrix" filterUnits="userSpaceOnUse" x="-300" y="-300" width="700" height="700" color-interpolation-filters="sRGB">
          <feColorMatrix values="0 0 1 0 0  1 0 0 0 0  0 1 0 0 0  0 0 0 1 0"/>
        </filter>
        <g transform="translate(-9 0) skewX(20)" filter="url(#matrix)">
          <rect x="57" y="13" width="18" height="14" fill="#17ad4f"/>
        </g>
      </svg>"##,
      &WebFaces::default(),
    )
    .unwrap();
    assert_eq!(composited_pixel(&tree, 2, 111, 42, 255.), [161, 132, 211]);
    assert_eq!(composited_pixel(&tree, 2, 147, 42, 255.), [173, 146, 217]);
  }

  #[test]
  fn svg_blur_keeps_nested_content_outside_the_source_bounds() {
    let tree = svg_tree(
      r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="64">
        <filter id="move" filterUnits="userSpaceOnUse" x="0" y="0" width="100" height="64">
          <feOffset dx="35"/>
        </filter>
        <filter id="blur" filterUnits="userSpaceOnUse" x="0" y="0" width="100" height="64">
          <feGaussianBlur stdDeviation="1"/>
        </filter>
        <g transform="rotate(10 50 32)" filter="url(#blur)">
          <rect x="10" y="26" width="10" height="12" filter="url(#move)"/>
        </g>
      </svg>"##,
      &WebFaces::default(),
    )
    .unwrap();
    let pixels = svg_pixels(&tree, 100, 64, None).unwrap();
    assert_eq!(pixels.pixel(50, 32).unwrap().alpha(), 255);
  }

  #[test]
  fn svg_rotated_flood_splits_both_edges_at_corners() {
    let tree = svg_tree(
      r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="64">
        <filter id="f" filterUnits="userSpaceOnUse" x="0" y="0" width="100" height="64" color-interpolation-filters="sRGB">
          <feFlood x="25" y="13" width="26" height="39" flood-color="#723da8"/>
        </filter>
        <g transform="rotate(-15 50 32) translate(5 9) scale(.9 .75)" filter="url(#f)">
          <rect width="100" height="64"/>
        </g>
      </svg>"##,
      &WebFaces::default(),
    )
    .unwrap();
    for (scale, x, y, alpha) in [(1, 47, 18, 81), (2, 64, 104, 192)] {
      let pixels = svg_pixels(&tree, 100 * scale, 64 * scale, None).unwrap();
      assert_eq!(pixels.pixel(x, y).unwrap().alpha(), alpha);
    }
  }

  #[test]
  fn svg_transformed_blur_blends_before_rounding() {
    let tree = svg_tree(
      r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="64">
        <filter id="f" filterUnits="userSpaceOnUse" x="0" y="0" width="100" height="64">
          <feGaussianBlur stdDeviation="2 1"/>
        </filter>
        <g transform="rotate(-15 50 32) translate(5 9) scale(.9 .75)" filter="url(#f)">
          <rect x="57" y="13" width="18" height="14" fill="#17ad4f"/>
        </g>
      </svg>"##,
      &WebFaces::default(),
    )
    .unwrap();
    assert_eq!(composited_pixel(&tree, 1, 63, 13, 0.), [0, 5, 2]);
    assert_eq!(composited_pixel(&tree, 1, 63, 13, 255.), [247, 252, 250]);
  }

  #[test]
  fn svg_spot_light_rounds_after_the_specular_power() {
    let tree = svg_tree(
      r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="64">
        <filter id="f" filterUnits="userSpaceOnUse" x="0" y="0" width="100" height="64" color-interpolation-filters="sRGB">
          <feSpecularLighting in="SourceAlpha" lighting-color="#df9a65" surfaceScale="6" specularExponent="6">
            <feSpotLight x="60" y="15" z="35" pointsAtX="42" pointsAtY="35" pointsAtZ="4" specularExponent="5" limitingConeAngle="44"/>
          </feSpecularLighting>
        </filter>
        <rect x="15" y="13" width="38" height="31" filter="url(#f)"/>
      </svg>"##,
      &WebFaces::default(),
    )
    .unwrap();
    let pixels = svg_pixels(&tree, 200, 128, None).unwrap();
    for (x, y, rgb) in [(63, 42, [255, 228, 207]), (95, 53, [255, 205, 165])] {
      let p = pixels.pixel(x, y).unwrap();
      assert_eq!(
        [p.red(), p.green(), p.blue()].map(|v| v + (255 - p.alpha())),
        rgb
      );
    }
  }

  #[test]
  fn svg_convolution_rounds_half_values_to_even() {
    let tree = svg_tree(
      r##"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8">
        <filter id="f" filterUnits="userSpaceOnUse" x="0" y="0" width="8" height="8" color-interpolation-filters="sRGB">
          <feConvolveMatrix kernelMatrix="1 2 1 2 4 2 1 2 1"/>
        </filter>
        <rect x="1" y="3" width="4" height="4" filter="url(#f)" fill="#1666dd" fill-opacity=".7"/>
      </svg>"##,
      &WebFaces::default(),
    )
    .unwrap();
    let pixels = svg_pixels(&tree, 8, 8, None).unwrap();
    assert_eq!(pixels.pixel(5, 2).unwrap().green(), 4);
    assert_eq!(pixels.pixel(4, 3).unwrap().green(), 40);
  }

  #[test]
  fn svg_filters_follow_rotations_and_reflections() {
    let tree = svg_tree(
      r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="64">
        <filter id="move" filterUnits="userSpaceOnUse" x="0" y="0" width="64" height="64">
          <feOffset dx="16"/>
        </filter>
        <filter id="blur" filterUnits="userSpaceOnUse" x="0" y="0" width="100" height="64">
          <feGaussianBlur stdDeviation="3"/>
        </filter>
        <filter id="wide" filterUnits="userSpaceOnUse" x="-300" y="-300" width="700" height="700">
          <feOffset dx="4"/>
        </filter>
        <g transform="translate(40 0) rotate(90)">
          <rect x="8" y="14" width="8" height="8" filter="url(#move)"/>
        </g>
        <g transform="rotate(-18 50 32)">
          <rect x="57" y="13" width="18" height="14" filter="url(#blur)"/>
        </g>
        <g transform="translate(100 0) scale(-1 1)">
          <rect x="8" y="40" width="8" height="8" filter="url(#move)"/>
        </g>
        <g transform="skewX(20)">
          <rect x="18" y="46" width="8" height="8" filter="url(#wide)"/>
        </g>
      </svg>"##,
      &WebFaces::default(),
    )
    .unwrap();
    for scale in [1, 2] {
      let pixels = svg_pixels(&tree, 100 * scale, 64 * scale, None).unwrap();
      let alpha = |x, y| pixels.pixel(x * scale, y * scale).unwrap().alpha();
      assert_eq!(alpha(22, 28), 255);
      assert_eq!(alpha(22, 12), 0);
      assert!(alpha(62, 13) > 200);
      assert_eq!(alpha(72, 44), 255);
      assert_eq!(alpha(44, 50), 255);
    }
  }

  #[test]
  fn svg_filter_images_follow_the_scaled_subregion() {
    let tree = svg_tree(
      r##"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20">
        <defs>
          <rect id="tile" width="4" height="4" fill="red"/>
          <filter id="f" filterUnits="userSpaceOnUse" x="2" y="2" width="16" height="16">
            <feImage href="#tile" x="5" y="7" width="4" height="4"/>
          </filter>
        </defs>
        <rect width="20" height="20" filter="url(#f)"/>
      </svg>"##,
      &WebFaces::default(),
    )
    .unwrap();
    let pixels = svg_pixels(&tree, 40, 40, None).unwrap();
    assert_eq!(pixels.pixel(10, 14).unwrap().red(), 255);
    assert_eq!(pixels.pixel(17, 21).unwrap().red(), 255);
    assert_eq!(pixels.pixel(18, 22).unwrap().alpha(), 0);
  }

  #[test]
  fn text_draws_with_its_family_and_fallback_faces() {
    // A web font of the test, so the family does not depend on the fonts of the machine. Its glyphs are boxes.
    let mut page = crate::render::page::PageState::default();
    page.fonts.system = Some(std::rc::Rc::new(renderer::TextSystem::new()));
    let font = std::fs::read(concat!(
      env!("CARGO_MANIFEST_DIR"),
      "/tests/fonts/test.woff2"
    ))
    .unwrap();
    page
      .add_font("SVG Boxes", font, Default::default(), 0)
      .unwrap();
    let draw = |text: &str| {
      let tree = svg_tree(&format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="120" height="40"><text x="0" y="32" font-family="SVG Boxes" font-size="32">{text}</text></svg>"##), &page.fonts.svg).unwrap();
      svg_pixels(&tree, 120, 40, None).unwrap()
    };
    let pixels = draw("A");
    assert!(
      (2..26).all(|x| (16..30).all(|y| pixels.pixel(x, y).unwrap().alpha() == 255)),
      "the family draws the box of the letter"
    );
    // The test font has no arrow. usvg draws the whole run with the fallback face when that face has all of it.
    let pixels = draw("A→");
    let ink =
      |x0: u32, x1: u32| (x0..x1).any(|x| (0..40).any(|y| pixels.pixel(x, y).unwrap().alpha() > 0));
    assert!(
      ink(0, 10) && ink(24, 120),
      "a fallback face draws the arrow"
    );
  }
}
