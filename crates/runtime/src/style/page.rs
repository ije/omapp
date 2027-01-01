use super::{Motion, Shadows, StyleCache};
use crate::css::value::units::Lengths;
use crate::css::{properties::Prop, properties::Style, selector::Selector, sheet::Stylesheet};
use crate::dom::{Document, LayoutMirror, Walk};
use crate::style::cascade::computed::ComputedStyles;
use rustc_hash::{FxHashMap, FxHashSet};
use std::{
  collections::{HashMap, HashSet},
  rc::Rc,
};

// The style state of a page: the last pass, its caches, the animations and the selection modes.
#[derive(Default)]
pub(crate) struct Styles {
  pub(crate) computed: Option<Rc<ComputedStyles>>,
  pub(crate) previous: Option<Rc<ComputedStyles>>,
  pub(crate) walk: Walk,
  pub(crate) editable: Vec<usize>,
  pub(crate) inert: Vec<usize>,
  pub(crate) select_marks: Vec<u8>,
  pub(crate) select_base: MarkBase,
  pub(crate) shadow_walk: Rc<ShadowWalk>,
  pub(crate) epoch: u64,
  pub(crate) sheets: HashMap<Rc<str>, Rc<Stylesheet>>,
  pub(crate) inserted: Vec<(String, Rc<Stylesheet>, bool)>,
  pub(crate) cache: StyleCache,
  pub(crate) highlights: std::cell::RefCell<crate::style::cascade::Highlights>,
  pub(crate) key: Key,
  pub(crate) queries: FxHashMap<Box<str>, Rc<[Selector]>>,
  pub(crate) linted: bool,
  pub(crate) warned: HashSet<String>,
  pub(crate) checked: FxHashSet<(u8, Prop, Rc<str>)>,
  // The values in `checked` by address. Each holds its value, so no other value takes the address.
  pub(crate) checked_values: FxHashMap<(usize, u8, Prop), Rc<str>>,
  pub(crate) motion: Motion,
  // The timer that wakes the page for the next animation frame.
  pub(crate) wake: Option<(std::time::Instant, renderer::Timer)>,
  pub(crate) animated: HashMap<usize, Style>,
  pub(crate) animating: HashMap<usize, Rc<Style>>,
  pub(crate) animating_pseudos: HashMap<usize, Rc<[Style; 2]>>,
  // The units of the last frame where animated font sizes or zoom changed them.
  pub(crate) animating_units: Vec<(usize, crate::css::value::units::Lengths)>,
  pub(crate) recolored: Vec<usize>,
  // The nodes whose style moved or sized them since the last frame, which suppress scroll anchoring.
  pub(crate) unanchored: Vec<usize>,
  pseudo_made: FxHashMap<(*const [Style; 2], *const Style), Made>,
  // The styles of the last pass, whose hidden pseudo-element nodes have their styles.
  pseudo_values: Option<super::Chunked<Rc<Style>>>,
  // The hidden pseudo-element nodes that the last pass freed, whose data the page drops.
  pub(crate) freed_pseudos: Vec<usize>,
}

#[derive(Default)]
pub(crate) struct ShadowWalk {
  pub(crate) tree: u64,
  pub(crate) count: usize,
  pub(crate) shadows: Rc<Shadows>,
  // The flat children of hosts and slots that have assigned nodes.
  pub(crate) children: Rc<FxHashMap<usize, Vec<usize>>>,
  // The slot nodes of the arena, while the page has shadow roots.
  pub(crate) known: Option<Vec<usize>>,
}

// The select marks of a node: hidden, editable, inert, and inert by its own attribute.
const HIDDEN: u8 = 1;
const EDITABLE: u8 = 2;
const INERT: u8 = 4;
const OWN_INERT: u8 = 8;
// The style flags that decide the flat lists: `display: contents` and the table role.
const PASSES_ON: u16 = super::DISPLAY_CONTENTS | 0xff00;

// What a style pass reads from the page.
pub(crate) struct Page<'a> {
  pub(crate) shadows: &'a FxHashMap<usize, usize>,
  pub(crate) hosts: &'a FxHashMap<usize, usize>,
  pub(crate) top_layer: &'a [usize],
  pub(crate) font_aliases: &'a HashMap<String, String>,
  pub(crate) text_system: Option<&'a renderer::TextSystem>,
  pub(crate) bounds: &'a mut LayoutMirror,
  pub(crate) free: &'a mut std::collections::BinaryHeap<std::cmp::Reverse<usize>>,
}

// The styles of the hidden nodes of one pair of pseudo styles under one parent style, with their units under the
// last units of the parent. Elements with equal styles share them.
struct Made {
  pair: Rc<[Style; 2]>,
  parent: Rc<Style>,
  styles: [(Rc<Style>, u16); 2],
  // Whether each of the two draws a box.
  want: [bool; 2],
  lengths: Vec<(Lengths, [Lengths; 2])>,
}

// The last pass that made the selection marks and flat lists, with what the next pass reads of it. Animated
// passes are among them, so they don't restart the marks from the whole tree.
#[derive(Default)]
pub(crate) struct MarkBase {
  pass: u64,
  subject: Option<usize>,
  serial: u64,
  flattened: bool,
  composed: Rc<FxHashMap<usize, Vec<usize>>>,
  flags: super::Chunked<u16>,
  user_select: super::Chunked<(super::UserSelect, usize)>,
  children: Rc<FxHashMap<usize, Vec<usize>>>,
  revision: u64,
}

type Key = ([f32; 2], Option<f32>, u32);

// A pass that `begin` found to be needed.
pub(crate) struct Pending {
  key: Key,
  animated: HashMap<usize, Style>,
}

impl Styles {
  // The styles of the last frame, also after a change that asks the next frame for new ones.
  pub(crate) fn last(&self) -> Option<&Rc<ComputedStyles>> {
    self.computed.as_ref().or(self.previous.as_ref())
  }

  pub(crate) fn invalidate(&mut self) {
    if let Some(computed) = self.computed.take() {
      self.previous = Some(computed);
    }
  }

  // A node joins the arena with `len` nodes.
  pub(crate) fn place(&mut self, id: usize, len: usize) {
    if let Some(cached) = &mut self.computed {
      // Grow every per-node list here. Initialize detached nodes as a full style pass does.
      if let Some(computed) = Rc::get_mut(cached) {
        computed.place(id, len);
      } else if id >= cached.values.len() {
        self.invalidate();
      }
    }
  }

  // The last pass when it still holds, or else what the next pass needs.
  pub(crate) fn begin(
    &mut self,
    doc: &Document,
    viewport: [f32; 2],
    theme: u32,
    scale: Option<f32>,
    bounds: &mut LayoutMirror,
  ) -> Result<Rc<ComputedStyles>, Pending> {
    let key = (viewport, scale, theme);
    let animated = std::mem::take(&mut self.animated);
    // Resize observers read content boxes, which these values change without a new border box.
    if animated.values().any(|style| {
      !style.vars().is_empty()
        || style.own().any(|(prop, _)| {
          let name = prop.name();
          ["padding", "border", "overflow", "scrollbar"]
            .iter()
            .any(|start| name.starts_with(start))
            || matches!(name, "display" | "font-size" | "zoom" | "box-sizing")
        })
    }) {
      bounds.restyled();
    }
    if animated.is_empty()
      && self.key == key
      && let Some(computed) = &self.computed
      && computed.values.len() == doc.nodes.len()
    {
      return Ok(computed.clone());
    }
    Err(Pending { key, animated })
  }

  // Chooses the scopes for the first pass of a page, so its fonts can load before it.
  pub(crate) fn prepare(&mut self, doc: &Document, key: Key, page: &Page) {
    let context = self.context(doc, key, HashMap::new(), page);
    super::prepare_scopes(
      doc,
      key.0[0],
      key.0[1],
      page.text_system,
      &mut self.sheets,
      &mut self.cache,
      Some(&context),
    );
  }

  fn context<'p>(
    &mut self,
    doc: &Document,
    (_, scale, theme): Key,
    animated: HashMap<usize, Style>,
    page: &Page<'p>,
  ) -> super::StyleContext<'p> {
    if self.shadow_walk.tree != doc.nodes.tree() || self.shadow_walk.count != page.shadows.len() {
      // A node gets a revision when it is placed, so the new slot nodes are among the changed ones.
      let known = match &self.shadow_walk.known {
        _ if page.shadows.is_empty() => None,
        Some(known) => {
          let mut known = known.clone();
          for id in doc.nodes.changed_since(self.shadow_walk.tree) {
            if doc.nodes[id].tag == "slot" && !known.contains(&id) {
              known.push(id);
            }
          }
          known.retain(|&id| doc.nodes.get(id).is_some_and(|node| node.tag == "slot"));
          Some(known)
        }
        None => Some(
          (0..doc.nodes.len())
            .filter(|&id| doc.nodes[id].tag == "slot")
            .collect(),
        ),
      };
      let all =
        || crate::dom::tree::slots(doc, page.shadows.iter().map(|(&host, &root)| (host, root)));
      let slots = known
        .as_deref()
        .and_then(|known| crate::dom::tree::known_slots(doc, known, page.shadows, page.hosts))
        .unwrap_or_else(all);
      debug_assert!(slots == all(), "slots of the known slot nodes differ");
      let assigned: rustc_hash::FxHashSet<usize> = slots.values().flatten().copied().collect();
      let mut composed = rustc_hash::FxHashMap::default();
      for (&host, &root) in page.shadows {
        composed.insert(
          host,
          std::iter::once(root)
            .chain(
              doc.nodes[host]
                .children
                .iter()
                .copied()
                .filter(|child| !assigned.contains(child)),
            )
            .collect(),
        );
      }
      for (&slot, nodes) in &slots {
        if !nodes.is_empty() {
          composed.insert(
            slot,
            nodes
              .iter()
              .chain(&doc.nodes[slot].children)
              .copied()
              .collect(),
          );
        }
      }
      let old = &self.shadow_walk.shadows.hosts;
      let hosts = if old.len() == page.hosts.len()
        && page
          .hosts
          .iter()
          .all(|(root, host)| old.get(root) == Some(host))
      {
        old.clone()
      } else {
        Rc::new(
          page
            .hosts
            .iter()
            .map(|(&root, &host)| (root, host))
            .collect(),
        )
      };
      let children = (page.shadows.iter())
        .map(|(&host, &root)| (host, doc.nodes[root].children.clone()))
        .chain(slots.into_iter().filter(|(_, nodes)| !nodes.is_empty()))
        .collect();
      self.shadow_walk = Rc::new(super::ShadowWalk {
        tree: doc.nodes.tree(),
        children: Rc::new(children),
        count: page.shadows.len(),
        known,
        shadows: Rc::new(super::Shadows {
          roots: page.shadows.clone(),
          hosts,
          composed,
        }),
      });
    }
    super::StyleContext {
      shadows: self.shadow_walk.shadows.clone(),
      theme,
      scale: scale.unwrap_or(1.),
      aliases: Some(page.font_aliases),
      animated,
      inserted: self
        .inserted
        .iter()
        .map(|(_, sheet, user)| (sheet.clone(), *user))
        .collect(),
      previous: None,
      path: &[],
      top_layer: page.top_layer.to_vec(),
    }
  }

  pub(crate) fn update(
    &mut self,
    doc: &mut Document,
    Pending { key, animated }: Pending,
    path: &[usize],
    mut page: Page,
  ) -> Rc<ComputedStyles> {
    let viewport = key.0;
    let animating = !animated.is_empty();
    let mut context = self.context(doc, key, animated, &page);
    context.path = path;
    context.previous = if path.is_empty() {
      self.computed.clone().or_else(|| self.previous.take())
    } else {
      self.previous.clone()
    };
    let shadow_walk = self.shadow_walk.clone();
    let mut result = super::compute_styles(
      doc,
      viewport[0],
      viewport[1],
      page.text_system,
      &mut self.sheets,
      &mut self.cache,
      Some(&context),
    );
    self.cache.finish();
    if !path.is_empty() {
      return Rc::new(result);
    }
    self.sheets.retain(|text, _| Rc::strong_count(text) > 1);
    result.children = shadow_walk.children.clone();
    result.shadows = shadow_walk.shadows.clone();
    let serial = self.walk.serial;
    let walked = serial;
    let mut relisted = false;
    if self
      .walk
      .update(doc, &result.children, self.cache.document_walk())
    {
      let inert = |id: usize| doc.nodes[id].attrs.contains_key("inert");
      let editable = |id: usize| {
        let node = &doc.nodes[id];
        matches!(node.tag.as_str(), "input" | "textarea") || node.content_editable() == Some(true)
      };
      // The marks of the last pass tell which nodes the lists hold. A listed node that only changed keeps its
      // place in the lists.
      let moved = self.walk.moved_since(serial).map_or(0, <[u32]>::len);
      let kept = self.walk.since(serial).is_some_and(|touched| {
        touched.iter().enumerate().all(|(at, &id)| {
          let id = id as usize;
          let old = (self.select_marks.get(id)).map_or(0, |marks| marks & (EDITABLE | OWN_INERT));
          let new = match self.walk.contains(id) {
            true => (u8::from(editable(id)) * EDITABLE) | (u8::from(inert(id)) * OWN_INERT),
            false => 0,
          };
          old == new && (old == 0 || at >= moved)
        })
      });
      if !kept || cfg!(debug_assertions) {
        let nodes = self.walk.order().iter();
        let nodes = nodes.map(|&(id, _)| id as usize);
        let lists = (
          nodes.clone().filter(|&id| editable(id)).collect::<Vec<_>>(),
          nodes.filter(|&id| inert(id)).collect::<Vec<_>>(),
        );
        relisted = (&lists.0, &lists.1) != (&self.editable, &self.inert);
        assert!(!kept || !relisted, "kept editable and inert lists differ");
        (self.editable, self.inert) = lists;
      }
    }
    let subject = [crate::dom::MODAL, crate::dom::FULLSCREEN]
      .into_iter()
      .find_map(|bit| {
        page
          .top_layer
          .iter()
          .rev()
          .copied()
          .find(|&id| doc.nodes.get(id).is_some_and(|node| node.state & bit != 0))
      });
    let walk = &self.walk;
    // A node takes its marks and selection mode from its parent. Returns whether they changed.
    let settle = |marks: &mut [u8],
                  select: &mut super::Chunked<(super::UserSelect, usize)>,
                  id: usize,
                  parent: u32| {
      let (inherited, hidden, inert) = match parent {
        u32::MAX => ((super::UserSelect::Text, 0), false, false),
        parent => (
          select[parent as usize],
          marks[parent as usize] & HIDDEN != 0,
          Some(id) != subject
            && (parent == 0 && subject.is_some() || marks[parent as usize] & INERT != 0),
        ),
      };
      let flags = result.flags[id];
      let hidden = hidden || flags & super::DISPLAY_NONE != 0;
      let inert = inert || marks[id] & OWN_INERT != 0;
      let own = marks[id] & (EDITABLE | OWN_INERT);
      let mode = if hidden || flags & super::INVISIBLE != 0 {
        super::UserSelect::None
      } else if own & EDITABLE != 0 {
        super::UserSelect::Text
      } else if flags & super::SELECT_NONE != 0 {
        super::UserSelect::None
      } else if flags & super::SELECT_ALL != 0 {
        super::UserSelect::All
      } else if flags & super::SELECT_TEXT != 0 {
        super::UserSelect::Text
      } else {
        inherited.0
      };
      let new = (
        own | (u8::from(hidden) * HIDDEN) | (u8::from(inert) * INERT),
        (mode, if mode == inherited.0 { inherited.1 } else { id }),
      );
      let changed = (marks[id], select[id]) != new;
      if changed {
        (marks[id], select[id]) = new;
      }
      changed
    };
    let all = |marks: &mut Vec<u8>, select: &mut super::Chunked<(super::UserSelect, usize)>| {
      marks.clear();
      marks.resize(doc.nodes.len(), 0);
      for &id in &self.editable {
        marks[id] = EDITABLE;
      }
      for &id in &self.inert {
        marks[id] |= OWN_INERT;
      }
      for &(id, parent) in walk.order().iter() {
        settle(marks, select, id as usize, parent);
      }
    };
    // The last pass gives the marks when it had the same lists, modal subject and, but for a patch, walk.
    // Then only nodes with other style flags or another place can change, and the nodes below them.
    let base = Some(&self.select_base).filter(|base| {
      base.pass != 0
        && base.subject == subject
        && !relisted
        && self.select_marks.len() <= doc.nodes.len()
    });
    let touched = base.and_then(|_| match self.select_base.serial == walk.serial {
      true => Some(&[][..]),
      false => walk.since(self.select_base.serial),
    });
    let mut marks = std::mem::take(&mut self.select_marks);
    let mut select = std::mem::take(&mut result.user_select);
    page.bounds.reserve(doc.nodes.len().saturating_sub(1));
    // `visibility: hidden` also takes focus away, as in browsers.
    let unfocusable = |id: usize, marks: u8| {
      marks & (HIDDEN | INERT) != 0 || result.flags[id] & super::INVISIBLE != 0
    };
    let mirror = |bounds: &LayoutMirror, id: usize, marks: u8| {
      bounds.mark_inert(id, unfocusable(id, marks));
    };
    let mut contents = None;
    // The nodes that started or stopped to pass their children on, or changed their table role.
    let mut regrouped = None;
    match (base, touched) {
      (Some(previous), Some(touched)) => {
        let regrouped = regrouped.insert(Vec::new());
        select.clone_from(&previous.user_select);
        select.resize(doc.nodes.len(), (super::UserSelect::None, 0));
        marks.resize(doc.nodes.len(), 0);
        let mut places = Vec::new();
        for id in result.flags.differing(&previous.flags).flatten() {
          let old = previous.flags.get(id).copied();
          if old.is_none_or(|old| (old ^ result.flags[id]) & PASSES_ON != 0) {
            regrouped.push(id);
          }
          if old != Some(result.flags[id])
            && let Some(at) = walk.place(id)
          {
            places.push(at as usize);
          }
        }
        for &id in touched {
          match walk.place(id as usize) {
            Some(at) => places.push(at as usize),
            None => {
              marks[id as usize] = 0;
              select[id as usize] = (super::UserSelect::None, 0);
            }
          }
        }
        places.sort_unstable();
        let mut flattened = self.select_base.flattened;
        let (mut next, mut scan) = (0, 0);
        let mut places = places.into_iter();
        loop {
          if next >= scan {
            match places.find(|&at| at >= next) {
              Some(at) => next = at,
              None => break,
            }
          }
          let (id, parent) = walk.order()[next];
          if settle(&mut marks, &mut select, id as usize, parent) {
            scan = scan.max(next + walk.span(id as usize));
          }
          mirror(page.bounds, id as usize, marks[id as usize]);
          flattened |= result.flags[id as usize] & super::DISPLAY_CONTENTS != 0;
          next += 1;
        }
        // A node that stops to pass its children on needs the scan below, like every pass after one.
        contents = Some(flattened);
        #[cfg(debug_assertions)]
        {
          let (mut full, mut modes) = (Vec::new(), select.clone());
          all(&mut full, &mut modes);
          assert!(
            full == marks && modes == select,
            "kept selection marks differ"
          );
        }
      }
      _ => {
        select.clear();
        select.resize(doc.nodes.len(), (super::UserSelect::None, 0));
        all(&mut marks, &mut select);
        for &(id, _) in walk.order().iter() {
          mirror(page.bounds, id as usize, marks[id as usize]);
        }
      }
    }
    #[cfg(debug_assertions)]
    for &(id, _) in walk.order().iter() {
      let shown = !unfocusable(id as usize, marks[id as usize]);
      let mirrored = !page.bounds.inert(id as usize);
      assert!(shown == mirrored, "kept inert mirror differs");
    }
    let mut flatten = contents.unwrap_or_else(|| {
      let mut nodes = walk.order().iter();
      nodes.any(|&(id, _)| result.flags[id as usize] & super::DISPLAY_CONTENTS != 0)
    });
    #[cfg(debug_assertions)]
    {
      let mut nodes = walk.order().iter();
      let any = nodes.any(|&(id, _)| result.flags[id as usize] & super::DISPLAY_CONTENTS != 0);
      assert!(flatten || !any, "kept display contents scan differs");
    }
    (self.select_marks, result.user_select) = (marks, select);
    let serial = walk.serial;
    // The flat lists of the last pass hold but for the nodes that moved, changed, pass their children on in another
    // way, or changed the text in such a node, which tells whether a row is empty, and the nodes around them that
    // pass their children on.
    let composed = result.children.clone();
    let contents = |child: usize| result.flags[child] & super::DISPLAY_CONTENTS != 0;
    // The children of `id` with the flat lists in `lists` of the nodes in it that pass their children on, when it
    // has such a node.
    let flat = |lists: &FxHashMap<usize, Vec<usize>>, id: usize| {
      let children = composed.get(&id).unwrap_or(&doc.nodes[id].children);
      if !children.iter().any(|&child| contents(child)) {
        return None;
      }
      let mut flattened = Vec::new();
      for &child in children {
        if contents(child) {
          let kids = lists.get(&child).unwrap_or(&doc.nodes[child].children);
          // A row or row group without nodes stays in its table, which lists it. White space and comments in it
          // make no boxes.
          let empty = kids.iter().all(|&kid| {
            let node = &doc.nodes[kid];
            node.tag == "#comment" || node.tag == "#text" && node.text.trim_ascii().is_empty()
          });
          match empty && (super::ROW..=super::FOOTER).contains(&(result.flags[child] >> 8)) {
            true => flattened.push(child),
            false => flattened.extend(kids),
          }
        } else {
          flattened.push(child);
        }
      }
      Some(flattened)
    };
    let kept = match (base, touched, regrouped) {
      (Some(previous), Some(touched), Some(regrouped)) if flatten => {
        let passes = |id: usize| {
          [&result.flags, &previous.flags].iter().any(|flags| {
            flags
              .get(id)
              .is_some_and(|flags| flags & super::DISPLAY_CONTENTS != 0)
          })
        };
        let old = &self.select_base.composed;
        let mut nodes: Vec<usize> = (touched.iter().map(|&id| id as usize))
          .chain(regrouped)
          .chain(
            doc
              .nodes
              .changed_since(previous.revision)
              .filter(|&id| doc.nodes[id].parent.is_some_and(passes)),
          )
          .chain(
            (composed.iter())
              .filter(|&(id, list)| old.get(id) != Some(list))
              .map(|(&id, _)| id),
          )
          .chain(old.keys().copied().filter(|id| !composed.contains_key(id)))
          .collect();
        for at in 0..nodes.len() {
          let mut node = nodes[at];
          while let Some(parent) = walk.parent(node).filter(|&parent| parent != u32::MAX) {
            if nodes.last() != Some(&(parent as usize)) {
              nodes.push(parent as usize);
            }
            if !passes(parent as usize) {
              break;
            }
            node = parent as usize;
          }
        }
        // Only a node with a list, or with a child that passes its children on, can have another list. Children
        // first, so a node reads the new lists of the nodes in it.
        let listed = |id: usize| {
          previous.children.contains_key(&id)
            || composed.contains_key(&id)
            || doc.nodes[id].children.iter().any(|&child| contents(child))
        };
        let mut places: Vec<(u32, usize)> = (nodes.into_iter())
          .filter(|&id| listed(id))
          .map(|id| (walk.place(id).unwrap_or(u32::MAX), id))
          .collect();
        places.sort_unstable_by(|a, b| b.cmp(a));
        places.dedup();
        let mut lists = previous.children.clone();
        for (at, id) in places {
          let list = match at {
            u32::MAX => None,
            _ => flat(&lists, id),
          };
          let list = list.or_else(|| composed.get(&id).cloned());
          if lists.get(&id) != list.as_ref() {
            match list {
              Some(list) => Rc::make_mut(&mut lists).insert(id, list),
              None => Rc::make_mut(&mut lists).remove(&id),
            };
          }
        }
        Some(lists)
      }
      _ => None,
    };
    if flatten && kept.is_none() {
      renderer::count!(FlatLists);
    }
    if flatten && (kept.is_none() || cfg!(debug_assertions)) {
      let mut parents = vec![false; doc.nodes.len()];
      flatten = false;
      for &(id, parent) in self.walk.order().iter() {
        if contents(id as usize) {
          flatten = true;
          if parent != u32::MAX {
            parents[parent as usize] = true;
          }
        }
      }
      for &(id, _) in self.walk.order().iter().rev() {
        let id = id as usize;
        if parents[id]
          && let Some(list) = flat(&result.children, id)
        {
          Rc::make_mut(&mut result.children).insert(id, list);
        }
      }
      assert!(
        kept.as_ref().is_none_or(|kept| **kept == *result.children),
        "kept flat lists differ"
      );
    }
    if let Some(kept) = kept {
      result.children = kept;
    }
    self.sync_pseudos(doc, &mut result, &mut page, key.1, walked);
    self.pseudo_values = Some(result.values.clone());
    if let Some(previous) = &context.previous {
      for range in result.values.differing(&previous.values) {
        for id in range {
          let (new, old) = (&result.values[id], previous.values.get(id));
          if old.is_some_and(|old| Rc::ptr_eq(old, new)) {
            continue;
          }
          page.bounds.restamp(id);
          if doc.pseudo_index(id) == 0
            && old.is_some_and(|old| old.differs_in(new, &ANCHORING_PROPS))
            && self.unanchored.len() < 4096
          {
            self.unanchored.push(id);
          }
        }
      }
    } else {
      (0..result.values.len()).for_each(|id| page.bounds.restamp(id));
    }
    page.bounds.zoomed(result.lengths.zoomed);
    let result = Rc::new(result);
    self.select_base = MarkBase {
      pass: result.pass,
      subject,
      serial,
      flattened: flatten,
      composed,
      flags: result.flags.clone(),
      user_select: result.user_select.clone(),
      children: result.children.clone(),
      revision: result.revision,
    };
    if animating {
      return result;
    }
    self.animating.clear();
    self.animating_pseudos.clear();
    self.animating_units.clear();
    self.epoch += 1;
    page.bounds.restyled();
    self.key = key;
    self.linted = false;
    self.computed = Some(result.clone());
    self.previous = None;
    result
  }

  // Gives each drawn `::before` and `::after` a hidden node with its style, and frees the nodes of the ones that are
  // not drawn any more.
  fn sync_pseudos(
    &mut self,
    doc: &mut Document,
    result: &mut ComputedStyles,
    page: &mut Page,
    scale: Option<f32>,
    walked: u64,
  ) {
    // The nodes that joined or left the tree, when the walk was patched.
    let touched = (self.walk.serial == walked)
      .then_some(&[][..])
      .or_else(|| self.walk.since(walked));
    // A pass keeps the nodes of elements whose style stayed since the last synced pass. Others visit all.
    let elements: Vec<usize> = match (&self.pseudo_values, touched) {
      (Some(synced), Some(touched)) => {
        let mut elements: Vec<usize> = (result.values.differing(synced).flatten())
          .filter(|&id| {
            (synced.get(id).zip(result.values.get(id)))
              .is_none_or(|(old, new)| !Rc::ptr_eq(old, new))
          })
          .chain(touched.iter().map(|&id| id as usize))
          .filter_map(|id| match doc.pseudo_index(id) {
            0 => {
              (result.extras(id).generated.is_some() || doc.pseudos.contains_key(&id)).then_some(id)
            }
            _ => doc.nodes[id].parent,
          })
          .collect();
        elements.sort_unstable();
        elements.dedup();
        elements
      }
      _ => {
        let mut elements: Vec<usize> = (doc.pseudos.keys().copied())
          .chain(result.extras.generated_ids())
          .collect();
        elements.sort_unstable();
        elements.dedup();
        elements
      }
    };
    if elements.is_empty() {
      return;
    }
    if self.pseudo_made.len() > 1024 {
      self
        .pseudo_made
        .retain(|_, made| Rc::strong_count(&made.pair) > 1 && Rc::strong_count(&made.parent) > 1);
    }
    let mut freed = Vec::new();
    for el in elements {
      let mut slots = doc.pseudos.get(&el).copied().unwrap_or_default();
      let units = result.lengths[el];
      let made = result
        .generated(el)
        .filter(|_| self.walk.contains(el))
        .map(|pair| {
          let parent = &result.values[el];
          (self.pseudo_made)
            .entry((Rc::as_ptr(pair), Rc::as_ptr(parent)))
            .or_insert_with(|| Made {
              styles: [0, 1].map(|index| {
                let style = &pair[index];
                let flags = match style.display() {
                  Some(crate::css::properties::Display::None) => super::DISPLAY_NONE,
                  Some(crate::css::properties::Display::Contents) => super::DISPLAY_CONTENTS,
                  _ => 0,
                } | match style.get(Prop::VISIBILITY) {
                  Some("hidden" | "collapse") => super::INVISIBLE,
                  _ => 0,
                };
                (Rc::new(style.clone()), flags)
              }),
              want: [0, 1]
                .map(|index| crate::render::inline::drawn(&pair[index], parent).is_some()),
              pair: pair.clone(),
              parent: parent.clone(),
              lengths: Vec::new(),
            })
        })
        .filter(|made| made.want != [false; 2]);
      let Some(made) = made else {
        freed.extend(slots.into_iter().filter(|&id| id != 0));
        doc.pseudos.remove(&el);
        continue;
      };
      let want = made.want;
      let lengths = match made.lengths.iter().find(|(old, _)| *old == units) {
        Some((_, lengths)) => *lengths,
        None => {
          let lengths = [0, 1].map(|index| match page.text_system {
            Some(text) => crate::render::layout::size::pseudo_lengths(
              &units,
              &made.parent,
              &made.pair[index],
              text,
              scale.unwrap_or(1.),
            ),
            None => units,
          });
          if made.lengths.len() == 8 {
            made.lengths.remove(0);
          }
          made.lengths.push((units, lengths));
          lengths
        }
      };
      for index in 0..2 {
        if !want[index] {
          freed.extend(Some(slots[index]).filter(|&id| id != 0));
          slots[index] = 0;
          continue;
        }
        if slots[index] == 0 {
          let id = page.free.pop().map_or(doc.nodes.len(), |free| free.0);
          doc.nodes.put_hidden(
            id,
            crate::dom::Node {
              tag: ["::before", "::after"][index].into(),
              parent: Some(el),
              ..Default::default()
            },
          );
          result.place(id, doc.nodes.len());
          slots[index] = id;
        }
        let (id, (style, flags)) = (slots[index], &made.styles[index]);
        result.values.set(id, style.clone(), Rc::ptr_eq);
        result.vars.set(id, style.vars().clone(), Rc::ptr_eq);
        result.lengths.set(id, lengths[index]);
        result.flags.set(id, *flags, u16::eq);
        result
          .user_select
          .set(id, (super::UserSelect::None, id), |a, b| a == b);
      }
      doc.pseudos.insert(el, slots);
    }
    page.bounds.reserve(doc.nodes.len().saturating_sub(1));
    for &id in &freed {
      doc.nodes.put_hidden(id, crate::dom::Node::default());
      result.place(id, doc.nodes.len());
      page.free.push(std::cmp::Reverse(id));
    }
    self.freed_pseudos.extend(freed);
  }

  pub(crate) fn inert(&self, id: usize) -> bool {
    self
      .select_marks
      .get(id)
      .is_some_and(|marks| marks & INERT != 0)
  }
}

// Like Chrome, a change of these properties of the scroll anchor or a box around it keeps the scroll offset.
const ANCHORING_PROPS: crate::css::properties::PropSet = crate::css::properties::PropSet::new(&[
  Prop::POSITION,
  Prop::TOP,
  Prop::RIGHT,
  Prop::BOTTOM,
  Prop::LEFT,
  Prop::INSET_BLOCK_START,
  Prop::INSET_BLOCK_END,
  Prop::INSET_INLINE_START,
  Prop::INSET_INLINE_END,
  Prop::WIDTH,
  Prop::HEIGHT,
  Prop::MIN_WIDTH,
  Prop::MIN_HEIGHT,
  Prop::MAX_WIDTH,
  Prop::MAX_HEIGHT,
  Prop::INLINE_SIZE,
  Prop::BLOCK_SIZE,
  Prop::MIN_INLINE_SIZE,
  Prop::MIN_BLOCK_SIZE,
  Prop::MAX_INLINE_SIZE,
  Prop::MAX_BLOCK_SIZE,
  Prop::MARGIN_TOP,
  Prop::MARGIN_RIGHT,
  Prop::MARGIN_BOTTOM,
  Prop::MARGIN_LEFT,
  Prop::PADDING_TOP,
  Prop::PADDING_RIGHT,
  Prop::PADDING_BOTTOM,
  Prop::PADDING_LEFT,
  Prop::TRANSFORM,
  Prop::TRANSLATE,
  Prop::ROTATE,
  Prop::SCALE,
  Prop::MARGIN_BLOCK_START,
  Prop::MARGIN_BLOCK_END,
  Prop::MARGIN_INLINE_START,
  Prop::MARGIN_INLINE_END,
  Prop::PADDING_BLOCK_START,
  Prop::PADDING_BLOCK_END,
  Prop::PADDING_INLINE_START,
  Prop::PADDING_INLINE_END,
]);

#[cfg(test)]
mod tests {
  use super::*;
  use crate::style::Used;

  #[test]
  fn moving_anchored_boxes_free_their_old_pseudo_styles() {
    let mut doc = Document::parse(
      "<style>p{position:absolute;position-anchor:--a}p::before{content:'x'}</style><p>a</p>",
    );
    let p = (0..doc.nodes.len())
      .find(|&id| doc.nodes[id].tag == "p")
      .unwrap();
    let mut styles = Styles::default();
    let (none, aliases) = (FxHashMap::default(), HashMap::new());
    let (mut bounds, mut free) = (LayoutMirror::default(), Default::default());
    for step in 0..1100 {
      let used = Used {
        lengths: vec![(Prop::LEFT, Some(step as f32))],
        ..Default::default()
      };
      styles.cache.anchored = Rc::new(FxHashMap::from_iter([(p, Rc::new(used))]));
      styles.invalidate();
      let Err(pending) = styles.begin(&doc, [800., 600.], 0, None, &mut bounds) else {
        panic!("no new pass");
      };
      let page = Page {
        shadows: &none,
        hosts: &none,
        top_layer: &[],
        font_aliases: &aliases,
        text_system: None,
        bounds: &mut bounds,
        free: &mut free,
      };
      let result = styles.update(&mut doc, pending, &[], page);
      let left = format!("{step}px");
      assert_eq!(result.values[p].get(Prop::LEFT), Some(left.as_str()));
    }
    assert!(styles.pseudo_made.len() < 200);
  }
}
