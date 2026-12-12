use super::Build;
use super::create::create;
use super::kept::Read;
use super::query::passed;
use renderer::Child;

// A kept box that takes new colors equals the box that a build gives.
pub(crate) fn recolored(child: &Child, recolor: &renderer::Recolor, tree: &renderer::Tree) {
  let key = recolor.key;
  let Child::Node(node) = child else {
    panic!("box {key:?} that takes new colors is kept in its build");
  };
  let style = tree.style_of(key).map(|style| recolor.apply(style));
  assert!(
    node.element_id() == Some(key) && style.as_ref() == Some(node.style_ref()),
    "box {key:?} that takes new colors has another style than a build gives: {style:?} instead of {:?}",
    node.style_ref()
  );
  assert_eq!(
    tree.child_count(key),
    Some(node.kids().len()),
    "box {key:?} that takes new colors has other children than a build gives"
  );
  let mut texts = std::iter::once(&**node)
    .chain(node.kids().iter().filter_map(|kid| match kid {
      Child::Node(kid) if kid.text_content().is_some() => Some(&**kid),
      _ => None,
    }))
    .filter(|node| node.text_content().is_some());
  let same = match (&recolor.text, texts.next()) {
    (Some((key, runs, _)), Some(text)) => {
      let (content, fresh) = text.text_content().unwrap();
      (text.element_id() == Some(*key) || std::ptr::eq(text, &**node) && *key == recolor.key)
        && tree.text_of(*key) == Some(Some(content))
        && fresh.is_some_and(|fresh| **runs == *fresh)
    }
    (None, None) => true,
    // Text without runs takes the color of its box.
    (None, Some(text)) => text.text_content().is_some_and(|(_, runs)| runs.is_none()),
    _ => false,
  };
  assert!(
    same,
    "box {key:?} that takes new colors has other text than a build gives"
  );
}

pub(crate) fn same_in_place(
  fresh: &Child,
  placed: &[renderer::Node],
  tree: &renderer::Tree,
  recolored: &[renderer::Recolor],
) {
  fn find(child: &Child, id: renderer::NodeKey) -> Option<&renderer::Node> {
    let Child::Node(node) = child else {
      return None;
    };
    if node.element_id() == Some(id) {
      return Some(node);
    }
    node.kids().iter().find_map(|kid| find(kid, id))
  }
  fn same(
    fresh: &renderer::Node,
    placed: &renderer::Node,
    tree: &renderer::Tree,
    recolored: &[renderer::Recolor],
  ) {
    let id = fresh.element_id();
    assert!(
      fresh.style_ref() == placed.style_ref(),
      "box {id:?} built in place has another style than a full build gives"
    );
    assert!(
      fresh.text_content() == placed.text_content(),
      "box {id:?} built in place has other text than a full build gives"
    );
    assert_eq!(
      fresh.kids().len(),
      placed.kids().len(),
      "box {id:?} built in place has other children than a full build gives"
    );
    for (fresh, placed) in fresh.kids().iter().zip(placed.kids()) {
      match (fresh, placed) {
        // A build in place has no view to cull in, so it keeps the boxes that a full build makes spacers for.
        (Child::Node(fresh), _)
          if fresh.style_ref().scroll_anchor & renderer::ScrollAnchor::STANDS_IN != 0 => {}
        (Child::Node(fresh), Child::Node(placed)) => same(fresh, placed, tree, recolored),
        (Child::Node(fresh), Child::Kept(kept)) => {
          let style = tree.style_of(*kept).map(|style| {
            match recolored.iter().rfind(|recolor| recolor.key == *kept) {
              Some(recolor) => recolor.apply(style),
              None => style.clone(),
            }
          });
          assert!(
            style.as_ref() == Some(fresh.style_ref()),
            "box {kept:?} kept in a box built in place has another style than a full build gives"
          )
        }
        _ => {}
      }
    }
  }
  for node in placed {
    if let Some(id) = node.element_id()
      && let Some(fresh) = find(fresh, id)
    {
      same(fresh, node, tree, recolored);
    }
  }
}

thread_local! {
  // The box that a debug build builds to check its new colors, which traces name apart.
  pub(crate) static RECOLORING: std::cell::Cell<usize> = const { std::cell::Cell::new(usize::MAX) };
  // A debug build whose boxes the tree does not take, so they keep no state of the view.
  pub(crate) static SHADOW: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(super) static TRACE: std::sync::LazyLock<bool> =
  std::sync::LazyLock::new(|| std::env::var_os("OMAPP_TRACE_BUILDS").is_some());

pub(super) fn check(
  build: &Build<'_>,
  id: usize,
  containing: [f32; 2],
  container: [f32; 2],
  mark: usize,
  printed: usize,
) {
  let culls = std::cell::Cell::new([0; 2]);
  let shadow = Build {
    ancestors: build.ancestors.clone(),
    perspective: build.perspective.clone(),
    zone: None,
    culls: &culls,
    checking: true,
    extra: Default::default(),
    plan: Default::default(),
    ..*build
  };
  let start = build.reads.borrow().len();
  let fresh = renderer::muted!(create(&shadow, id, containing, container));
  let depth = build.ancestors.len();
  let set = |reads: &[Read]| {
    let mut set: Vec<_> = reads
      .iter()
      .filter(|read| usize::from(read.scope) <= depth)
      .map(|read| (read.query, usize::from(read.reader) > depth, read.value))
      .collect();
    set.sort_unstable_by_key(|&(query, below, _)| (query, below));
    set.dedup_by_key(|&mut (query, below, _)| (query, below));
    set
  };
  let mut log = build.reads.borrow_mut();
  // A kept box passes its reads on as its parent holds them.
  for read in &mut log[start..] {
    read.query = passed(
      build.styles,
      id,
      read.query,
      usize::from(read.reader) > depth,
    );
  }
  let (kept, now) = (set(&log[mark..start]), set(&log[start..]));
  log.truncate(start);
  drop(log);
  let tag = &build.doc.nodes[id].tag;
  assert!(
    kept == now,
    "kept box {id} <{tag}> reads otherwise when built again: {:?} instead of {:?}",
    now.iter().map(|read| read.0).collect::<Vec<_>>(),
    kept.iter().map(|read| read.0).collect::<Vec<_>>()
  );
  let field = super::text_field(&build.doc.nodes[id], &build.styles.values[id]);
  let print = print(&shadow, printed + 1, id.into(), field, &fresh);
  let mut prints = build.prints.borrow_mut();
  assert_eq!(
    prints[printed].1, print,
    "kept box {id} <{tag}> builds otherwise when built again"
  );
  prints.truncate(printed + 1);
}

pub(super) fn print(
  build: &Build<'_>,
  from: usize,
  key: renderer::NodeKey,
  field: bool,
  child: &Child,
) -> u64 {
  use std::hash::Hasher;
  struct Hashed(rustc_hash::FxHasher);
  impl std::fmt::Write for Hashed {
    fn write_str(&mut self, text: &str) -> std::fmt::Result {
      self.0.write(text.as_bytes());
      Ok(())
    }
  }
  fn walk(hasher: &mut Hashed, child: &Child, below: &[u64], field: bool) {
    let Child::Node(node) = child else {
      return;
    };
    let _ = std::fmt::Write::write_fmt(hasher, format_args!("{:?}", node.style_ref()));
    // Warning: a field builds again on its own when its value changes, after the build that keeps it.
    if let Some((text, runs)) = node.text_content().filter(|_| !field) {
      hasher.0.write(text.as_bytes());
      hasher.0.write_usize(runs.map_or(0, <[_]>::len));
    }
    hasher.0.write_usize(node.kids().len());
    for kid in node.kids() {
      if let Child::Node(kid) = kid
        && kid
          .element_id()
          .is_some_and(|key| below.binary_search(&key.0).is_ok())
      {
        continue;
      }
      walk(hasher, kid, below, field);
    }
  }
  let mut hasher = Hashed(Default::default());
  hasher.0.write_u64(build.extra.take());
  let mut prints = build.prints.borrow_mut();
  let mut below = Vec::with_capacity(prints.len() - from);
  for (key, print) in prints.drain(from..) {
    hasher.0.write_u64(print);
    below.push(key.0);
  }
  below.sort_unstable();
  walk(&mut hasher, child, &below, field);
  let print = hasher.0.finish();
  prints.push((key, print));
  print
}
