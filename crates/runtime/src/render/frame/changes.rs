use super::super::{LAYOUT_REVISION, PageState, effects};
use super::Cx;
use super::visibility::walk;
use crate::css;
use crate::css::properties::{Display, Overflow, Position, Prop};
use crate::render::layout::cull;
use crate::style;
use crate::style::ComputedStyles;
use std::hash::Hash;
use std::rc::Rc;
use std::sync::Arc;

// A change of more boxes than this builds them with the boxes around them: many boxes built in place cost more
// than that one build, which culls.
const MANY: usize = 256;

// The boxes whose style, children or content changed since the last frame. It gives the flags of each visited
// node, the nodes with a new layout, the nodes that changed when the tree and the focus didn't, and whether a box
// built in place that others read without a record, like a row for its cells.
pub(super) fn detect(
  cx: &Cx,
  dom: &mut PageState,
  styles: &ComputedStyles,
  paint: &[(usize, Rc<css::properties::Style>)],
  paint_flags: &[u32],
  info: &mut Vec<cull::Info>,
  fresh: &mut Option<Vec<usize>>,
) -> (Vec<usize>, Option<Vec<usize>>, bool) {
  let (mut changed, mut sources, mut framed) = (Vec::new(), None, false);
  walk(cx.doc, dom, styles);
  let walk = std::mem::take(&mut dom.layout.cull.walk);
  let mut marked = std::mem::take(&mut dom.layout.cull.marked);
  let (mut partial, mut list, mut placing) = (false, Vec::new(), false);
  // Rows and row groups are not in the walk: their table reads them.
  let grouping = |id: usize| (style::ROW..=style::FOOTER).contains(&style::role(styles, id));
  let rewalked = !walk.holds(cx.walked);
  // Composed children can change the walk of a node without a new revision. A patched walk lists
  // those nodes, another new walk doesn't.
  let touched = walk.since(cx.serial);
  if let Some((latest, focus, computed)) = cx.last.filter(|(.., computed)| {
    (!rewalked || touched.is_some() || styles.children.is_empty() && computed.children.is_empty())
      && dom.layout.cull.frame == cx.frame
      && styles.numbered.0 <= computed.pass
      && info.len() <= cx.doc.nodes.len()
      && dom.layout.cull.parents.len() == cx.doc.nodes.len()
  }) {
    // New nodes have a newer revision, so they get their flags below.
    info.resize(cx.doc.nodes.len(), cull::Info::default());
    match touched {
      Some(touched) => {
        for &id in touched.iter().filter(|&&id| !walk.contains(id as usize)) {
          info[id as usize] = cull::Info::default();
        }
      }
      None if rewalked => {
        renderer::count!(RewalkScans);
        let mut present = vec![false; cx.doc.nodes.len()];
        for &(id, _) in walk.order().iter() {
          present[id as usize] = true;
        }
        for &(id, _) in cx.walked.iter() {
          if present.get(id as usize) == Some(&false) {
            info[id as usize] = cull::Info::default();
          }
        }
      }
      None => {}
    }
    partial = true;
    marked.resize(cx.doc.nodes.len(), false);
    let parents = &dom.layout.cull.parents;
    let mut mark = |mut id: usize| {
      while !walk.contains(id) && grouping(id) {
        let Some(parent) = cx.doc.nodes[id].parent else {
          return;
        };
        id = parent;
      }
      while !marked[id] {
        marked[id] = true;
        list.push(id);
        match parents[id] {
          u32::MAX => break,
          parent => id = parent as usize,
        }
      }
    };
    // Relies on a node getting a new revision when it leaves or joins the tree.
    // A node that moved keeps its flags. One that joined has none yet.
    let changed = walk.changed_since(cx.serial).into_iter().flatten();
    let joined = touched.into_iter().flatten();
    let joined = joined.filter(|&&id| info[id as usize].subtree == 0);
    let patched: Vec<usize> = changed.chain(joined).map(|&id| id as usize).collect();
    let mut newer: Vec<usize> = cx.doc.nodes.changed_since(*latest).collect();
    for &id in newer
      .iter()
      .chain(&patched)
      .filter(|&&id| walk.contains(id) || grouping(id))
    {
      mark(id);
    }
    // A new counter text changes no style value.
    if !Rc::ptr_eq(&styles.numbered, &computed.numbered) {
      for &id in &styles.numbered.1 {
        if walk.contains(id) {
          mark(id);
          newer.push(id);
        }
      }
    }
    for id in styles.values.differing(&computed.values).flatten() {
      if id < cx.doc.nodes.len()
        && cx.doc.pseudo_index(id) == 0
        && !computed
          .values
          .get(id)
          .is_some_and(|old| Rc::ptr_eq(old, &styles.values[id]))
      {
        mark(id);
        newer.push(id);
      }
    }
    sources = (patched.is_empty() && *focus == dom.interaction.focus).then_some(newer);
    for id in [*focus, dom.interaction.focus]
      .into_iter()
      .flatten()
      .chain(dom.layout.cull.painted.iter().copied())
      .chain(paint.iter().map(|(id, _)| *id))
      .chain(std::mem::take(&mut dom.layout.cull.swapped))
    {
      if id < cx.doc.nodes.len() {
        mark(id);
      }
    }
    for &id in &list {
      info[id] = cull::Info::default();
    }
    placing = list.len() <= MANY;
    fresh.get_or_insert_default().extend(&list);
  } else {
    renderer::count!(FullChanges);
    info.clear();
    info.resize(cx.doc.nodes.len(), cull::Info::default());
    *fresh = None;
  }
  dom.layout.cull.painted.clear();
  dom
    .layout
    .cull
    .painted
    .extend(paint.iter().map(|(id, _)| *id));
  // Compare units too: equal style values can resolve differently after a root font change.
  let units = |lengths: &css::value::units::Lengths| {
    let [font, root] = [lengths.font, lengths.root];
    let mut hasher = rustc_hash::FxHasher::default();
    std::hash::Hash::hash(
      &[
        font.em, font.ch, font.ex, font.cap, font.ic, font.lh, root.em, root.ch, root.ex, root.cap,
        root.ic, root.lh,
      ]
      .map(f32::to_bits),
      &mut hasher,
    );
    std::hash::Hasher::finish(&hasher)
  };
  let mut memo = cx.view.flags.borrow_mut();
  let mut parts = rustc_hash::FxHashMap::default();
  let mut pseudo_marks = rustc_hash::FxHashMap::default();
  // Animated values are new styles in each frame, so the memo would only keep them alive.
  let mut own_flags = |tag: &str, style: &Rc<css::properties::Style>, id: usize, animated: bool| {
    if animated {
      return cull::flags(tag, style, &styles.lengths[id], cx.frame[1]);
    }
    let kind = if tag.starts_with('#') {
      1
    } else {
      u8::from(cull::replaced(tag)) * 2
    };
    let (lengths, height) = (&styles.lengths[id], cx.frame[1].to_bits());
    let list = memo.entry((Rc::as_ptr(style), kind)).or_default();
    if let Some(&(.., flags)) = list
      .iter()
      .find(|(_, units, at, _)| units == lengths && *at == height)
    {
      return flags;
    }
    let flags = cull::flags(tag, style, lengths, cx.frame[1]);
    if list.len() == 4 {
      list.remove(0);
    }
    list.push((style.clone(), *lengths, height, flags));
    flags
  };
  for ((id, _), &flags) in paint.iter().zip(paint_flags) {
    info[*id].flags = flags;
  }
  // Children come before their parents. A partial pass visits the marked nodes only.
  let mut order: Vec<(u32, usize)> = list
    .iter()
    .filter_map(|&id| Some((walk.place(id)?, id)))
    .collect();
  order.sort_unstable_by(|a, b| b.cmp(a));
  let mut some = order.iter().map(|place| place.1);
  let mut every = walk.order().iter().rev().map(|node| node.0 as usize);
  debug_assert!(
    !partial || some.clone().eq(every.clone().filter(|&id| marked[id])),
    "marked nodes differ"
  );
  let nodes: &mut dyn Iterator<Item = usize> = match partial {
    true => &mut some,
    false => &mut every,
  };
  // The node is in a box that a spacer stands for.
  let culled = |id: usize| {
    let culled = cx.view.culled.borrow();
    !culled.is_empty()
      && std::iter::successors(cx.doc.nodes[id].parent, |&at| cx.doc.nodes[at].parent)
        .any(|at| culled.contains(&at))
  };
  let mut revived = rustc_hash::FxHashSet::default();
  // Boxes that build in place in a change of many boxes.
  let mut painted = 0;
  // Whether the style of each parent changed at most in paint, filled on demand: 1 for yes, 2 for no. Under a parent
  // with a new layout, a box with a new layout builds with it.
  let mut steady: Vec<u8> = Vec::new();
  let (mut pseudo_same, mut pseudo_made, mut pseudo_kept) = (
    rustc_hash::FxHashMap::default(),
    rustc_hash::FxHashMap::default(),
    rustc_hash::FxHashMap::default(),
  );
  for id in nodes {
    // A hidden pseudo-element node gets a new revision with a new style. Elements with equal styles share theirs.
    // A kept box whose style changed only in colors takes them in place.
    let (mut rebuilt, mut recolored) = (false, false);
    let animated = (cx.restore_pseudos)
      .binary_search_by_key(&id, |(at, _)| *at)
      .is_ok();
    for &pseudo in (cx.doc.pseudos.get(&id).into_iter().flatten()).filter(|&&pseudo| pseudo != 0) {
      let style = &styles.values[pseudo];
      let own_units = units(&styles.lengths[pseudo]);
      let node = &mut dom.layout.layout_nodes[pseudo];
      let change = match node.as_ref() {
        Some(old) if old.units == own_units && Rc::ptr_eq(&old.style, style) => 0,
        Some(old) if old.units == own_units => *pseudo_same
          .entry((Rc::as_ptr(&old.style), Rc::as_ptr(style)))
          .or_insert_with(|| match *old.style == **style {
            true => 0,
            false
              if crate::render::element::create::recolors(&old.style, style, false)
                && crate::render::element::create::fits(cx.doc, styles, pseudo) =>
            {
              1
            }
            false => 2,
          }),
        _ => 2,
      };
      let change = match (change, node.as_ref()) {
        (1, Some(old))
          if cx.tree.contains(pseudo)
            && (cx.view.kept.borrow().get(&pseudo)).is_some_and(|record| {
              #[cfg(debug_assertions)]
              if let Some(path) = record.in_place() {
                cx.view.around.borrow_mut().extend(path.iter());
              }
              record.in_place().is_some()
            }) =>
        {
          cx.view
            .recolors
            .borrow_mut()
            .insert(pseudo, old.style.clone());
          cx.view.repaint.borrow_mut().insert(pseudo);
          recolored = true;
          0
        }
        (0, _) => 0,
        _ => 2,
      };
      rebuilt |= change == 2;
      if change == 2 {
        let (revision, flags) = *pseudo_made
          .entry((Rc::as_ptr(style), own_units))
          .or_insert_with(|| {
            (
              LAYOUT_REVISION.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
              own_flags(&cx.doc.nodes[pseudo].tag, style, pseudo, animated) | pseudo_reads(style),
            )
          });
        match node {
          Some(old) => (old.revision, old.flags, old.units) = (revision, flags, own_units),
          None => {
            *node = Some(Box::new(crate::render::layout::LayoutNode {
              shape: 0,
              attrs: 0,
              seen: 0,
              style: style.clone(),
              pseudos: None,
              units: own_units,
              list: 0,
              kids: 0,
              out: 0,
              revision,
              geometry: revision,
              shell: revision,
              flags,
              marks: 0,
              hid: None,
            }))
          }
        }
      }
      let Some(node) = node else { continue };
      node.style = style.clone();
      info[pseudo] = cull::Info {
        revision: node.revision,
        subtree: node.revision,
        shell: node.revision,
        flags: node.flags,
      };
    }
    let node = &cx.doc.nodes[id];
    let style = &styles.values[id];
    let revision = cx.doc.nodes.revision(id);
    let old = dom.layout.layout_nodes[id].as_ref();
    let (shape, attrs) = match old {
      Some(old) if old.seen == revision => {
        debug_assert!(
          (old.shape, old.attrs) == cull::content(node, style),
          "node {id} changed without a new revision"
        );
        (old.shape, old.attrs)
      }
      _ => cull::content(node, style),
    };
    let pseudos = styles.generated(id);
    let repseudoed = |old: &crate::render::layout::LayoutNode| match (&old.pseudos, pseudos) {
      (Some(old), Some(new)) => !Rc::ptr_eq(old, new),
      (old, new) => old.is_some() != new.is_some(),
    };
    // Pseudo-elements that only take new colors leave their element as it was.
    let recolored = recolored
      && !rebuilt
      && old.is_some_and(|old| {
        let ptr = |pair: Option<&Rc<[css::properties::Style; 2]>>| {
          pair.map_or(std::ptr::null(), Rc::as_ptr)
        };
        *pseudo_kept
          .entry((
            Rc::as_ptr(&old.style),
            Rc::as_ptr(style),
            ptr(old.pseudos.as_ref()),
            ptr(pseudos),
          ))
          .or_insert_with(|| {
            (Rc::ptr_eq(&old.style, style) || *old.style == **style)
              && (old.pseudos.iter().zip(pseudos)).all(|(old, new)| {
                old
                  .iter()
                  .zip(new.iter())
                  .all(|(old, new)| cull::cosmetic(old, new))
              })
          })
      });
    let restyled = old.is_none_or(|old| {
      (!Rc::ptr_eq(&old.style, style) || repseudoed(old)) && !recolored || old.shape != shape
    });
    let own = restyled || old.is_some_and(|old| old.attrs != attrs);
    // Pseudo-elements are boxes of the element, and grid items. The ones that change other than in
    // paint, and `true` when they can change the size of the box.
    let repseudo = |old: &crate::render::layout::LayoutNode| {
      if !repseudoed(old) {
        return None;
      }
      let (Some(before), Some(now)) = (&old.pseudos, pseudos) else {
        return Some(true);
      };
      let positioned =
        |style: &css::properties::Style| style.position().is_some_and(Position::is_absolute);
      (before.iter().zip(now.iter()))
        .filter(|(old, new)| !cull::cosmetic(old, new))
        .map(|(old, new)| !positioned(old) || !positioned(new))
        .reduce(|a, b| a || b)
    };
    // The viewport takes the overflow of the root, so the root keeps its shape. It also decides whether the body
    // scrolls itself.
    let viewport = node.tag == "html"
      && node.parent == Some(0)
      && (node.children.iter()).all(|&kid| {
        cx.doc.nodes[kid].tag != "body"
          || (styles.values[kid].overflow().into_iter())
            .all(|axis| axis.is_none_or(|value| value == Overflow::Visible))
      });
    let shaped = old.map(|old| {
      let own = old.shape != shape
        || !Rc::ptr_eq(&old.style, style)
          && (old.units != units(&styles.lengths[id])
            || !cull::differs_only(&old.style, style, |prop| {
              cull::paints(prop)
                || viewport && matches!(prop, Prop::OVERFLOW | Prop::OVERFLOW_X | Prop::OVERFLOW_Y)
            }));
      (own, repseudo(old))
    });
    let reshaped = shaped.is_none_or(|(own, pseudo)| own || pseudo.is_some());
    // An absolutely positioned pseudo-element leaves the size of the box and its place as they were.
    let resized = shaped.is_none_or(|(own, pseudo)| own || pseudo == Some(true));
    let (flags, marks) = match old {
      Some(old) if !restyled => (old.flags, old.marks),
      _ => {
        let flags = own_flags(&node.tag, style, id, cx.restored.binary_search(&id).is_ok());
        // List every tag with unrecorded sibling, row, counter or quote dependencies. Those that read only
        // their parent or their table read around them.
        let framed = matches!(node.tag.as_str(), "dialog" | "q" | "slot");
        let around = cull::reads_around(&node.tag, style, style::role(styles, id));
        // Pseudo-elements with counters or quotes, heights, percent edges or viewport units.
        let generated = pseudos.map_or(0, |pair| {
          *(pseudo_marks.entry(Rc::as_ptr(pair))).or_insert_with(|| {
            pair
              .iter()
              .fold(0, |marks, pseudo| marks | pseudo_reads(pseudo))
          })
        });
        // A turned box takes its room from the height of its containing block or of the viewport, and percent widths
        // from its width. Layout gives it its other sizes.
        let turned = crate::render::layout::size::turned(cx.doc, styles, id).is_some();
        let heighted = turned || generated & cull::READS_HEIGHT != 0;
        // An svg with a ratio and no size fills the room, and so does a video with a ratio and no frame.
        let free = |prop, attr| {
          style
            .get(prop)
            .map_or(!node.attrs.contains_key(attr), |value| value == "auto")
        };
        let blocked = turned
          && [Prop::WIDTH, Prop::MIN_WIDTH, Prop::MAX_WIDTH]
            .into_iter()
            .any(|prop| style.get(prop).is_some_and(|value| value.contains('%')))
          || node.tag == "svg"
          && (free(Prop::WIDTH, "width") && free(Prop::HEIGHT, "height")
            || [Prop::WIDTH, Prop::HEIGHT, Prop::MIN_WIDTH, Prop::MAX_WIDTH]
              .into_iter()
              .any(|prop| style.get(prop).is_some_and(|value| value.contains('%'))))
          || node.tag == "video"
          // Taffy sizes a flex item before its percent edges are known, so the build gives them in pixels.
          || (css::properties::PADDING.iter())
            .chain(&[Prop::MARGIN_LEFT, Prop::MARGIN_RIGHT])
            .any(|&prop| style.get(prop).is_some_and(|value| value.contains('%')))
            && cull::relative_edges(style)
            && (pseudos.is_some()
              || !cull::plain_tag(&node.tag)
              || (node.parent).is_some_and(|parent| {
                styles.values[parent]
                  .display().is_some_and(Display::is_flex)
              }))
          // The build gives the percent edges of pseudo-elements in pixels, also in grid areas.
          || generated & cull::READS_BLOCK != 0;
        (
          flags,
          (generated & (cull::READS_LAST_FRAME | cull::READS_VIEWPORT))
            | (u32::from(framed) * cull::READS_LAST_FRAME)
            | (u32::from(around) * cull::READS_AROUND)
            | (u32::from(heighted) * cull::READS_HEIGHT)
            | (u32::from(blocked) * cull::READS_BLOCK)
            | (u32::from(turned) * cull::READS_VIEWPORT),
        )
      }
    };
    // A box that a transform moves in a box that a spacer stands for builds that box again, for its geometry.
    let resized = resized
      || restyled
        && old.is_some_and(|old| (old.flags | flags) & cull::MOVES_CONTENT != 0)
        && culled(id);
    let (mut list, mut kids) = (
      rustc_hash::FxHasher::default(),
      rustc_hash::FxHasher::default(),
    );
    let (mut out, mut moved, mut below) = (0u64, 0u64, 0u32);
    let (mut positioned, mut any) = (rustc_hash::FxHasher::default(), false);
    // Rows and row groups are not in the walk, so a table lists them with their layout values.
    if style::table_box(style::role(styles, id)) {
      let mut rows = rustc_hash::FxHasher::default();
      let mut part = |part: usize, rows: &mut rustc_hash::FxHasher| {
        let style = &styles.values[part];
        let key = *parts.entry(Rc::as_ptr(style)).or_insert_with(|| {
          let mut key = rustc_hash::FxHasher::default();
          (style.iter())
            .filter(|&(prop, _)| !cull::paints(prop))
            .for_each(|value| value.hash(&mut key));
          std::hash::Hasher::finish(&key)
        });
        (part, key).hash(rows);
      };
      let mut group = usize::MAX;
      for [row, up] in style::table_rows(cx.doc, styles, id) {
        part(row, &mut rows);
        // A row with viewport units changes with the window size, as its table reads it.
        if cull::viewed(&styles.values[row]) {
          below |= cull::READS_VIEWPORT;
        }
        if up != group && up != id {
          group = up;
          part(group, &mut rows);
          cx.doc.nodes[group].children.hash(&mut rows);
        }
      }
      let rows = std::hash::Hasher::finish(&rows);
      std::hash::Hasher::write_u64(&mut list, rows);
      std::hash::Hasher::write_u64(&mut kids, rows);
    }
    for &child in &node.children {
      let child_info = &info[child];
      below |= child_info.flags;
      if child_info.flags & cull::OUT_OF_FLOW != 0 {
        std::hash::Hasher::write_usize(&mut positioned, child);
        any = true;
        // A positioned box that builds in place leaves its parent as it was, when only the
        // boxes in it changed.
        let inside = child_info.flags & cull::HIDDEN == 0
          && cx.view.outs.borrow().contains(&child)
          && cx.view.kept.borrow().contains_key(&child)
          && !culled(child);
        // Positioned boxes paint in their order.
        out = (out.rotate_left(5)
          ^ match inside {
            true => child_info.shell,
            false => child_info.subtree,
          })
        .wrapping_mul(0x517c_c1b7_2722_0a95);
      } else {
        std::hash::Hasher::write_usize(&mut list, child);
        std::hash::Hasher::write_usize(&mut kids, child);
        std::hash::Hasher::write_u64(&mut kids, child_info.subtree);
        // Warning: a revived box has an old revision, but it changes the size of its parent.
        moved = moved.max(match revived.contains(&child) {
          true => u64::MAX,
          false => child_info.revision,
        });
      }
    }
    // A positioned box in a paragraph splits its lines, so it changes the layout when it comes or goes.
    if any
      && node.children.iter().any(|&child| {
        let kid = &cx.doc.nodes[child];
        if kid.tag == "#text" {
          !kid.text.trim_ascii().is_empty()
        } else {
          !kid.tag.starts_with('#')
            && info[child].flags & cull::OUT_OF_FLOW == 0
            && styles.values[child]
              .display()
              .is_none_or(Display::is_inline)
        }
      })
    {
      std::hash::Hasher::write_u64(&mut list, std::hash::Hasher::finish(&positioned));
    }
    let (list, kids) = (
      std::hash::Hasher::finish(&list),
      std::hash::Hasher::finish(&kids),
    );
    let text_item = placing
      && !own
      && old.is_some_and(|old| old.kids != kids)
      && flags & (cull::OUT_OF_FLOW | cull::HIDDEN) == 0
      && cx.tree.contains(id)
      && cx.view.kept.borrow().get(&id).is_some_and(|record| {
        record.call.place.grid_parent
          && record
            .in_place()
            .is_some_and(|path| path.last() == node.parent)
      })
      && !culled(id)
      && !node.children.is_empty()
      && node
        .children
        .iter()
        .all(|&kid| cx.doc.nodes[kid].tag == "#text");
    // A box that takes new colors in place costs less than one in a build of the boxes around it. A text takes
    // them with its box.
    let recolors = restyled
      && !resized
      && !text_item
      && old.is_some_and(|old| {
        old.pseudos.is_none()
          && pseudos.is_none()
          && crate::render::element::create::recolors(&old.style, style, false)
      })
      && (node.tag == "#text" || crate::render::element::create::fits(cx.doc, styles, id));
    // A box that only paints otherwise and can't take it in place builds in place, also in a change of many boxes.
    let colored = restyled
      && !placing
      && painted < MANY
      && !resized
      && !text_item
      && !recolors
      && node.tag != "#text"
      && !culled(id)
      && (cx.tree.contains(id) || !crate::render::inline::own_box(cx.doc, styles, id));
    // A box whose style changed only in values of its own layout builds in place too, and layout places the boxes
    // around it again. A text takes them with its box.
    let relaid = restyled
      && resized
      && !text_item
      && match node.tag.as_str() {
        "#text" => node.parent.and_then(|at| cx.doc.nodes[at].parent),
        _ => node.parent,
      }
      .is_some_and(|parent| {
        if steady.is_empty() {
          steady.resize(cx.doc.nodes.len(), 0);
        }
        if steady[parent] == 0 {
          let new = &styles.values[parent];
          let kept = dom.layout.layout_nodes[parent].as_ref().is_some_and(|old| {
            Rc::ptr_eq(&old.style, new) || cull::differs_only(&old.style, new, cull::paints)
          });
          steady[parent] = 2 - u8::from(kept);
        }
        steady[parent] == 1
      })
      && old.is_some_and(|old| {
        old.shape == shape
          && old.pseudos.is_none()
          && pseudos.is_none()
          && (old.attrs, old.out, old.kids) == (attrs, out, kids)
          && (old.flags, old.marks) == (flags, marks)
      })
      // Warning: a far box that a spacer stands for is in no tree, so only a build around it can place it.
      && (node.tag == "#text"
        || !culled(id)
          && cx.tree.contains(id)
          && crate::render::element::create::fits_relaid(cx.doc, styles, id))
      && old.is_some_and(|old| crate::render::element::create::recolors(&old.style, style, true));
    let repainted = (placing || recolors || relaid || colored)
      && (restyled || text_item)
      && (!resized || relaid)
      && old.is_some_and(|old| {
        old.attrs == attrs
          && old.out == out
          && (old.kids == kids || text_item)
          && (old.flags, old.marks) == (flags, marks)
      })
      // A kept box far from the view takes new colors in place too.
      && (cx.view)
        .place(
          cx.doc,
          styles,
          &mut dom.layout.measurements.texts,
          &dom.geometry.mirror,
          cx.tree,
          cx.near.filter(|_| !recolors && !relaid && !colored),
          id,
        )
        .is_ok();
    // An inline box builds with its block.
    painted += usize::from(repainted && colored && cx.tree.contains(id));
    if repainted
      && recolors
      && node.tag != "#text"
      && let Some(old) = old
    {
      cx.view.recolors.borrow_mut().insert(id, old.style.clone());
    }
    framed |= repainted && (flags | marks) & (cull::READS_LAST_FRAME | cull::READS_AROUND) != 0;
    let mut relisted = false;
    let relaid = relaid && repainted && node.tag != "#text";
    if own && !repainted || relaid || old.is_some_and(|old| old.out != out || old.kids != kids) {
      relisted = old.is_none_or(|old| old.list != list);
      let geometry = old
        .filter(|old| !resized && !relisted && moved <= old.geometry)
        .map(|old| old.geometry);
      dom.layout.layout_revision =
        LAYOUT_REVISION.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
      let mut new = crate::render::layout::LayoutNode {
        shape,
        attrs,
        seen: revision,
        style: style.clone(),
        pseudos: pseudos.cloned(),
        units: units(&styles.lengths[id]),
        list,
        kids,
        out,
        revision: old
          .filter(|_| text_item && repainted || relaid)
          .map_or(dom.layout.layout_revision, |old| old.revision),
        geometry: geometry.unwrap_or(dom.layout.layout_revision),
        shell: old
          .filter(|_| !own)
          .map_or(dom.layout.layout_revision, |old| old.shell),
        flags,
        marks,
        hid: None,
      };
      // A hidden box that a spacer stood for keeps its revision until it shows, so a spacer can stand for it again
      // when nothing in it changed.
      if let Some(mut old) = dom.layout.layout_nodes[id].take() {
        if flags & cull::HIDDEN != 0 {
          new.hid = match old.flags & cull::HIDDEN {
            0 if !cx.tree.contains(id) => Some(Box::new((*old, cx.frame))),
            0 => None,
            _ => old.hid.take(),
          };
        } else if let Some((hid, frame)) = old.hid.map(|hid| *hid)
          && frame == cx.frame
          && (hid.shape, hid.attrs, hid.units) == (shape, attrs, new.units)
          && (hid.list, hid.kids, hid.out) == (list, kids, out)
          && (hid.flags, hid.marks) == (flags, marks)
          && cull::differs_only(&hid.style, style, |_| false)
          && match (&hid.pseudos, pseudos) {
            (Some(old), Some(new)) => {
              (old.iter().zip(new.iter())).all(|(old, new)| cull::differs_only(old, new, |_| false))
            }
            (old, new) => old.is_none() && new.is_none(),
          }
        {
          (new.revision, new.geometry, new.shell) = (hid.revision, hid.geometry, hid.shell);
          revived.insert(id);
        }
      }
      dom.layout.layout_nodes[id] = Some(Box::new(new));
      changed.push(id);
    } else if let Some(old) = &mut dom.layout.layout_nodes[id] {
      old.seen = revision;
      old.geometry = old.geometry.max(moved);
      if repainted || recolored {
        old.style = style.clone();
        old.pseudos = pseudos.cloned();
      }
    }
    // A box that confines what the boxes in it paint can still become a spacer.
    if below & (cull::UNCULLABLE | cull::PINNED) == cull::UNCULLABLE
      && cull::confines(&node.tag, style)
    {
      below = below & !cull::UNCULLABLE | cull::CONFINES;
    }
    let layout = dom.layout.layout_nodes[id].as_ref();
    info[id] = cull::Info {
      revision: layout.map_or(0, |node| node.geometry),
      subtree: layout.map_or(0, |node| node.revision),
      shell: layout.map_or(0, |node| node.shell),
      flags: if flags & cull::HIDDEN != 0 {
        flags
      } else {
        info[id].flags
          | flags
          | (u32::from(reshaped) * cull::CHANGED)
          | (u32::from(relisted) * cull::CHILDREN_CHANGED)
          | marks
          | (u32::from(dom.interaction.focus == Some(id)) * (cull::UNCULLABLE | cull::PINNED))
          | (u32::from(dom.layout.cull.spills.contains(&id)) * cull::UNCULLABLE)
          | below
            & (cull::UNCULLABLE
              | cull::PINNED
              | cull::CONFINES
              | cull::READS_VIEWPORT
              | cull::READS_LAST_FRAME
              | cull::READS_AROUND
              | cull::READS_HEIGHT
              | cull::READS_BLOCK
              | cull::READS_EDGES)
      },
    };
  }
  if memo.len() > 2 * cx.doc.nodes.len() + 4096 {
    memo.retain(|_, list| {
      list.retain(|(style, ..)| Rc::strong_count(style) > 1);
      !list.is_empty()
    });
  }
  drop(memo);
  dom.layout.cull.walk = walk;
  // A partial pass marks the changed nodes with their ancestors. A full pass can change any node.
  dom.layout.cull.touched = partial.then(|| list.clone());
  for id in list {
    marked[id] = false;
  }
  dom.layout.cull.marked = marked;
  (changed, sources, framed)
}

// What a pseudo-element reads around it: counters or quotes, heights, percent edges or viewport units.
fn pseudo_reads(pseudo: &css::properties::Style) -> u32 {
  [
    (
      (pseudo.get(Prop::CONTENT))
        .is_some_and(|value| value.contains("counter") || value.contains("quote")),
      cull::READS_LAST_FRAME,
    ),
    (cull::reads_height(pseudo), cull::READS_HEIGHT),
    (
      cull::reads_block(pseudo)
        || (css::properties::PADDING.iter())
          .chain(&[Prop::MARGIN_LEFT, Prop::MARGIN_RIGHT])
          .any(|&prop| pseudo.get(prop).is_some_and(|value| value.contains('%'))),
      cull::READS_BLOCK,
    ),
    (cull::viewed(pseudo), cull::READS_VIEWPORT),
  ]
  .into_iter()
  .fold(0, |marks, (on, bit)| if on { marks | bit } else { marks })
}

// Animated boxes take their flags and build in place where they can, and painted values go into `styles` until
// the end of the frame. It gives the number of restored values that move boxes.
pub(super) fn animate(
  cx: &Cx,
  dom: &mut PageState,
  styles: &mut Rc<ComputedStyles>,
  info: &mut [cull::Info],
  fresh: &mut Option<Vec<usize>>,
  paint: Vec<(usize, Rc<css::properties::Style>)>,
  restore: &mut Vec<(usize, Rc<css::properties::Style>)>,
) -> usize {
  for &(id, turns) in cx.composited {
    info[id].flags |= cull::COMPOSITED | (u32::from(turns) * cull::TRANSFORMED);
    fresh.iter_mut().for_each(|fresh| fresh.push(id));
  }
  for &id in cx.pseudo_layers {
    info[id].flags |= cull::COMPOSITED_PSEUDO;
    fresh.iter_mut().for_each(|fresh| fresh.push(id));
  }
  // The hidden nodes of animated pseudo-elements take the values of the frame, and build with them.
  for &(id, _) in cx.restore_pseudos {
    let Some(pair) = styles.generated(id).cloned() else {
      continue;
    };
    for (index, style) in pair.iter().enumerate() {
      if let Some(pseudo) = cx.doc.pseudo(id, index) {
        let values = &mut Rc::make_mut(styles).values;
        restore.push((
          pseudo,
          std::mem::replace(&mut values[pseudo], Rc::new(style.clone())),
        ));
        info[pseudo].flags |= cull::ANIMATED;
        fresh.iter_mut().for_each(|fresh| fresh.push(pseudo));
      }
    }
  }
  // Walk parents go from a shadow tree to its host, and from a slotted node to its slot.
  let parents = &dom.layout.cull.parents;
  let mut animate = |info: &mut [cull::Info], id: usize| {
    let mut node = Some(id);
    while let Some(id) = node.filter(|&id| id < info.len()) {
      if info[id].flags & cull::ANIMATED != 0 {
        break;
      }
      info[id].flags |= cull::ANIMATED;
      fresh.iter_mut().for_each(|fresh| fresh.push(id));
      node = match parents.get(id) {
        Some(&parent) if parent != u32::MAX => Some(parent as usize),
        _ => cx.doc.nodes[id].parent,
      };
    }
  };
  for &(id, _) in cx.composited {
    animate(info, id);
  }
  // A box that can't build in place builds again with its ancestors. It then keeps a record, so the
  // next frames build it in place.
  let mut unplaced = |info: &mut [cull::Info], node: usize| {
    cx.view.repaint.borrow_mut().insert(node);
    if let Some(parent) = cx.doc.nodes[node].parent {
      animate(info, parent);
    }
  };
  let mut placed = std::mem::take(&mut *cx.view.animated.borrow_mut());
  placed.retain(|&id| {
    id < cx.doc.nodes.len()
      && paint.binary_search_by_key(&id, |(id, _)| *id).is_err()
      && cx
        .place(
          styles,
          &mut dom.layout.measurements.texts,
          &dom.geometry.mirror,
          id,
        )
        .map_err(|node| unplaced(info, node))
        .is_ok()
  });
  for (id, _) in &paint {
    if let Err(node) = cx.place(
      styles,
      &mut dom.layout.measurements.texts,
      &dom.geometry.mirror,
      *id,
    ) {
      unplaced(info, node);
    }
    cx.view.animated.borrow_mut().push(*id);
  }
  // Pseudo-elements that only fade build their element in place too. Others can move its boxes.
  for &(id, _) in cx
    .restore_pseudos
    .iter()
    .filter(|(id, _)| cx.pseudo_layers.binary_search(id).is_ok())
  {
    if let Err(node) = cx.place(
      styles,
      &mut dom.layout.measurements.texts,
      &dom.geometry.mirror,
      id,
    ) {
      unplaced(info, node);
    }
    cx.view.animated.borrow_mut().push(id);
  }
  for &(id, _) in cx
    .restore_pseudos
    .iter()
    .filter(|(id, _)| cx.pseudo_layers.binary_search(id).is_err())
  {
    animate(info, id);
  }
  placed.extend(cx.view.animated.borrow().iter());
  let mut recolored = std::mem::take(&mut dom.styles.recolored);
  // The values that move boxes. `ViewState::animated` builds the boxes of painted values in place next frame.
  let relayouts = restore.len();
  if !paint.is_empty() {
    let values = &mut Rc::make_mut(styles).values;
    for (id, style) in paint {
      if style.get(Prop::COLOR) != values[id].get(Prop::COLOR) {
        dom.styles.recolored.push(id);
      }
      restore.push((id, std::mem::replace(&mut values[id], style)));
    }
  }
  // Hidden boxes leave the containing blocks in `visibility::forget`, and boxes whose new style makes no
  // containing block here: the animated ones, now or in the last frame, and else the ones with a new style.
  let establishes = |id: usize| effects::establishes(&styles.values[id]).absolute;
  let mut ids: Vec<usize> = restore
    .iter()
    .map(|(id, _)| *id)
    .chain(dom.styles.animating.keys().copied())
    .collect();
  if !cx.same {
    match cx.last {
      Some((_, _, last)) if last.values.len() == styles.values.len() => ids.extend(
        styles
          .values
          .differing(&last.values)
          .flatten()
          .filter(|&id| !Rc::ptr_eq(&last.values[id], &styles.values[id])),
      ),
      _ => ids = dom.layout.blocks.keys().copied().collect(),
    }
  }
  for id in ids {
    if dom.layout.blocks.contains_key(&id) && !establishes(id) {
      dom.layout.blocks.remove(&id);
    }
  }
  recolored.extend(&dom.styles.recolored);
  placed.sort_unstable();
  recolored.retain(|id| placed.binary_search(id).is_err());
  for &id in &recolored {
    animate(info, id);
  }
  for id in recolored {
    let mut node = Some(id).filter(|&id| id < styles.values.len());
    while let Some(id) = node {
      dom.layout.measurements.texts.remove(&id);
      node = cx.doc.nodes[id].parent.filter(|_| {
        styles.values[id]
          .display()
          .is_none_or(|value| matches!(value, Display::Inline | Display::Contents))
      });
    }
  }
  relayouts
}

// Measurements of boxes that a new frame size, a container query pass or a new layout changed go.
pub(super) fn remeasure(
  cx: &Cx,
  dom: &mut PageState,
  styles: &ComputedStyles,
  changed: &[usize],
  info: &mut [cull::Info],
  fresh: &mut Option<Vec<usize>>,
) {
  let last = dom.layout.cull.frame;
  if last[2] != cx.frame[2] {
    dom.layout.measurements.texts.clear();
  } else if last[..2] != cx.frame[..2] {
    let measured = &mut dom.layout.measurements;
    for (id, _) in
      (info.iter().enumerate()).filter(|(_, info)| info.flags & cull::READS_VIEWPORT != 0)
    {
      measured.texts.remove(&id);
    }
  } else if dom.layout.container_pass && !dom.styles.cache.units.is_empty() {
    // Container units change the boxes in the resized containers, and the sizes of the boxes around them.
    let mut nodes = rustc_hash::FxHashSet::default();
    for &container in &dom.styles.cache.units {
      let mut node = crate::dom::tree::flat_parent(cx.doc, styles, container);
      while let Some(id) = node.filter(|&id| nodes.insert(id)) {
        node = crate::dom::tree::flat_parent(cx.doc, styles, id);
      }
      let mut pending = vec![container];
      while let Some(id) = pending.pop() {
        if id < cx.doc.nodes.len() && nodes.insert(id) {
          pending.extend(&cx.doc.nodes[id].children);
          pending.extend(dom.tree.shadows.get(&id));
        }
      }
    }
    let measured = &mut dom.layout.measurements;
    for id in &nodes {
      measured.texts.remove(id);
    }
  }
  let mut around = rustc_hash::FxHashSet::default();
  for &id in changed {
    dom.layout.measurements.texts.remove(&id);
    if dom.layout.layout_nodes[id]
      .as_ref()
      .is_some_and(|node| node.geometry >= node.revision)
    {
      let mut node = Some(id);
      while let Some(id) = node.filter(|&id| around.insert(id)) {
        fresh.iter_mut().for_each(|fresh| fresh.push(id));
        node = crate::dom::tree::flat_parent(cx.doc, styles, id);
      }
    }
  }
  // Text layouts stay while their hooks stay in the tree, so a box that skips or shifts gives them no copy.
  dom.layout.unlay(&cx.view.unlaid.take());
}

// Images that load or decode later, and the selection, change paint without a new box. Background rasters are made
// by the paint of their box, which draws them, so they are no such change.
pub(super) fn repaint(state: &mut PageState) -> bool {
  let hash = |value: &dyn Fn(&mut rustc_hash::FxHasher)| {
    let mut hasher = rustc_hash::FxHasher::default();
    value(&mut hasher);
    std::hash::Hasher::finish(&hasher)
  };
  let revisions = [
    state.media.images.revision(),
    state.rasters.bitmaps.revision(),
    state.media.svg_images.revision(),
  ];
  let (seen, mut images) = state.layout.paint_images;
  if seen != revisions {
    images = (state.media.images.iter())
      .map(|(id, image)| hash(&|h| (id, image.id).hash(h)))
      .chain(
        state
          .rasters
          .bitmaps
          .values()
          .map(|image| Arc::as_ptr(image) as u64),
      )
      .chain(
        (state.media.svg_images.iter())
          .map(|(id, (source, _))| hash(&|h| (id, Rc::as_ptr(source)).hash(h))),
      )
      .fold(0u64, u64::wrapping_add);
    renderer::count!(
      ImageHashes,
      state.media.images.len() + state.rasters.bitmaps.len() + state.media.svg_images.len()
    );
    state.layout.paint_images = (revisions, images);
  }
  let selection = (state.interaction.selection.iter())
    .map(|entry| hash(&|h| entry.hash(h)))
    .fold(0u64, u64::wrapping_add);
  let interaction = &state.interaction;
  let marks = (interaction.selection_caret, interaction.highlight_changes);
  let inputs = hash(&|h| (images, selection, marks).hash(h));
  std::mem::replace(&mut state.layout.paint_inputs, inputs) != inputs
}

#[cfg(test)]
mod tests {
  use super::*;

  fn hashed() -> u64 {
    let at = (renderer::perf::names().split(' '))
      .position(|name| name == "ImageHashes")
      .unwrap();
    renderer::perf::take()[at]
  }

  #[test]
  fn paint_inputs_hash_the_images_only_after_a_write() {
    let mut state = PageState::default();
    let image = || Arc::new(renderer::RenderImage::new(1, 1, vec![0; 4]));
    repaint(&mut state);
    state.media.images.insert(1, image());
    assert!(repaint(&mut state));
    hashed();
    assert!(!repaint(&mut state));
    assert_eq!(hashed(), 0);
    // A write that changes nothing hashes, and paints nothing.
    state.media.images.retain(|_, _| true);
    assert!(!repaint(&mut state));
    assert_eq!(hashed(), 1);
    // A decode, an animation frame, a new SVG source and a removal each paint.
    state.media.images.insert(1, image());
    assert!(repaint(&mut state));
    state.rasters.bitmaps.insert("a".into(), image());
    assert!(repaint(&mut state));
    state.media.svg_images.insert(1, ("<svg/>".into(), [1.; 2]));
    assert!(repaint(&mut state));
    state.media.images.remove(&1);
    assert!(repaint(&mut state));
    // A new map has a revision that no other map had.
    state.media.images.insert(2, image());
    assert!(repaint(&mut state));
    let mut maps = std::mem::take(&mut state.media.images);
    assert!(repaint(&mut state));
    std::mem::swap(&mut state.media.images, &mut maps);
    assert!(repaint(&mut state));
  }

  #[test]
  #[ignore = "benchmark"]
  fn paint_inputs_with_many_images_benchmark() {
    let mut state = PageState::default();
    for id in 0..10_000 {
      let image = Arc::new(renderer::RenderImage::new(1, 1, vec![0; 4]));
      state.media.images.insert(id, image.clone());
      if id % 10 == 0 {
        state.rasters.bitmaps.insert(id.to_string(), image);
        state
          .media
          .svg_images
          .insert(id, ("<svg/>".into(), [1.; 2]));
      }
    }
    repaint(&mut state);
    hashed();
    let start = std::time::Instant::now();
    for _ in 0..10_000 {
      assert!(!repaint(&mut state));
    }
    eprintln!("paint inputs: {:?} per frame", start.elapsed() / 10_000);
    assert_eq!(hashed(), 0);
  }
}
