use crate::css::{
  properties::Prop, properties::Style, properties::Vars, sheet::MediaQuery, value::units::Lengths,
};
use crate::style::vars::var;
use rustc_hash::FxHashMap;
use std::rc::Rc;
#[derive(PartialEq, Eq)]
pub(crate) struct Container {
  pub(crate) id: usize,
  // `container-type: normal` with a name, for named `style()` queries only.
  pub(crate) sized: bool,
  pub(crate) size: bool,
  // `container-type: scroll-state`.
  pub(crate) scroll: bool,
  pub(crate) names: Option<Rc<str>>,
  // Custom properties of a named container, only while a sheet has named `style()` queries.
  pub(crate) vars: Option<Vars>,
  // Queries in `em` depend on the font size.
  pub(crate) font: Option<Rc<str>>,
  pub(crate) up: Option<Rc<Container>>,
}

impl Container {
  pub(crate) fn of(
    id: usize,
    style: &Style,
    vars: Option<&Vars>,
    up: Option<Rc<Container>>,
  ) -> Option<Self> {
    let kind = style.get(Prop::CONTAINER_TYPE).unwrap_or("normal");
    let sized = kind.contains("size");
    let names = style
      .value(Prop::CONTAINER_NAME)
      .filter(|names| &***names != "none")
      .cloned();
    let scroll = kind.ends_with("scroll-state");
    (sized || scroll || names.is_some()).then(|| Self {
      id,
      sized,
      scroll,
      size: kind.starts_with("size"),
      vars: vars.filter(|_| names.is_some()).cloned(),
      names,
      font: sized
        .then(|| style.value(Prop::FONT_SIZE).cloned())
        .flatten(),
      up,
    })
  }
}

// A `style()` query of custom properties against `vars`, the parent's, which adds the names it reads to
// `names`. `None` for other queries.
pub(crate) fn style_query(
  query: &MediaQuery,
  vars: Option<&Vars>,
  names: &mut Vec<Prop>,
) -> Option<bool> {
  match query {
    MediaQuery::Style(name, value) => {
      // Interned, so a name that no rule declares is still read.
      let prop = Prop::new(name);
      names.push(prop);
      let found = vars.and_then(|vars| var(vars, prop));
      Some(found.is_some_and(|found| value.is_empty() || found.trim() == value))
    }
    MediaQuery::Not(query) => style_query(query, vars, names).map(|matched| !matched),
    MediaQuery::And(items) | MediaQuery::Or(items) => {
      let and = matches!(query, MediaQuery::And(_));
      let mut result = and;
      for item in items {
        if style_query(item, vars, names)? != and {
          result = !and;
        }
      }
      Some(result)
    }
    _ => None,
  }
}

// The scroll state bits of a `scroll-state` container: stuck to the top, right, bottom and left edges, scrollable
// to them, then snapped on the x and y axes.
pub(crate) const STUCK: u16 = 0xf;
pub(crate) const SCROLLABLE: u16 = 0xf0;
pub(crate) const SNAPPED: u16 = 0x300;

// Whether a query has only `scroll-state()` tests, with `not`, `and` and `or`.
fn state_only(query: &MediaQuery) -> bool {
  match query {
    MediaQuery::State(_) => true,
    MediaQuery::Not(query) => state_only(query),
    MediaQuery::And(items) | MediaQuery::Or(items) => items.iter().all(state_only),
    _ => false,
  }
}

fn state_query(query: &MediaQuery, state: u16) -> bool {
  match query {
    MediaQuery::State(query) => state_query(query, state),
    MediaQuery::Not(query) => !state_query(query, state),
    MediaQuery::And(items) => items.iter().all(|item| state_query(item, state)),
    MediaQuery::Or(items) => items.iter().any(|item| state_query(item, state)),
    MediaQuery::Feature(name, op, value) if op.is_empty() || op == ":" => {
      let (mask, shift) = match name.as_str() {
        "stuck" => (STUCK, 0),
        "scrollable" => (SCROLLABLE, 4),
        "snapped" => (SNAPPED, 8),
        _ => return false,
      };
      let bits = (state & mask) >> shift;
      // Logical sides are physical in horizontal writing modes.
      let wanted = match value.as_str() {
        "" => return bits != 0,
        "none" => return bits == 0,
        "top" | "block-start" => 1,
        "right" | "inline-end" => 2,
        "bottom" | "block-end" => 4,
        "left" | "inline-start" => 8,
        "x" | "inline" if shift == 8 => 1,
        "y" | "block" if shift == 8 => 2,
        "both" if shift == 8 => 3,
        "x" | "inline" => 10,
        "y" | "block" => 5,
        _ => return false,
      };
      match shift {
        8 => bits & wanted == wanted,
        _ => bits & wanted != 0,
      }
    }
    _ => false,
  }
}

pub(crate) fn query_containers(
  conditions: &[(Option<String>, bool, MediaQuery)],
  chain: Option<&Container>,
  (scope, order): (usize, usize),
  (sizes, states): (&FxHashMap<usize, [f32; 2]>, &FxHashMap<usize, u16>),
  lengths: impl Fn(usize) -> Lengths,
  queries: &mut QueryCache,
  (vars, names): (Option<&Vars>, &std::cell::RefCell<Vec<Prop>>),
) -> bool {
  conditions
    .iter()
    .enumerate()
    .all(|(index, (name, block, query))| {
      let named = |container: &Container| {
        name.as_ref().is_none_or(|name| {
          container
            .names
            .as_ref()
            .is_some_and(|names| names.split_ascii_whitespace().any(|item| item == name))
        })
      };
      let mut link = chain;
      if state_only(query) {
        while let Some(container) = link {
          if container.scroll && named(container) {
            return state_query(query, states.get(&container.id).copied().unwrap_or(0));
          }
          link = container.up.as_deref();
        }
        return false;
      }
      // A named style query reads the nearest container of that name, of any type. The chain holds its
      // values, so a change gives a new chain and needs no reads.
      let mut names = names.borrow_mut();
      if name.is_some() {
        let mut found = chain;
        while let Some(container) = found.filter(|container| !named(container)) {
          found = container.up.as_deref();
        }
        let Some(container) = found else {
          return false;
        };
        let read = names.len();
        let matched = style_query(query, container.vars.as_ref(), &mut names);
        names.truncate(read);
        if let Some(matched) = matched {
          return matched;
        }
      } else if let Some(matched) = style_query(query, vars, &mut names) {
        return matched;
      }
      drop(names);
      while let Some(container) = link {
        if container.sized && (!block || container.size) && named(container) {
          let lengths = lengths(container.id);
          let matched = sizes.get(&container.id).is_some_and(|size| {
            query.matches(
              size[0],
              if container.size { size[1] } else { f32::NAN },
              false,
              0,
              lengths,
            ) == Some(true)
          });
          (queries.entry(container.id).or_default())
            .insert((scope, order, index), (!container.size, matched, lengths));
          return matched;
        }
        link = container.up.as_deref();
      }
      false
    })
}

// The size query results of each container, by scope, rule and condition.
pub(crate) type QueryCache =
  FxHashMap<usize, FxHashMap<(usize, usize, usize), (bool, bool, Lengths)>>;

pub(crate) type ContainerQuery = Rc<[(Option<String>, bool, MediaQuery)]>;
