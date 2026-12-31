use super::grid_tests::{laid_out, place};
use crate::{Collapse, Columns, Flow, Node, node, px};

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
