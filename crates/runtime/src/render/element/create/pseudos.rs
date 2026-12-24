use super::super::margin::float_side;
use super::super::query::static_mark;
use super::super::{Build, element};
use super::cx::{Carry, Cx, Frame};
use crate::css;
use crate::css::properties::{Display, Position, Prop};
use crate::style::{self};
use renderer::{SharedString, px, relative};

/// Places the boxes of `::before` and `::after`, which their hidden nodes build like other elements: in the box,
/// its lines or its items. The text of the box places the ones that are a part of it.
pub(super) fn pseudo_elements(
  cx: &Cx<'_>,
  fr: &Frame,
  mut el: renderer::Node,
  carry: &mut Carry,
  own: Option<[f32; 2]>,
) -> renderer::Node {
  let Cx {
    reader,
    build,
    id,
    node,
    display,
    parsed,
    flow,
    all_inline,
    flexbox,
    editable,
    ..
  } = *cx;
  let Build {
    doc, styles, view, ..
  } = *reader;
  let container = own.unwrap_or(cx.container);
  let content = fr.content_box(cx);
  for index in 0..2 {
    let Some(pseudo_id) = doc.pseudo(id, index) else {
      continue;
    };
    let pseudo = &styles.values[pseudo_id];
    // The text holds an inline pseudo-element: plain text as runs, a box as an atom.
    let held = cx.inline_text().or_else(|| cx.edge_text(index));
    let merged = !editable
      && !matches!(node.tag.as_str(), "svg" | "canvas" | "iframe" | "terminal")
      && held.as_ref().is_some_and(|data| {
        data.pseudos[index] || data.floats.iter().any(|&(float, _)| float == pseudo_id)
      });
    if merged {
      continue;
    }
    let own_display = pseudo.display().unwrap_or(Display::Inline);
    let absolute = pseudo.position().is_some_and(Position::is_absolute);
    let floated = float_side(pseudo).is_some() && !absolute && !flexbox && !display.is_grid();
    let own_line = !absolute
      && !floated
      && !own_display.is_inline()
      && (all_inline || display == Display::Inline);
    let positioned = match pseudo.position() {
      Some(Position::Absolute) => parsed.made.absolute,
      Some(Position::Fixed) => parsed.made.fixed,
      _ => false,
    };
    let containing = match positioned {
      true => [
        content[0] + fr.padding[1] + fr.padding[3],
        content[1] + fr.padding[0] + fr.padding[2],
      ],
      false => content,
    };
    if !matches!(
      own_display,
      Display::Inline | Display::None | Display::Contents
    ) {
      carry
        .pseudo_origin
        .get_or_insert_with(|| view.pseudo_origin(id));
    }
    let child = element(build, pseudo_id, containing, container);
    // Like an out-of-flow child, an `::after` at its static place in the last line follows a placeholder there.
    if index == 1
      && crate::render::inline::static_after(styles, id)
      && flow
      && !flexbox
      && !display.is_grid()
      && !node.children.is_empty()
      && cx.inline_text().is_none()
    {
      let mut placeholder = static_mark(pseudo_id, false).flex_shrink_0();
      placeholder.style().align_self = Some(renderer::AlignItems::FlexStart);
      carry.static_anchor = Some(placeholder);
    }
    // A block pseudo-element in a line of text takes a line of its own.
    let child: renderer::Child = match own_line {
      true => renderer::node()
        .w_full()
        .flex()
        .flex_col()
        .child(child)
        .into(),
      false => child,
    };
    let grid_item = !absolute && display.is_grid() && !build.place.grid_parent;
    // Children with an `order` are sorted, so an ordered pseudo-element only moves to the far end.
    let order = pseudo
      .get(Prop::ORDER)
      .filter(|_| flexbox || build.place.grid_parent)
      .and_then(|value| value.parse::<i32>().ok())
      .unwrap_or(0);
    // A float in a line comes before the line.
    let column = !all_inline && display != Display::Inline && !flexbox;
    let order = if floated && !column { i32::MIN } else { order };
    if grid_item || (flexbox || build.place.grid_parent) && !absolute {
      let base = content[0];
      let margin = styles.lengths[pseudo_id].edges(pseudo, css::properties::MARGIN, base);
      carry.items[index] = Some((order, child, margin));
    } else if flow
      && !all_inline
      && display != Display::Inline
      && !absolute
      && own_display.is_inline()
      && !floated
      && !node.children.is_empty()
      && !editable
      && !matches!(node.tag.as_str(), "svg" | "canvas" | "iframe" | "terminal")
      && cx.inline_text().is_none()
    {
      carry.lines[index] = Some(child);
    } else if index == 0 && order <= 0 || index == 1 && order < 0 {
      if std::mem::take(&mut carry.strut_due) {
        el = el.child(cx.strut());
      }
      el = el.child(child);
    } else {
      carry.after.push((order, child));
    }
  }
  el
}

/// The generated content of the box of a `::before` or `::after`: its text, its images, or an inside disclosure
/// marker and its text.
pub(super) fn generated(cx: &Cx<'_>, fr: &Frame, mut el: renderer::Node) -> renderer::Node {
  let Cx {
    reader,
    id,
    node,
    style: pseudo,
    units,
    parsed,
    display: own,
    rtl,
    ..
  } = *cx;
  let Build {
    doc,
    text,
    pixel_ratio,
    view,
    ..
  } = *reader;
  let element = node.parent.unwrap_or_default();
  let content = pseudo.get(Prop::CONTENT).unwrap_or_default();
  let imaged = css::value::image::holds_image(content);
  let words = match imaged {
    true => String::new(),
    false => style::pseudo_content(doc, element, pseudo, content),
  };
  let face = &parsed.face;
  let absolute = pseudo.position().is_some_and(Position::is_absolute);
  let floated = float_side(pseudo).is_some();
  // Images of the content sit in a line with its text, at their natural size. A gradient has none, so it takes
  // the size of the box, or 0 on an axis where the box shrinks to fit.
  let images = imaged.then(|| {
    let font = text.face(face);
    let em = px(units.font.em);
    let [ascent, descent, _] = text.line_metrics(font, em * pixel_ratio).map(f32::from);
    let line = match own {
      Display::Inline => (ascent + descent) / pixel_ratio,
      _ => units.font.lh,
    };
    let above = f32::from(text.baseline(font, em, px(line), pixel_ratio));
    let mut row = renderer::node().flex().flex_row().child(
      renderer::node()
        .w(px(0.))
        .h(px(above))
        .mb(px(line - above))
        .flex_shrink_0()
        .baseline(renderer::Baseline::Bottom),
    );
    row.style().align_items = Some(renderer::AlignItems::Baseline);
    let size = el.style_ref().size;
    let fill = [
      match size.width {
        renderer::Length::Px(width) => px(f32::from(width) - fr.extra[0]).into(),
        _ if !own.is_inline() && !absolute && !floated => relative(1.),
        _ => px(0.).into(),
      },
      match size.height {
        renderer::Length::Px(height) => px(f32::from(height) - fr.extra[1]).into(),
        _ => px(0.).into(),
      },
    ];
    let mut words = String::new();
    let mut count = 0;
    // The text after `/` is for assistive tools only.
    let shown = css::value::tokens::components(content, '/');
    for part in css::value::tokens::components(shown.first().copied().unwrap_or_default(), ' ') {
      if !css::value::image::is_image(part) {
        words.push_str(&style::pseudo_content(doc, element, pseudo, part));
        continue;
      }
      let natural = crate::render::paint::background::natural_size(view, id, part);
      let [width, height] = match natural {
        Some(crate::render::paint::background::Natural::Ready(size)) => {
          size.map(|side| px(side).into())
        }
        None => fill,
        _ => continue,
      };
      if !words.is_empty() {
        row = row.child(SharedString::from(std::mem::take(&mut words)));
      }
      let slot = crate::render::paint::background::CONTENT_SLOT + 48 + count.min(15);
      count += 1;
      let mut image =
        crate::render::paint::background::image_box(view, pseudo, units, id, slot, part)
          .w(width)
          .h(height)
          .baseline(renderer::Baseline::Bottom);
      // Like Chrome, a gradient in a block one starts at its top, not on the baseline.
      if natural.is_none() && !own.is_inline() {
        image.style().align_self = Some(renderer::AlignItems::FlexStart);
      }
      row = row.child(image);
    }
    if !words.is_empty() {
      row = row.child(SharedString::from(words));
    }
    reader.inputs().naturals();
    row
  });
  // An inside disclosure marker starts the line of a list item, as for a `<summary>`.
  let images = images.or_else(|| {
    let kind = pseudo
      .get(Prop::LIST_STYLE_TYPE)
      .filter(|kind| kind.starts_with("disclosure-"))
      .filter(|_| pseudo.list_item() && !words.is_empty())
      .filter(|_| pseudo.get(Prop::LIST_STYLE_POSITION) == Some("inside"))?;
    let ink = pseudo
      .get(Prop::COLOR)
      .and_then(css::value::color::color)
      .map_or(0, |(ink, _)| ink);
    let marker = super::marker::disclosure(
      reader,
      text.face(face),
      [units.font.em, units.font.lh],
      units.font.zoom,
      ink,
      kind == "disclosure-open",
      rtl,
      id,
    );
    let mut row = renderer::node().flex().flex_row().child(marker);
    row.style().align_items = Some(renderer::AlignItems::Baseline);
    Some(row.child(SharedString::from(words.clone())))
  });
  let blank = words.trim_ascii().is_empty() && images.is_none();
  let collapsed = blank
    && !own.is_inline()
    && pseudo
      .get(Prop::WHITE_SPACE)
      .is_none_or(|value| !matches!(value, "pre" | "pre-wrap" | "pre-line" | "break-spaces"));
  if pseudo
    .get(Prop::WHITE_SPACE)
    .is_some_and(|value| value == "pre" || value.ends_with("nowrap"))
  {
    el = el.whitespace_nowrap().flex_nowrap();
    if pseudo.get(Prop::TEXT_OVERFLOW) == Some("ellipsis")
      && !own.is_flex()
      && !own.is_grid()
      && el.style_ref().overflow.x != renderer::Overflow::Visible
    {
      el.text_style().set_text_overflow(Some("…".into()));
    }
  } else if pseudo.contains(Prop::WHITE_SPACE) {
    el.text_style()
      .set_white_space(renderer::WhiteSpace::Normal);
  }
  el = match (pseudo.get(Prop::TEXT_ALIGN), rtl) {
    (Some("center" | "-webkit-center"), _) => el.text_center(),
    (Some("right" | "-webkit-right") | Some("end"), false)
    | (Some("start" | "justify") | None, true) => el.text_right(),
    _ => el,
  };
  match images {
    Some(row) => el.child(row),
    // Plain text is the text of the box, like a paragraph.
    None if !words.is_empty() && !collapsed && el.kids().is_empty() => {
      el.adopt(renderer::text(words, None))
    }
    None if !words.is_empty() && !collapsed => el.child(SharedString::from(words)),
    None => el,
  }
}

/// The hooks of the box of a `::before` or `::after`: its place for `getComputedStyle()`, and the keyed layer of an
/// opacity animation.
pub(super) fn hooks(cx: &Cx<'_>, mut el: renderer::Node) -> renderer::Node {
  let Cx {
    reader,
    id,
    node,
    style,
    display,
    ..
  } = *cx;
  let Build {
    doc,
    styles,
    view,
    info,
    ..
  } = *reader;
  let element = node.parent.unwrap_or_default();
  let pseudo = doc.pseudo_index(id);
  // An opacity animation keeps one keyed layer, so its frames only patch the layer's opacity.
  if info[element].flags & crate::render::layout::cull::COMPOSITED_PSEUDO != 0 {
    el = el.hooks(crate::render::paint::Effected {
      effect: renderer::PaintEffect {
        opacity: crate::render::effects::opacity(style),
        key: Some(crate::render::effects::pseudo_key(element, pseudo)),
        ..Default::default()
      },
      backdrop: None,
    });
  }
  // Only boxes that `getComputedStyle()` reads keep their place.
  if matches!(display, Display::Inline | Display::None | Display::Contents) {
    return el;
  }
  el.hooks(crate::render::paint::PseudoBox {
    view: view.clone(),
    element,
    origin: view.pseudo_origin(element),
    shift: None,
    mirrored: !crate::render::inline::own_box(doc, styles, element),
    key: crate::render::inline::atom_key(element, pseudo),
  })
}
