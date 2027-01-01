use super::super::raster::{Inputs, sized};
use super::Effected;
use crate::css;
use crate::css::properties::{Overflow, Prop};
use crate::style;
use renderer::{Child, point, px};
use std::{
  collections::HashMap,
  rc::Rc,
  sync::{Arc, Mutex, PoisonError},
};

type Backgrounds = HashMap<(usize, usize), (Inputs, Arc<renderer::RenderImage>)>;
type Bitmaps = super::super::Revised<HashMap<String, Arc<renderer::RenderImage>>>;

// The image of a file that decodes on an image thread when it is done, and the window that it wakes then.
#[derive(Default)]
pub(crate) struct Slot {
  image: Option<crate::render::media::Bitmap>,
  wake: Option<renderer::Refresher>,
}
pub(crate) type Decoding = Arc<Mutex<Slot>>;
// A file that an element waits for, and its decode that the window doesn't watch yet.
pub(crate) type Wait = (String, std::path::PathBuf, usize, Option<Decoding>);
// A decoded image, and for SVG its tree and whether its view box keeps its ratio.
pub(crate) type Source = (Arc<renderer::RenderImage>, Option<(Rc<usvg::Tree>, bool)>);
// The natural size of an image file, known after its first load.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Natural {
  Unknown,
  Ready([f32; 2]),
  // The file has no image, so it loads no more.
  Broken,
}
// The slice and target of a border image part on one axis, and its first tile, step, tile count and tile size.
type Part = [([f32; 4], (f32, f32, usize, f32)); 2];

// Draws the window again when the decode is done.
fn watch(decoding: &Decoding, window: &mut renderer::Window) {
  let mut slot = decoding.lock().unwrap_or_else(PoisonError::into_inner);
  match slot.image {
    Some(_) => window.next_frame(|window, _| {
      window.repaint();
      window.refresh();
    }),
    None => slot.wake = Some(window.refresher()),
  }
}

// The decoded bitmap of a file and, for SVG, its tree and whether its view box keeps its ratio. `None` while the file
// decodes, and the window redraws when it is done.
pub(crate) fn load(
  view: &super::super::ViewState,
  bitmaps: &mut Bitmaps,
  id: usize,
  file: &str,
  path: &std::path::Path,
  window: &mut renderer::Window,
) -> Option<Source> {
  // Take a decoded bitmap only where a layer holds it at once, since `retire` drops unheld bitmaps.
  let bitmap = match bitmaps.get(file).cloned() {
    // The frame of an animation that shows now.
    Some(bitmap) => match view.animations.borrow().get(file) {
      Some(animation) => {
        let frame = animation.show(window);
        if !Arc::ptr_eq(&frame, &bitmap) {
          bitmaps.insert(file.into(), frame.clone());
        }
        frame
      }
      None => bitmap,
    },
    None => {
      // The last box that waits owns the decode, so a decode stays while a box that shows waits for it.
      let done = view
        .decoding
        .borrow_mut()
        .get_mut(file)
        .map(|(owner, slot)| {
          *owner = id;
          slot
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .image
            .take()
        });
      let Some(Some(image)) = done else {
        if done.is_none() {
          watch(&decode(view, id, file, path), window);
        }
        // The decode can end before the next paint, so that paint must not copy this one.
        window.paint_volatile();
        return None;
      };
      view.decoding.borrow_mut().remove(file);
      let (image, frames) = image;
      let image = Arc::new(image);
      if let Some((frames, delay)) = frames {
        let animation = super::super::raster::image::Animation::new(image.clone(), delay, frames);
        (view.animations.borrow_mut()).insert(file.into(), Rc::new(animation));
      }
      bitmaps.insert(file.into(), image.clone());
      image
    }
  };
  // Undecodable files are SVG or broken, and SVG draws at each size. Each file reads and parses once for its bitmap.
  if bitmap.size().width as u32 != 0 {
    return Some((bitmap, None));
  }
  let mut trees = view.svg_sources.borrow_mut();
  if let Some((held, tree)) = trees.get(file)
    && held
      .upgrade()
      .is_some_and(|held| Arc::ptr_eq(&held, &bitmap))
  {
    return Some((bitmap, tree.clone()));
  }
  let tree = super::super::raster::image::read(path)
    .and_then(|bytes| Ok(String::from_utf8(bytes)?))
    .and_then(|text| {
      // A view box keeps its ratio in other tiles.
      let kept = text.contains("viewBox")
        && !text.contains("AspectRatio=\"none")
        && !text.contains("AspectRatio='none");
      Ok((
        Rc::new(super::super::raster::svg::svg_tree(
          &text,
          &Default::default(),
        )?),
        kept,
      ))
    })
    // A failed download has its message already.
    .inspect_err(|error| {
      if super::super::raster::image::remote(path).is_none() {
        eprintln!("omapp: CSS image {file}: {error}")
      }
    })
    .ok();
  if trees.len() >= 64 && trees.len().is_power_of_two() {
    trees.retain(|_, (held, _)| held.strong_count() > 0);
  }
  trees.insert(file.into(), (Arc::downgrade(&bitmap), tree.clone()));
  Some((bitmap, tree))
}

// Decodes a file on an image thread into its slot of `decoding`. A file without an image gives an empty bitmap.
fn decode(
  view: &super::super::ViewState,
  id: usize,
  file: &str,
  path: &std::path::Path,
) -> Decoding {
  let slot = Decoding::default();
  view
    .decoding
    .borrow_mut()
    .insert(file.into(), (id, slot.clone()));
  let (path, done) = (path.to_path_buf(), slot.clone());
  super::super::raster::image::read_later(
    &path.clone(),
    Box::new(move || {
      // No box waits for a decode that left `decoding`.
      let image = (Arc::strong_count(&done) > 1).then(|| {
        super::super::raster::image::read(&path)
          .and_then(|bytes| super::super::raster::image::decode_frames(bytes.into()))
          .unwrap_or_else(|_| (renderer::RenderImage::new(0, 0, Vec::new()), None))
      });
      let wake = {
        let mut slot = done.lock().unwrap_or_else(PoisonError::into_inner);
        slot.image = image;
        slot.wake.take()
      };
      if let Some(wake) = wake {
        wake.refresh(true);
      }
    }),
  );
  slot
}

// The natural size of a decoded file, or of its SVG tree when it decodes to no bitmap.
fn measure(
  view: &super::super::ViewState,
  bitmaps: &Bitmaps,
  file: &str,
  path: &std::path::Path,
) -> Option<Natural> {
  let size = match bitmaps.get(file) {
    Some(image) => image.size(),
    None => view
      .decoding
      .borrow()
      .get(file)?
      .1
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .image
      .as_ref()?
      .0
      .size(),
  };
  let size = match size.width as u32 {
    0 => super::super::raster::image::read(path)
      .ok()
      .and_then(|bytes| {
        usvg::Tree::from_data(
          &bytes,
          &Default::default(),
          &super::super::raster::svg::svg_resolvers(),
        )
        .ok()
      })
      .map_or([0.; 2], |tree| [tree.size().width(), tree.size().height()]),
    _ => [size.width as u32 as f32, size.height as u32 as f32],
  };
  let natural = match size[0] > 0. && size[1] > 0. {
    true => Natural::Ready(size),
    false => Natural::Broken,
  };
  view.naturals.borrow_mut().insert(file.into(), natural);
  Some(natural)
}

/// The natural size of an image of `content` or `list-style-image`, which lays out at that size, for the pixel ratio
/// of the page. `None` for a gradient, which has no natural size. A file that is not measured yet starts to decode, and
/// its element `id` builds again when `wake_waits()` measures it.
pub(crate) fn natural_size(
  view: &super::super::ViewState,
  id: usize,
  image: &str,
) -> Option<Natural> {
  let store = view.store.borrow();
  let state = store.page_state(view.id);
  let (image, resolution) =
    css::value::image::shown(image, state.map_or(1., |state| state.pixel_ratio));
  let source = image.strip_prefix("url(")?.strip_suffix(')')?;
  let Some(path) = super::super::raster::image::url_file(
    source,
    state.and_then(|state| state.base.as_ref()),
    &store.app.assets,
  ) else {
    return Some(Natural::Broken);
  };
  let file = path.to_string_lossy();
  // The build only reads sizes, so its boxes stay the same when built again in a frame.
  let known = view.naturals.borrow().get(&*file).copied();
  let natural = known.unwrap_or_else(|| {
    let mut waits = view.waits.borrow_mut();
    if !waits.iter().any(|wait| wait.2 == id && wait.0 == *file) {
      let decoding = view.decoding.borrow().contains_key(&*file);
      let slot = (!decoding).then(|| decode(view, id, &file, &path));
      waits.push((file.to_string(), path.clone(), id, slot));
    }
    Natural::Unknown
  });
  Some(match natural {
    Natural::Ready(size) => Natural::Ready(size.map(|side| side / resolution)),
    other => other,
  })
}

/// The first slot of the images of `content` and `list-style-image`: 16 for each of `::before`, `::after` and the marker.
pub(crate) const CONTENT_SLOT: usize = 4;
// The slots of the parts after the first of a `box-decoration-break: clone` box: 3 for each part.
pub(crate) const CLONE_SLOT: usize = 1 << 16;
/// The cache keys of the layers of a slot: `slot * LAYERS` plus the layer, and plus `LAYERS / 2` for the second image
/// of a cross-fade.
pub(crate) const LAYERS: usize = 1 << 12;

/// A box that draws an image of `content` or `list-style-image` over its size.
pub(crate) fn image_box(
  view: &Rc<super::super::ViewState>,
  style: &css::properties::Style,
  units: css::value::units::Lengths,
  id: usize,
  slot: usize,
  image: &str,
) -> renderer::Node {
  let mut layer = css::properties::Style::new();
  layer.insert(Prop::BACKGROUND_IMAGE, image);
  layer.insert(Prop::BACKGROUND_SIZE, "100% 100%");
  layer.insert(Prop::BACKGROUND_REPEAT, "no-repeat");
  if let Some(value) = style.value(Prop::IMAGE_RENDERING) {
    layer.insert(Prop::IMAGE_RENDERING, value.clone());
  }
  let base = view
    .store
    .borrow()
    .page_state(view.id)
    .and_then(|state| state.base.clone());
  let layers = css_background(
    &layer,
    units,
    id,
    slot,
    Default::default(),
    [[0.; 4]; 3],
    view.clone(),
    base.as_ref(),
    &view.store.borrow().app.assets,
    false,
  );
  renderer::node().flex_shrink_0().children(layers)
}

/// Lays out again the elements whose image files of `natural_size()` are decoded, and has the window draw when the
/// files that started to decode are done. Returns whether an element lays out again.
pub(crate) fn wake_waits(
  view: &super::super::ViewState,
  doc: &crate::dom::Document,
  dom: &mut crate::render::page::PageState,
  window: &mut renderer::Window,
) -> bool {
  let mut waits = view.waits.take();
  let mut woke = false;
  waits.retain_mut(|(file, path, id, slot)| {
    if let Some(slot) = slot.take() {
      watch(&slot, window);
    }
    let known = view.naturals.borrow().get(file.as_str()).copied();
    let natural = known.or_else(|| measure(view, &dom.rasters.bitmaps, file, path));
    // A hidden box drops its decode, and asks again when it builds.
    if natural.is_none() && view.decoding.borrow().contains_key(file.as_str()) {
      return true;
    }
    if *id < doc.nodes.len() && natural != Some(Natural::Broken) {
      woke = true;
      for up in std::iter::successors(Some(*id), |&up| doc.nodes[up].parent) {
        dom.layout.relayout(up);
      }
    }
    false
  });
  view.waits.borrow_mut().append(&mut waits);
  woke
}

/// The root element, or the body when the root has no background, gives the canvas its background.
pub(crate) fn canvas_source(
  doc: &crate::dom::Document,
  styles: &style::ComputedStyles,
) -> Option<usize> {
  let find = |id: usize, tag| {
    doc.nodes[id]
      .children
      .iter()
      .copied()
      .find(|&child| doc.nodes[child].tag == tag)
  };
  let html = find(0, "html")?;
  let style = &styles.values[html];
  let painted = style
    .get(Prop::BACKGROUND_COLOR)
    .and_then(css::value::color::color)
    .is_some_and(|color| color.1 > 0)
    || style
      .get(Prop::BACKGROUND_IMAGE)
      .is_some_and(|value| value != "none");
  if painted {
    Some(html)
  } else {
    find(html, "body")
  }
}

enum ImageLayer {
  // The file of a `url()`, or `None` when it names none, and its resolution.
  File(Option<std::path::PathBuf>, f32),
  Text(String),
}

// An image of a layer. A cross-fade is two images of one layer, each with its share.
type LayerImage = (usize, ImageLayer, Option<f32>);

// The layers of `background-image`. A box that builds again on each frame keeps its style value, which can hold
// large `data:` URLs, so its layers are parsed once per value.
fn image_layers(
  style: &css::properties::Style,
  base: Option<&url::Url>,
  assets: &HashMap<String, std::path::PathBuf>,
  scale: f32,
) -> Rc<[LayerImage]> {
  type Parsed = (Rc<str>, Option<url::Url>, f32, Rc<[LayerImage]>);
  thread_local! {
      static PARSED: std::cell::RefCell<rustc_hash::FxHashMap<usize, Parsed>> = Default::default();
  }
  let Some(value) = style.value(Prop::BACKGROUND_IMAGE) else {
    return Rc::new([]);
  };
  let key = Rc::as_ptr(value).cast::<u8>() as usize;
  PARSED.with_borrow_mut(|parsed| {
    // The entry holds its value, so no other value takes its address.
    if let Some((_, known, drawn, layers)) = parsed.get(&key)
      && known.as_ref() == base
      && *drawn == scale
    {
      return layers.clone();
    }
    let parse = |image: &str| {
      let (image, resolution) = css::value::image::shown(image, scale);
      match image.strip_prefix("url(").and_then(|v| v.strip_suffix(')')) {
        Some(source) => ImageLayer::File(
          super::super::raster::image::url_file(source, base, assets),
          resolution,
        ),
        None => ImageLayer::Text(image.into_owned()),
      }
    };
    let layers: Rc<[LayerImage]> = css::value::tokens::components(value, ',')
      .into_iter()
      .enumerate()
      .flat_map(
        |(index, image)| match css::value::image::cross_fade(image) {
          // Like Chrome, a cross-fade with no image draws nothing.
          Some(([a, b], _))
            if [a, b]
              .iter()
              .any(|image| image.eq_ignore_ascii_case("none")) =>
          {
            vec![(index, ImageLayer::Text("none".into()), None)]
          }
          Some(([a, b], share)) => vec![
            (index, parse(a), Some(1. - share)),
            (index, parse(b), Some(share)),
          ],
          None => vec![(index, parse(image), None)],
        },
      )
      .collect();
    if parsed.len() >= 1024 {
      parsed.clear();
    }
    parsed.insert(key, (value.clone(), base.cloned(), scale, layers.clone()));
    layers
  })
}

/// Draws a background layer over its clip box.
pub(crate) type Painter = Rc<dyn Fn(renderer::Rect<renderer::Pixels>, &mut renderer::Window)>;

fn pick<'a>(values: &[&'a str], index: usize) -> &'a str {
  values
    .get(index % values.len().max(1))
    .copied()
    .unwrap_or_default()
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn css_background(
  style: &css::properties::Style,
  units: css::value::units::Lengths,
  id: usize,
  slot: usize,
  radius: renderer::Radii<renderer::Length>,
  // `under` is a border that the layers keep out of, while their corners follow its inner edge.
  edges: [[f32; 4]; 3],
  view: Rc<super::super::ViewState>,
  base: Option<&url::Url>,
  assets: &HashMap<String, std::path::PathBuf>,
  // Layers of the canvas tile over the whole viewport, from the box of the root element.
  canvas: bool,
) -> Vec<Child> {
  let painters = background_painters(
    style, units, id, slot, radius, edges, view, base, assets, canvas,
  );
  let mut layers = Vec::new();
  let mut indexes = Vec::new();
  for (index, share, clip, draw) in painters {
    // Canvas layers paint outside their box.
    let draw = move |bounds, _: &(), window: &mut renderer::Window| draw(bounds, window);
    let node = match canvas {
      true => renderer::canvas(|_, _| (), draw),
      false => renderer::canvas_within(|_, _| (), draw),
    };
    layers.push(
      node
        .absolute()
        .top(px(clip[0]))
        .right(px(clip[1]))
        .bottom(px(clip[2]))
        .left(px(clip[3])),
    );
    indexes.push((index, share));
  }
  if indexes.iter().any(|(_, share)| share.is_some()) {
    let mut joined: Vec<(renderer::Node, usize)> = Vec::new();
    for (node, (index, share)) in layers.into_iter().zip(indexes) {
      let Some(share) = share else {
        joined.push((node, index));
        continue;
      };
      let part = node.hooks(Effected {
        effect: renderer::PaintEffect {
          opacity: share,
          blend_mode: renderer::BlendMode::PlusLighter,
          ..Default::default()
        },
        backdrop: None,
      });
      match joined.last_mut().filter(|(_, last)| *last == index) {
        Some((group, _)) => *group = std::mem::take(group).child(part),
        None => joined.push((
          renderer::node()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .child(part)
            .hooks(Effected {
              effect: renderer::PaintEffect::default(),
              backdrop: None,
            }),
          index,
        )),
      }
    }
    (layers, indexes) = joined
      .into_iter()
      .map(|(node, index)| (node, (index, None)))
      .unzip();
  }
  let modes =
    css::value::tokens::components(style.get(Prop::BACKGROUND_BLEND_MODE).unwrap_or(""), ',');
  if modes
    .iter()
    .all(|mode| matches!(mode.trim(), "" | "normal"))
  {
    return layers.into_iter().map(Into::into).collect();
  }
  let mut group = renderer::node().absolute().top_0().left_0().size_full();
  if let Some(ink) = style
    .get(Prop::BACKGROUND_COLOR)
    .and_then(css::value::color::paint)
  {
    let mut color = renderer::node().absolute().size_full().bg(ink);
    color.style().corner_radii = radius;
    group = group.child(color);
  }
  for (layer, (index, _)) in layers.into_iter().zip(indexes) {
    let blend_mode = super::super::effects::filter::blend_mode(pick(&modes, index));
    group = group.child(layer.hooks(Effected {
      effect: renderer::PaintEffect {
        blend_mode,
        ..Default::default()
      },
      backdrop: None,
    }));
  }
  vec![
    group
      .hooks(Effected {
        effect: renderer::PaintEffect::default(),
        backdrop: None,
      })
      .into(),
  ]
}

/// The layers of `background-image`, from the bottom one, with the index of each layer, its share of a cross-fade,
/// and the insets of its clip box from the padding box.
#[allow(clippy::too_many_arguments)]
pub(crate) fn background_painters(
  style: &css::properties::Style,
  units: css::value::units::Lengths,
  id: usize,
  slot: usize,
  radius: renderer::Radii<renderer::Length>,
  [borders, padding, under]: [[f32; 4]; 3],
  view: Rc<super::super::ViewState>,
  base: Option<&url::Url>,
  assets: &HashMap<String, std::path::PathBuf>,
  canvas: bool,
) -> Vec<(usize, Option<f32>, [f32; 4], Painter)> {
  let scale = {
    let store = view.store.borrow();
    store
      .page_state(view.id)
      .map_or(1., |state| state.pixel_ratio)
  };
  let list = |prop| css::value::tokens::components(style.get(prop).unwrap_or(""), ',');
  let (sizes, positions, repeats, clips, origins) = (
    list(Prop::BACKGROUND_SIZE),
    list(Prop::BACKGROUND_POSITION),
    list(Prop::BACKGROUND_REPEAT),
    list(Prop::BACKGROUND_CLIP),
    list(Prop::BACKGROUND_ORIGIN),
  );
  let attachments = list(Prop::BACKGROUND_ATTACHMENT);
  let pixelated = matches!(
    style.get(Prop::IMAGE_RENDERING),
    Some("pixelated" | "crisp-edges")
  );
  let mut painters: Vec<(usize, Option<f32>, [f32; 4], Painter)> = Vec::new();
  let images = image_layers(style, base, assets, scale);
  for (position, (index, image, share)) in images.iter().enumerate().rev() {
    let index = *index;
    // The cache keys have room for `LAYERS / 2` layers.
    if index >= LAYERS / 2 {
      continue;
    }
    // The second image of a cross-fade has a raster of its own.
    let raster = match share.is_some() && position > 0 && images[position - 1].0 == index {
      true => index + LAYERS / 2,
      false => index,
    };
    let (size, position, repeat) = (
      pick(&sizes, index).to_owned(),
      pick(&positions, index).to_owned(),
      pick(&repeats, index).to_owned(),
    );
    let fixed = pick(&attachments, index).trim() == "fixed";
    let page = view.clone();
    // The positioning and painting areas of a layer, and whether it is fixed. A fixed layer is placed in the
    // viewport. Like Chrome, a fixed layer of a box with a transform on it or around it scrolls with the box.
    let areas = move |bounds: renderer::Rect<renderer::Pixels>, window: &mut renderer::Window| {
      if canvas {
        window.cull();
      }
      let fixed = fixed
        && (canvas || {
          let store = page.store.borrow();
          (store.pages.get(&page.id)).is_some_and(|page| {
            let Some(styles) = page.state.styles.last() else {
              return false;
            };
            let transformed = |node: usize| {
              (crate::render::effects::TRANSFORM_PROPS.iter()).any(|&prop| {
                styles.values[node]
                  .get(prop)
                  .is_some_and(|value| value != "none")
              })
            };
            !std::iter::successors(Some(id), |&node| page.doc.nodes[node].parent).any(transformed)
          })
        });
      // The content mask of a scroll is its interest area, larger than the viewport. A fixed layer moves
      // in the content with each scroll, so its paint can't be copied.
      if fixed {
        window.paint_volatile();
      }
      let mask = window.content_mask().bounds;
      (
        match fixed {
          true => renderer::Rect::new(Default::default(), window.viewport_size()),
          false => bounds,
        },
        if canvas { mask } else { bounds },
        fixed,
      )
    };
    // Insets of the clip and origin boxes from the padding box, where the layer node sits.
    let edges = |value: &str, default: [f32; 4]| match value.trim() {
      "border-box" => borders.map(|width| -width),
      "padding-box" => [0.; 4],
      "content-box" => padding,
      _ => default,
    };
    let clip = edges(pick(&clips, index), borders.map(|width| -width));
    let origin = edges(pick(&origins, index), [0.; 4]);
    // The origin box in the clip box: its offset, and how much larger it is.
    let area = [
      origin[3] - clip[3],
      origin[0] - clip[0],
      clip[1] + clip[3] - origin[1] - origin[3],
      clip[0] + clip[2] - origin[0] - origin[2],
    ];
    let inset = std::array::from_fn::<_, 4, _>(|side| px(clip[side] + borders[side] + under[side]));
    let corners = move |bounds: renderer::Rect<renderer::Pixels>| {
      let outer = renderer::size(
        bounds.size.width + inset[1] + inset[3],
        bounds.size.height + inset[0] + inset[2],
      );
      radius
        .resolve(outer)
        .inset(inset[0], inset[1], inset[2], inset[3])
        .fit(bounds.size)
    };
    if let ImageLayer::File(path, resolution) = image {
      let resolution = *resolution;
      if let Some(path) = path.clone() {
        let file = path.to_string_lossy().into_owned();
        let name: Rc<str> = file.as_str().into();
        let view = view.clone();
        let natural = std::cell::Cell::new(Natural::Unknown);
        // The tiles of the last size, which most frames draw again.
        type Tiles = (
          [f32; 2],
          [f32; 2],
          [f32; 2],
          [[f32; 2]; 2],
          [u32; 2],
          Inputs,
        );
        let laid = std::cell::RefCell::new(None::<([u32; 5], Tiles)>);
        painters.push((
          index,
          *share,
          clip,
          Rc::new(move |bounds, window: &mut renderer::Window| {
            let (bounds, clip, fixed) = areas(bounds, window);
            let area = if fixed { [0.; 4] } else { area };
            let [width, height] = [f32::from(bounds.size.width), f32::from(bounds.size.height)];
            if width <= 0. || height <= 0. {
              return;
            }
            let view = &*view;
            let mut store = view.store.borrow_mut();
            let dom = store.state(view.id);
            let (backgrounds, bitmaps, sources) = (
              &mut dom.rasters.backgrounds,
              &mut dom.rasters.bitmaps,
              &mut dom.rasters.layer_sources,
            );
            let scale = window.scale_factor();
            let key = (id, slot * LAYERS + raster);
            let modes = super::super::effects::gradient::repeat_modes(&repeat);
            let limit = super::super::raster::RASTER_MAX as f32;
            let tiles = |natural: [f32; 2]| {
              let extent = [width + area[2], height + area[3]];
              let [mut tile, mut at] = super::super::effects::gradient::tile(
                &size,
                &position,
                &units,
                extent[0],
                extent[1],
                Some(natural),
              );
              // `round` scales tiles to fit a whole number, and `space` puts whole tiles at
              // both edges with even gaps between them.
              let mut gap = [0.; 2];
              let mut repeats = [false; 2];
              for axis in 0..2 {
                let fit = extent[axis] / tile[axis];
                repeats[axis] = match modes[axis] {
                  "no-repeat" => false,
                  "round" => {
                    tile[axis] = extent[axis] / fit.round().max(1.);
                    true
                  }
                  "space" if fit.floor() >= 2. => {
                    let count = fit.floor();
                    gap[axis] = (extent[axis] - count * tile[axis]) / (count - 1.);
                    at[axis] = 0.;
                    true
                  }
                  "space" => {
                    if fit < 1. {
                      tile[axis] = 0.;
                    }
                    false
                  }
                  _ => true,
                };
              }
              let [[tile_width, tile_height], [x, y]] = [tile, at];
              // Repeated tiles group into bitmaps of at least 256 device pixels per side. This
              // bounds draw calls, and tiles in a bitmap have no seams from filtering.
              let group = |axis: usize, side: f32| {
                if repeats[axis] && gap[axis] == 0. {
                  (256. / (side * scale)).ceil().max(1.)
                } else {
                  1.
                }
              };
              let [nx, ny] = [group(0, tile_width), group(1, tile_height)];
              let cell = [tile_width * nx, tile_height * ny]
                .map(|extent| (extent * scale).ceil().clamp(1., limit) as u32);
              let source = Inputs::new(name.clone(), [nx, ny, f32::from(u8::from(pixelated))]);
              (
                [tile_width, tile_height],
                [x + area[0], y + area[1]],
                [nx, ny],
                [gap, repeats.map(f32::from)],
                cell,
                source,
              )
            };
            let layout = |natural: [f32; 2]| {
              let key = [width, height, natural[0], natural[1], scale].map(f32::to_bits);
              let mut laid = laid.borrow_mut();
              match &*laid {
                Some((old, tiles)) if *old == key => tiles.clone(),
                _ => laid.insert((key, tiles(natural))).1.clone(),
              }
            };
            let fixed = |bitmaps: &Bitmaps, image: &Arc<renderer::RenderImage>| {
              bitmaps
                .get(&file)
                .is_some_and(|bitmap| Arc::ptr_eq(bitmap, image))
            };
            let stale =
              |backgrounds: &Backgrounds, bitmaps: &Bitmaps, source: &Inputs, cell: [u32; 2]| {
                backgrounds.get(&key).is_none_or(|(old, image)| {
                  old != source
                    || !fixed(bitmaps, image)
                      && [image.size().width, image.size().height].map(|side| side as u32) != cell
                })
              };
            // An animated image loads its frame each paint.
            let animated = view.animations.borrow().contains_key(&file);
            let load_now = match natural.get() {
              Natural::Unknown => true,
              Natural::Ready(_) if animated => true,
              Natural::Ready(natural) => {
                let (.., cell, source) = layout(natural);
                stale(backgrounds, bitmaps, &source, cell)
              }
              Natural::Broken => return,
            };
            let bitmap = if load_now {
              let Some((bitmap, tree)) = load(view, bitmaps, id, &file, &path, window) else {
                return;
              };
              if let Natural::Unknown = natural.get() {
                let size = match &tree {
                  Some((tree, _)) => [tree.size().width(), tree.size().height()],
                  None => {
                    [bitmap.size().width, bitmap.size().height].map(|side| side as f32 / resolution)
                  }
                };
                natural.set(if size[0] > 0. && size[1] > 0. {
                  Natural::Ready(size)
                } else {
                  Natural::Broken
                });
              }
              Some((bitmap, tree))
            } else {
              None
            };
            let Natural::Ready(natural) = natural.get() else {
              return;
            };
            let ([tile_width, tile_height], [x, y], [nx, ny], [gap, repeats], cell, source) =
              layout(natural);
            if tile_width <= 0. || tile_height <= 0. {
              return;
            }
            let frame = (bitmap.as_ref())
              .filter(|_| animated)
              .map_or(0., |(bitmap, _)| f32::from_bits(bitmap.id as u32));
            let source = match animated {
              true => Inputs::new(
                name.clone(),
                [nx, ny, f32::from(u8::from(pixelated)), frame],
              ),
              false => source,
            };
            if let Some((bitmap, tree)) = bitmap
              && stale(backgrounds, bitmaps, &source, cell)
            {
              // Boxes with the same tiles share one grouped bitmap.
              // The frame of an animation is not in the key, so a new frame takes the place of the last one.
              let group = (nx * ny > 1.).then(|| {
                use std::hash::{Hash, Hasher};
                let [cx, cy] = cell.map(|side| side as f32);
                let hard = f32::from(u8::from(pixelated));
                let numbers = [nx, ny, cx, cy, tile_width, tile_height, scale, hard];
                let mut hasher = std::hash::DefaultHasher::new();
                Inputs::new(name.clone(), numbers).hash(&mut hasher);
                let inputs = Inputs::new(name.clone(), numbers.into_iter().chain([frame]));
                ((usize::MAX, hasher.finish() as usize), inputs)
              });
              let held = group
                .as_ref()
                .and_then(|(at, name)| backgrounds.get(at).filter(|(old, _)| old == name));
              let image = match held.map(|(_, image)| image.clone()) {
                Some(image) => image,
                None => {
                  let raster = [tile_width, tile_height]
                    .map(|extent| (extent * scale).ceil().clamp(1., limit) as u32);
                  let image = match tree {
                    Some((tree, kept)) => {
                      let size = [tree.size().width(), tree.size().height()];
                      let [w, h] = raster.map(|side| side as f32);
                      let scale = (w / size[0]).min(h / size[1]);
                      let [fw, fh] = size.map(|side| side * scale);
                      let [x, y] = [(w - fw) / 2., (h - fh) / 2.];
                      let fit = ([fw, fh], [1., 0., 0., 1., x, y]);
                      match super::super::raster::svg::render_svg(
                        &tree,
                        raster[0],
                        raster[1],
                        kept.then_some(fit),
                      ) {
                        Ok(image) => image,
                        Err(_) => return,
                      }
                    }
                    None => bitmap.clone(),
                  };
                  let image = match super::super::raster::pixmap(&image)
                    .filter(|_| nx * ny > 1.)
                    .zip(tiny_skia::Pixmap::new(cell[0], cell[1]))
                  {
                    Some((mut tile, mut pixels)) => {
                      use tiny_skia as skia;
                      let filter = match pixelated {
                        true => skia::FilterQuality::Nearest,
                        false => skia::FilterQuality::Bilinear,
                      };
                      // Scale a bitmap to its tile first, with clamped edges, so repeats don't
                      // blend the opposite edges into each other.
                      if [tile.width(), tile.height()] != raster
                        && let Some(mut scaled) = skia::Pixmap::new(raster[0], raster[1])
                        && let Some(rect) =
                          skia::Rect::from_xywh(0., 0., raster[0] as f32, raster[1] as f32)
                      {
                        scaled.fill_rect(
                          rect,
                          &skia::Paint {
                            shader: skia::Pattern::new(
                              tile.as_ref(),
                              skia::SpreadMode::Pad,
                              filter,
                              1.,
                              skia::Transform::from_scale(
                                raster[0] as f32 / tile.width() as f32,
                                raster[1] as f32 / tile.height() as f32,
                              ),
                            ),
                            ..Default::default()
                          },
                          skia::Transform::identity(),
                          None,
                        );
                        tile = scaled;
                      }
                      let [w, h] = cell.map(|side| side as f32);
                      if let Some(rect) = skia::Rect::from_xywh(0., 0., w, h) {
                        pixels.fill_rect(
                          rect,
                          &skia::Paint {
                            shader: skia::Pattern::new(
                              tile.as_ref(),
                              skia::SpreadMode::Repeat,
                              filter,
                              1.,
                              skia::Transform::from_scale(
                                w / nx / tile.width() as f32,
                                h / ny / tile.height() as f32,
                              ),
                            ),
                            ..Default::default()
                          },
                          skia::Transform::identity(),
                          None,
                        );
                      }
                      super::super::raster::render_image(&pixels, Vec::new())
                    }
                    None => image,
                  };
                  if let Some((at, name)) = group
                    && let Some((_, old)) = backgrounds.insert(at, (name, image.clone()))
                    && Arc::strong_count(&old) == 1
                  {
                    window.release_image(old);
                  }
                  image
                }
              };
              if let Some((_, old)) = backgrounds.insert(key, (source, image))
                && Arc::strong_count(&old) == 1
              {
                window.release_image(old);
              }
              sources.insert(key, bitmap);
            }
            let Some((_, image)) = backgrounds.get(&key) else {
              return;
            };
            // Calculate visible tile indices directly. Iteration from distant origins or across
            // tiny tiles can run indefinitely.
            let visible = window.content_mask().bounds.intersect(clip);
            if visible != clip {
              window.cull();
            }
            let [width, height] = [tile_width * nx, tile_height * ny];
            let [step_x, step_y] = [width + gap[0], height + gap[1]];
            let snap = |at: f32| (at * scale).round() / scale;
            let origin = [
              f32::from(bounds.origin.x) + x,
              f32::from(bounds.origin.y) + y,
            ];
            let span = |repeats: bool, start: f32, side: f32, low, high| {
              if repeats {
                let [low, high]: [f32; 2] = [f32::from(low), f32::from(high)];
                ((low - start) / side).floor() as i64..((high - start) / side).ceil() as i64
              } else {
                0..1
              }
            };
            let columns = span(
              repeats[0] > 0.,
              origin[0],
              step_x,
              visible.left(),
              visible.right(),
            );
            let rows = span(
              repeats[1] > 0.,
              origin[1],
              step_y,
              visible.top(),
              visible.bottom(),
            );
            if columns
              .end
              .saturating_sub(columns.start)
              .saturating_mul(rows.end.saturating_sub(rows.start))
              > 1 << 16
            {
              return;
            }
            let radii = corners(if canvas { bounds } else { clip });
            // Grouped tiles snap to device pixels, so they meet without seams.
            let grouped = nx * ny > 1.;
            for row in rows {
              for column in columns.clone() {
                let [left, top] = [
                  origin[0] + column as f32 * step_x,
                  origin[1] + row as f32 * step_y,
                ];
                let [left, top, right, bottom] = [left, top, left + width, top + height]
                  .map(|at| if grouped { snap(at) } else { at });
                let tile = renderer::Rect::between(
                  renderer::point(px(left), px(top)),
                  renderer::point(px(right), px(bottom)),
                );
                window.with_content(Some(natural), |window| {
                  window.draw_image(clip, tile, radii, image.clone(), pixelated);
                });
              }
            }
          }),
        ));
      }
      continue;
    }
    let ImageLayer::Text(image) = image else {
      continue;
    };
    let Some((kind, body)) = image
      .split_once('(')
      .filter(|(kind, _)| kind.ends_with("-gradient"))
      .and_then(|(kind, body)| Some((kind.to_owned(), body.strip_suffix(')')?.to_owned())))
    else {
      continue;
    };
    let view = view.clone();
    // The ramp doesn't read the position, so boxes and frames that only move the tiles keep it.
    let text: Rc<str> = [&*kind, &body, &size, &repeat].join("\0").into();
    // The gradient of the last inputs, and its ramp in `rasters.backgrounds`.
    let made = std::cell::RefCell::new(None::<(Inputs, Option<renderer::Gradient>)>);
    painters.push((
      index,
      *share,
      clip,
      Rc::new(move |bounds, window: &mut renderer::Window| {
        let (bounds, clip, fixed) = areas(bounds, window);
        let area = if fixed { [0.; 4] } else { area };
        let [width, height] = [f32::from(bounds.size.width), f32::from(bounds.size.height)];
        // A canvas layer tiles the whole canvas, also around an empty root box.
        if !canvas && (width <= 0. || height <= 0.) {
          return;
        }
        let scale = window.scale_factor();
        let within = [0., 0., width + area[2], height + area[3]];
        let inputs = Inputs::new(
          text.clone(),
          sized([width, height], &units).chain([
            units.font.zoom,
            units.root.zoom,
            within[2],
            within[3],
            scale,
          ]),
        );
        let view = &*view;
        let mut store = view.store.borrow_mut();
        let dom = store.state(view.id);
        let key = (id, slot * LAYERS + raster);
        let mut made = made.borrow_mut();
        let entry = dom.rasters.backgrounds.get(&key);
        if entry.is_none_or(|(old, _)| old != &inputs)
          || made.as_ref().is_none_or(|(old, _)| old != &inputs)
        {
          let gradients = &mut dom.rasters.gradients;
          let shared = gradients
            .iter()
            .rfind(|(old, ..)| old == &inputs)
            .map(|(_, ramp, gradient)| (ramp.clone(), *gradient));
          let found = shared.or_else(|| {
            let (ramp, gradient) = super::super::effects::gradient::gradient_ramp(
              &kind, &body, &size, &position, &repeat, units, within, scale,
            )?;
            let ramp = Arc::new(ramp);
            let next = (inputs.clone(), ramp.clone(), gradient);
            // Replace the old ramp on resize so other boxes can share the new one.
            // An animated gradient keeps at most one slot in the list.
            if let Some((_, old)) = entry.filter(|(old, _)| old != &inputs) {
              if let Some(slot) = gradients
                .iter_mut()
                .rfind(|(_, image, _)| Arc::ptr_eq(image, old))
              {
                *slot = next;
              }
            } else {
              gradients.push(next);
              if gradients.len() > 64 {
                let (_, old, _) = gradients.remove(0);
                if Arc::strong_count(&old) == 1 {
                  window.release_image(old);
                }
              }
            }
            Some((ramp, gradient))
          });
          let old = match &found {
            Some((ramp, _)) => dom
              .rasters
              .backgrounds
              .insert(key, (inputs.clone(), ramp.clone())),
            None => dom.rasters.backgrounds.remove(&key),
          };
          if let Some((_, old)) = old
            && Arc::strong_count(&old) == 1
          {
            window.release_image(old);
          }
          let at = super::super::effects::gradient::tile_repeat(
            &size, &position, &repeat, &units, within[2], within[3], None,
          )
          .0[1];
          *made = Some((
            inputs,
            found.map(|(_, mut gradient)| {
              gradient.tile.origin = point(px(at[0]), px(at[1]));
              gradient
            }),
          ));
        }
        let (Some((_, Some(gradient))), Some((_, ramp))) =
          (made.as_ref(), dom.rasters.backgrounds.get(&key))
        else {
          return;
        };
        let mut gradient = *gradient;
        gradient.tile.origin += bounds.origin + point(px(area[0]), px(area[1]));
        // The canvas has no corners, and paints all that its mask shows.
        match canvas {
          true => window.draw_gradient(
            clip,
            renderer::Radii::<renderer::Pixels>::default(),
            ramp,
            &gradient,
          ),
          // A fixed layer draws only in its box.
          false => window.draw_gradient(clip, corners(clip), ramp, &gradient),
        }
      }),
    ));
  }
  painters
}

// The cache layer of the border image of a box, plus the slot of its pseudo-element, beside the control rasters.
pub(crate) const BORDER_IMAGE: usize = usize::MAX - 63;

/// The `border-image` of a box, as a node in its padding box. `None` when the box draws its normal border: without a
/// source, or when the source file doesn't exist.
pub(crate) fn border_image(
  style: &css::properties::Style,
  units: css::value::units::Lengths,
  id: usize,
  slot: usize,
  borders: [f32; 4],
  view: &Rc<super::super::ViewState>,
) -> Option<renderer::Node> {
  let source = style
    .get(Prop::BORDER_IMAGE_SOURCE)
    .filter(|value| *value != "none")?;
  let ratio = {
    let store = view.store.borrow();
    store
      .page_state(view.id)
      .map_or(1., |state| state.pixel_ratio)
  };
  let source = css::value::image::shown(source, ratio).0;
  let (path, gradient) = match source
    .strip_prefix("url(")
    .and_then(|v| v.strip_suffix(')'))
  {
    Some(url) => {
      let store = view.store.borrow();
      let base = store
        .page_state(view.id)
        .and_then(|state| state.base.clone());
      let path = super::super::raster::image::url_file(url, base.as_ref(), &store.app.assets)
        .filter(|path| {
          path
            .to_str()
            .is_some_and(|path| path.starts_with(super::super::raster::image::DATA_PREFIX))
            || super::super::raster::image::remote(path).is_some()
            || path.is_file()
        })?;
      (path, None)
    }
    None => {
      let (kind, body) = source
        .split_once('(')
        .filter(|(kind, _)| kind.ends_with("-gradient"))?;
      (
        Default::default(),
        Some((kind.to_owned(), body.strip_suffix(')')?.to_owned())),
      )
    }
  };
  let file = path.to_string_lossy().into_owned();
  let text: Rc<str> = match &gradient {
    Some((kind, body)) => format!("{kind}\0{body}").into(),
    None => file.as_str().into(),
  };
  // The four sides of a longhand, in CSS order.
  let sides = |prop, initial: &str| -> [String; 4] {
    let parts: Vec<&str> = css::value::tokens::components(style.get(prop).unwrap_or(initial), ' ')
      .into_iter()
      .filter(|part| *part != "fill")
      .collect();
    let at = |index: usize, fallback: usize| {
      parts
        .get(index)
        .or(parts.get(fallback))
        .or(parts.first())
        .map_or(initial, |part| part)
        .to_owned()
    };
    [at(0, 0), at(1, 0), at(2, 0), at(3, 1)]
  };
  let (slices, widths, outsets) = (
    sides(Prop::BORDER_IMAGE_SLICE, "100%"),
    sides(Prop::BORDER_IMAGE_WIDTH, "1"),
    sides(Prop::BORDER_IMAGE_OUTSET, "0"),
  );
  let fill = style
    .get(Prop::BORDER_IMAGE_SLICE)
    .is_some_and(|value| value.split_whitespace().any(|part| part == "fill"));
  let mut repeat = style
    .get(Prop::BORDER_IMAGE_REPEAT)
    .unwrap_or("")
    .split_whitespace();
  let first = repeat.next().unwrap_or("stretch").to_owned();
  let modes = [first.clone(), repeat.next().map_or(first, str::to_owned)];
  let pixelated = matches!(
    style.get(Prop::IMAGE_RENDERING),
    Some("pixelated" | "crisp-edges")
  );
  // The overflow clip of the box doesn't clip its border image, as for an outline.
  let clipped = style
    .overflow()
    .into_iter()
    .flatten()
    .any(|value| value != Overflow::Visible);
  let view = view.clone();
  // The decoded file, held so that new sizes don't decode it again.
  let held = std::cell::RefCell::new(None);
  let mut node = renderer::canvas(
    |_, _| (),
    move |bounds, _, window| {
      // Numbers are multiples of the border width.
      let resolve = |value: &str, side: usize, base: f32| match value.parse::<f32>() {
        Ok(number) => number * borders[side],
        Err(_) => units.resolve(value, base).unwrap_or(0.),
      };
      let outset: [f32; 4] =
        std::array::from_fn(|side| resolve(&outsets[side], side, f32::NAN).max(0.));
      let [x, y] = [
        f32::from(bounds.left()) - borders[3] - outset[3],
        f32::from(bounds.top()) - borders[0] - outset[0],
      ];
      let [w, h] = [
        f32::from(bounds.size.width) + borders[1] + borders[3] + outset[1] + outset[3],
        f32::from(bounds.size.height) + borders[0] + borders[2] + outset[0] + outset[2],
      ];
      if w <= 0. || h <= 0. {
        return;
      }
      let scale = window.scale_factor();
      let view = &*view;
      let mut store = view.store.borrow_mut();
      let dom = store.state(view.id);
      let key = (id, BORDER_IMAGE + slot);
      let mut held = held.borrow_mut();
      // An animated image loads its frame each paint.
      let animated = gradient.is_none() && view.animations.borrow().contains_key(&file);
      if gradient.is_none() && (held.is_none() || animated) {
        *held = load(view, &mut dom.rasters.bitmaps, id, &file, &path, window).or(held.take());
      }
      // A gradient has the size of the border image area.
      let Some([nw, nh]) = (match &*held {
        _ if gradient.is_some() => Some([w, h]),
        Some((_, Some((tree, _)))) => Some([tree.size().width(), tree.size().height()]),
        Some((bitmap, None)) => {
          Some([bitmap.size().width, bitmap.size().height].map(|side| side as f32))
        }
        None => None,
      })
      .filter(|[nw, nh]| *nw > 0. && *nh > 0.) else {
        return;
      };
      // The slices in image pixels, and the widths of the border image.
      let slice: [f32; 4] = std::array::from_fn(|side| {
        let whole = if side % 2 == 0 { nh } else { nw };
        match slices[side].strip_suffix('%') {
          Some(percent) => percent.parse::<f32>().unwrap_or(0.) / 100. * whole,
          None => slices[side].parse().unwrap_or(0.),
        }
        .clamp(0., whole)
      });
      let mut width: [f32; 4] = std::array::from_fn(|side| {
        match widths[side].as_str() {
          // A gradient has no size of its own, so its slices have none either.
          "auto" if gradient.is_some() => borders[side],
          "auto" => slice[side],
          value => resolve(value, side, if side % 2 == 0 { h } else { w }),
        }
        .max(0.)
      });
      let fit = (w / (width[1] + width[3])).min(h / (width[0] + width[2]));
      if fit < 1. {
        width = width.map(|side| side * fit);
      }
      let source = [
        [0., slice[3], nw - slice[1], nw],
        [0., slice[0], nh - slice[2], nh],
      ];
      let target = [
        [x, x + width[3], x + w - width[1], x + w],
        [y, y + width[0], y + h - width[2], y + h],
      ];
      // How much each edge scales its slice. The middle scales like the top or left edge.
      let ratio =
        |side: usize| (slice[side] > 0. && width[side] > 0.).then(|| width[side] / slice[side]);
      let scales = [
        [ratio(0), ratio(0).or(ratio(2)), ratio(2)],
        [ratio(3), ratio(3).or(ratio(1)), ratio(1)],
      ];
      // For each of the nine parts, row by row: its slice and target on each axis, and the first tile, the
      // step between tiles, their count and size. Edges tile along their length, and corners stretch.
      let parts: [Option<Part>; 9] = std::array::from_fn(|part| {
        let cell = [part % 3, part / 3];
        if cell == [1, 1] && !fill {
          return None;
        }
        let axes = [0, 1].map(|axis| {
          let index = cell[axis];
          let [s0, s1, t0, t1] = [
            source[axis][index],
            source[axis][index + 1],
            target[axis][index],
            target[axis][index + 1],
          ];
          let extent = t1 - t0;
          let mode = if index == 1 {
            modes[axis].as_str()
          } else {
            "stretch"
          };
          let tile = (s1 - s0) * scales[axis][cell[1 - axis]].unwrap_or(1.);
          let tiling = if mode == "stretch" || tile <= 0.01 {
            (t0, extent, 1, extent)
          } else if mode == "round" {
            let count = (extent / tile).round().max(1.);
            (t0, extent / count, count as usize, extent / count)
          } else if mode == "space" {
            let count = (extent / tile).floor();
            let gap = (extent - count * tile) / (count + 1.);
            (t0 + gap, tile + gap, count as usize, tile)
          } else {
            // Repeated tiles center in the edge.
            let center = t0 + (extent - tile) / 2.;
            let first = center - ((center - t0) / tile).ceil() * tile;
            (first, tile, ((t1 - first) / tile).ceil() as usize, tile)
          };
          ([s0, s1, t0, t1], tiling)
        });
        axes
          .iter()
          .all(|([s0, s1, t0, t1], _)| s1 > s0 && t1 > t0)
          .then_some(axes)
      });
      let limit = super::super::raster::RASTER_MAX;
      // One image of three rows and columns has all parts. An SVG draws each part at the size of its tiles, so it
      // stays sharp at every scale. A bitmap does so for tiles that repeat, and the GPU stretches its other slices.
      let bitmap = matches!(&*held, Some((_, None)));
      let mut cells = [[0u32; 2]; 9];
      let grid = [0, 1].map(|axis| {
        let line = |index: usize| if axis == 0 { index % 3 } else { index / 3 };
        let mut sizes = [0; 3];
        // The middle gets the room that the corners leave.
        for at in [0, 2, 1] {
          let room = match at {
            1 => limit - sizes[0] - sizes[2],
            _ => limit / 3,
          };
          for (index, part) in parts
            .iter()
            .enumerate()
            .filter(|(index, _)| line(*index) == at)
          {
            let Some(part) = part else { continue };
            let ([s0, s1, t0, t1], (.., count, tile)) = part[axis];
            let mut size = (tile * scale).ceil();
            if bitmap && count == 1 && tile == t1 - t0 {
              size = size.min((s1 - s0).round());
            }
            cells[index][axis] = size.clamp(1., room as f32) as u32;
            sizes[at] = sizes[at].max(cells[index][axis]);
          }
        }
        [0, sizes[0], sizes[0] + sizes[1], sizes.iter().sum()]
      });
      let frame = (held.as_ref())
        .filter(|_| animated)
        .map_or(0., |(bitmap, _)| f32::from_bits(bitmap.id as u32));
      let inputs = match &gradient {
        Some(_) => Inputs::new(text.clone(), sized([w, h], &units).chain([scale])),
        None => {
          let cells = cells.as_flattened().iter().map(|&side| side as f32);
          Inputs::new(
            text.clone(),
            cells
              .chain(slice)
              .chain([frame, f32::from(u8::from(pixelated))]),
          )
        }
      };
      if dom
        .rasters
        .backgrounds
        .get(&key)
        .is_none_or(|(old, _)| *old != inputs)
      {
        let image = match &gradient {
          Some((kind, body)) => {
            let [rw, rh] = [w, h].map(|side| (side * scale).ceil().clamp(1., limit as f32) as u32);
            super::super::effects::gradient::gradient_svg(
              kind,
              body,
              "",
              "0% 0%",
              "no-repeat",
              units,
              w,
              h,
              [0., 0., w, h],
            )
            .and_then(|(svg, p3)| super::super::raster::svg::svg_gradient((svg, p3), rw, rh))
          }
          // Each part draws at the size of its tiles, into one image of three rows and columns, so
          // tiles show no pixels of other parts at their edges, and SVG stays sharp.
          None => (|| {
            let (bitmap, tree) = held.as_ref()?;
            let bitmap = super::super::raster::pixmap(bitmap).filter(|_| tree.is_none());
            let mut pixels = tiny_skia::Pixmap::new(grid[0][3].max(1), grid[1][3].max(1))?;
            for (index, part) in parts.iter().enumerate() {
              let Some(part) = part else { continue };
              let [cw, ch] = cells[index];
              let ([s0, s1, ..], _) = part[0];
              let ([t0, t1, ..], _) = part[1];
              let tile = match (&bitmap, tree) {
                (_, Some((tree, _))) => {
                  let [kx, ky] = [cw as f32 / (s1 - s0), ch as f32 / (t1 - t0)];
                  super::super::raster::svg::svg_pixels(
                    tree,
                    cw,
                    ch,
                    Some(([nw, nh], [kx, 0., 0., ky, -s0 * kx, -t0 * ky])),
                  )
                  .ok()
                }
                (Some(bitmap), None) => {
                  // The slice alone, so its edge pixels repeat outward.
                  let [x0, y0] = [s0, t0].map(|at| at.round() as i32);
                  let [sw, sh] = [s1 - s0, t1 - t0].map(|side| side.round().max(1.) as u32);
                  let slice = bitmap.clone_rect(tiny_skia::IntRect::from_xywh(x0, y0, sw, sh)?)?;
                  let mut tile = tiny_skia::Pixmap::new(cw, ch)?;
                  tile.fill_rect(
                    tiny_skia::Rect::from_xywh(0., 0., cw as f32, ch as f32)?,
                    &tiny_skia::Paint {
                      shader: tiny_skia::Pattern::new(
                        slice.as_ref(),
                        tiny_skia::SpreadMode::Pad,
                        if pixelated {
                          tiny_skia::FilterQuality::Nearest
                        } else {
                          tiny_skia::FilterQuality::Bilinear
                        },
                        1.,
                        tiny_skia::Transform::from_scale(
                          cw as f32 / sw as f32,
                          ch as f32 / sh as f32,
                        ),
                      ),
                      ..Default::default()
                    },
                    tiny_skia::Transform::identity(),
                    None,
                  );
                  Some(tile)
                }
                _ => None,
              };
              if let Some(tile) = tile {
                pixels.draw_pixmap(
                  grid[0][index % 3] as i32,
                  grid[1][index / 3] as i32,
                  tile.as_ref(),
                  &tiny_skia::PixmapPaint::default(),
                  tiny_skia::Transform::identity(),
                  None,
                );
              }
            }
            Some(super::super::raster::render_image(&pixels, Vec::new()))
          })(),
        };
        let old = match image {
          Some(image) => dom.rasters.backgrounds.insert(key, (inputs, image)),
          None => dom.rasters.backgrounds.remove(&key),
        };
        if let Some((_, old)) = old
          && Arc::strong_count(&old) == 1
        {
          window.release_image(old);
        }
      }
      let Some((_, image)) = dom.rasters.backgrounds.get(&key) else {
        return;
      };
      let image = image.clone();
      drop((held, store));
      let atlas = gradient.is_none();
      let view = window.content_mask().bounds;
      // The tiles of an axis that reach into the window. Only parts with very many tiles draw only these.
      let shown = |start: f32,
                   step: f32,
                   count: usize,
                   size: f32,
                   low: renderer::Pixels,
                   high: renderer::Pixels| {
        if count <= 1 || step <= 0. {
          return 0..count;
        }
        let first = ((f32::from(low) - start - size) / step).ceil().max(0.) as usize;
        let last = ((f32::from(high) - start) / step).floor().max(-1.) as usize + 1;
        first.min(count)..last.min(count)
      };
      for (index, part) in parts.iter().enumerate() {
        let Some(part) = part else {
          continue;
        };
        let [
          (from, (left, step_x, columns, tile_w)),
          (to, (top, step_y, rows, tile_h)),
        ] = *part;
        let (mut columns, mut rows) = (0..columns, 0..rows);
        if columns.len().saturating_mul(rows.len()) > 1 << 14 {
          columns = shown(left, step_x, columns.end, tile_w, view.left(), view.right());
          rows = shown(top, step_y, rows.end, tile_h, view.top(), view.bottom());
          window.paint_volatile();
        }
        // The part in the pixels of the image, and the size of the whole image in the same units.
        let ([u0, u1, v0, v1], whole) = if atlas {
          let [x0, y0] = [grid[0][index % 3], grid[1][index / 3]].map(|at| at as f32);
          let size = [image.size().width, image.size().height].map(|side| side as f32);
          (
            [
              x0,
              x0 + cells[index][0] as f32,
              y0,
              y0 + cells[index][1] as f32,
            ],
            size,
          )
        } else {
          ([from[0], from[1], to[0], to[1]], [nw, nh])
        };
        // Too many tiles in the window, as tiles under a transform can be, draw as one stretched part.
        if columns.len().saturating_mul(rows.len()) > 1 << 14 {
          let [kx, ky] = [(from[3] - from[2]) / (u1 - u0), (to[3] - to[2]) / (v1 - v0)];
          window.draw_image(
            renderer::Rect::between(
              renderer::point(px(from[2]), px(to[2])),
              renderer::point(px(from[3]), px(to[3])),
            ),
            renderer::Rect::new(
              renderer::point(px(from[2] - u0 * kx), px(to[2] - v0 * ky)),
              renderer::size(px(whole[0] * kx), px(whole[1] * ky)),
            ),
            renderer::Radii::default(),
            image.clone(),
            pixelated,
          );
          continue;
        }
        let [kx, ky] = [tile_w / (u1 - u0), tile_h / (v1 - v0)];
        for j in rows {
          for i in columns.clone() {
            let [tx, ty] = [left + i as f32 * step_x, top + j as f32 * step_y];
            let clip = renderer::Rect::between(
              renderer::point(px(tx.max(from[2])), px(ty.max(to[2]))),
              renderer::point(px((tx + tile_w).min(from[3])), px((ty + tile_h).min(to[3]))),
            );
            let whole = renderer::Rect::new(
              renderer::point(px(tx - u0 * kx), px(ty - v0 * ky)),
              renderer::size(px(whole[0] * kx), px(whole[1] * ky)),
            );
            window.draw_image(
              clip,
              whole,
              renderer::Radii::default(),
              image.clone(),
              pixelated,
            );
          }
        }
      }
    },
  )
  .absolute()
  .top_0()
  .left_0()
  .size_full();
  if clipped {
    node.style().escape = renderer::Escape::OUTLINE;
  }
  Some(node)
}
