use super::{Declaration, Declarations, Prop, Rule, Style, Stylesheet};
use crate::css::value::color::color;
use crate::dom::{Document, Walk};
use crate::style::tailwind::tables::{
  BASE, DEFAULTS, KEYFRAMES, ORDER_INDEX, PROPERTY_NAMES, TEXT,
};
use crate::style::tailwind::value::{
  braces, calls, escape, escape_name, inline_theme, removes, split,
};
use rustc_hash::{FxHashMap, FxHashSet};
use std::{
  cmp::{Ordering, Reverse},
  collections::{BTreeMap, BTreeSet},
  fmt::Write,
  rc::Rc,
  sync::LazyLock,
};

mod tables;
mod text;
mod utility;
mod value;
mod variant;

type Pairs = Vec<(String, String)>;
type Nested = (Vec<String>, String, Pairs);
type Applied = Rc<[Rc<Rule>]>;

// The properties of a body and its count of declarations, more first.
type Order = (Vec<u16>, Reverse<usize>);
type Ordered = (Body, Order);

#[derive(Clone, Default)]
struct Body {
  declarations: Pairs,
  nested: Vec<Nested>,
  sort: Option<&'static str>,
}

impl Body {
  fn new(declarations: &[(&str, String)]) -> Option<Self> {
    Some(Self {
      declarations: declarations
        .iter()
        .map(|(key, value)| ((*key).to_owned(), value.clone()))
        .collect(),
      ..Self::default()
    })
  }

  // Builds the body of a template like `>--tw-sort:row-gap;margin:$`. It starts with `>` for a rule of the
  // children and with `:` for `::placeholder`, and `$` stands for the value.
  fn fill(template: &str, value: &str) -> Self {
    let (selector, template) = match template.as_bytes().first() {
      Some(b'>') => (Some(":where(& > :not(:last-child))"), &template[1..]),
      Some(b':') => (Some("&::placeholder"), &template[1..]),
      _ => (None, template),
    };
    let mut body = Self::default();
    for (key, item) in template.split(';').filter_map(|item| item.split_once(':')) {
      if key == "--tw-sort" {
        body.sort = ORDER_INDEX.get_key_value(item).map(|(&name, _)| name);
        continue;
      }
      body.declarations.push((
        key.to_owned(),
        match item {
          "$" => value.to_owned(),
          _ if item.contains('$') => item.replace('$', value),
          _ => item.to_owned(),
        },
      ));
    }
    if let Some(selector) = selector {
      let pairs = std::mem::take(&mut body.declarations);
      body.nested.push((Vec::new(), selector.to_owned(), pairs));
    }
    body
  }

  // Like Tailwind's rules for one class, the declarations of `other` come after these.
  fn merge(mut self, other: Self) -> Self {
    self
      .declarations
      .retain(|(key, _)| other.declarations.iter().all(|(name, _)| name != key));
    self.declarations.extend(other.declarations);
    self.nested.extend(other.nested);
    self
  }

  fn push(&mut self, at: Vec<String>, selector: String, pairs: Pairs) {
    if pairs.is_empty() {
      return;
    }
    match self.nested.last_mut() {
      None if at.is_empty() && selector == "&" => self.declarations.extend(pairs),
      Some(last) if last.0 == at && last.1 == selector => last.2.extend(pairs),
      _ => self.nested.push((at, selector, pairs)),
    }
  }

  // Tailwind's sort key of a rule: the order of its properties, then more declarations first.
  fn order(&self) -> Order {
    let mut properties = BTreeSet::new();
    let mut count = usize::from(self.sort.is_some());
    for (key, _) in self
      .declarations
      .iter()
      .chain(self.nested.iter().flat_map(|(.., values)| values))
    {
      count += 1;
      if let Some(&index) = ORDER_INDEX.get(self.sort.unwrap_or(key)) {
        properties.insert(index);
      }
    }
    let mut properties: Vec<_> = properties.into_iter().collect();
    properties.push(u16::MAX);
    (properties, Reverse(count))
  }

  fn nest(mut self, at: &[&str], selector: &str, source: &str) -> Self {
    let pairs = Self::fill(source, "").declarations;
    self.nested.push((
      at.iter().map(|&rule| rule.to_owned()).collect(),
      selector.to_owned(),
      pairs,
    ));
    self
  }
}

#[derive(Default)]
struct Variant {
  branches: Vec<(Vec<String>, Option<String>)>,
  content: bool,
  never: bool,
  relative: bool,
}

type Rank = (u16, String);

type Expansion = (usize, Option<String>, Option<String>);

#[derive(Clone, PartialEq, Eq)]
struct Sort {
  variants: Vec<Rank>,
  properties: Vec<u16>,
  count: Reverse<usize>,
  name: String,
}

impl PartialOrd for Sort {
  fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
    Some(self.cmp(other))
  }
}

impl Ord for Sort {
  fn cmp(&self, other: &Self) -> Ordering {
    (&self.variants, &self.properties, self.count)
      .cmp(&(&other.variants, &other.properties, other.count))
      .then_with(|| {
        // Tailwind compares digit runs as numbers, so `p-2` sorts before `p-10`.
        let (a, z) = (self.name.as_bytes(), other.name.as_bytes());
        let mut i = 0;
        while i < a.len().min(z.len()) {
          if a[i].is_ascii_digit() && z[i].is_ascii_digit() {
            let end = |s: &[u8]| i + s[i..].iter().take_while(|b| b.is_ascii_digit()).count();
            let (x, y) = (&a[i..end(a)], &z[i..end(z)]);
            let trim = |s: &[u8]| s.len() - s.iter().take_while(|&&b| b == b'0').count();
            let order = trim(x)
              .cmp(&trim(y))
              .then_with(|| x[x.len() - trim(x)..].cmp(&y[y.len() - trim(y)..]))
              .then_with(|| x.cmp(y));
            if order.is_ne() {
              return order;
            }
            i += x.len();
          } else if a[i] != z[i] {
            return a[i].cmp(&z[i]);
          } else {
            i += 1;
          }
        }
        a.len().cmp(&z.len())
      })
  }
}

// The rules of a class. The core utility and the custom ones of a class are parts that sort apart.
struct Compiled {
  sort: Sort,
  rules: Vec<Nested>,
  more: Vec<(Sort, Vec<Nested>)>,
}

impl Compiled {
  fn parts(self) -> impl Iterator<Item = (Sort, Vec<Nested>)> {
    std::iter::once((self.sort, self.rules)).chain(self.more)
  }
}

pub(crate) struct Update<'a> {
  pub(crate) root: Rc<Style>,
  // The selector list of the first `:root` rule of Tailwind, whose layer and order later ones take.
  pub(crate) theme: usize,
  pub(crate) added: Vec<(Rc<Stylesheet>, Vec<Rc<Stylesheet>>)>,
  pub(crate) rules: Vec<&'a Rule>,
  pub(crate) keys: &'a FxHashMap<usize, u64>,
  pub(crate) moved: &'a [usize],
  pub(crate) removed: &'a [usize],
  // The classes that this update compiled first, and the nodes that hold them.
  pub(crate) compiled: &'a FxHashSet<Box<str>>,
  pub(crate) holders: &'a [usize],
}

const INLINE_VALUE: u8 = 1;
const REFERENCE: u8 = 2;
const DEFAULT: u8 = 4;
const STATIC_VALUE: u8 = 8;

#[derive(Clone)]
struct Theme {
  value: String,
  options: u8,
}

// The parts of Tailwind that a stylesheet can import.
const THEME: usize = 0;
const BASE_STYLES: usize = 1;
const UTILITIES: usize = 2;

#[derive(Default)]
struct Config {
  key: String,
  lists: Vec<Vec<Rc<Stylesheet>>>,
  theme: BTreeMap<String, Theme>,
  prefix: String,
  important: bool,
  // The options of the default theme.
  options: u8,
  // The layers of the imported parts of Tailwind.
  imports: [Option<String>; 3],
  referenced: bool,
  excluded: BTreeSet<String>,
  // The classes of `@source inline(…)`, which Tailwind makes also when no node holds them.
  inline: Vec<String>,
  cleared: Vec<String>,
  variants: Vec<(String, String)>,
  utilities: Vec<(String, String)>,
  expanding: std::cell::RefCell<Vec<usize>>,
  // Do not cache expansions cut short by cycles or depth limits: their result depends on the starting
  // point.
  expanded: std::cell::RefCell<FxHashMap<Expansion, Option<Body>>>,
  cut: std::cell::Cell<bool>,
  // A class or rule went past a size limit. Its first caller reports it.
  limited: std::cell::Cell<bool>,
  // The variants of `@custom-variant` that are open, and the bytes made for one class or rule.
  open: std::cell::RefCell<Vec<usize>>,
  work: std::cell::Cell<usize>,
  nested: std::cell::Cell<u8>,
  classes: FxHashMap<String, bool>,
  compiled: FxHashSet<Box<str>>,
  holders: Vec<usize>,
  scanned: Vec<u64>,
  // The serial of the walk and the latest node revision of the last scan, so the next one reads only the nodes
  // that joined or changed since.
  seen: Option<(u64, u64)>,
  // The attribute values with variables that `vars` has read.
  read: FxHashSet<Box<str>>,
  applied: Vec<(Rc<Stylesheet>, Rc<Stylesheet>)>,
  // The top-level rules of author sheets by address, with their rules after `@apply` when they change, and the
  // count after the last cleanup.
  rules: FxHashMap<usize, (std::rc::Weak<Rule>, Option<Applied>)>,
  kept: usize,
  sorted: Vec<(Sort, u64, Vec<Rule>)>,
  chunks: Vec<(u64, Rc<Stylesheet>)>,
  keys: FxHashMap<usize, u64>,
  // The selector lists whose keys the last update changed, and the ones it removed.
  moved: Vec<usize>,
  removed: Vec<usize>,
  // The count of compiled classes after the last removal of unused ones.
  live: usize,
  // The first header has the layer order. Each later one adds the variables, `@property` and keyframes that
  // came into use, so the cascade keeps its rules.
  headers: Vec<Rc<Stylesheet>>,
  // The variables, properties and keyframes in the headers, and the selector list of the first `:root` rule.
  written: FxHashSet<String>,
  theme_rule: usize,
  vars: BTreeMap<String, String>,
  properties: BTreeSet<&'static str>,
  base: Option<Rc<Stylesheet>>,
  order: String,
  // The used keyframes, and the source of the ones of author `@theme` blocks.
  keyframes: BTreeSet<String>,
  frames: Vec<(String, String)>,
  root: Rc<Style>,
}

#[derive(Default)]
pub(crate) struct Compiler(Vec<Config>);

impl Compiler {
  pub(crate) fn update(
    &mut self,
    sheets: &mut Vec<Rc<Stylesheet>>,
    doc: &Document,
    walk: &Walk,
  ) -> Option<Update<'_>> {
    let index = sheets
      .iter()
      .position(|sheet| sheet.0.iter().any(|rule| imports(rule)))?;
    let at = match self.0.iter().position(|config| config.serves(sheets)) {
      Some(at) => at,
      None => {
        let key: String = sheets
          .iter()
          .flat_map(|sheet| &sheet.0)
          .filter(|rule| configures(rule))
          .map(|rule| rule.source())
          .collect();
        let at = self
          .0
          .iter()
          .position(|config| config.key == key)
          .unwrap_or_else(|| {
            if self.0.len() == 4 {
              self.0.remove(0);
            }
            self.0.push(Config::new(key, sheets));
            self.0.len() - 1
          });
        self.0[at].remember(sheets);
        at
      }
    };
    self.0[at..].rotate_left(1);
    let config = self.0.last_mut()?;
    Some(config.update(sheets, index, doc, walk))
  }

  // A debug pass that styles the page again keeps the marks of the scans, so they still test the next pass.
  #[cfg(debug_assertions)]
  pub(crate) fn seen(&self) -> Vec<(String, Option<(u64, u64)>)> {
    self
      .0
      .iter()
      .map(|config| (config.key.clone(), config.seen))
      .collect()
  }

  #[cfg(debug_assertions)]
  pub(crate) fn keep_seen(&mut self, seen: Vec<(String, Option<(u64, u64)>)>) {
    for config in &mut self.0 {
      config.seen = (seen.iter()).find_map(|(key, seen)| (*key == config.key).then_some(*seen)?);
    }
  }
}

impl Config {
  // Whether this configuration compiled this exact list of sheets lately.
  fn serves(&self, sheets: &[Rc<Stylesheet>]) -> bool {
    self.lists.iter().any(|list| {
      list.len() == sheets.len() && list.iter().zip(sheets).all(|(a, b)| Rc::ptr_eq(a, b))
    })
  }

  fn remember(&mut self, sheets: &[Rc<Stylesheet>]) {
    if self.lists.len() == 4 {
      self.lists.remove(0);
    }
    self.lists.push(sheets.to_vec());
  }

  fn new(key: String, sheets: &[Rc<Stylesheet>]) -> Self {
    let mut config = Self {
      key,
      ..Self::default()
    };
    for rule in sheets.iter().flat_map(|sheet| &sheet.0) {
      config.configure(rule, None);
    }
    config
  }

  fn configure(&mut self, rule: &Rule, layer: Option<&str>) {
    match rule {
      Rule::Layer(names, children) => {
        for child in children {
          self.configure(child, names.first().map(String::as_str).or(Some("")));
        }
      }
      Rule::Tailwind(text) => self.import(text, layer),
      Rule::Theme(options, children) => {
        let options = self.options(options);
        for child in children {
          if let Rule::Keyframes(name, _) = child {
            self.frames.retain(|(other, _)| other != name);
            self.frames.push((name.clone(), child.source()));
          }
          let Rule::Declarations(values) = child else {
            continue;
          };
          for value in &values.0 {
            let Declaration::Property(name, value) = value else {
              continue;
            };
            let old = self.theme.get(name);
            if name.ends_with("-*") {
              self.theme.retain(|other, _| !removes(name, other));
              self.cleared.push(name.clone());
            } else if old.is_some_and(|old| {
              options & DEFAULT != 0 && old.options & DEFAULT == 0
                || options & REFERENCE != 0 && old.options & REFERENCE == 0 && old.value == *value
            }) {
            } else if value == "initial" {
              self.theme.remove(name);
              self.cleared.push(name.clone());
            } else {
              let value = value.clone();
              self.theme.insert(name.clone(), Theme { value, options });
            }
          }
        }
      }
      Rule::CustomVariant(name, template) => {
        match self.variants.iter_mut().find(|(other, _)| other == name) {
          Some((_, old)) => old.clone_from(template),
          None => self.variants.push((name.clone(), template.clone())),
        }
      }
      Rule::Utility(name, body) => {
        let start = name.strip_prefix('-').unwrap_or(name);
        let utility = (name.clone(), body.clone());
        if start.starts_with(|c: char| c.is_ascii_lowercase()) && !self.utilities.contains(&utility)
        {
          self.utilities.push(utility);
        }
      }
      _ => {}
    }
  }

  // Reads an import, like `import "tailwindcss" prefix(tw) important`.
  fn import(&mut self, text: &str, outer: Option<&str>) {
    let words: Vec<_> = split(text, ' ')
      .into_iter()
      .filter(|word| !word.is_empty())
      .collect();
    let name = words.get(1).copied().unwrap_or_default();
    let name = name.trim_matches(['"', '\'']);
    match words.first().copied() {
      Some("source") => {
        let not = name == "not";
        let list = words
          .get(1 + usize::from(not))
          .and_then(|word| word.strip_prefix("inline(")?.strip_suffix(')'))
          .unwrap_or_default();
        let list = list.trim().trim_matches(['"', '\'']);
        for word in list.split_ascii_whitespace() {
          match not {
            true => self.excluded.extend(braces(word)),
            false => self.inline.extend(braces(word)),
          }
        }
        return;
      }
      Some("reference") => {
        self.referenced = true;
        return;
      }
      Some("tailwind") => {
        self.imports[UTILITIES].get_or_insert(outer.unwrap_or_default().to_owned());
        return;
      }
      _ => {}
    }
    let mut layer = outer.map(str::to_owned);
    for word in words.iter().skip(2) {
      if let Some(name) = word
        .strip_prefix("layer(")
        .and_then(|w| w.strip_suffix(')'))
      {
        layer = Some(match layer {
          Some(inner) => format!("{name}.{inner}"),
          None => name.to_owned(),
        });
      } else if let Some(options) = word.strip_prefix("theme(") {
        self.options |= self.options(options.strip_suffix(')').unwrap_or(options));
      } else if *word == "important" {
        self.important = true;
      } else if word.starts_with("prefix(") {
        self.options(word);
      }
    }
    let nested = |part: &str| match &layer {
      Some(layer) => format!("{layer}.{part}"),
      None => part.to_owned(),
    };
    match name.trim_end_matches(".css") {
      "tailwindcss/theme" => self.imports[THEME] = Some(layer.unwrap_or_default()),
      "tailwindcss/preflight" => self.imports[BASE_STYLES] = Some(layer.unwrap_or_default()),
      "tailwindcss/utilities" => self.imports[UTILITIES] = Some(layer.unwrap_or_default()),
      _ => {
        self.imports = ["theme", "base", "utilities"].map(|part| Some(nested(part)));
      }
    }
  }

  fn options(&mut self, text: &str) -> u8 {
    let mut options = 0;
    for word in text.split_ascii_whitespace() {
      match word {
        "inline" => options |= INLINE_VALUE,
        "reference" => options |= REFERENCE,
        "default" => options |= DEFAULT,
        "static" => options |= STATIC_VALUE,
        _ => {
          if let Some(prefix) = word.strip_prefix("prefix(") {
            let prefix = prefix.trim_end_matches(')');
            if !prefix.is_empty() && prefix.bytes().all(|b| b.is_ascii_lowercase()) {
              self.prefix = prefix.to_owned();
            }
          }
        }
      }
    }
    options
  }

  fn update(
    &mut self,
    sheets: &mut Vec<Rc<Stylesheet>>,
    index: usize,
    doc: &Document,
    walk: &Walk,
  ) -> Update<'_> {
    let mut used = String::new();
    let first = self.headers.is_empty();
    if first {
      // Like Tailwind, only `static` variables and the ones that some CSS uses go to `:root`.
      let statics = (self.options & STATIC_VALUE != 0).then(|| DEFAULTS.keys());
      let names = (self.theme.iter())
        .filter(|(_, theme)| theme.options & STATIC_VALUE != 0)
        .map(|(name, _)| name.as_str());
      for name in names.chain(statics.into_iter().flatten().copied()) {
        let _ = write!(used, "var({})", self.prefixed(name));
      }
      if self.imports[BASE_STYLES].is_some() {
        let preflight = match self.prefix.as_str() {
          "" => TEXT.preflight.to_owned(),
          _ => TEXT
            .preflight
            .replace("var(--default", &format!("var(--{}-default", self.prefix)),
        };
        used.push_str(&preflight);
        let layer = self.imports[BASE_STYLES].as_deref().unwrap_or_default();
        self.base = Some(match (layer, self.prefix.as_str()) {
          ("base", "") => BASE.with(Clone::clone),
          ("", _) => Rc::new(Stylesheet::parse(&preflight)),
          _ => Rc::new(Stylesheet::parse(&format!("@layer {layer}{{{preflight}}}"))),
        });
      }
      // Author layers that are named before the import stay in front.
      let builtin = |sheet: &&Rc<Stylesheet>| {
        #[cfg(target_os = "macos")]
        return crate::style::ua::GLASS_SHEET.with(|glass| Rc::ptr_eq(glass, sheet));
        #[cfg(not(target_os = "macos"))]
        return {
          let _ = sheet;
          false
        };
      };
      let sheets = sheets
        .iter()
        .take(index + 1)
        .filter(|sheet| !builtin(sheet));
      for rule in sheets.flat_map(|sheet| &sheet.0) {
        if imports(rule) {
          break;
        }
        if matches!(&**rule, Rule::Layer(_, children) if children.is_empty()) {
          self.order.push_str(&rule.source());
        }
      }
    }
    let mut fresh = Vec::new();
    self.compiled.clear();
    self.holders.clear();
    if self.scanned.len() < doc.nodes.len() {
      self.scanned.resize(doc.nodes.len(), 0);
    }
    let since = self.seen.and_then(|(serial, latest)| {
      let joined = match serial == walk.serial {
        true => &[][..],
        false => walk.since(serial)?,
      };
      let changed = doc.nodes.changed_since(latest);
      Some(joined.iter().map(|&id| id as usize).chain(changed))
    });
    let ids: Box<dyn Iterator<Item = usize>> = match since {
      Some(ids) => Box::new(ids.filter(|&id| walk.contains(id))),
      None => Box::new(walk.order().iter().map(|&(id, _)| id as usize)),
    };
    self.seen = Some((walk.serial, doc.nodes.latest()));
    // The class lists of the nodes that changed, and the inline classes on the first update.
    let inline = std::mem::take(&mut self.inline);
    let mut lists = Vec::new();
    if first && self.imports[UTILITIES].is_some() {
      lists.extend(inline.iter().map(|class| (usize::MAX, class.as_str())));
    }
    for id in ids {
      let revision = doc.nodes.revision(id);
      if std::mem::replace(&mut self.scanned[id], revision) == revision {
        continue;
      }
      let node = &doc.nodes[id];
      for (name, value) in node.attrs.iter() {
        if name != "class" {
          if value.contains("var(--") && !self.read.contains(value.as_str()) {
            if self.read.len() > 4096 {
              self.read.clear();
            }
            self.read.insert(value.as_str().into());
            used.push_str(value);
          }
          continue;
        }
        if self.imports[UTILITIES].is_some() {
          lists.push((id, value.as_str()));
        }
      }
    }
    for (id, value) in lists.iter().copied() {
      for class in value.split_ascii_whitespace() {
        if self.classes.contains_key(class) {
          continue;
        }
        self.work.set(0);
        self.limited.set(false);
        let compiled = self.compile(class, &escape(class), self.important);
        if compiled.is_none() && self.limited.get() {
          error(format!(
            "Tailwind class `{class}` is ignored: its CSS is past the size limits."
          ));
        }
        self.classes.insert(class.to_owned(), compiled.is_some());
        if let Some(compiled) = compiled {
          self.compiled.insert(class.into());
          if id != usize::MAX && self.holders.last() != Some(&id) {
            self.holders.push(id);
          }
          for (sort, rules) in compiled.parts() {
            let css = css(&rules);
            used.push_str(&css);
            let rules = Stylesheet::parse(&css).0.into_iter();
            fresh.push((sort, rules.map(Rc::unwrap_or_clone).collect()));
          }
        }
      }
    }
    drop(lists);
    self.inline = inline;
    // Classes that come and go, like `w-[${x}px]` in a drag, leave rules that no node uses. When they are as
    // many as the used ones, they go, so the work is small for each new class.
    let mut gone = BTreeSet::new();
    // The chunks that held removed classes, found with their bounds before these move.
    let mut stale = FxHashSet::default();
    self.removed.clear();
    if self.classes.len() > 2 * self.live + 1024 {
      let mut held: FxHashSet<_> = self.inline.iter().map(String::as_str).collect();
      for &(id, _) in walk.order() {
        if let Some(classes) = doc.nodes[id as usize].attrs.get("class") {
          held.extend(classes.split_ascii_whitespace());
        }
      }
      self
        .classes
        .retain(|class, _| held.contains(class.as_str()));
      self.sorted.retain(|(sort, key, rules)| {
        if held.contains(sort.name.as_str()) {
          return true;
        }
        gone.insert(*key);
        for rule in rules {
          selectors(rule, &mut |list| {
            let list = Rc::as_ptr(list) as usize;
            self.keys.remove(&list);
            self.removed.push(list);
          });
        }
        false
      });
      let mut low = 0;
      for (bound, sheet) in &self.chunks {
        if gone.range(low..*bound).next().is_some() {
          stale.insert(Rc::as_ptr(sheet));
        }
        low = *bound;
      }
      // A chunk ends at the key of the first class of the next one, so a renumbered key can move it.
      for (bound, _) in &mut self.chunks {
        let next = self.sorted.partition_point(|(_, key, _)| key < bound);
        *bound = self.sorted.get(next).map_or(u64::MAX, |(_, key, _)| *key);
      }
      // A node that leaves the page and joins again with the same revision must be read again.
      for (id, revision) in self.scanned.iter_mut().enumerate() {
        if !walk.contains(id) {
          *revision = 0;
        }
      }
      self.live = self.classes.len();
    }
    for sheet in sheets.iter_mut() {
      if let Some((_, applied)) = self
        .applied
        .iter()
        .find(|(source, _)| Rc::ptr_eq(source, sheet))
      {
        *sheet = applied.clone();
        continue;
      }
      // A changed sheet keeps most of its rules, so only the rules that this config has not seen are read. The
      // weak reference keeps the address of a rule from being reused.
      // Only the declarations, conditions and bodies can name variables and keyframes, so selectors stay
      // as they are. An unused `@utility` or `@theme` variable does not use what it names.
      fn plain(rule: &Rule, used: &mut String) {
        let declare = |values: &Declarations, used: &mut String| {
          for value in &values.0 {
            if let Declaration::Property(name, value) = value {
              let _ = write!(used, "{name}:{value};");
            }
          }
        };
        match rule {
          Rule::Declarations(values)
          | Rule::FontFace(values)
          | Rule::CounterStyle(_, values)
          | Rule::PositionTry(_, values) => declare(values, used),
          Rule::Keyframes(_, frames) => frames.iter().for_each(|(_, values)| declare(values, used)),
          Rule::Property(name, _, _, initial) => {
            let _ = write!(used, "{name};{};", initial.as_deref().unwrap_or_default());
          }
          Rule::Function(.., body) => {
            used.push_str(body);
            used.push(';');
          }
          Rule::Supports(condition, _, children) => {
            let _ = write!(used, "{condition};");
            children.iter().for_each(|child| plain(child, used));
          }
          Rule::Container(_, _, query, children) => {
            let _ = write!(used, "{};", query.source());
            children.iter().for_each(|child| plain(child, used));
          }
          Rule::Style(_, children)
          | Rule::Scope(_, _, children)
          | Rule::Media(_, children)
          | Rule::Layer(_, children)
          | Rule::Starting(children) => children.iter().for_each(|child| plain(child, used)),
          _ => {}
        }
      }
      let mut changed = false;
      let mut rules = Vec::with_capacity(sheet.0.len());
      for rule in &sheet.0 {
        let key = Rc::as_ptr(rule) as usize;
        let output = match self.rules.get(&key) {
          Some((_, output)) => output.clone(),
          None => {
            let output = self
              .apply(std::slice::from_ref(rule), None, &mut used)
              .map(|rules| rules.into_iter().map(Rc::new).collect::<Rc<[_]>>());
            match &output {
              Some(rules) => rules.iter().for_each(|rule| plain(rule, &mut used)),
              None => plain(rule, &mut used),
            }
            self
              .rules
              .insert(key, (Rc::downgrade(rule), output.clone()));
            output
          }
        };
        match output {
          Some(output) => {
            changed = true;
            rules.extend(output.iter().cloned());
          }
          None => rules.push(rule.clone()),
        }
      }
      let applied = match changed {
        true => Rc::new(Stylesheet(rules)),
        false => sheet.clone(),
      };
      self.applied.push((sheet.clone(), applied.clone()));
      *sheet = applied;
    }
    let lists = &self.lists;
    self.applied.retain(|(source, _)| {
      lists
        .iter()
        .any(|list| list.iter().any(|sheet| Rc::ptr_eq(sheet, source)))
    });
    if self.rules.len() > 2 * self.kept + 1024 {
      self.rules.retain(|_, (rule, _)| rule.strong_count() > 0);
      self.kept = self.rules.len();
    }
    let header = self.vars(&used) || first;
    let mut added = Vec::new();
    let mut rules = Vec::new();
    if header {
      let mut css = match first {
        true => format!(
          "@layer properties;{}@layer theme,base,components,utilities;",
          self.order
        ),
        false => String::new(),
      };
      let written = &mut self.written;
      for line in TEXT.properties.lines().skip(1) {
        let mut fields = line.split('|');
        let mut field = || fields.next().unwrap_or_default();
        let (name, value, syntax, group) = (field(), field(), field(), field());
        if self.properties.contains(group) && written.insert(name.to_owned()) {
          let _ = write!(css, "@property {name}{{syntax:\"{syntax}\";inherits:false;");
          if value != "initial" {
            let _ = write!(css, "initial-value:{value}");
          }
          css.push('}');
        }
      }
      let mut theme = String::new();
      for (name, value) in &self.vars {
        if written.insert(name.clone()) {
          let _ = write!(theme, "{}:{value};", escape_name(name));
        }
      }
      if first || !theme.is_empty() {
        let layer = self.imports[THEME].as_deref().unwrap_or("theme");
        let _ = match layer {
          "" => write!(css, ":root,:host{{{theme}}}"),
          _ => write!(css, "@layer {layer}{{:root,:host{{{theme}}}}}"),
        };
        self.root = Rc::new(
          self
            .vars
            .iter()
            .map(|(name, value)| (Prop::new(name), value.as_str().into()))
            .collect(),
        );
      }
      for (name, frames) in KEYFRAMES {
        if self.keyframes.contains(*name)
          && self.frames.iter().all(|(other, _)| other != name)
          && written.insert(format!("@{name}"))
        {
          let _ = write!(css, "@keyframes {name}{{{frames}}}");
        }
      }
      for (name, source) in &self.frames {
        if self.keyframes.contains(name) && written.insert(format!("@{name}")) {
          css.push_str(source);
        }
      }
      let sheet = Rc::new(Stylesheet::parse(&css));
      match self.headers.last() {
        Some(last) => added.push((last.clone(), vec![last.clone(), sheet.clone()])),
        None => {
          for rule in &sheet.0 {
            selectors(rule, &mut |list| {
              self.theme_rule = Rc::as_ptr(list) as usize
            });
          }
        }
      }
      self.headers.push(sheet);
    }
    let mut new = BTreeSet::new();
    self.moved.clear();
    let changed = !fresh.is_empty() || !gone.is_empty();
    if !fresh.is_empty() {
      fresh.sort_unstable_by(|a, b| a.0.cmp(&b.0));
      // Keys must stay below 2^56, so a selector index fits below them in 64 bits.
      const KEYS: u64 = 1 << 56;
      let mut inserted = Vec::with_capacity(fresh.len());
      let mut full = Vec::new();
      let mut merged = Vec::with_capacity(self.sorted.len() + fresh.len());
      let mut fresh = fresh.into_iter().peekable();
      let mut sorted = std::mem::take(&mut self.sorted).into_iter().peekable();
      while let Some(next) = fresh.peek() {
        while let Some(old) = sorted.next_if(|old| old.0 < next.0) {
          merged.push(old);
        }
        let low = merged.last().map_or(0, |(_, key, _)| *key);
        let high = sorted.peek().map_or(KEYS, |(_, key, _)| *key);
        let start = merged.len();
        while let Some((sort, rules)) =
          fresh.next_if(|item| sorted.peek().is_none_or(|old| item.0 < old.0))
        {
          inserted.push(merged.len());
          merged.push((sort, 0, rules));
        }
        let step = (high - low) / ((merged.len() - start) as u64 + 1);
        match step {
          0 => full.push(start..merged.len()),
          _ => (start..merged.len())
            .for_each(|index| merged[index].1 = low + step * (index - start + 1) as u64),
        }
      }
      merged.extend(sorted);
      // A run with no free keys takes keys again with its neighbors, in a window that grows until each has a
      // gap of 2^32. The order of the old keys does not change, so the cascade only reads their new keys.
      // The first keys of the old entries that move.
      let mut moved = FxHashMap::default();
      for range in full {
        let (mut start, mut end) = (range.start, range.end);
        loop {
          while merged.get(end).is_some_and(|(_, key, _)| *key == 0) {
            end += 1;
          }
          let low = start.checked_sub(1).map_or(0, |index| merged[index].1);
          let high = merged.get(end).map_or(KEYS, |(_, key, _)| *key);
          let count = (end - start) as u64 + 1;
          if (high - low) / count >= 1 << 32 || start == 0 && end == merged.len() {
            let step = (high - low) / count;
            for (index, entry) in merged[start..end].iter_mut().enumerate() {
              let old = std::mem::replace(&mut entry.1, low + step * (index as u64 + 1));
              let index = start + index;
              if old != 0 && inserted.binary_search(&index).is_err() {
                moved.entry(index).or_insert(old);
              }
            }
            break;
          }
          let width = end - start;
          (start, end) = (start.saturating_sub(width), (end + width).min(merged.len()));
        }
      }
      self.sorted = merged;
      new.extend(inserted.iter().map(|&index| self.sorted[index].1));
      let mut bounds = FxHashMap::default();
      let entries = inserted.iter().map(|&index| (index, false));
      for (index, moving) in entries.chain(moved.iter().map(|(&index, _)| (index, true))) {
        let (_, key, rules) = &self.sorted[index];
        if moving {
          bounds.insert(moved[&index], *key);
        }
        let mut position = 0;
        for rule in rules {
          selectors(rule, &mut |list| {
            let list = Rc::as_ptr(list) as usize;
            self.keys.insert(list, *key << 8 | position);
            if moving {
              self.moved.push(list);
            }
            position = (position + 1).min(255);
          });
        }
      }
      for (bound, _) in &mut self.chunks {
        if let Some(key) = bounds.get(bound) {
          *bound = *key;
        }
      }
    }
    if changed {
      let layer = self.imports[UTILITIES].as_deref().unwrap_or_default();
      if self.chunks.is_empty() {
        for start in (0..self.sorted.len()).step_by(128) {
          let end = (start + 128).min(self.sorted.len());
          let next = self.sorted.get(end).map_or(u64::MAX, |(_, key, _)| *key);
          self
            .chunks
            .push((next, chunk(&self.sorted[start..end], layer)));
        }
      } else {
        let mut index = 0;
        while index < self.chunks.len() {
          let low = index
            .checked_sub(1)
            .map_or(0, |previous| self.chunks[previous].0);
          let high = self.chunks[index].0;
          let start = self.sorted.partition_point(|(_, key, _)| *key < low);
          let end = self.sorted.partition_point(|(_, key, _)| *key < high);
          let range = &self.sorted[start..end];
          if new.range(low..high).next().is_none()
            && !stale.contains(&Rc::as_ptr(&self.chunks[index].1))
          {
            index += 1;
            continue;
          }
          let parts = if range.len() > 256 {
            let middle = range.len() / 2;
            vec![
              (range[middle].1, chunk(&range[..middle], layer)),
              (high, chunk(&range[middle..], layer)),
            ]
          } else {
            vec![(high, chunk(range, layer))]
          };
          let count = parts.len();
          let sheets = parts.iter().map(|(_, sheet)| sheet.clone()).collect();
          added.push((self.chunks[index].1.clone(), sheets));
          self.chunks.splice(index..=index, parts);
          index += count;
        }
      }
    }
    if header && !first {
      rules.extend(
        self
          .headers
          .last()
          .iter()
          .flat_map(|sheet| &sheet.0)
          .map(|rule| &**rule),
      );
    }
    rules.extend(
      new
        .iter()
        .filter_map(|key| {
          self
            .sorted
            .binary_search_by_key(key, |(_, key, _)| *key)
            .ok()
        })
        .flat_map(|index| &self.sorted[index].2),
    );
    if self.imports.iter().any(Option::is_some) {
      let generated = self
        .headers
        .iter()
        .chain(self.chunks.iter().map(|(_, sheet)| sheet));
      let base = self.base.clone();
      sheets.splice(index..index, generated.cloned().chain(base));
    }
    Update {
      root: self.root.clone(),
      theme: self.theme_rule,
      added,
      rules,
      keys: &self.keys,
      moved: &self.moved,
      removed: &self.removed,
      compiled: &self.compiled,
      holders: &self.holders,
    }
  }

  // Counts the bytes that a class or an author rule makes. Lists of variants and chains of `@apply` can
  // multiply at every level.
  fn spend(&self, bytes: usize) -> Option<()> {
    self.work.set(self.work.get() + bytes + 16);
    if self.work.get() > 1 << 20 {
      return self.limit();
    }
    Some(())
  }

  fn limit<T>(&self) -> Option<T> {
    self.cut.set(true);
    self.limited.set(true);
    None
  }

  // Reports a class of `@apply` that did not compile, like Tailwind.
  fn unapplied(&self, class: &str, cut: bool) {
    error(match () {
      _ if self.limited.get() => {
        format!("Tailwind `@apply {class}` is ignored: its CSS is past the size limits.")
      }
      _ if cut => return,
      _ if self.excluded.contains(class) => {
        format!("Cannot apply utility class `{class}` because it has been explicitly disabled")
      }
      _ => format!("Cannot apply unknown utility class `{class}`"),
    });
  }

  fn vars(&mut self, css: &str) -> bool {
    let mut changed = false;
    let mut pending: Vec<String> = names(css, "var(--")
      .filter_map(|name| self.unprefixed(name))
      .collect();
    while let Some(name) = pending.pop() {
      if self.vars.contains_key(&self.prefixed(&name)) {
        continue;
      }
      let value = match self.theme.get(&name) {
        Some(theme) if theme.options & REFERENCE != 0 => continue,
        Some(theme) => self.functions(&theme.value),
        None if self.raw(&name).is_none() || self.flags(&name) & REFERENCE != 0 => {
          continue;
        }
        None => {
          let value = DEFAULTS[name.as_str()];
          match value
            .strip_prefix("--theme(")
            .and_then(|value| value.strip_suffix(", initial)"))
          {
            Some(other) => match self.variable(other) {
              Some(value) => value,
              None => continue,
            },
            None => value.to_owned(),
          }
        }
      };
      pending.extend(names(&value, "var(--").filter_map(|name| self.unprefixed(name)));
      if name.starts_with("--animate-") {
        self.animations(&value);
      }
      self.vars.insert(self.prefixed(&name), value);
      changed = true;
    }
    // Like Tailwind, the keyframes of `@theme` are used when an `animation` declaration names them.
    for (index, _) in css.match_indices("animation:") {
      if !css[..index].ends_with(|c: char| c == '-' || c.is_ascii_alphanumeric()) {
        let rest = &css[index + 10..];
        changed |= self.animations(&rest[..rest.find([';', '}']).unwrap_or(rest.len())]);
      }
    }
    // Like Tailwind, CSS that sets or reads a property registers its group.
    for name in names(css, "--tw-") {
      let start = name.as_ptr() as usize - css.as_ptr() as usize;
      let read = css[..start - 5].ends_with("var(");
      let set = !read && css[start + name.len()..].starts_with(':');
      if let Some(field) = PROPERTY_NAMES.get(name) {
        let (group, how) = field.split_once('|').unwrap_or((field, ""));
        if (read && how != "set") || (set && how != "read") {
          changed |= self.properties.insert(group);
        }
      }
    }
    changed
  }

  fn animations(&mut self, value: &str) -> bool {
    let mut changed = false;
    for word in value.split([' ', ',']) {
      if !self.keyframes.contains(word)
        && (KEYFRAMES.iter().any(|(name, _)| *name == word)
          || self.frames.iter().any(|(name, _)| name == word))
      {
        changed |= self.keyframes.insert(word.to_owned());
      }
    }
    changed
  }

  fn apply<R: std::borrow::Borrow<Rule>>(
    &self,
    rules: &[R],
    parent: Option<&str>,
    used: &mut String,
  ) -> Option<Vec<Rule>> {
    // Whether a rule has something to rewrite, so most author rules build no selector text.
    fn rewrites(rule: &Rule) -> bool {
      match rule {
        Rule::Declarations(values) => values.0.iter().any(|value| match value {
          Declaration::Apply(_) => true,
          Declaration::Property(_, value) => calls(value),
        }),
        Rule::VariantBlock(..) => true,
        Rule::Media(queries, children) => {
          queries.iter().any(|query| calls(&query.source())) || children.iter().any(rewrites)
        }
        Rule::Container(_, _, query, children) => {
          calls(&query.source()) || children.iter().any(rewrites)
        }
        Rule::Style(_, children)
        | Rule::Scope(_, _, children)
        | Rule::Layer(_, children)
        | Rule::Supports(_, _, children)
        | Rule::Starting(children) => children.iter().any(rewrites),
        _ => false,
      }
    }
    // The rules are copied only after the first one that changes.
    let mut result: Option<Vec<Rule>> = None;
    for (index, rule) in rules.iter().enumerate() {
      let rule = rule.borrow();
      if parent.is_none() && self.nested.get() == 0 {
        self.work.set(0);
      }
      let rewritten = match rule {
        Rule::Style(..) | Rule::Scope(..) if !rewrites(rule) => None,
        Rule::Style(selectors, children) | Rule::Scope(selectors, _, children) => {
          let prelude = match rule {
            Rule::Scope(_, prelude, _) => Some(prelude.clone()),
            _ => None,
          };
          let base: Vec<_> = selectors
            .iter()
            .map(|selector| match parent {
              Some(parent) => selector.source().replace('&', &format!(":is({parent})")),
              None => selector.source(),
            })
            .collect();
          let base = match base.as_slice() {
            [single] => single.clone(),
            _ => format!(":is({})", base.join(",")),
          };
          self
            .apply(children, Some(&base), used)
            .map(|children| match prelude {
              Some(prelude) => vec![Rule::Scope(selectors.clone(), prelude, children)],
              None => vec![Rule::Style(selectors.clone(), children)],
            })
        }
        Rule::Declarations(values)
          if values.0.iter().any(|value| match value {
            Declaration::Apply(_) => true,
            Declaration::Property(_, value) => calls(value),
          }) =>
        {
          let mut rules = Vec::new();
          let declare = |rules: &mut Vec<Rule>, name: &str, value: String| {
            let declaration = Declaration::Property(name.to_owned(), value);
            match rules.last_mut() {
              Some(Rule::Declarations(values)) => values.0.push(declaration),
              _ => rules.push(Rule::Declarations(Declarations(vec![declaration]))),
            }
          };
          for value in &values.0 {
            let classes = match value {
              Declaration::Property(name, value) => {
                declare(&mut rules, name, self.functions(value));
                continue;
              }
              Declaration::Apply(classes) => classes,
            };
            let Some(base) = parent else {
              continue;
            };
            let mut compiled = Vec::with_capacity(classes.len());
            for class in classes {
              let outer = self.cut.replace(false);
              self.limited.set(false);
              match self.compile(class, base, false) {
                Some(class) => compiled.extend(class.parts()),
                None => self.unapplied(class, self.cut.get()),
              }
              self.cut.set(outer || self.cut.get());
            }
            compiled.sort_unstable_by(|a, b| a.0.cmp(&b.0));
            for (at, selector, pairs) in compiled.into_iter().flat_map(|(_, rules)| rules) {
              if at.is_empty() && selector == base {
                for (name, value) in pairs {
                  used.push_str(&value);
                  declare(&mut rules, &name, value);
                }
                continue;
              }
              let extra = css(&[(at, selector, pairs)]);
              used.push_str(&extra);
              let parsed = Stylesheet::parse(&extra).0;
              rules.extend(parsed.into_iter().map(Rc::unwrap_or_clone));
            }
          }
          Some(rules)
        }
        Rule::VariantBlock(name, body) => {
          let depth = self.nested.get();
          let base = parent.unwrap_or(":scope");
          let mut css = String::new();
          self.limited.set(false);
          let list = match depth < 32 {
            true => self.variant_list(name, base, 0),
            false => self.limit(),
          };
          if list.is_none() && self.limited.get() {
            error(format!(
              "Tailwind `@variant {name}` is ignored: its CSS is past the size limits."
            ));
          }
          for (at, selectors) in list.into_iter().flatten() {
            if self.spend(body.len()).is_none() {
              break;
            }
            for rule in &at {
              let _ = write!(css, "{rule}{{");
            }
            let selector = selectors.join(",");
            if parent.is_none() && selector == ":scope" {
              css.push_str(body);
            } else {
              let _ = write!(css, "{selector}{{{body}}}");
            }
            css.push_str(&"}".repeat(at.len()));
          }
          let parsed: Vec<_> = Stylesheet::parse(&css)
            .0
            .into_iter()
            .map(Rc::unwrap_or_clone)
            .collect();
          self.nested.set(depth + 1);
          let applied = self.apply(&parsed, None, used).unwrap_or(parsed);
          self.nested.set(depth);
          Some(applied)
        }
        Rule::Media(queries, children) if queries.iter().any(|query| calls(&query.source())) => {
          let text: Vec<_> = queries
            .iter()
            .map(|query| self.functions(&inline_theme(&query.source())))
            .collect();
          let parsed = Stylesheet::parse(&format!("@media {}{{}}", text.join(",")));
          let queries = match parsed.0.first().map(|rule| &**rule) {
            Some(Rule::Media(queries, _)) => queries.clone(),
            _ => queries.clone(),
          };
          let children = self
            .apply(children, parent, used)
            .unwrap_or_else(|| children.clone());
          Some(vec![Rule::Media(queries, children)])
        }
        Rule::Container(name, _, query, children) if calls(&query.source()) => {
          let name = name.as_deref().unwrap_or_default();
          let query = self.functions(&inline_theme(&query.source()));
          let parsed = Stylesheet::parse(&format!("@container {name} {query}{{}}"));
          let children = self
            .apply(children, parent, used)
            .unwrap_or_else(|| children.clone());
          Some(match parsed.0.first().map(|rule| &**rule) {
            Some(Rule::Container(name, block, query, _)) => vec![Rule::Container(
              name.clone(),
              *block,
              query.clone(),
              children,
            )],
            _ => Vec::new(),
          })
        }
        Rule::Starting(children) => self
          .apply(children, parent, used)
          .map(|children| vec![Rule::Starting(children)]),
        Rule::Media(queries, children) => self
          .apply(children, parent, used)
          .map(|children| vec![Rule::Media(queries.clone(), children)]),
        Rule::Layer(names, children) => self
          .apply(children, parent, used)
          .map(|children| vec![Rule::Layer(names.clone(), children)]),
        Rule::Supports(condition, _, children) if calls(condition) => {
          let condition = self.functions(&inline_theme(condition));
          let children = self
            .apply(children, parent, used)
            .unwrap_or_else(|| children.clone());
          let supported = match Stylesheet::parse(&format!("@supports {condition}{{}}"))
            .0
            .first()
          {
            Some(rule) => matches!(**rule, Rule::Supports(_, true, _)),
            None => false,
          };
          Some(vec![Rule::Supports(condition, supported, children)])
        }
        Rule::Supports(condition, supported, children) => self
          .apply(children, parent, used)
          .map(|children| vec![Rule::Supports(condition.clone(), *supported, children)]),
        Rule::Container(name, block, query, children) => {
          self.apply(children, parent, used).map(|children| {
            vec![Rule::Container(
              name.clone(),
              *block,
              query.clone(),
              children,
            )]
          })
        }
        _ => None,
      };
      match (rewritten, &mut result) {
        (Some(new), Some(result)) => result.extend(new),
        (Some(new), None) => {
          let mut copied: Vec<_> = rules[..index]
            .iter()
            .map(|rule| rule.borrow().clone())
            .collect();
          copied.extend(new);
          result = Some(copied);
        }
        (None, Some(result)) => result.push(rule.clone()),
        (None, None) => {}
      }
    }
    result
  }
}

fn error(message: String) {
  crate::css::sheet::parser::ERRORS.with_borrow_mut(|errors| {
    if errors.len() < 256 {
      errors.insert(message);
    }
  });
}

fn imports(rule: &Rule) -> bool {
  match rule {
    Rule::Layer(_, children) => matches!(children.first(), Some(Rule::Tailwind(_))),
    _ => matches!(rule, Rule::Tailwind(_)),
  }
}

fn configures(rule: &Rule) -> bool {
  match rule {
    Rule::Tailwind(_)
    | Rule::Theme(..)
    | Rule::CustomVariant(..)
    | Rule::VariantBlock(..)
    | Rule::Utility(..) => true,
    Rule::Layer(_, children) => children.is_empty() || children.iter().any(configures),
    _ => false,
  }
}

fn css(rules: &[Nested]) -> String {
  let mut css = String::new();
  for (at, selector, pairs) in rules {
    for rule in at {
      let _ = write!(css, "{rule}{{");
    }
    let _ = write!(css, "{selector}{{");
    for (key, value) in pairs {
      let _ = write!(css, "{key}:{value};");
    }
    css.push_str(&"}".repeat(at.len() + 1));
  }
  css
}

fn chunk(utilities: &[(Sort, u64, Vec<Rule>)], layer: &str) -> Rc<Stylesheet> {
  let rules = utilities
    .iter()
    .flat_map(|(.., rules)| rules.iter().cloned());
  Rc::new(Stylesheet(match layer {
    "" => rules.map(Rc::new).collect(),
    _ => vec![Rc::new(Rule::Layer(vec![layer.into()], rules.collect()))],
  }))
}

fn selectors(rule: &Rule, visit: &mut impl FnMut(&super::SelectorList)) {
  match rule {
    Rule::Style(list, children) | Rule::Scope(list, _, children) => {
      visit(list);
      for child in children {
        selectors(child, visit);
      }
    }
    Rule::Media(_, children)
    | Rule::Layer(_, children)
    | Rule::Supports(_, _, children)
    | Rule::Container(.., children) => {
      for child in children {
        selectors(child, visit);
      }
    }
    _ => {}
  }
}

fn names<'a>(text: &'a str, prefix: &'a str) -> impl Iterator<Item = &'a str> {
  text.match_indices(prefix).filter_map(move |(index, _)| {
    let rest = &text[index + prefix.len()..];
    let end = rest
      .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.'))
      .unwrap_or(rest.len());
    (end > 0).then(|| &rest[..end])
  })
}

#[cfg(test)]
mod tests;

/// The mistakes in a stylesheet that Tailwind reports as errors, like an unknown class in `@apply`, also in a
/// `@utility` that no class uses.
pub fn errors(css: &str) -> Vec<String> {
  crate::css::sheet::parser::ERRORS.take();
  let mut sheets = vec![Rc::new(Stylesheet::parse(css))];
  let mut compiler = Compiler::default();
  let doc = Document::parse("");
  if compiler
    .update(&mut sheets, &doc, &Walk::default())
    .is_some()
    && let Some(config) = compiler.0.last()
  {
    for (name, _) in &config.utilities {
      config.work.set(0);
      config.limited.set(false);
      config.cut.set(false);
      config.custom(
        &name
          .strip_suffix('*')
          .map_or(name.clone(), |name| format!("{name}1")),
      );
    }
  }
  crate::css::sheet::parser::ERRORS
    .take()
    .into_iter()
    .collect()
}

#[cfg(test)]
pub(crate) fn page_css(css: &str, text: &str) -> String {
  let stop = |c: char| c.is_whitespace() || "\"'`<>=;,&".contains(c);
  let words: Vec<_> = text.split(stop).filter(|word| !word.is_empty()).collect();
  let doc = Document::parse(&format!("<p class=\"{}\">", words.join(" ")));
  let mut walk = Walk::default();
  walk.update(&doc, &Default::default(), None);
  let mut sheets = vec![Rc::new(Stylesheet::parse(css))];
  Compiler::default().update(&mut sheets, &doc, &walk);
  // A web view does not know the rules that only configure Tailwind.
  let plain = |rule: &&Rc<Rule>| matches!(***rule, Rule::Layer(..)) || !configures(rule);
  let rules = sheets.iter().flat_map(|sheet| &sheet.0).filter(plain);
  rules.map(|rule| rule.source()).collect()
}
