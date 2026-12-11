use super::super::Build;
use super::super::query::text_indent;
use super::cx::{Cx, Frame};
use crate::css;
use crate::css::properties::Prop;
use crate::render::paint::background::{self, Natural};
use crate::style::{self};
use renderer::{Color, SharedString, px, relative};
use std::rc::Rc;

/// Builds the marker of a list item.
#[inline(never)]
pub(super) fn list_marker(cx: &Cx<'_>, fr: &Frame, mut el: renderer::Node) -> renderer::Node {
  let Cx {
    reader,
    id,
    node,
    style,
    units,
    parsed,
    containing,
    rtl,
    ..
  } = *cx;
  let Build {
    doc,
    styles,
    text,
    pixel_ratio,
    view,
    ..
  } = *reader;
  // Marker metrics round at the pixels of lines.
  let pixel_ratio = renderer::line_ratio(pixel_ratio);
  let Frame {
    padding, borders, ..
  } = *fr;
  let marker_style = styles
    .extras(id)
    .text
    .as_ref()
    .and_then(|pseudos| pseudos[0].as_ref());
  let content = marker_style
    .and_then(|marker| marker.get(Prop::CONTENT))
    .filter(|value| *value != "normal");
  // An image of `list-style-image` that doesn't load gives the marker of `list-style-type`.
  let image = style
    .get(Prop::LIST_STYLE_IMAGE)
    .filter(|value| *value != "none" && content.is_none() && style.list_item())
    .map(|value| (value, background::natural_size(view, id, value)))
    .filter(|(_, natural)| *natural != Some(Natural::Broken));
  if style.list_item()
    && content.is_none_or(|value| value != "none")
    && let Some(kind) = Some(style.get(Prop::LIST_STYLE_TYPE).unwrap_or("disc"))
      .filter(|kind| *kind != "none" || content.is_some() || image.is_some())
  {
    let (marker, custom) = words(reader, id, kind, content, rtl);
    let inside = style
      .get(Prop::LIST_STYLE_POSITION)
      .is_some_and(|value| value == "inside");
    let (indent, percent) = text_indent(style, &units);
    let indent = indent + percent * containing[0];
    let face = text.face(&style::font(marker_style.unwrap_or(style)));
    let size = marker_style
      .and_then(|marker| marker.get(Prop::FONT_SIZE))
      .and_then(|value| units.resolve(value, units.font.em))
      .unwrap_or(units.font.em);
    let metrics = text
      .line_metrics(face, px(size * pixel_ratio))
      .map(f32::from);
    let line = match marker_style.map(|marker| style::line_height(marker, units.font.zoom)) {
      Some(style::LineHeight::Fixed(line)) => line,
      Some(style::LineHeight::Scale(scale)) => scale * size,
      Some(style::LineHeight::Normal) => metrics.iter().sum::<f32>() / pixel_ratio,
      None => units.font.lh,
    };
    let mut top = padding[0];
    // Like Chrome, an inside marker before a block is in a line of its own.
    let alone = crate::render::layout::size::inside_marker(styles, id)
      && cx
        .flat
        .iter()
        .enumerate()
        .find(|&(_, &child)| {
          cx.content(child)
            && !cx.floated(child)
            && !crate::render::inline::makes_no_line(doc, styles, child)
        })
        .is_some_and(|(index, &child)| {
          !cx.inline_level(child)
            && !cx.cuts.iter().any(|&(cut, from, to)| {
              from <= index && super::super::margin::edge(reader, cut, 3)
                || to <= index && super::super::margin::edge(reader, cut, 1)
            })
        });
    // The marker starts the first line, so the content of that line starts after its width.
    let start = |mut el: renderer::Node, width: f32| {
      if alone {
        return el;
      }
      if cx.all_inline && cx.inline_text().is_none() {
        return el.child(renderer::node().w(px(width)).flex_shrink_0());
      }
      el.text_style()
        .set_text_indent(px(indent + width))
        .set_text_indent_percent(0.);
      el
    };
    let imaged = image.is_some() || content.is_some_and(css::value::image::holds_image);
    if !inside && marker_style.is_some() && !imaged {
      let own = text.face(&parsed.face);
      let rise = f32::from(text.baseline(face, px(size), px(line), pixel_ratio))
        - f32::from(text.baseline(own, px(units.font.em), px(units.font.lh), pixel_ratio));
      if rise > 0. {
        el = el.pt(px(padding[0] + rise));
      } else {
        top -= rise;
      }
    }
    let marker_box = if imaged {
      reader.inputs().naturals();
      let mut row = renderer::node().flex().flex_row();
      row.style().align_items = Some(renderer::AlignItems::Baseline);
      let [mut tall, mut width] = [0.; 2];
      let mut words = String::new();
      if image.is_none() {
        // The text sits on a strut of the marker font, like the text of a line.
        tall = f32::from(text.baseline(face, px(size), px(line), pixel_ratio));
        row = row.child(
          renderer::node()
            .w(px(0.))
            .h(px(tall))
            .mb(px(line - tall))
            .flex_shrink_0()
            .baseline(renderer::Baseline::Bottom),
        );
      }
      let run = |words: &str| style::text_run(marker_style.unwrap_or(style), &units, words.len());
      let parts = match content {
        Some(content) => css::value::tokens::components(content, ' '),
        None => image.iter().map(|(image, _)| *image).collect(),
      };
      for (index, part) in parts.into_iter().enumerate() {
        if !css::value::image::is_image(part) {
          if let Ok(string) = cssparser::Parser::new(part).expect_string() {
            words.push_str(string);
          }
          continue;
        }
        if !words.is_empty() {
          width += f32::from(text.shape_line(&words, px(size), &run(&words)).line.width);
          row = row.child(SharedString::from(std::mem::take(&mut words)));
        }
        // Like Chrome, an image of `list-style-image` without a natural size is a square of half the ascent.
        let [w, h] = match image.map_or_else(
          || background::natural_size(view, id, part),
          |(_, natural)| natural,
        ) {
          Some(Natural::Ready(size)) => size,
          None if image.is_some() => [metrics[0] / pixel_ratio / 2.; 2],
          _ => [0.; 2],
        };
        let slot = background::CONTENT_SLOT + 32 + index.min(15);
        row = row.child(
          background::image_box(view, marker_style.unwrap_or(style), units, id, slot, part)
            .w(px(w))
            .h(px(h))
            .baseline(renderer::Baseline::Bottom),
        );
        (tall, width) = (tall.max(h), width + w);
      }
      if !words.is_empty() {
        width += f32::from(text.shape_line(&words, px(size), &run(&words)).line.width);
        row = row.child(SharedString::from(words));
      }
      let base = f32::from(text.baseline(
        text.face(&parsed.face),
        px(units.font.em),
        px(units.font.lh),
        pixel_ratio,
      ));
      // Like Chrome, the first line grows for a taller marker, and an image of `list-style-image` is 7px from the text.
      let grow = (tall - base).max(0.);
      if grow > 0. {
        el = el.pt(px(padding[0] + grow));
      }
      let gap = if image.is_some() { 7. } else { 0. };
      let row = row.absolute().top(px(padding[0] + grow + base - tall));
      if inside {
        el = start(el, width + gap);
      }
      match (inside, rtl) {
        (true, true) => row.right(px(padding[1] + indent)),
        (true, false) => row.left(px(padding[3] + indent)),
        (false, true) => row.left(relative(1.)).ml(px(gap)),
        (false, false) => row.right(relative(1.)).mr(px(gap)),
      }
    } else if content.is_none() && kind.starts_with("disclosure-") {
      let ink = marker_style
        .unwrap_or(style)
        .get(Prop::COLOR)
        .and_then(css::value::color::color)
        .map_or(0, |(ink, _)| ink);
      let marker = disclosure(
        reader,
        face,
        [size, line],
        units.font.zoom,
        ink,
        kind == "disclosure-open",
        rtl,
        id,
      );
      if inside {
        marker
      } else {
        let marker = marker.absolute().top(px(top));
        match rtl {
          true => marker.left(relative(1.)),
          false => marker.right(relative(1.)),
        }
      }
    } else if inside && !(content.is_none() && matches!(kind, "disc" | "circle" | "square")) {
      // The affixes of a counter style are all of its text.
      let marker = match rtl {
        _ if marker.ends_with(' ') || custom => marker,
        true => format!(" {marker}"),
        false => marker + " ",
      };
      let run = style::text_run(marker_style.unwrap_or(style), &units, marker.len());
      let width = f32::from(text.shape_line(&marker, px(size), &run).line.width);
      el = start(el, width);
      let marker = renderer::node()
        .absolute()
        .top(px(top))
        .whitespace_nowrap()
        .child(marker);
      match rtl {
        true => marker.right(px(padding[1] + indent)),
        false => marker.left(px(padding[3] + indent)),
      }
    } else if content.is_none() && matches!(kind, "disc" | "circle" | "square") {
      let color = marker_style
        .unwrap_or(style)
        .get(Prop::COLOR)
        .and_then(css::value::color::paint)
        .unwrap_or(Color::hex(0x000000ff));
      let [ascent, descent, _] = metrics;
      let offset = (ascent * 2. / 3.).floor();
      let leading = ((line * pixel_ratio - ascent - descent) / 2.).floor();
      let side = ((offset + 1.) / 2.).floor() / pixel_ratio;
      // Like Chrome, an inside symbol takes its size, a device pixel and 1em before the text.
      if inside {
        el = start(el, side + 1. / pixel_ratio + size);
      }
      let start = if inside {
        indent
      } else {
        -(offset + 7.) / pixel_ratio
      };
      let dot = renderer::node().absolute();
      let dot = match rtl {
        true => dot.right(px(padding[1] + start)),
        false => dot.left(px(padding[3] + start)),
      }
      .top(px(
        top + (leading + (3. * (ascent - offset) / 2.).floor()) / pixel_ratio,
      ))
      .size(px(side));
      match kind {
        "disc" => dot.rounded_full().bg(color),
        "circle" => dot
          .rounded_full()
          .border(px(1. / pixel_ratio))
          .border_color(color),
        _ => dot.bg(color),
      }
    } else {
      // Like Chrome, a counter marker ends with a space, and strings and `、` end as they are.
      let space = if content.is_some()
        || marker.ends_with(['、', '፦', ' '])
        || kind.starts_with(['"', '\''])
        || custom
      {
        0.
      } else {
        text
          .advance(face, px(size), ' ')
          .map_or(size / 4., f32::from)
      };
      let marker = renderer::node()
        .absolute()
        .top(px(top))
        .whitespace_nowrap()
        .child(marker);
      match rtl {
        true => marker.left(relative(1.)).pl(px(space)),
        false => marker.right(relative(1.)).pr(px(space)),
      }
    };
    let marker_box = dress(marker_box, marker_style, size, line);
    if alone {
      return el.child(
        renderer::node()
          .w_full()
          .h(px(line))
          .flex_shrink_0()
          .child(marker_box),
      );
    }
    // Like Chrome, an empty item keeps the line of its marker.
    if node.children.iter().all(|&child| {
      doc.nodes[child].tag == "#text" && doc.nodes[child].text.trim_ascii().is_empty()
    }) && style.get(Prop::HEIGHT).is_none_or(|v| v == "auto")
      && style.get(Prop::MIN_HEIGHT).is_none_or(|v| v == "auto")
    {
      let edges = padding[0] + padding[2] + borders[0] + borders[2];
      el = el.min_h(px(line.max(units.font.lh) + edges));
    }
    el = el.child(marker_box);
  }
  el
}

// Gives a marker box the font and color of `::marker`.
fn dress(
  mut marker_box: renderer::Node,
  marker_style: Option<&css::properties::Style>,
  size: f32,
  line: f32,
) -> renderer::Node {
  if let Some(marker) = marker_style {
    let face = style::font(marker);
    marker_box = marker_box
      .font_family(face.family)
      .font_weight(face.weight)
      .text_size(px(size))
      .line_height(px(line));
    marker_box
      .text_style()
      .set_font_style(face.style)
      .set_font_synthesis(face.synthesis);
    if let Some(ink) = marker.get(Prop::COLOR).and_then(css::value::color::color) {
      marker_box = marker_box.text_color(css::value::color::rgba(ink));
    }
  }
  // Like Chrome's `::marker`, numbers take tabular widths.
  marker_box
    .text_style()
    .set_font_features(Rc::from([("tnum".to_owned(), 1)]));
  marker_box
}

/// Builds the marker of an inline list item: an atom at the start of its text. Like Chrome, it is inside the box
/// for each `list-style-position`. An image marker shows its `list-style-type`.
pub(super) fn inline_marker(reader: &Build<'_>, id: usize) -> renderer::Child {
  let Build {
    styles,
    text,
    pixel_ratio,
    ..
  } = *reader;
  let pixel_ratio = renderer::line_ratio(pixel_ratio);
  let (style, units) = (&*styles.values[id], styles.lengths[id]);
  let marker_style = (styles.extras(id).text.as_ref()).and_then(|pseudos| pseudos[0].as_ref());
  let content = marker_style
    .and_then(|marker| marker.get(Prop::CONTENT))
    .filter(|value| *value != "normal");
  let kind = style.get(Prop::LIST_STYLE_TYPE).unwrap_or("disc");
  if content.is_some_and(|value| value == "none") || kind == "none" && content.is_none() {
    return renderer::node().into();
  }
  let rtl = style.get(Prop::DIRECTION) == Some("rtl");
  let (marker, custom) = words(reader, id, kind, content, rtl);
  let face = text.face(&style::font(marker_style.unwrap_or(style)));
  let size = marker_style
    .and_then(|marker| marker.get(Prop::FONT_SIZE))
    .and_then(|value| units.resolve(value, units.font.em))
    .unwrap_or(units.font.em);
  let [ascent, descent, _] = text
    .line_metrics(face, px(size * pixel_ratio))
    .map(f32::from);
  let line = match marker_style.map(|marker| style::line_height(marker, units.font.zoom)) {
    Some(style::LineHeight::Fixed(line)) => line,
    Some(style::LineHeight::Scale(scale)) => scale * size,
    Some(style::LineHeight::Normal) => (ascent + descent) / pixel_ratio,
    None => units.font.lh,
  };
  let symbol = content.is_none() && matches!(kind, "disc" | "circle" | "square");
  let marker_box = if content.is_none() && kind.starts_with("disclosure-") {
    let ink = (marker_style.unwrap_or(style).get(Prop::COLOR))
      .and_then(css::value::color::color)
      .map_or(0, |(ink, _)| ink);
    disclosure(
      reader,
      face,
      [size, line],
      units.font.zoom,
      ink,
      kind == "disclosure-open",
      rtl,
      id,
    )
  } else if symbol {
    let color = (marker_style.unwrap_or(style).get(Prop::COLOR))
      .and_then(css::value::color::paint)
      .unwrap_or(Color::hex(0x000000ff));
    let offset = (ascent * 2. / 3.).floor();
    let leading = ((line * pixel_ratio - ascent - descent) / 2.).floor();
    let side = ((offset + 1.) / 2.).floor() / pixel_ratio;
    let dot = renderer::node()
      .absolute()
      .top(px(
        (leading + (3. * (ascent - offset) / 2.).floor()) / pixel_ratio,
      ))
      .size(px(side));
    let dot = match rtl {
      true => dot.right(px(0.)),
      false => dot.left_0(),
    };
    let dot = match kind {
      "disc" => dot.rounded_full().bg(color),
      "circle" => dot
        .rounded_full()
        .border(px(1. / pixel_ratio))
        .border_color(color),
      _ => dot.bg(color),
    };
    // Like Chrome, an inside symbol takes its size, a device pixel and 1em before the text.
    let above = (leading + ascent) / pixel_ratio;
    renderer::node()
      .flex_shrink_0()
      .w(px(side + 1. / pixel_ratio + size))
      .h(px(above))
      .mb(px(line - above))
      .baseline(renderer::Baseline::Bottom)
      .child(dot)
  } else {
    let marker = match rtl {
      _ if marker.ends_with(' ') || custom || content.is_some() => marker,
      true => format!(" {marker}"),
      false => marker + " ",
    };
    renderer::node()
      .whitespace_nowrap()
      .baseline(renderer::Baseline::Last)
      .child(marker)
  };
  dress(marker_box, Some(marker_style.unwrap_or(style)), size, line).into()
}

/// The text of the marker of list item `id`, and whether a counter style gives it.
fn words(
  reader: &Build<'_>,
  id: usize,
  kind: &str,
  content: Option<&str>,
  rtl: bool,
) -> (String, bool) {
  let Build {
    doc,
    styles,
    siblings,
    ..
  } = *reader;
  let node = &doc.nodes[id];
  let counter_styles = styles.counter_styles.of(doc, id);
  let list = node.parent.map(|parent| &doc.nodes[parent]);
  let items = node.parent.map(|parent| {
    siblings
      .borrow_mut()
      .entry(parent)
      .or_insert_with(|| {
        let items = doc.nodes[parent]
          .children
          .iter()
          .copied()
          .filter(|&child| styles.values[child].list_item());
        Rc::new(
          items
            .enumerate()
            .map(|(index, item)| (item, index))
            .collect(),
        )
      })
      .clone()
  });
  let position = items
    .as_ref()
    .and_then(|items| items.get(&id).copied())
    .unwrap_or(0) as i64;
  let count = items.as_ref().map_or(1, |items| items.len()) as i64;
  let start = list
    .and_then(|list| list.attrs.get("start"))
    .and_then(|value| value.parse::<i64>().ok());
  let number = node
    .attrs
    .get("value")
    .and_then(|value| value.parse::<i64>().ok())
    .unwrap_or(
      if list.is_some_and(|list| list.attrs.contains_key("reversed")) {
        start.unwrap_or(count) - position
      } else {
        start.unwrap_or(1) + position
      },
    );
  let number = styles.list_items.get(&id).copied().unwrap_or(number);
  let custom =
    content.is_none() && (counter_styles.contains_key(kind) || kind.starts_with("symbols("));
  let marker = match kind {
    _ if custom => {
      let (text, affixes) = css::value::counter::counter(counter_styles, kind, number);
      let [prefix, suffix] = affixes.unwrap_or_default();
      prefix + &text + &suffix
    }
    "disc" | "circle" | "square" | "disclosure-closed" | "disclosure-open" => {
      css::value::counter::counter_text(kind, number)
    }
    other if other.starts_with(['"', '\'']) => other.trim_matches(['"', '\'']).to_owned(),
    _ => {
      let number = css::value::counter::counter_text(kind, number);
      let suffix = css::value::counter::suffix(kind).trim_end();
      match rtl && suffix == "." {
        true => format!(".{number}"),
        false => number + suffix,
      }
    }
  };
  let marker = content.map_or(marker, |content| {
    let mut text = String::new();
    // The cascade writes the counters of the content as strings.
    for part in css::value::tokens::components(content, ' ') {
      let mut input = cssparser::Parser::new(part);
      if let Ok(string) = input.expect_string() {
        text.push_str(string);
      }
    }
    text
  });
  (marker, custom)
}

/// The triangle of a `disclosure-open` or `disclosure-closed` marker and the space after it, in a line of `size`
/// and `line` height.
#[allow(clippy::too_many_arguments)]
pub(super) fn disclosure(
  reader: &Build<'_>,
  face: renderer::FontId,
  [size, line]: [f32; 2],
  zoom: f32,
  ink: u32,
  open: bool,
  rtl: bool,
  id: usize,
) -> renderer::Node {
  let (text, pixel_ratio) = (reader.text, renderer::line_ratio(reader.pixel_ratio));
  let [ascent, descent, _] = text
    .line_metrics(face, px(size * pixel_ratio))
    .map(f32::from);
  let side = (ascent * 2. / 3.).floor();
  let leading = ((line * pixel_ratio - ascent - descent) / 2.).floor();
  let space = text
    .advance(face, px(size), ' ')
    .map_or(size / 4., f32::from);
  let look = crate::render::paint::control::Look {
    zoom,
    control: crate::render::paint::control::Control::Disclosure,
    checked: open,
    ink,
    ..Default::default()
  };
  let triangle = renderer::node().absolute();
  let triangle = match rtl {
    true => triangle.right(px(0.)),
    false => triangle.left_0(),
  }
  .top(px((leading + ascent - side) / pixel_ratio))
  .size(px(side / pixel_ratio))
  .child(crate::render::paint::control::layer(
    id,
    look,
    reader.view.clone(),
  ));
  let above = (leading + ascent) / pixel_ratio;
  renderer::node()
    .flex_shrink_0()
    .w(px(side / pixel_ratio + space))
    .h(px(above))
    .mb(px(line - above))
    .baseline(renderer::Baseline::Bottom)
    .child(triangle)
}
