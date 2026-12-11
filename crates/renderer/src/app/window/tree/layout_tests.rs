use super::grid_tests::{laid_out, place};
use crate::{Columns, Node, node, px};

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
