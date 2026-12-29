use super::{Document, Node};

type Composed = rustc_hash::FxHashMap<usize, Vec<usize>>;

// The bytes that a wrapper can keep of a node out of the document: its slot, strings and attributes.
pub(crate) const HELD_NODE: usize = 1024;

#[derive(Default)]
pub struct Tree {
  pub(crate) free: std::collections::BinaryHeap<std::cmp::Reverse<usize>>,
  pub(crate) removed: Vec<usize>,
  pub(crate) created: usize,
  pub(crate) returned: usize,
  pub(crate) pixels: usize,
  // Removed nodes since the last release.
  pub(crate) waiting: usize,
  pub(crate) detached: Vec<usize>,
  // A held node of each detached root that waits, so the next collect checks it before it walks the subtree.
  held: rustc_hash::FxHashMap<usize, usize>,
  pub(crate) live: rustc_hash::FxHashSet<usize>,
  pub shadows: rustc_hash::FxHashMap<usize, usize>,
  pub(crate) hosts: rustc_hash::FxHashMap<usize, usize>,
  reserved: rustc_hash::FxHashSet<usize>,
}

impl Tree {
  // A free node ID, or a new one at the end of the arena.
  pub(crate) fn slot(&mut self, doc: &mut Document) -> usize {
    self.free.pop().map_or_else(
      || {
        doc.nodes.push(Node::default());
        doc.nodes.len() - 1
      },
      |id| id.0,
    )
  }

  pub(crate) fn place(&mut self, doc: &mut Document, id: usize, node: Node) {
    doc.nodes[id] = node;
    self.detached.push(id);
  }

  // Takes `child` out of its parent. The parent keeps it in its list of children until the caller prunes it.
  pub(crate) fn detach(&mut self, doc: &mut Document, child: usize) {
    doc.nodes[child].parent = None;
    self.detached.push(child);
    self.removed.push(child);
  }

  pub(crate) fn detach_children(&mut self, doc: &mut Document, id: usize) {
    for child in std::mem::take(&mut doc.nodes[id].children) {
      self.detach(doc, child);
    }
  }

  // IDs that a page gets for the nodes it creates, until a batch places them.
  pub(crate) fn reserve(&mut self, ids: &[usize]) {
    self.reserved.extend(ids);
  }

  pub(crate) fn claim(&mut self, id: usize) -> bool {
    self.reserved.remove(&id)
  }

  pub(crate) fn attach_shadow(
    &mut self,
    doc: &Document,
    host: usize,
    root: usize,
  ) -> anyhow::Result<()> {
    anyhow::ensure!(
      !doc.nodes[host].tag.starts_with('#')
        && doc.nodes[root].tag == "#fragment"
        && doc.nodes[root].parent.is_none(),
      "Invalid shadow root"
    );
    anyhow::ensure!(
      !self.shadows.contains_key(&host) && !self.hosts.contains_key(&root),
      "Shadow root already exists"
    );
    anyhow::ensure!(!self.reaches(doc, host, root), "Cannot create a DOM cycle");
    self.shadows.insert(host, root);
    self.hosts.insert(root, host);
    Ok(())
  }

  // Whether `to` is above `id`, through tree parents and the hosts of shadow roots.
  pub(crate) fn reaches(&self, doc: &Document, mut id: usize, to: usize) -> bool {
    loop {
      if id == to {
        return true;
      }
      match doc
        .nodes
        .get(id)
        .and_then(|node| node.parent)
        .or_else(|| self.hosts.get(&id).copied())
      {
        Some(parent) => id = parent,
        None => return false,
      }
    }
  }

  // The nodes of the removed subtrees that are still out of the tree: their data can go before a GC.
  pub(crate) fn take_removed(&mut self, doc: &Document) -> Vec<usize> {
    let mut gone = Vec::new();
    for root in std::mem::take(&mut self.removed) {
      if doc.nodes.get(root).is_none_or(|node| node.parent.is_some())
        || self.hosts.contains_key(&root)
      {
        continue;
      }
      let mut next = gone.len();
      gone.push(root);
      while next < gone.len() {
        let id = gone[next];
        next += 1;
        gone.extend(&doc.nodes[id].children);
        gone.extend(self.shadows.get(&id));
      }
    }
    gone
  }

  // Pages report the nodes that have wrappers, which keep their subtrees, and the wrappers that died.
  pub(crate) fn mark_live(
    &mut self,
    doc: &Document,
    wrapped: impl Iterator<Item = usize>,
    dead: impl Iterator<Item = usize>,
  ) {
    for id in wrapped {
      if doc.nodes.get(id).is_some_and(|node| !node.tag.is_empty()) {
        self.live.insert(id);
      }
    }
    for id in dead {
      self.live.remove(&id);
    }
  }

  // The nodes of detached subtrees that no wrapper holds. Each root with a held node waits for the next call.
  pub(crate) fn collect(&mut self, doc: &Document) -> Vec<usize> {
    let mut roots = std::mem::take(&mut self.detached);
    roots.sort_unstable();
    roots.dedup();
    let mut dead = Vec::new();
    for root in roots {
      if root == 0
        || doc
          .nodes
          .get(root)
          .is_none_or(|node| node.parent.is_some() || node.tag.is_empty())
        || self.hosts.contains_key(&root)
      {
        self.held.remove(&root);
        continue;
      }
      if let Some(&held) = self.held.get(&root)
        && self.live.contains(&held)
        && self.reaches(doc, held, root)
      {
        self.detached.push(root);
        continue;
      }
      let mut pending = vec![root];
      let start = dead.len();
      let mut live = None;
      while let Some(id) = pending.pop() {
        if self.live.contains(&id) {
          live = Some(id);
          break;
        }
        dead.push(id);
        pending.extend(&doc.nodes[id].children);
        if let Some(root) = self.shadows.get(&id) {
          pending.push(*root);
        }
      }
      if let Some(held) = live {
        dead.truncate(start);
        self.detached.push(root);
        self.held.insert(root, held);
      } else {
        self.held.remove(&root);
      }
    }
    dead
  }

  // Counts the bytes that wrappers of nodes can hold and those that they gave back, until `take_created`.
  pub(crate) fn note_created(&mut self, created: usize, returned: usize) {
    self.created += created * HELD_NODE;
    self.returned += returned * HELD_NODE;
  }

  pub(crate) fn take_created(&mut self) -> [usize; 2] {
    [
      std::mem::take(&mut self.created),
      std::mem::take(&mut self.returned),
    ]
  }

  // The same for pixels, which can grow while scripts allocate little.
  pub(crate) fn note_pixels(&mut self, bytes: usize) {
    self.pixels += bytes;
  }

  pub(crate) fn take_pixels(&mut self) -> usize {
    std::mem::take(&mut self.pixels)
  }

  pub(crate) fn free_count(&self) -> usize {
    self.free.len()
  }

  // Empties a dead node and gives its ID back.
  pub(crate) fn free(&mut self, doc: &mut Document, id: usize) {
    doc.pseudos.remove(&id);
    match doc.pseudo_index(id) {
      0 => doc.nodes[id] = Node::default(),
      _ => doc.nodes.put_hidden(id, Node::default()),
    }
    if let Some(root) = self.shadows.remove(&id) {
      self.hosts.remove(&root);
    }
    self.hosts.remove(&id);
    self.free.push(std::cmp::Reverse(id));
  }

  // Cuts the free IDs at the end of the arena of `len` nodes, and returns the new length.
  pub(crate) fn trim(&mut self, mut len: usize) -> usize {
    let mut free = std::mem::take(&mut self.free).into_sorted_vec();
    let cut = free
      .iter()
      .take_while(|id| {
        let last = id.0 + 1 == len;
        if last {
          len = id.0;
        }
        last
      })
      .count();
    free.drain(..cut);
    free.shrink_to_fit();
    self.free = free.into();
    len
  }
}

// The parent in the flat tree of the last style pass: the slot of a slotted node, or the host of a shadow root.
pub(crate) fn flat_parent(
  doc: &Document,
  styles: &crate::style::ComputedStyles,
  id: usize,
) -> Option<usize> {
  thread_local! {
    // The slot of each slotted node, for the composed children it comes from. The weak link keeps that allocation,
    // so a new map never gets its address.
    static SLOTS: std::cell::RefCell<(std::rc::Weak<Composed>, rustc_hash::FxHashMap<usize, usize>)> =
      Default::default();
  }
  let (composed, shadows) = (&styles.children, &styles.shadows);
  match doc.nodes[id].parent {
    Some(parent) if !shadows.roots.contains_key(&parent) => return Some(parent),
    None => return shadows.hosts.get(&id).copied(),
    _ => {}
  }
  SLOTS.with_borrow_mut(|(seen, slots)| {
    if seen.as_ptr() != std::rc::Rc::as_ptr(composed) {
      *seen = std::rc::Rc::downgrade(composed);
      slots.clear();
      // A list can hold the nodes of a slot inside it too, so a node keeps the slot of its host's shadow tree.
      for (&slot, kids) in composed.iter() {
        if doc.nodes[slot].tag != "slot" {
          continue;
        }
        let mut top = slot;
        while let Some(parent) = doc.nodes[top].parent {
          top = parent;
        }
        if let Some(&host) = shadows.hosts.get(&top) {
          let own = kids
            .iter()
            .filter(|&&kid| doc.nodes[kid].parent == Some(host));
          slots.extend(own.map(|&kid| (kid, slot)));
        }
      }
    }
    slots.get(&id).copied()
  })
}

// The slots of `slots`, from all slot nodes of the arena. None when a tree has two slots with one name, which need
// the tree order.
pub(crate) fn known_slots(
  doc: &Document,
  known: &[usize],
  shadows: &rustc_hash::FxHashMap<usize, usize>,
  hosts: &rustc_hash::FxHashMap<usize, usize>,
) -> Option<rustc_hash::FxHashMap<usize, Vec<usize>>> {
  let mut slots = rustc_hash::FxHashMap::default();
  let mut names = rustc_hash::FxHashMap::default();
  for &slot in known {
    let (mut root, mut template) = (slot, false);
    while let Some(parent) = doc.nodes[root].parent {
      template |= doc.nodes[parent].tag == "template";
      root = parent;
    }
    if template || !hosts.contains_key(&root) {
      continue;
    }
    slots.insert(slot, Vec::new());
    let name = doc.nodes[slot].attrs.get("name").map_or("", String::as_str);
    if names.insert((root, name), slot).is_some() {
      return None;
    }
  }
  for (&host, &root) in shadows {
    for &child in &doc.nodes[host].children {
      let node = &doc.nodes[child];
      if (node.tag == "#text" || !node.tag.starts_with('#'))
        && let Some(slot) = names.get(&(root, node.attrs.get("slot").map_or("", String::as_str)))
        && let Some(assigned) = slots.get_mut(slot)
      {
        assigned.push(child);
      }
    }
  }
  Some(slots)
}

pub(crate) fn slots(
  doc: &Document,
  roots: impl IntoIterator<Item = (usize, usize)>,
) -> rustc_hash::FxHashMap<usize, Vec<usize>> {
  let mut slots = rustc_hash::FxHashMap::default();
  let (mut names, mut pending) = (rustc_hash::FxHashMap::default(), Vec::new());
  for (host, root) in roots {
    names.clear();
    pending.push(root);
    while let Some(id) = pending.pop() {
      let node = &doc.nodes[id];
      if node.tag == "slot" {
        slots.insert(id, Vec::new());
        names
          .entry(node.attrs.get("name").map_or("", String::as_str))
          .or_insert(id);
      }
      if node.tag != "template" {
        pending.extend(node.children.iter().rev());
      }
    }
    for &child in &doc.nodes[host].children {
      let node = &doc.nodes[child];
      if (node.tag == "#text" || !node.tag.starts_with('#'))
        && let Some(slot) = names.get(node.attrs.get("slot").map_or("", String::as_str))
        && let Some(assigned) = slots.get_mut(slot)
      {
        assigned.push(child);
      }
    }
  }
  slots
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_held_detached_tree_waits_until_its_held_node_dies() {
    let mut doc = Document::parse("<div><p><i></i><b></b></p></div>");
    let at = |doc: &Document, tag: &str| {
      (0..doc.nodes.len())
        .find(|&id| doc.nodes[id].tag == tag)
        .unwrap()
    };
    let [div, p, i, b] = ["div", "p", "i", "b"].map(|tag| at(&doc, tag));
    let mut tree = Tree::default();
    doc.nodes[div].children.retain(|&id| id != p);
    tree.detach(&mut doc, p);
    tree.mark_live(&doc, [b].into_iter(), std::iter::empty());
    assert!(tree.collect(&doc).is_empty());
    assert_eq!(tree.held.get(&p), Some(&b));
    assert!(tree.collect(&doc).is_empty());
    tree.mark_live(&doc, std::iter::empty(), [b].into_iter());
    let mut dead = tree.collect(&doc);
    dead.sort_unstable();
    let mut all = vec![p, i, b];
    all.sort_unstable();
    assert_eq!(dead, all);
    assert!(tree.held.is_empty());
  }

  #[test]
  fn a_slotted_node_gets_the_slot_of_its_host() {
    let mut doc = Document::parse(
      "<div id=a><i></i></div><b id=r1><div id=c><slot id=s1></slot></div></b><b id=r2><slot id=s2></slot></b>",
    );
    let find = |doc: &Document, tag: &str, id: &str| {
      (0..doc.nodes.len())
        .find(|&at| {
          doc.nodes[at].tag == tag
            && (id.is_empty() || doc.nodes[at].attrs.get("id").map(String::as_str) == Some(id))
        })
        .unwrap()
    };
    let [a, c, x, s1, s2] = [
      ("div", "a"),
      ("div", "c"),
      ("i", ""),
      ("slot", "s1"),
      ("slot", "s2"),
    ]
    .map(|(tag, id)| find(&doc, tag, id));
    let [r1, r2] = ["r1", "r2"].map(|id| find(&doc, "b", id));
    for root in [r1, r2] {
      doc.nodes[root].tag = "#fragment".into();
      doc.nodes[root].parent = None;
    }
    let styles = |slots: &[usize]| {
      let mut styles = crate::style::ComputedStyles::default();
      styles.children = std::rc::Rc::new(slots.iter().map(|&slot| (slot, vec![x])).collect());
      styles.shadows = std::rc::Rc::new(crate::style::Shadows {
        roots: [(a, r1), (c, r2)].into_iter().collect(),
        hosts: std::rc::Rc::new([(r1, a), (r2, c)].into_iter().collect()),
        ..Default::default()
      });
      styles
    };
    // The list of the outer slot holds the nodes of the inner slot, which passes its children on.
    let both = styles(&[s1, s2]);
    assert_eq!(flat_parent(&doc, &both, x), Some(s1));
    assert_eq!(flat_parent(&doc, &both, r1), Some(a));
    assert_eq!(flat_parent(&doc, &both, s2), Some(r2));
    assert_eq!(flat_parent(&doc, &styles(&[s2]), x), None);
  }
}
