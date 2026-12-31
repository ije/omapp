use super::{Tree, index_of};
use crate::{Child, node, px, size};

fn live(tree: &Tree) -> usize {
  tree.slots.iter().filter(|slot| slot.live).count()
}

fn slot(tree: &Tree, id: usize) -> &super::Slot {
  &tree.slots[tree.index(id.into()).unwrap() as usize]
}

#[test]
fn retained_paint_snaps_to_the_same_pixel_after_a_scroll() {
  use crate::geometry::snap;
  for start in [25.49, 25.5, 25.51, 0.5, -0.5] {
    for by in [-106., -53., 53., 106.] {
      assert_eq!(snap(start) + by, snap(start + by));
    }
  }
  assert_eq!(snap(1.5), 1.);
}

#[test]
fn subtree_reuse_spans_prepaint_wrap_and_ancestor_skips() {
  let mut reuse = super::SubtreeReuse::default();
  reuse.kept(u32::MAX, Some(42));
  reuse.kept(0, Some(u32::MAX));
  reuse.kept(3, Some(0));
  assert_eq!(reuse.first, u32::MAX);
  for source in [u32::MAX - 1, u32::MAX, 0, 2, 3] {
    assert!(super::SubtreeReuse::covers(reuse.first, source, 3));
  }
  assert!(!super::SubtreeReuse::covers(reuse.first, u32::MAX - 2, 3));
  reuse.kept(6, Some(5));
  assert_eq!(reuse.first, 6);
  assert!(!super::SubtreeReuse::covers(reuse.first, 3, 6));
  reuse.visited(0, false, None);
  assert!(!reuse.stable_at(0, Some(0)));
  reuse.kept(1, Some(0));
  assert_eq!(reuse.first, 1);
  assert!(!super::SubtreeReuse::covers(reuse.first, u32::MAX, 1));
}

#[test]
fn kept_subtrees_link_and_dropped_boxes_free() {
  let mut tree = Tree::default();
  let viewport = size(px(100.), px(100.));
  let page = |rows: Vec<Child>| node().id(0usize).children(rows).into();
  let row = |id: usize| node().id(id).child(node().w(px(1.))).child("text").into();
  tree.begin(1., 0);
  tree.commit_root(page(vec![row(1), row(2), row(3)]), viewport, 1.);
  assert_eq!(live(&tree), 1 + 3 * 3);
  tree.begin(1., 0);
  let kept = slot(&tree, 2).children.clone();
  tree.commit_root(page(vec![row(1), Child::Kept(2usize.into())]), viewport, 1.);
  assert_eq!(live(&tree), 1 + 2 * 3);
  assert!(tree.contains(2usize) && !tree.contains(3usize));
  assert_eq!(slot(&tree, 2).children, kept);
  tree.begin(1., 0);
  let moved = node().id(4usize).child(Child::Kept(2usize.into())).into();
  tree.commit_root(page(vec![moved]), viewport, 1.);
  assert!(tree.contains(2usize) && !tree.contains(1usize));
  assert_eq!(live(&tree), 1 + 1 + 3);
  let parent = tree.index(4usize.into()).unwrap();
  assert_eq!(slot(&tree, 2).parent, parent);
  assert!(
    slot(&tree, 2)
      .children
      .iter()
      .all(|&child| { tree.slots[index_of(child) as usize].live })
  );
}

#[test]
fn mostly_free_arenas_compact() {
  let mut tree = Tree::default();
  let viewport = size(px(100.), px(100.));
  let page = |rows: usize, kept: bool| {
    let rows = (1..=rows).map(|id| match kept {
      true => Child::Kept(if id == 3 { 1999usize } else { id }.into()),
      _ => node().id(id).child(node()).into(),
    });
    node()
      .id(0usize)
      .children(rows.collect::<Vec<Child>>())
      .into()
  };
  tree.begin(1., 0);
  tree.commit_root(page(2000, false), viewport, 1.);
  for id in [1999usize, 2000] {
    let at = tree.index(id.into()).unwrap();
    tree.slots[at as usize].reuse.move_by(
      at,
      crate::point(px(0.), px(53.)),
      &mut tree.pending_motion,
    );
  }
  let before = tree.index(1999usize.into()).unwrap();
  let kept = slot(&tree, 1999).children.clone();
  tree.begin(1., 0);
  tree.commit_root(page(3, true), viewport, 1.).unwrap();
  tree.bury();
  let root = tree.root.unwrap();
  assert_eq!(tree.slots.len(), 1 + 3 * 2);
  assert_eq!(slot(&tree, 1999).children.len(), kept.len());
  let child = index_of(slot(&tree, 1999).children[0]);
  assert_eq!(
    tree.slots[child as usize].parent,
    tree.index(1999usize.into()).unwrap()
  );
  assert_eq!(slot(&tree, 1999).parent, root);
  let at = tree.index(1999usize.into()).unwrap();
  assert_ne!(at, before);
  assert_eq!(
    tree.pending_motion.iter().copied().collect::<Vec<_>>(),
    [at]
  );
  let reuse = &mut tree.slots[at as usize].reuse;
  reuse.move_by(at, crate::point(px(0.), px(-53.)), &mut tree.pending_motion);
  assert!(tree.pending_motion.is_empty());
  reuse.move_by(at, crate::point(px(0.), px(53.)), &mut tree.pending_motion);
  tree.begin(2., 0);
  assert!(tree.pending_motion.is_empty());
}

#[test]
fn arenas_compact_again_before_a_prepaint() {
  let mut tree = Tree::default();
  let viewport = size(px(100.), px(100.));
  let page = |rows: usize, kept: bool| {
    let rows = (1..=rows).map(|id| match kept {
      true => Child::Kept(id.into()),
      _ => node().id(id).into(),
    });
    node()
      .id(0usize)
      .children(rows.collect::<Vec<Child>>())
      .into()
  };
  tree.begin(1., 0);
  tree.commit_root(page(100_000, false), viewport, 1.);
  // A prepaint lists the z-indexed boxes in a box. Layouts for scripts can leave it out.
  let listed = [1usize, 100_000].map(|id| tree.index(id.into()).unwrap());
  let root = tree.root.unwrap();
  tree.slots[root as usize].cold_mut().listing = Box::new(listed);
  // Each build frees enough boxes to compact after its draw.
  for rows in [40_000, 5_000] {
    tree.begin(1., 0);
    tree.commit_root(page(rows, true), viewport, 1.);
    tree.bury();
    assert_eq!(tree.slots.len(), 1 + rows);
  }
  let first = tree.index(1usize.into()).unwrap();
  let root = tree.root.unwrap();
  assert_eq!(tree.slots[root as usize].listing(), [first, super::NONE]);
}

#[test]
fn kept_text_follows_the_inherited_style() {
  let mut tree = Tree::default();
  let viewport = size(px(100.), px(100.));
  let page = |font: f32, child: Child| {
    let mut page = node().id(0usize).child(child);
    page.style().text.set_font_size(px(font));
    page.into()
  };
  tree.begin(1., 0);
  tree.commit_root(page(10., node().id(1usize).child("a").into()), viewport, 1.);
  tree.begin(1., 0);
  tree.commit_root(page(20., Child::Kept(1usize.into())), viewport, 1.);
  let text = index_of(slot(&tree, 1).children[0]);
  assert_eq!(tree.slots[text as usize].text.font_size, px(20.));
  assert!(tree.slots[text as usize].cache.is_empty());
}

#[test]
fn paint_only_text_changes_keep_the_measured_state() {
  let mut tree = Tree::default();
  let viewport = size(px(100.), px(100.));
  let page = |color: u32, child: Child| {
    let mut page = node().id(0usize).child(child);
    page.style().text.set_color(crate::Color::hex(color));
    page.into()
  };
  let text = |tree: &Tree| index_of(slot(tree, 1).children[0]) as usize;
  let state = |tree: &Tree| tree.slots[text(tree)].state.clone().unwrap();
  tree.begin(1., 0);
  tree.commit_root(
    page(0xff0000ff, node().id(1usize).child("a").into()),
    viewport,
    1.,
  );
  let first = state(&tree);
  tree.begin(1., 0);
  tree.commit_root(page(0x0000ffff, Child::Kept(1usize.into())), viewport, 1.);
  assert_eq!(
    tree.slots[text(&tree)].text.color,
    crate::Color::hex(0x0000ffff)
  );
  assert!(std::rc::Rc::ptr_eq(&first, &state(&tree)));
  tree.begin(1., 0);
  tree.commit_root(
    page(0x00ff00ff, node().id(1usize).child("a").into()),
    viewport,
    1.,
  );
  assert_eq!(
    tree.slots[text(&tree)].text.color,
    crate::Color::hex(0x00ff00ff)
  );
  assert!(std::rc::Rc::ptr_eq(&first, &state(&tree)));
}

#[test]
fn patches_replace_kept_boxes_in_place() {
  let mut tree = Tree::default();
  let viewport = size(px(100.), px(100.));
  let field = |width: f32| node().id(2usize).w(px(width)).child(node().child("a"));
  let page = |child: Child| {
    node()
      .id(0usize)
      .child(node().id(1usize).child(child))
      .into()
  };
  let width = |tree: &Tree| slot(tree, 2).style.size.width;
  tree.begin(1., 0);
  tree.commit_root(page(field(10.).into()), viewport, 1.);
  let (parent, own, inner) = (
    tree.index(1usize.into()).unwrap(),
    tree.index(2usize.into()).unwrap(),
    slot(&tree, 2).children.clone(),
  );
  let slots = live(&tree);
  tree.begin(1., 0);
  tree.commit_root(Child::Kept(0usize.into()), viewport, 1.);
  tree.patch_all([field(20.)], 1.);
  assert_eq!(width(&tree), px(20.).into());
  assert_eq!(slot(&tree, 1).children, [(own as usize).into()]);
  assert_eq!(slot(&tree, 2).parent, parent);
  assert_eq!(slot(&tree, 2).children, inner);
  assert_eq!(live(&tree), slots);
  tree.begin(1., 0);
  tree.commit_root(page(field(30.).into()), viewport, 1.);
  tree.patch_all([field(40.)], 1.);
  assert_eq!(
    width(&tree),
    px(30.).into(),
    "a box built in this pass keeps its build"
  );
}

#[test]
fn patches_keep_the_layout_caches_around_a_box_with_the_same_layout() {
  let mut tree = Tree::default();
  let viewport = size(px(100.), px(100.));
  let field = |width: f32, color: u32| {
    node()
      .id(2usize)
      .w(px(width))
      .bg(crate::Color::hex(color))
      .child(node().child("a"))
  };
  let page = node()
    .id(0usize)
    .child(node().id(1usize).child(field(10., 0xff0000ff)));
  tree.begin(1., 0);
  tree.commit_root(page.into(), viewport, 1.);
  let parent = tree.index(1usize.into()).unwrap() as usize;
  let cached = |tree: &mut Tree, patch| {
    tree.begin(1., 0);
    tree.commit_root(Child::Kept(0usize.into()), viewport, 1.);
    let inputs = taffy::LayoutInput {
      run_mode: taffy::RunMode::PerformLayout,
      ..taffy::LayoutInput::HIDDEN
    };
    tree.slots[parent]
      .cache
      .store(&inputs, taffy::LayoutOutput::HIDDEN);
    tree.patch_all([patch], 1.);
    !tree.slots[parent].cache.is_empty()
  };
  assert!(cached(&mut tree, field(10., 0x0000ffff)), "a new color");
  assert!(!cached(&mut tree, field(20., 0x0000ffff)), "a new width");
}

#[test]
fn new_colors_keep_the_layout_and_replace_the_text_runs_and_hooks() {
  use std::{cell::Cell, rc::Rc};
  struct Counted(Rc<Cell<u32>>);
  impl crate::Hooks for Counted {
    fn release(&self) {
      self.0.set(self.0.get() + 1);
    }
  }
  let [outer, inner] = [Rc::new(Cell::new(0)), Rc::new(Cell::new(0))];
  let run = |color: u32| {
    Rc::from([crate::TextRun {
      len: 1,
      color: crate::Color::hex(color),
      ..Default::default()
    }])
  };
  let mut tree = Tree::default();
  let viewport = size(px(100.), px(100.));
  // The text of the box is its own, and the hooks of the text are the inner ones of its chain.
  let mut field = node()
    .id(2usize)
    .bg(crate::Color::hex(0xff0000ff))
    .adopt(crate::text("a", Some(run(0x000000ff))).hooks(Counted(inner.clone())))
    .hooks(Counted(outer.clone()));
  field.style().text.set_color(crate::Color::hex(0x000000ff));
  let page = node().id(0usize).child(node().id(1usize).child(field));
  tree.begin(1., 0);
  tree.commit_root(page.into(), viewport, 1.);
  let parent = tree.index(1usize.into()).unwrap() as usize;
  let state = slot(&tree, 2).state.clone().unwrap();
  tree.begin(1., 0);
  tree.commit_root(Child::Kept(0usize.into()), viewport, 1.);
  let inputs = taffy::LayoutInput {
    run_mode: taffy::RunMode::PerformLayout,
    ..taffy::LayoutInput::HIDDEN
  };
  tree.slots[parent]
    .cache
    .store(&inputs, taffy::LayoutOutput::HIDDEN);
  assert_eq!(tree.text_of(2usize), Some(Some("a")));
  let green = crate::Color::hex(0x00ff00ff);
  tree.recolor_all(
    &mut vec![crate::Recolor {
      key: 2usize.into(),
      background: Some(green),
      border_color: None,
      color: Some(green),
      text: Some((
        2usize.into(),
        run(0x00ff00ff),
        Rc::new(Counted(inner.clone())),
      )),
    }],
    1.,
  );
  let own = slot(&tree, 2);
  assert_eq!(own.style.background, Some(green));
  assert_eq!(own.text.color, green);
  let kept = own.state.clone().unwrap();
  let text = kept.downcast_ref::<super::TextState>().unwrap();
  assert!(Rc::ptr_eq(&state, &kept), "the text keeps its measure");
  assert_eq!(text.runs()[0].color, green);
  assert_eq!(
    [outer.get(), inner.get()],
    [0, 1],
    "only the hooks of the text go"
  );
  assert!(own.reuse.placed.is_none());
  assert!(
    !tree.slots[parent].cache.is_empty(),
    "the box around keeps its layout"
  );
}

#[cfg(debug_assertions)]
#[test]
fn copies_match_their_paint_but_for_rounding() {
  let same = |now: &str, last: &str| super::same_records(&[now.into()], &[last.into()]);
  assert!(same("-1 [1966.2743, 2.0]", "-1 [1966.2744, 2.0]"));
  assert!(!same("-1 [1966.27, 2.0]", "-1 [1966.52, 2.0]"));
  assert!(!same("-1 [1966.27, 2.0]", "-1 [1966.27, 3.0]"));
}

#[test]
fn compaction_and_new_scales_move_the_held_boundaries() {
  let mut tree = Tree::default();
  let viewport = size(px(100.), px(100.));
  let page = |rows: usize, text: &'static str| {
    let mut float = node().id(1usize).w(px(10.)).h(px(10.)).child(text);
    float.style().flow = crate::Flow::FLOAT;
    let rows = (2..rows + 2).map(|id| node().id(id).child(node()).into());
    let children = rows.chain([float.into()]).collect::<Vec<Child>>();
    node().id(0usize).children(children).into()
  };
  tree.begin(1., 0);
  tree.commit_root(page(2000, "a"), viewport, 1.);
  let float = tree.index(1usize.into()).unwrap();
  let inputs = taffy::LayoutInput {
    run_mode: taffy::RunMode::PerformLayout,
    ..taffy::LayoutInput::HIDDEN
  };
  let slot = &mut tree.slots[float as usize];
  slot.cold_mut().inputs = Some(inputs);
  slot.cache.store(&inputs, taffy::LayoutOutput::HIDDEN);
  tree.begin(1., 0);
  tree.commit_root(page(3, "b"), viewport, 1.);
  assert_eq!(tree.bounded, [float]);
  tree.bury();
  assert_eq!(tree.bounded, [tree.index(1usize.into()).unwrap()]);
  tree.begin(2., 0);
  assert!(tree.bounded.is_empty());
}

#[test]
fn a_new_overflow_clears_the_far_corners_of_all_boxes() {
  let mut tree = Tree::default();
  let viewport = size(px(100.), px(100.));
  let page = |overflow: crate::Overflow, kept: bool| {
    let mut row = node().id(1usize).child(node().id(2usize));
    row.style().overflow = crate::point(overflow, overflow);
    let rows = (3..6usize).map(|id| match kept {
      true => Child::Kept(id.into()),
      false => node().id(id).child(node()).into(),
    });
    let children = [row.into()].into_iter().chain(rows);
    node()
      .id(0usize)
      .children(children.collect::<Vec<Child>>())
      .into()
  };
  let corners = Some([crate::point(1., 1.); 2]);
  tree.begin(1., 0);
  tree.commit_root(page(crate::Overflow::Visible, false), viewport, 1.);
  tree
    .slots
    .iter_mut()
    .for_each(|slot| slot.cold_mut().far = [corners; 2]);
  tree.begin(1., 0);
  tree.commit_root(page(crate::Overflow::Visible, true), viewport, 1.);
  assert!(tree.slots.iter().any(|slot| slot.far() == [corners; 2]));
  tree.begin(1., 0);
  tree.commit_root(page(crate::Overflow::Hidden, true), viewport, 1.);
  assert!(tree.slots.iter().all(|slot| slot.far() == [None; 2]));
}

#[test]
fn a_new_scale_releases_the_hooks_of_all_boxes() {
  use std::{cell::Cell, rc::Rc};
  struct Counted(Rc<Cell<u32>>);
  impl crate::Hooks for Counted {
    fn release(&self) {
      self.0.set(self.0.get() + 1);
    }
  }
  let released = Rc::new(Cell::new(0));
  let mut tree = Tree::default();
  let page = node()
    .id(0usize)
    .child(node().id(1usize).hooks(Counted(released.clone())));
  tree.begin(1., 0);
  tree.commit_root(page.into(), size(px(100.), px(100.)), 1.);
  tree.begin(2., 0);
  assert_eq!(released.get(), 1);
}

#[test]
fn rigid_boxes_follow_their_text_and_children() {
  let mut tree = Tree::default();
  let viewport = size(px(100.), px(100.));
  let rigid = |tree: &Tree, id: usize| slot(tree, id).flow_state & super::RIGID != 0;
  let page = |nowrap: bool, grid: bool| {
    let row = node()
      .id(1usize)
      .flex()
      .flex_row()
      .child(node().id(2usize).child("text"));
    let row = if nowrap { row.whitespace_nowrap() } else { row };
    let outer = node().id(0usize).child(row);
    if grid { outer.grid() } else { outer }.into()
  };
  tree.begin(1., 0);
  tree.commit_root(page(true, false), viewport, 1.);
  assert!(rigid(&tree, 2) && rigid(&tree, 1) && rigid(&tree, 0));
  // A kept box takes the white space of its new parent, and the boxes around it follow.
  tree.begin(1., 0);
  let row = node()
    .id(1usize)
    .flex()
    .flex_row()
    .child(Child::Kept(2usize.into()));
  tree.commit_root(node().id(0usize).child(row).into(), viewport, 1.);
  assert!(!rigid(&tree, 2) && !rigid(&tree, 1) && !rigid(&tree, 0));
  tree.begin(1., 0);
  tree.commit_root(page(true, true), viewport, 1.);
  assert!(rigid(&tree, 1) && !rigid(&tree, 0));
}

#[test]
fn compaction_keeps_no_old_slots_in_the_floats_of_a_box() {
  let mut tree = Tree::default();
  let mut float = node().id(3usize).w(px(10.)).h(px(10.));
  float.style().flow = crate::Flow::LEFT;
  float.style().outside = Some(std::rc::Rc::new(crate::Outside {
    key: 1,
    points: Box::new(|_| Vec::new()),
    margin: 0.,
    rows: Default::default(),
  }));
  let mut inner = node().id(2usize).flex().flex_col().child(float);
  inner.style().flow = crate::Flow::BLOCK;
  let rows = (10..3000usize).map(|id| node().id(id));
  let page = node().id(1usize).flex().flex_col().child(inner);
  let page = node().child(node().children(rows)).child(page);
  super::grid_tests::lay_out(&mut tree, page, 100.);
  let shape = |tree: &Tree| {
    let cold = slot(tree, 2).cold.as_ref().unwrap();
    cold.spill.as_ref().map(|(floats, ..)| floats[0].shape)
  };
  let old = tree.index(3usize.into());
  assert_eq!(shape(&tree), Some(old));
  tree.begin(1., 0);
  let page = node().id(0usize).child(Child::Kept(1usize.into()));
  tree.commit_root(page.into(), size(px(100.), px(100.)), 1.);
  tree.bury();
  let new = tree.index(3usize.into());
  assert_ne!(new, old);
  assert!(shape(&tree).is_none_or(|shape| shape == new));
}

#[test]
fn patches_that_release_many_boxes_keep_the_slots_of_the_build() {
  let mut tree = Tree::default();
  let viewport = size(px(100.), px(100.));
  let rows = |id: usize, count: usize| node().id(id).children((0..count).map(|_| node()));
  tree.begin(1., 0);
  let page = node().id(0usize).children([rows(1, 14000), rows(2, 20000)]);
  tree.commit_root(page.into(), viewport, 1.);
  tree.begin(1., 0);
  let page = node().id(0usize).child(Child::Kept(1usize.into()));
  let root = tree.commit_root(page.into(), viewport, 1.);
  tree.patch_all([rows(1, 0)], 1.);
  assert_eq!(root.map(index_of), tree.root);
  tree.bury();
  assert_eq!(tree.slots.len(), 2);
}

#[test]
fn new_orphans_and_widows_lay_out_the_text_again() {
  let mut tree = Tree::default();
  let viewport = size(px(100.), px(100.));
  let page = |kept: [u8; 2], child: Child| {
    let mut page = node().id(0usize).child(child);
    page.text_style().set_lines_kept(kept);
    page.into()
  };
  let inputs = taffy::LayoutInput {
    run_mode: taffy::RunMode::PerformLayout,
    ..taffy::LayoutInput::HIDDEN
  };
  tree.begin(1., 0);
  tree.commit_root(
    page([2, 2], node().id(1usize).child("a").into()),
    viewport,
    1.,
  );
  for (kept, child) in [
    ([3, 2], Child::Kept(1usize.into())),
    ([3, 3], node().id(1usize).child("a").into()),
  ] {
    for slot in &mut tree.slots {
      slot.cache.store(&inputs, taffy::LayoutOutput::HIDDEN);
    }
    tree.begin(1., 0);
    tree.commit_root(page(kept, child), viewport, 1.);
    assert!(tree.slots.iter().all(|slot| slot.cache.is_empty()));
  }
}
