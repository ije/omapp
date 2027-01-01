use super::Tree;
use super::grid_tests::{laid_out, lay_out, place, relay};
use crate::{Break, Child, Collapse, Columns, Escape, Flow, Node, node, px};

// A box with columns, as the runtime builds it: a set whose first child is the flow, with blocks `height` tall.
fn multicol(count: u16, width: Option<f32>, blocks: &[f32]) -> Node {
  let mut set = node().id(2usize).flex().flex_col().w_full().flex_shrink_0();
  set.style().columns = Some(Box::new(Columns {
    count,
    gap: px(10.),
    width: width.map(px),
    height: None,
    fill: false,
  }));
  let flow = node().id(3usize).flex().flex_col().w_full();
  let blocks = blocks.iter().map(|&height| node().h(px(height)));
  node().id(1usize).child(set.child(flow.children(blocks)))
}

#[test]
fn column_sets_take_the_number_of_columns_from_their_used_width() {
  let columns = |count, width: Option<f32>| Columns {
    count,
    gap: px(10.),
    width: width.map(px),
    height: None,
    fill: false,
  };
  assert_eq!(columns(0, Some(60.)).used(300.), 4);
  assert_eq!(columns(3, Some(60.)).used(300.), 3);
  assert_eq!(columns(3, None).used(10.), 3);
  assert_eq!(columns(0, Some(60.)).used(20.), 1);
  assert_eq!(columns(0, Some(60.)).column(300.), 67.5);
  for (width, column, height) in [(300., 67.5, 20.), (150., 70., 40.)] {
    let tree = laid_out(multicol(0, Some(60.), &[20.; 4]), width);
    assert_eq!(place(&tree, 3)[2], column);
    assert_eq!(place(&tree, 2)[3], height);
  }
}

#[test]
fn column_sets_that_fit_their_content_are_at_least_a_column_wide() {
  // Like Chrome, a flex item with columns is as wide as its count of columns, each at least `column-width` wide, and
  // an `auto` count is one column.
  let fit = |inner: Node| node().id(5usize).flex().flex_row().child(inner);
  let tree = laid_out(fit(multicol(0, Some(60.), &[20.; 2])), 400.);
  assert_eq!(place(&tree, 2)[2], 60.);
  let tree = laid_out(fit(multicol(2, Some(60.), &[20.; 2])), 400.);
  assert_eq!(place(&tree, 2)[2], 130.);
}

#[test]
fn size_containment_sizes_boxes_as_empty_and_lays_out_their_children_in_them() {
  let contained = |axes: [Option<f32>; 2]| {
    let mut item = node()
      .id(2usize)
      .child(node().id(3usize).w(px(100.)).h(px(40.)));
    item.style().contained = axes;
    item
  };
  // In a flex row, the width of the item is its content width, and its height stretches to the row.
  let row = |item: Node| node().id(1usize).flex().flex_row().child(item);
  let tree = laid_out(row(contained([Some(30.), Some(5.)])), 400.);
  assert_eq!(place(&tree, 2), [0., 0., 30., 5.]);
  assert_eq!(place(&tree, 3), [0., 0., 100., 40.]);
  let tree = laid_out(row(contained([Some(0.), None])), 400.);
  assert_eq!(place(&tree, 2), [0., 0., 0., 40.]);
  // A block keeps the width that its parent gives it.
  let tree = laid_out(
    node().id(1usize).child(contained([Some(0.), Some(0.)])),
    400.,
  );
  assert_eq!(place(&tree, 2), [0., 0., 400., 0.]);
}

#[test]
fn a_max_content_item_keeps_its_width_in_the_min_content_of_its_row() {
  // Like Chrome, the item gives its max-content width of 60px to the min-content width of the row, though the
  // max-content pass of the row asked the same question for its automatic minimum, which is 30px.
  let sizing = |width| {
    Some(std::rc::Rc::new(crate::Sizing {
      key: width as u64,
      width: Some((width, Box::new(|found| found))),
      height: None,
      width_limits: None,
      ratio: None,
      definite: false,
    }))
  };
  let words = (0..2).map(|_| node().w(px(30.)).h(px(10.)));
  let mut item = node().id(2usize).flex().flex_wrap().children(words);
  item.style().sizing = sizing(crate::ContentWidth::Max);
  let mut row = node().id(1usize).flex().child(item);
  row.style().sizing = sizing(crate::ContentWidth::Fit);
  row.style().align_self = Some(crate::AlignItems::FlexStart);
  let tree = laid_out(node().flex().flex_col().w(px(40.)).child(row), 400.);
  assert_eq!([place(&tree, 1)[2], place(&tree, 2)[2]], [60., 60.]);
}

#[test]
fn flex_factors_below_one_take_their_share_of_the_free_space_without_the_gaps() {
  // CSS Flexbox 9.7: the free space is 300 - 20 - 100 = 180px, and a factor of 0.5 takes 90px of it.
  let row = |items: [Node; 2]| {
    let mut row = node().id(1usize).flex().flex_row().items_center();
    row.style().gap.width = px(20.).into();
    laid_out(row.w(px(300.)).h(px(20.)).children(items), 1000.)
  };
  let mut grows = node().id(2usize).h(px(10.));
  (grows.style().flex_grow, grows.style().flex_basis) = (0.5, px(0.).into());
  let tree = row([
    grows,
    node().id(3usize).w(px(100.)).h(px(10.)).flex_shrink_0(),
  ]);
  assert_eq!([place(&tree, 2)[2], place(&tree, 3)[0]], [90., 110.]);
  // The items are 120px too wide, and a factor of 0.5 takes 60px of it.
  let shrinks = node().id(2usize).w(px(300.)).h(px(10.)).flex_shrink(0.5);
  let tree = row([
    shrinks,
    node().id(3usize).w(px(100.)).h(px(10.)).flex_shrink_0(),
  ]);
  assert_eq!([place(&tree, 2)[2], place(&tree, 3)[0]], [240., 260.]);
}

// A block in the formatting context of its parent, whose margins collapse.
fn block(id: usize) -> Node {
  let mut block = node().id(id).flex().flex_col();
  let style = block.style();
  (style.block, style.flow) = (true, Flow::BLOCK);
  style.collapse = Collapse::BLOCK | Collapse::START | Collapse::END;
  block
}

#[test]
fn nested_blocks_with_a_float_and_a_negative_margin_lay_out_in_linear_time() {
  let work = |depth: usize| {
    let mut float = node().w(px(100.)).h(px(10.));
    float.style().flow = Flow::LEFT;
    let inner = block(1).child(block(2).h(px(5.))).child(float);
    let mut page = inner.child(block(3).h(px(20.)).mt(px(-1.)));
    for level in 1..depth {
      let first = block(level * 10).h(px(5.));
      page = block(level * 10 + 1).mt(px(2.)).child(first).child(page);
    }
    crate::perf::take_count(crate::perf::Count::Size);
    crate::perf::take_count(crate::perf::Count::Perform);
    let tree = laid_out(page, 300.);
    assert_eq!(place(&tree, 3)[1], 4.);
    crate::perf::take_count(crate::perf::Count::Size)
      + crate::perf::take_count(crate::perf::Count::Perform)
  };
  let [short, long] = [work(5), work(10)];
  assert!(long < short * 3, "{short} for 5 levels, {long} for 10");
}

#[test]
fn new_columns_containment_breaks_and_containing_blocks_lay_out_again() {
  // `lay_out` checks each layout against one without caches.
  let mut tree = Tree::default();
  for (count, height) in [(2, 40.), (4, 20.), (1, 80.)] {
    lay_out(&mut tree, multicol(count, None, &[20.; 4]), 300.);
    assert_eq!(place(&tree, 2)[3], height);
  }
  let mut tree = Tree::default();
  for (axes, height) in [([None; 2], 40.), ([None, Some(5.)], 5.), ([None; 2], 40.)] {
    let mut item = node().id(2usize).child(node().h(px(40.)));
    item.style().contained = axes;
    lay_out(&mut tree, item, 300.);
    assert_eq!(place(&tree, 2)[3], height);
  }
  let mut tree = Tree::default();
  for (breaks, height) in [(0, 20.), (Break::AVOID_INSIDE, 40.), (0, 20.)] {
    let mut set = multicol(2, None, &[]);
    let Child::Node(mut columns) = set.take_children().remove(0) else {
      unreachable!()
    };
    let mut block = node().id(4usize).flex().flex_col();
    block.style().breaks = breaks;
    let rows = (0..2).map(|_| node().h(px(20.)).flex_shrink_0());
    let flow = node().id(3usize).flex().flex_col().w_full();
    columns.take_children();
    let set = set.child(columns.child(flow.child(block.children(rows))));
    lay_out(&mut tree, set, 300.);
    assert_eq!(place(&tree, 2)[3], height);
  }
  // A box that shrinks to fit takes the room of its containing block: 100px, then 300px.
  let mut tree = Tree::default();
  for (contains, width) in [(1, 100.), (0, 300.), (1, 100.)] {
    let words = (0..4).map(|_| node().w(px(90.)).h(px(10.)));
    let mut item = node().id(3usize).absolute().flex().flex_wrap();
    item.style().escape = Escape::ABSOLUTE;
    let mut parent = node().id(2usize).w(px(100.)).h(px(10.));
    parent.style().contains = contains;
    let child = parent.child(item.children(words));
    lay_out(&mut tree, node().id(1usize).child(child), 300.);
    assert_eq!(place(&tree, 3)[2], width);
  }
}

#[test]
fn a_column_measures_its_items_at_their_limited_width() {
  // The three words of 60px take three lines in 100px and two in 130px, and the item has a flex basis of 0.
  let column = |limit: fn(Node) -> Node| {
    let words = (0..3).map(|_| node().w(px(60.)).h(px(10.)));
    let mut item = limit(node().id(2usize).flex().flex_wrap().flex_1());
    item.style().flex_basis = px(0.).into();
    let column = node()
      .id(1usize)
      .flex()
      .flex_col()
      .child(item.children(words));
    laid_out(column, 1000.)
  };
  let sizes = |tree: &Tree| [place(tree, 1)[3], place(tree, 2)[2], place(tree, 2)[3]];
  assert_eq!(
    sizes(&column(|item| item.w_full().max_w(px(100.)))),
    [30., 100., 30.]
  );
  assert_eq!(
    sizes(&column(|item| item.w(px(50.)).min_w(px(130.)))),
    [20., 130., 20.]
  );
  let boxed = column(|mut item| {
    item.style().content_box = true;
    item.style().padding.left = px(20.).into();
    item.max_w(px(100.))
  });
  assert_eq!(sizes(&boxed), [30., 120., 30.]);
}

fn floats(count: usize) -> impl Iterator<Item = Node> {
  (0..count).map(|_| {
    let mut float = node().w(px(100.)).h(px(10.));
    float.style().flow = Flow::LEFT;
    float
  })
}

#[test]
fn boxes_that_fit_their_floats_take_the_limits_of_blocks_and_the_room() {
  // CSS Sizing 3, 5.1: the contribution of a block to the content width of its parent is within its own limits.
  let fit = |limit: fn(Node) -> Node, count| {
    let mut inner = limit(node().id(3usize).flex().flex_col());
    inner.style().flow = Flow::BLOCK;
    let outer = node().id(2usize).flex().flex_col();
    let row = node().id(1usize).flex().flex_row();
    laid_out(row.child(outer.child(inner.children(floats(count)))), 1000.)
  };
  let tree = fit(|inner| inner.max_w(px(200.)), 4);
  assert_eq!(place(&tree, 2), [0., 0., 200., 20.]);
  let tree = fit(|inner| inner.min_w(px(300.)), 1);
  assert_eq!(place(&tree, 2), [0., 0., 300., 10.]);
  // CSS 2, 10.3.5: `min(max(min-content, room), max-content)`, so ten floats of 100px fill a room of 500px.
  let item = node().id(2usize).flex().flex_col().children(floats(10));
  let mut column = node().id(1usize).flex().flex_col().w(px(500.));
  column.style().align_items = Some(crate::AlignItems::Center);
  let tree = laid_out(column.child(item), 1000.);
  assert_eq!(place(&tree, 2), [0., 0., 500., 20.]);
}

#[test]
fn a_box_that_becomes_empty_in_place_collapses_the_margins_around_it() {
  let mut tree = Tree::default();
  let inner = |height: f32| block(4).h(px(height));
  let section = block(2).mt(px(16.)).mb(px(16.)).child(inner(40.));
  let page = block(1).child(block(5).h(px(10.))).child(section);
  lay_out(&mut tree, page.child(block(3).h(px(10.))), 300.);
  assert_eq!(place(&tree, 3)[1], 82.);
  // The margins of 16px around the empty box are one margin, and they are two again around its height.
  for (height, y) in [(0., 26.), (40., 82.)] {
    tree.begin(1., 0);
    tree.commit_root(
      Child::Kept(0usize.into()),
      crate::size(px(300.), px(600.)),
      1.,
    );
    tree.patch_all([inner(height)], 1.);
    relay(&mut tree, 300.);
    assert_eq!(place(&tree, 3)[1], y);
  }
}

#[test]
fn escaped_boxes_inside_escaped_boxes_take_their_place_from_the_outer_ones() {
  // A transformed box holds a static wrapper at 5,5, an absolute box at 50,60 in it, and a fixed box at 10,10 in that.
  // Kept boxes give the slots another order for each `pad`.
  for pad in 0..16usize {
    let fixed = || {
      let mut fixed = node().id(4usize).absolute().left(px(10.)).top(px(10.));
      (fixed.style().escape, fixed.style().placed) = (Escape::FIXED, 3);
      fixed.w(px(10.)).h(px(10.))
    };
    let mut tree = Tree::default();
    let early = node().children((10..10 + pad).map(|id| node().id(id)));
    let early = match pad % 2 {
      0 => early,
      _ => early.child(node().id(3usize)),
    };
    lay_out(&mut tree, early, 300.);
    let mut popover = node().id(3usize).absolute().left(px(50.)).top(px(60.));
    (popover.style().escape, popover.style().placed) = (Escape::ABSOLUTE, 3);
    popover.style().contains = Escape::ABSOLUTE;
    let wrapper = node().id(2usize).ml(px(5.)).w(px(100.)).h(px(100.));
    let mut outer = node().id(1usize).flex().w(px(200.)).h(px(200.));
    outer.style().contains = Escape::ABSOLUTE | Escape::FIXED;
    let popover = popover.w(px(20.)).h(px(20.)).child(fixed());
    lay_out(&mut tree, outer.child(wrapper.child(popover)), 300.);
    tree.contain(crate::size(px(300.), px(600.)), 1.);
    let places = [3, 4].map(|id| place(&tree, id)[..2].to_vec());
    assert_eq!(
      places,
      [[45., 60.], [-40., -50.]],
      "with {pad} boxes before"
    );
  }
}

#[test]
fn floats_go_below_the_first_ones_that_leave_them_room() {
  // The float of 40x30 stays beside three rows, though the floats after it end before it.
  let mut page = node().id(1usize).flex().flex_col();
  for (id, height) in [(2, 30.), (3, 10.), (4, 10.), (5, 10.), (6, 10.)] {
    let mut float = node().id(id).w(px(40.)).h(px(height));
    float.style().flow = Flow::LEFT;
    page = page.child(float);
  }
  let tree = laid_out(page, 100.);
  let places = [2, 3, 4, 5, 6].map(|id| place(&tree, id)[..2].to_vec());
  assert_eq!(
    places,
    [[0., 0.], [40., 0.], [40., 10.], [40., 20.], [0., 30.]]
  );
}
