use super::super::Build;
use super::super::kept::Kept;
use super::paragraph::text_hooks;
use crate::css::properties::{Display, Overflow, Position, Prop, Style};
use crate::css::value::color::paint;
use crate::dom::Document;
use crate::render::{effects, layout::cull};
use crate::style::{self, ComputedStyles};
use std::rc::Rc;

// Whether a style changed only in values that a kept box takes in place. Its colors decide no part of its boxes,
// but the text runs hold the colors of the text, so they come again. A `background` sets the other values of a
// background, which paint nothing new while they are initial. With `layout`, also values that lay out only the box
// and the text in it.
pub(crate) fn recolors(old: &Style, new: &Style, layout: bool) -> bool {
  cull::differs_only(old, new, |prop| {
    prop.is_custom()
      || matches!(
        prop,
        Prop::COLOR
          | Prop::BACKGROUND_COLOR
          | Prop::BORDER_TOP_COLOR
          | Prop::BORDER_RIGHT_COLOR
          | Prop::BORDER_BOTTOM_COLOR
          | Prop::BORDER_LEFT_COLOR
          | Prop::TEXT_DECORATION_COLOR
      )
      || layout
        && matches!(
          prop,
          Prop::FONT_FAMILY
            | Prop::FONT_SIZE
            | Prop::FONT_STYLE
            | Prop::FONT_WEIGHT
            | Prop::FONT_STRETCH
            | Prop::FONT_FEATURE_SETTINGS
            | Prop::FONT_VARIATION_SETTINGS
            | Prop::FONT_VARIANT_NUMERIC
            | Prop::LINE_HEIGHT
            | Prop::LETTER_SPACING
            | Prop::WORD_SPACING
            | Prop::TEXT_ALIGN
            | Prop::TEXT_INDENT
            | Prop::WIDTH
            | Prop::HEIGHT
            | Prop::MIN_WIDTH
            | Prop::MAX_WIDTH
            | Prop::MIN_HEIGHT
            | Prop::MAX_HEIGHT
            | Prop::PADDING_TOP
            | Prop::PADDING_RIGHT
            | Prop::PADDING_BOTTOM
            | Prop::PADDING_LEFT
        )
      // A layer that only fades takes a new opacity under 1.
      || prop == Prop::OPACITY
        && [old, new].into_iter().all(|style| {
          let opacity = effects::opacity(style);
          opacity > 0. && opacity < 1.
        })
      || [old.get(prop), new.get(prop)].into_iter().all(|value| {
        value.is_none_or(|value| {
          matches!(
            (prop, value),
            (Prop::BACKGROUND_IMAGE, "none")
              | (Prop::BACKGROUND_SIZE, "auto")
              | (Prop::BACKGROUND_REPEAT, "repeat")
              | (Prop::BACKGROUND_POSITION, "0% 0%")
              | (Prop::BACKGROUND_POSITION_X, "0%")
              | (Prop::BACKGROUND_POSITION_Y, "0%")
              | (Prop::BACKGROUND_ORIGIN, "padding-box")
              | (Prop::BACKGROUND_CLIP, "border-box")
              | (Prop::BACKGROUND_ATTACHMENT, "scroll")
          )
        })
      })
  })
}

// A box that a new layout of its own leaves the build of the boxes around as it was: a block, or an item of a flex or
// grid box, so no line of its parent holds it.
pub(crate) fn fits_relaid(doc: &Document, styles: &ComputedStyles, id: usize) -> bool {
  let style = &styles.values[id];
  let item = (doc.nodes[id].parent).is_some_and(|parent| {
    (styles.values[parent].display()).is_some_and(|value| value.is_flex() || value.is_grid())
  });
  style::role(styles, id) == 0
    && fits(doc, styles, id)
    && match style.display() {
      Some(Display::Block | Display::Flex | Display::Grid | Display::FlowRoot) => true,
      Some(Display::None) => false,
      _ => item,
    }
}

// A box whose colors are fields of its own box: no layer, scroll bar, outline, shadow, image or pseudo-element
// paints with them, and its hooks read none of them. Only values that `recolors` leaves out decide it.
pub(crate) fn fits(doc: &Document, styles: &ComputedStyles, id: usize) -> bool {
  let (node, style) = (&doc.nodes[id], &styles.values[id]);
  let unset = |prop| {
    style
      .get(prop)
      .is_none_or(|value| matches!(value, "none" | "normal" | "auto"))
  };
  let item = || {
    (node.parent).is_some_and(|parent| {
      (styles.values[parent].display()).is_some_and(|value| value.is_flex() || value.is_grid())
    })
  };
  let extras = styles.extras(id);
  matches!(
    node.tag.as_str(),
    "div"
      | "span"
      | "a"
      | "p"
      | "section"
      | "article"
      | "header"
      | "footer"
      | "nav"
      | "main"
      | "aside"
      | "h1"
      | "h2"
      | "h3"
      | "h4"
      | "h5"
      | "h6"
      | "b"
      | "i"
      | "strong"
      | "em"
      | "small"
      | "label"
      | "ul"
      | "ol"
      | "code"
      | "form"
      | "button"
      | "td"
      | "th"
      | "::before"
      | "::after"
  ) && !style.list_item()
    && match style.display() {
    Some(
      Display::Block
      | Display::Flex
      | Display::Grid
      | Display::FlowRoot
      | Display::InlineBlock
      | Display::InlineFlex
      | Display::InlineGrid,
    ) => true,
    // A hidden box paints nothing, so its new colors need no work.
    Some(Display::None) => true,
    Some(Display::TableCell) => style::role(styles, id) == style::CELL,
    // An inline `::before` or `::after` with a node is a box in a line.
    None | Some(Display::Inline) => item() || node.tag.starts_with("::"),
    _ => false,
  } && matches!(style::role(styles, id), 0 | style::CELL)
    && matches!(
      style.position(),
      None | Some(Position::Static | Position::Relative | Position::Sticky)
    )
    && [
      Prop::FLOAT,
      Prop::FILTER,
      Prop::WEBKIT_FILTER,
      Prop::BACKDROP_FILTER,
      Prop::WEBKIT_BACKDROP_FILTER,
      Prop::CLIP_PATH,
      Prop::WEBKIT_CLIP_PATH,
      Prop::MASK_IMAGE,
      Prop::WEBKIT_MASK_IMAGE,
      Prop::MIX_BLEND_MODE,
      Prop::BOX_SHADOW,
      Prop::BORDER_IMAGE_SOURCE,
      Prop::BACKGROUND_IMAGE,
      Prop::OUTLINE_STYLE,
      Prop::PERSPECTIVE,
      Prop::MACOS_GLASS,
      Prop::COLUMN_COUNT,
      Prop::COLUMN_WIDTH,
      Prop::SCROLLBAR_GUTTER,
    ]
    .into_iter()
    .chain(effects::TRANSFORM_PROPS)
    .all(unset)
    && effects::opacity(style) > 0.
    // A focus ring draws in the outline color, which can be the text color.
    && style.get(Prop::OUTLINE_STYLE) != Some("auto")
    && (style.get(Prop::BACKGROUND_CLIP)).is_none_or(|value| value == "border-box")
    && (style.get(Prop::VISIBILITY)).is_none_or(|value| value == "visible")
    && (style.get(Prop::CONTENT_VISIBILITY)).is_none_or(|value| value == "visible")
    && (style.get(Prop::WRITING_MODE)).is_none_or(|value| value == "horizontal-tb")
    && (style.overflow().into_iter())
      .all(|axis| !matches!(axis, Some(Overflow::Auto | Overflow::Scroll)))
    && extras.generated.is_none()
    && extras.text.is_none()
    && extras.animations.is_none()
    && node.native_control(style).is_none()
    // A button that looks like a control paints with its own colors.
    && crate::render::paint::control::kind(&node.tag, None, false, style).is_none()
    && !node.attrs.contains_key("contenteditable")
}

// The new colors of a kept box whose style changed only in `recolors` from `old`, when its boxes stay the same:
// what the box reads holds, its borders draw with one color, and its text keeps its runs but for their colors.
pub(crate) fn recolor(
  build: &Build<'_>,
  id: usize,
  record: &Kept,
  old: &Rc<Style>,
) -> Option<renderer::Recolor> {
  let Build {
    doc,
    styles,
    view,
    info,
    tree,
    ..
  } = *build;
  let (node, style) = (&doc.nodes[id], &styles.values[id]);
  let [containing, container] = record.containing.get();
  if info[id].flags & (cull::ANIMATED | cull::COMPOSITED | cull::TRANSFORMED | cull::SKIPS) != 0
    || build.top_layer.contains(&id)
    || !fits(doc, styles, id)
    || effects::establishes(style).layer
    || record.call.place.columned
    || style.display().is_none_or(|value| value == Display::Inline)
      && !(record.call.place.flex_parent
        || record.call.place.grid_parent
        || node.tag.starts_with("::"))
  {
    return None;
  }
  let mut units = styles.lengths[id];
  units.container = Some(container);
  let (parsed, before) = {
    let mut plans = view.plans.borrow_mut();
    (
      plans.get(style, &units, build.pixel_ratio),
      plans.get(old, &units, build.pixel_ratio),
    )
  };
  let borders = parsed
    .borders
    .unwrap_or_else(|| units.borders(style, containing[0]));
  // An inline `::before` or `::after` in a line paints its fill and border on a canvas of each line.
  if node.tag.starts_with("::")
    && style.display().is_none_or(|value| value == Display::Inline)
    && !(record.call.place.flex_parent || record.call.place.grid_parent)
    && (parsed.background.is_some()
      || before.background.is_some()
      || borders.iter().any(|width| *width > 0.))
  {
    return None;
  }
  let kinds = crate::css::properties::BORDERS.map(|[_, kind, _]| style.get(kind).unwrap_or("none"));
  let mut visible = (0..4).filter(|&side| borders[side] > 0.);
  let border_color = match visible.next() {
    Some(first) => {
      // Mixed colors or shaded styles draw on a canvas of their own.
      if visible.any(|side| {
        kinds[side] != kinds[first]
          || parsed.border_colors[side] != parsed.border_colors[first]
          || before.border_colors[side] != before.border_colors[first]
      }) || matches!(kinds[first], "groove" | "ridge" | "inset" | "outset")
      {
        return None;
      }
      Some(parsed.border_colors[first])
    }
    None => None,
  };
  // The text of the box, its only paragraph, takes new runs and hooks.
  let data = match node.children.is_empty() {
    true => None,
    false => build
      .measured
      .borrow_mut()
      .texts
      .entry(id)
      .or_insert_with(|| {
        crate::render::inline::inline_text(doc, styles, id, &[], &[], [true; 2]).map(Rc::new)
      })
      .clone(),
  };
  let own = tree.text_of(record.key)?;
  let text = match data {
    Some(data) => {
      if data.text.is_empty()
        || data.first_line.is_some()
        || !data.atoms.is_empty()
        || !data.marks.is_empty()
        || !data.floats.is_empty()
        || !data.lifted.is_empty()
        || !data.cuts.is_empty()
        || data.leads
      {
        return None;
      }
      let key = match own {
        Some(_) => record.key,
        None => renderer::NodeKey::from(("text", data.key)),
      };
      if tree.text_of(key) != Some(Some(&*data.text)) {
        return None;
      }
      let hooks = text_hooks(
        build,
        id,
        data.clone(),
        record.call.place.columned,
        Rc::default(),
        Rc::default(),
        0.,
      );
      if hooks.mixed {
        return None;
      }
      Some((
        key,
        data.runs.clone(),
        Rc::new(hooks) as Rc<dyn renderer::Hooks>,
      ))
    }
    // The children are boxes of their own, and no text between them makes a line.
    None => {
      let flow = !style
        .display()
        .is_some_and(|value| value.is_flex() || value.is_grid());
      // The text of a `::before` or `::after` is its own, in the color of its box.
      if own.is_some() && !node.tag.starts_with("::")
        || !node.children.iter().all(|&child| {
          let kid = &doc.nodes[child];
          match kid.tag.as_str() {
            "#comment" => true,
            "#text" => kid.text.trim_ascii().is_empty(),
            tag if tag.starts_with('#') => false,
            _ => {
              let own = &styles.values[child];
              match own.display() {
                Some(Display::None) => true,
                Some(Display::Contents) | None => false,
                Some(display) => {
                  !flow
                    || !display.is_inline()
                      && own.position().is_none_or(|value| !value.is_absolute())
                }
              }
            }
          }
        })
      {
        return None;
      }
      None
    }
  };
  // What the box and the boxes in it read holds, also the backdrop of scroll bars and controls in it.
  let store = view.store.borrow();
  let dom = store.page_state(view.id);
  let holds = |at: usize, record: &Kept| {
    let containing = record.containing.get()[0];
    (record.reads.iter()).all(|read| build.replay(at, containing, dom, read))
  };
  if !holds(id, record) {
    return None;
  }
  let backdrop = |style: &Style| {
    style
      .get(Prop::BACKGROUND_COLOR)
      .and_then(crate::css::value::color::color)
      .filter(|(_, alpha)| *alpha >= 128)
  };
  if backdrop(old) != backdrop(style) {
    let kept = view.kept.borrow();
    for &child in &node.children {
      if doc.nodes[child].tag.starts_with('#')
        || styles.values[child].display() == Some(Display::None)
      {
        continue;
      }
      if !kept.get(&child).is_some_and(|record| holds(child, record)) {
        return None;
      }
    }
  }
  let opacity = effects::opacity(style);
  if opacity != effects::opacity(old) {
    view.fades.borrow().get(&id)?.set(opacity);
  }
  Some(renderer::Recolor {
    key: record.key,
    // A cell without a background of its own paints the fill of its row or column, as `create` does.
    background: parsed.background.or_else(|| {
      (crate::style::role(styles, id) == crate::style::CELL)
        .then(|| super::super::inputs::source::row_fill(doc, styles, id))
        .flatten()
    }),
    border_color,
    color: style
      .get(Prop::WEBKIT_TEXT_FILL_COLOR)
      .and_then(paint)
      .or(parsed.ink),
    text,
  })
}
