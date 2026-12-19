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
fn font_resolver(faces: WebFaces) -> usvg::FontResolver<'static> {
  use usvg::{FontFamily, FontResolver, fontdb::Family};
  let add = |name: &str| {
    installed(name, |db| {
      for file in renderer::font_files(name) {
        let _ = db.load_font_file(file);
      }
    })
  };
  // The shared database that `db` holds with the web faces.
  let base = Mutex::new(fonts().0.clone());
  let more = faces.clone();
  FontResolver {
    select_font: Box::new(move |font, db| {
      let mut shared = None;
      // usvg falls back to the serif family.
      for family in font.families().iter().chain([&FontFamily::Serif]) {
        let name = match family {
          FontFamily::Named(name) => name.clone(),
          FontFamily::Serif => db.family_name(&Family::Serif).to_owned(),
          FontFamily::SansSerif => db.family_name(&Family::SansSerif).to_owned(),
          FontFamily::Cursive => db.family_name(&Family::Cursive).to_owned(),
          FontFamily::Fantasy => db.family_name(&Family::Fantasy).to_owned(),
          FontFamily::Monospace => db.family_name(&Family::Monospace).to_owned(),
        };
        shared = Some(add(&name));
      }
      let mut base = base
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
      if let Some(shared) = shared.filter(|shared| !Arc::ptr_eq(shared, &base)) {
        *db = with_faces(shared.clone(), &faces);
        *base = shared;
      }
      FontResolver::default_font_selector()(font, db)
    }),
    select_fallback: Box::new(move |ch, used, db| {
      let fallback = FontResolver::default_fallback_selector();
      fallback(ch, used, db).or_else(|| {
        let family = db.face(*used.first()?)?.families.first()?.0.clone();
        let file = renderer::fallback_file(&family, ch)?;
        let shared = installed(&file.to_string_lossy(), |db| {
          let _ = db.load_font_file(&file);
        });
        *db = with_faces(shared, &more);
        fallback(ch, used, db)
      })
    }),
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
pub fn svg_options(text: bool, faces: &WebFaces) -> usvg::Options<'static> {
  let mut options = usvg::Options::default();
  if text {
    #[cfg(target_os = "macos")]
    {
      options.fontdb = with_faces(fonts().0.clone(), faces);
      options.font_resolver = font_resolver(faces.clone());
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
      options.fontdb = with_faces(installed, faces);
    }
  }
  options.image_href_resolver.resolve_string = Box::new(|_, _| None);
  options
}

// Only inline SVG takes `faces`: an SVG image is a document of its own, without the web fonts of the page.
pub fn svg_tree(source: &str, faces: &WebFaces) -> Result<usvg::Tree> {
  Ok(usvg::Tree::from_str(
    source,
    &svg_options(source.contains("<text"), faces),
  )?)
}

pub fn render_svg(
  tree: &usvg::Tree,
  width: u32,
  height: u32,
  transform: Option<([f32; 2], [f32; 6])>,
) -> Result<Arc<renderer::RenderImage>> {
  Ok(render_image(
    &svg_pixels(tree, width, height, transform)?,
    Vec::new(),
  ))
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
  let [width, height] = [width.max(1), height.max(1)];
  let [w, h] = raster_size([width as f32, height as f32]);
  let mut pixels = skia::Pixmap::new(w, h).context("Cannot allocate SVG image")?;
  let size = tree.size();
  let ([fit_width, fit_height], [a, b, c, d, e, f]) =
    transform.unwrap_or(([width as f32, height as f32], [1., 0., 0., 1., 0., 0.]));
  super::resvg::render(
    tree,
    skia::Transform::from_scale(w as f32 / width as f32, h as f32 / height as f32)
      .pre_concat(skia::Transform::from_row(a, b, c, d, e, f))
      .pre_scale(fit_width / size.width(), fit_height / size.height()),
    &mut pixels.as_mut(),
  );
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
      boxes.push((
        node.id().to_owned(),
        rect(
          node
            .bounding_box()
            .transform(transform)
            .unwrap_or(node.abs_bounding_box()),
        ),
        rect(node.bounding_box()),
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
    rect(content),
    boxes,
    [painted.x(), painted.y(), painted.width(), painted.height()],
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
      let rect = node.bounding_box();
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
