// Origin values are in precedence order and important ones rank `IMPORTANT - origin`, so don't reorder them.
use crate::css::properties::{FOLDED, LOGICAL, Prop, Style, side};
use crate::style::cascade::shadow::ShadowRule;
use bbtree::unsync::BBTreeMap;
pub(crate) const AGENT: u8 = 0;
pub(crate) const USER: u8 = 1;
pub(crate) const HINT: u8 = 2;
pub(crate) const AUTHOR: u8 = 3;
pub(crate) const ANIMATION: u8 = 4;
pub(crate) const IMPORTANT: u8 = 8;

// The derived `Ord` compares fields in declaration order, which must stay the cascade's order.
#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct CascadeRank {
  pub(crate) level: u8,
  pub(crate) context: i8,
  pub(crate) inline: bool,
  pub(crate) layer: u32,
  pub(crate) specificity: [u32; 3],
  // Higher for a nearer `@scope` root, and 0 out of a scope.
  pub(crate) proximity: u32,
  pub(crate) order: u128,
  pub(crate) position: u16,
}

impl CascadeRank {
  // The rank of a declaration of a rule from another tree: important ones turn the order of the trees around.
  pub(crate) fn shadowed(rule: &ShadowRule, important: bool, position: u16) -> Self {
    Self {
      context: if important {
        -rule.context
      } else {
        rule.context
      },
      ..Self::rule(
        rule.layer,
        important,
        rule.specificity,
        rule.order,
        position,
      )
    }
  }

  pub(crate) fn new(
    origin: u8,
    important: bool,
    layer: u32,
    specificity: [usize; 3],
    order: u128,
  ) -> Self {
    Self {
      level: if important {
        IMPORTANT - origin
      } else {
        origin
      },
      context: 0,
      inline: false,
      layer: if important { !layer } else { layer },
      specificity: specificity.map(|value| value.min(u32::MAX as usize) as u32),
      proximity: 0,
      order,
      position: 0,
    }
  }

  pub(crate) fn rule(
    layer: Layer,
    important: bool,
    specificity: [usize; 3],
    order: u128,
    position: u16,
  ) -> Self {
    Self {
      position,
      ..Self::new(layer.origin, important, layer.rank, specificity, order)
    }
  }

  pub(crate) fn important(&self) -> bool {
    self.level > ANIMATION
  }

  pub(crate) fn source(&self) -> (u8, u32) {
    let origin = if self.important() {
      IMPORTANT - self.level
    } else {
      self.level
    };
    (
      origin.min(HINT),
      if self.important() {
        !self.layer
      } else {
        self.layer
      },
    )
  }
}

// On equal ranks the later declaration wins.
pub(crate) fn put<V>(
  cascade: &mut BBTreeMap<Prop, (CascadeRank, V)>,
  prop: Prop,
  rank: CascadeRank,
  value: V,
) {
  match cascade.entry(prop) {
    bbtree::unsync::bbtree_map::Entry::Occupied(mut old) => {
      if rank >= old.get().0 {
        old.insert((rank, value));
      }
    }
    bbtree::unsync::bbtree_map::Entry::Vacant(slot) => {
      slot.insert((rank, value));
    }
  }
}

// Makes logical properties physical. Returns whether longhands of `FOLDED` need `fold()`.
pub(crate) fn physical<V: AsRef<str> + Clone>(
  cascade: &mut BBTreeMap<Prop, (CascadeRank, V)>,
  parent: &Style,
) -> bool {
  let vertical = |mode: &str| mode.starts_with("vertical") || mode.starts_with("sideways");
  let lines = cascade
    .get(&Prop::WRITING_MODE)
    .filter(|(_, mode)| {
      vertical(mode.as_ref()) && !parent.get(Prop::WRITING_MODE).is_some_and(vertical)
    })
    .cloned();
  let special = cascade.keys().any(|prop| prop.is_special());
  if special && cascade.keys().any(|prop| prop.is_logical()) {
    let rtl = match cascade.get(&Prop::DIRECTION).map(|value| value.1.as_ref()) {
      Some("rtl") => true,
      Some("ltr") => false,
      _ => parent.get(Prop::DIRECTION) == Some("rtl"),
    };
    let mode = lines.as_ref().map(|(_, mode)| mode.as_ref());
    for (logical, ..) in LOGICAL {
      if let Some((rank, value)) = cascade.remove(&logical) {
        put(cascade, side(logical, rtl, mode), rank, value);
      }
    }
  }
  if let Some((rank, mode)) = lines {
    put(cascade, Prop::INTERNAL_LINES, rank, mode);
  }
  special && FOLDED.iter().any(|prop| cascade.contains_key(prop))
}
// While rules are collected, `rank` is the index of the layer in `Collect.layers`, not its rank.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Layer {
  pub(crate) origin: u8,
  pub(crate) rank: u32,
}

pub(crate) const DELETED: u8 = u8::MAX;

impl Layer {
  // The layer of a rule of the author, also when the rule is deleted.
  pub(crate) fn kept(self) -> Self {
    Self {
      origin: AUTHOR,
      ..self
    }
  }
}

pub(crate) const UNLAYERED: u32 = u32::MAX;

// Folds the declared longhands of `white-space`, `text-wrap` and `font-synthesis` into the stored shorthands,
// which keep the values that layout reads.
pub(crate) fn fold(style: &mut Style, parent: Option<&Style>) {
  use crate::css::value::shorthand::expand;
  for (shorthand, initial) in [
    (Prop::WHITE_SPACE, "normal"),
    (Prop::TEXT_WRAP, "wrap"),
    (Prop::FONT_SYNTHESIS, "weight style small-caps"),
  ] {
    let parts = |from: Option<&Style>| {
      let mut parts = Vec::new();
      let value = from.and_then(|from| from.get(shorthand));
      expand(shorthand.name(), value.unwrap_or(initial), &mut parts);
      parts
    };
    let mut own = parts(Some(style));
    if !own.iter().any(|(name, _)| style.contains(Prop::new(name))) {
      continue;
    }
    let (inherited, first) = (parts(parent), parts(None));
    for ((name, value), (inherited, first)) in own.iter_mut().zip(inherited.into_iter().zip(first))
    {
      if let Some(declared) = style.get(Prop::new(name)) {
        *value = match declared {
          "initial" => first.1,
          "inherit" | "unset" | "revert" | "revert-layer" => inherited.1,
          declared => declared.to_owned(),
        };
      }
    }
    let part = |index: usize| own[index].1.as_str();
    let text = match shorthand {
      Prop::WHITE_SPACE => match (part(0), part(1)) {
        ("collapse", "wrap") => "normal".to_owned(),
        ("collapse", "nowrap") => "nowrap".to_owned(),
        ("preserve", "nowrap") => "pre".to_owned(),
        ("preserve", "wrap") => "pre-wrap".to_owned(),
        ("preserve-breaks", "wrap") => "pre-line".to_owned(),
        ("break-spaces", "wrap") => "break-spaces".to_owned(),
        (collapse, _) => format!("{collapse} nowrap"),
      },
      Prop::TEXT_WRAP => match (part(0), part(1)) {
        (mode, "auto") => mode.to_owned(),
        ("wrap", style) => style.to_owned(),
        (mode, style) => format!("{mode} {style}"),
      },
      _ => {
        let on: Vec<&str> = ["weight", "style", "small-caps"]
          .into_iter()
          .enumerate()
          .filter(|&(index, _)| part(index) == "auto")
          .map(|(_, name)| name)
          .collect();
        if on.is_empty() {
          "none".to_owned()
        } else {
          on.join(" ")
        }
      }
    };
    style.insert(shorthand, text);
  }
  for prop in FOLDED {
    style.remove(prop);
  }
}
