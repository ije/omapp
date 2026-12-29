use self::tables::{DEFAULTS, KEYFRAMES, ORDER_INDEX, PROPERTY_NAMES, TEXT};
use self::value::{braces, calls, escape, escape_name, inline_theme, removes, split, statements};
use omapp_runtime::css::value::color::color;
use rustc_hash::{FxHashMap, FxHashSet};
use std::{
  cell::{Cell, RefCell},
  cmp::{Ordering, Reverse},
  collections::{BTreeMap, BTreeSet},
  fmt::Write,
  sync::LazyLock,
};

mod scan;
mod tables;
mod text;
mod utility;
mod value;
mod variant;

pub(super) use scan::{Scan, Words, files, words};

type Pairs = Vec<(String, String)>;
type Nested = (Vec<String>, String, Pairs);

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

// Where the classes of a stylesheet come from.
#[derive(Clone, Default, PartialEq, Eq, Hash)]
pub(crate) struct Sources {
  // The folder of `source("…")`, or `Some(None)` for `source(none)`, which turns the search of the project off.
  pub(crate) base: Option<Option<String>>,
  // The paths and globs of `@source`, and whether each is a `@source not`.
  pub(crate) paths: Vec<(bool, String)>,
}

#[derive(Default)]
struct Config {
  // The app is for macOS, which has Liquid Glass.
  glass: bool,
  theme: BTreeMap<String, Theme>,
  prefix: String,
  important: bool,
  // The options of the default theme.
  options: u8,
  // The layers of the imported parts of Tailwind.
  imports: [Option<String>; 3],
  referenced: bool,
  sources: Sources,
  excluded: BTreeSet<String>,
  // The classes of `@source inline(…)`, which Tailwind makes also when no file holds them.
  inline: Vec<String>,
  cleared: Vec<String>,
  variants: Vec<(String, String)>,
  utilities: Vec<(String, String)>,
  expanding: RefCell<Vec<usize>>,
  // Do not cache expansions cut short by cycles or depth limits: their result depends on the starting
  // point.
  expanded: RefCell<FxHashMap<Expansion, Option<Body>>>,
  cut: Cell<bool>,
  // A class or rule went past a size limit. Its first caller reports it.
  limited: Cell<bool>,
  // The variants of `@custom-variant` that are open, and the bytes made for one class or rule.
  open: RefCell<Vec<usize>>,
  work: Cell<usize>,
  nested: Cell<u8>,
  // The theme variables, `@property` groups and keyframes that the CSS uses.
  vars: BTreeMap<String, String>,
  properties: BTreeSet<&'static str>,
  keyframes: BTreeSet<String>,
  // The source of the keyframes of author `@theme` blocks.
  frames: Vec<(String, String)>,
}

thread_local! {
  // Mistakes that Tailwind reports as errors.
  static ERRORS: RefCell<BTreeSet<String>> = RefCell::default();
}

fn error(message: String) {
  ERRORS.with_borrow_mut(|errors| {
    if errors.len() < 256 {
      errors.insert(message);
    }
  });
}

// The name of an at-rule in lower case, and the rest of its prelude.
fn at_rule(prelude: &str) -> (String, &str) {
  let Some(rest) = prelude.strip_prefix('@') else {
    return (String::new(), prelude);
  };
  let end = rest
    .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
    .unwrap_or(rest.len());
  (rest[..end].to_ascii_lowercase(), rest[end..].trim())
}

// Whether an `@import` names a part of Tailwind.
fn tailwind(rest: &str) -> bool {
  let name = (rest.strip_prefix(['"', '\'']))
    .and_then(|name| name.split(['"', '\'']).next())
    .unwrap_or_default();
  matches!(
    name.strip_suffix(".css").unwrap_or(name),
    "tailwindcss"
      | "tailwindcss/index"
      | "tailwindcss/preflight"
      | "tailwindcss/theme"
      | "tailwindcss/utilities"
  )
}

// Takes the comments out. One between two tokens leaves an empty comment, so they stay apart.
fn uncomment(css: &str) -> String {
  let bytes = css.as_bytes();
  let (mut result, mut copied, mut pos, mut quote) = (String::with_capacity(css.len()), 0, 0, 0);
  while pos < bytes.len() {
    let byte = bytes[pos];
    if quote != 0 {
      pos += usize::from(byte == b'\\');
      quote = if byte == quote { 0 } else { quote };
    } else if matches!(byte, b'"' | b'\'') {
      quote = byte;
    } else if byte == b'\\' {
      pos += 1;
    } else if bytes[pos..].starts_with(b"/*") {
      let end = css[pos + 2..]
        .find("*/")
        .map_or(bytes.len(), |end| pos + end + 4);
      result.push_str(&css[copied..pos]);
      let space = |byte: Option<&u8>| byte.is_none_or(u8::is_ascii_whitespace);
      if !space(result.as_bytes().last()) && !space(bytes.get(end)) {
        result.push_str("/**/");
      }
      (copied, pos) = (end, end);
      continue;
    }
    pos += 1;
  }
  result.push_str(&css[copied.min(css.len())..]);
  result
}

// One space for each run of white space outside of strings.
fn tidy(value: &str) -> String {
  let mut result = String::with_capacity(value.len());
  let (mut quote, mut escaped) = (None, false);
  for character in value.trim().chars() {
    if quote.is_none() && !escaped && character.is_whitespace() {
      if !result.ends_with(' ') {
        result.push(' ');
      }
      continue;
    }
    match (quote, character) {
      _ if escaped => escaped = false,
      (_, '\\') => escaped = true,
      (None, '"' | '\'') => quote = Some(character),
      (Some(open), _) if open == character => quote = None,
      _ => {}
    }
    result.push(character);
  }
  result
}

// Whether the braces, brackets, parentheses and strings of generated CSS close, so the CSS of a class can't break
// the rules behind it.
fn balanced(css: &str) -> bool {
  let mut stack = Vec::new();
  let mut chars = css.chars();
  while let Some(character) = chars.next() {
    match character {
      '\\' => {
        if chars.next().is_none() {
          return false;
        }
      }
      '"' | '\'' => {
        let mut escaped = false;
        loop {
          match chars.next() {
            None | Some('\n') => return false,
            Some(_) if escaped => escaped = false,
            Some('\\') => escaped = true,
            Some(other) if other == character => break,
            Some(_) => {}
          }
        }
      }
      '(' => stack.push(')'),
      '[' => stack.push(']'),
      '{' => stack.push('}'),
      ')' | ']' | '}' if stack.pop() != Some(character) => return false,
      _ => {}
    }
  }
  stack.is_empty()
}

/// Compiles the Tailwind parts of a stylesheet: the theme, the utilities of the classes that `scan` finds, `@apply`,
/// `@variant` and the theme functions. `None` means that the stylesheet does not use Tailwind. `glass` is true for
/// an app for macOS.
pub(crate) fn compile(
  css: &str,
  glass: bool,
  scan: impl FnOnce(&Sources) -> std::rc::Rc<Scan>,
) -> Result<Option<String>, String> {
  if !["tailwindcss", "@tailwind", "@reference", "@source"]
    .iter()
    .any(|name| css.contains(name))
  {
    return Ok(None);
  }
  let source = uncomment(css);
  let items = statements(&source);
  let Some(mut config) = Config::new(&items, glass) else {
    return Ok(None);
  };
  ERRORS.take();
  // The text that can use theme variables, `--tw-` properties and keyframes.
  let mut used = String::new();
  let mut utilities = String::new();
  if config.imports[UTILITIES].is_some() {
    let scan = scan(&config.sources);
    for name in &scan.vars {
      let _ = write!(used, "var(--{name})");
    }
    let mut parts = Vec::new();
    let classes =
      (config.inline.iter().map(String::as_str)).chain(scan.classes.iter().map(|class| &**class));
    let mut seen = FxHashSet::default();
    for class in classes.filter(|class| seen.insert(*class)) {
      config.work.set(0);
      config.limited.set(false);
      for (sort, rules) in (config.compile(class, &escape(class), config.important))
        .into_iter()
        .flat_map(Compiled::parts)
      {
        let css = self::css(&rules);
        if balanced(&css) && !css.contains("</") {
          parts.push((sort, css));
        }
      }
    }
    parts.sort_by(|a, b| a.0.cmp(&b.0));
    utilities = parts.into_iter().map(|(_, css)| css).collect();
  }
  // Like Tailwind, only `static` variables and the ones that some CSS uses go to `:root`.
  let statics = (config.options & STATIC_VALUE != 0).then(|| DEFAULTS.keys());
  let names = (config.theme.iter())
    .filter(|(_, theme)| theme.options & STATIC_VALUE != 0)
    .map(|(name, _)| name.as_str());
  for name in names.chain(statics.into_iter().flatten().copied()) {
    let _ = write!(used, "var({})", config.prefixed(name));
  }
  let preflight = (config.imports[BASE_STYLES].is_some()).then(|| match config.prefix.as_str() {
    "" => TEXT.preflight.to_owned(),
    prefix => TEXT
      .preflight
      .replace("var(--default", &format!("var(--{prefix}-default")),
  });
  // The rules of the author, and where the import was.
  let (mut author, mut at) = (String::new(), None);
  for (prelude, body) in &items {
    let (name, rest) = at_rule(prelude);
    if at.is_none() && body.is_none() && (name == "import" && tailwind(rest) || name == "tailwind")
    {
      at = Some(author.len());
    }
    config.work.set(0);
    config.item(prelude, *body, false, true, &mut author);
  }
  // Mistakes in a `@utility` that no class uses are errors too.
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
  let errors = ERRORS.take();
  if !errors.is_empty() {
    return Err(errors.into_iter().collect::<Vec<_>>().join("\n"));
  }
  if config.imports.iter().all(Option::is_none) {
    return Ok(Some(author));
  }
  used.push_str(&utilities);
  used.push_str(&author);
  used.push_str(preflight.as_deref().unwrap_or_default());
  config.vars(&used);
  let layered = |css: &mut String, layer: &str, rules: &str| {
    let _ = match layer {
      "" => write!(css, "{rules}"),
      _ => write!(css, "@layer {layer}{{{rules}}}"),
    };
  };
  let mut css = String::from("@layer theme,base,components,utilities;");
  for line in TEXT.properties.lines().skip(1) {
    let mut fields = line.split('|');
    let mut field = || fields.next().unwrap_or_default();
    let (name, value, syntax, group) = (field(), field(), field(), field());
    if config.properties.contains(group) {
      let _ = write!(css, "@property {name}{{syntax:\"{syntax}\";inherits:false;");
      if value != "initial" {
        let _ = write!(css, "initial-value:{value}");
      }
      css.push('}');
    }
  }
  let mut theme = String::new();
  for (name, value) in &config.vars {
    let _ = write!(theme, "{}:{value};", escape_name(name));
  }
  if !theme.is_empty() {
    let layer = config.imports[THEME].as_deref().unwrap_or("theme");
    layered(&mut css, layer, &format!(":root,:host{{{theme}}}"));
  }
  for (name, frames) in KEYFRAMES {
    if config.keyframes.contains(*name) && config.frames.iter().all(|(other, _)| other != name) {
      let _ = write!(css, "@keyframes {name}{{{frames}}}");
    }
  }
  for (name, source) in &config.frames {
    if config.keyframes.contains(name) {
      css.push_str(source);
    }
  }
  if let Some(preflight) = &preflight {
    let layer = config.imports[BASE_STYLES].as_deref().unwrap_or_default();
    layered(&mut css, layer, preflight);
  }
  if !utilities.is_empty() {
    let layer = config.imports[UTILITIES].as_deref().unwrap_or_default();
    layered(&mut css, layer, &utilities);
  }
  let at = at.unwrap_or(0);
  Ok(Some(format!(
    "@layer properties;{}{css}{}",
    &author[..at],
    &author[at..]
  )))
}

impl Config {
  // The configuration of a stylesheet that uses Tailwind.
  fn new(items: &[(&str, Option<&str>)], glass: bool) -> Option<Self> {
    let mut config = Self {
      glass,
      ..Self::default()
    };
    let mut active = false;
    for (prelude, body) in items {
      active |= config.configure(prelude, *body, None, true);
    }
    active.then_some(config)
  }

  // Reads a rule that configures Tailwind. True for the ones that turn Tailwind on.
  fn configure(
    &mut self,
    prelude: &str,
    body: Option<&str>,
    layer: Option<&str>,
    top: bool,
  ) -> bool {
    let (name, rest) = at_rule(prelude);
    match (name.as_str(), body) {
      ("layer", Some(body)) => {
        let layer = rest.split(',').next().unwrap_or_default().trim();
        let mut active = false;
        for (prelude, body) in statements(body) {
          active |= self.configure(prelude, body, Some(layer), false);
        }
        return active;
      }
      ("import", None) if top && tailwind(rest) => {
        self.import(&format!("import {}", tidy(rest)), layer)
      }
      ("reference" | "source", None) if top => {
        self.import(&format!("{name} {}", tidy(rest)), layer)
      }
      ("tailwind", None) if rest.starts_with("utilities") => {
        self.import("tailwind utilities", layer)
      }
      ("theme", Some(body)) => {
        let options = self.options(rest);
        for (prelude, body) in statements(body) {
          let (name, rest) = at_rule(prelude);
          if let Some(body) = body {
            if matches!(name.as_str(), "keyframes" | "-webkit-keyframes") {
              let name = rest.trim_matches(['"', '\'']);
              self.frames.retain(|(other, _)| other != name);
              self.frames.push((
                name.to_owned(),
                format!("@keyframes {name}{{{}}}", tidy(body)),
              ));
            }
            continue;
          }
          let Some((name, value)) = prelude.split_once(':') else {
            continue;
          };
          let (name, value) = (name.trim(), tidy(value));
          if !name.starts_with("--") {
            continue;
          }
          let old = self.theme.get(name);
          if name.ends_with("-*") {
            if value == "initial" {
              self.theme.retain(|other, _| !removes(name, other));
              self.cleared.push(name.to_owned());
            }
          } else if old.is_some_and(|old| {
            options & DEFAULT != 0 && old.options & DEFAULT == 0
              || options & REFERENCE != 0 && old.options & REFERENCE == 0 && old.value == value
          }) {
          } else if value == "initial" {
            self.theme.remove(name);
            self.cleared.push(name.to_owned());
          } else {
            self.theme.insert(name.to_owned(), Theme { value, options });
          }
        }
        return false;
      }
      ("custom-variant" | "variant", _) if top => {
        let end = rest
          .find(|c: char| c == '(' || c.is_whitespace())
          .unwrap_or(rest.len());
        let (variant, template) = (&rest[..end], rest[end..].trim());
        let template = match (template.strip_prefix('('), body) {
          (Some(template), None) => tidy(template.strip_suffix(')').unwrap_or(template)),
          (None, Some(body))
            if template.is_empty() && (name == "custom-variant" || body.contains("@slot")) =>
          {
            body.trim().to_owned()
          }
          _ => return false,
        };
        match self.variants.iter_mut().find(|(other, _)| other == variant) {
          Some((_, old)) => *old = template,
          None => self.variants.push((variant.to_owned(), template)),
        }
        return false;
      }
      ("utility", Some(body)) if top => {
        let mut name = rest.to_owned();
        name.retain(|c| !c.is_whitespace());
        let start = name.strip_prefix('-').unwrap_or(&name);
        let utility = (name.clone(), body.trim().to_owned());
        if start.starts_with(|c: char| c.is_ascii_lowercase()) && !self.utilities.contains(&utility)
        {
          self.utilities.push(utility);
        }
        return false;
      }
      _ => return false,
    }
    true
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
        let word = words.get(1 + usize::from(not)).copied().unwrap_or_default();
        let Some(list) = word
          .strip_prefix("inline(")
          .and_then(|word| word.strip_suffix(')'))
        else {
          let path = word.trim_matches(['"', '\'']);
          if !path.is_empty() {
            self.sources.paths.push((not, path.to_owned()));
          }
          return;
        };
        let list = list.trim().trim_matches(['"', '\'']);
        for word in list.split_ascii_whitespace() {
          match not {
            true => self.excluded.extend(braces(word)),
            false => self.inline.extend(braces(word)),
          }
        }
        return;
      }
      // The bundler reads the file of an `@reference`, and leaves this rule when the file imports Tailwind.
      Some("reference") => {
        self.referenced |= name.starts_with("tailwindcss");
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
      } else if let Some(path) = word
        .strip_prefix("source(")
        .and_then(|w| w.strip_suffix(')'))
      {
        let path = path.trim().trim_matches(['"', '\'']);
        self.sources.base = Some((path != "none").then(|| path.to_owned()));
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

  // Whether CSS has parts that Tailwind compiles, so most author rules are copied as they are.
  fn rewrites(text: &str) -> bool {
    calls(text)
      || text.match_indices('@').any(|(at, _)| {
        ["apply", "variant", "theme", "tailwind"]
          .iter()
          .any(|name| {
            (text.get(at + 1..at + 1 + name.len()))
              .is_some_and(|word| word.eq_ignore_ascii_case(name))
          })
      })
  }

  // Writes rules with their Tailwind parts compiled. In a style rule (`parent`), `&` stands for its selector.
  fn rules(&self, source: &str, parent: bool, out: &mut String) {
    if !Self::rewrites(source) {
      out.push_str(source);
      return;
    }
    for (prelude, body) in statements(source) {
      if !parent && self.nested.get() == 0 {
        self.work.set(0);
      }
      self.item(prelude, body, parent, false, out);
    }
  }

  fn item(&self, prelude: &str, body: Option<&str>, parent: bool, top: bool, out: &mut String) {
    let (name, rest) = at_rule(prelude);
    let Some(body) = body else {
      match name.as_str() {
        "" => match prelude.split_once(':') {
          Some((key, value)) if calls(value) => {
            let _ = write!(
              out,
              "{}:{};",
              key.trim_end(),
              self.functions(value.trim_start())
            );
          }
          _ => {
            let _ = write!(out, "{prelude};");
          }
        },
        "apply" => {
          if parent {
            self.applied(rest, out);
          }
        }
        "import" if top && tailwind(rest) => {}
        "reference" | "source" | "custom-variant" | "variant" if top => {}
        "tailwind" if !parent => {}
        _ => {
          let _ = write!(out, "{prelude};");
        }
      }
      return;
    };
    let block = |out: &mut String, prelude: &str, parent: bool| {
      let _ = write!(out, "{prelude}{{");
      self.rules(body, parent, out);
      out.push('}');
    };
    match name.as_str() {
      // A custom property can have a block as its value.
      "" if prelude.starts_with("--") && prelude.ends_with(':') => {
        let _ = write!(out, "{prelude}{{{body}}};");
      }
      "" | "scope" => block(out, prelude, true),
      "theme" if !parent => {}
      "utility" | "custom-variant" if top => {}
      "variant" if top && body.contains("@slot") => {}
      "variant" => {
        let depth = self.nested.get();
        let base = if parent { "&" } else { ":scope" };
        self.limited.set(false);
        let list = match depth < 32 {
          true => self.variant_list(rest, base, 0),
          false => self.limit(),
        };
        if list.is_none() && self.limited.get() {
          error(format!(
            "Tailwind `@variant {rest}` is ignored: its CSS is past the size limits."
          ));
        }
        let mut css = String::new();
        for (at, selectors) in list.into_iter().flatten() {
          if self.spend(body.len()).is_none() {
            break;
          }
          for rule in &at {
            let _ = write!(css, "{rule}{{");
          }
          let selector = selectors.join(",");
          if selector == base {
            let _ = write!(css, "{body};");
          } else {
            let _ = write!(css, "{selector}{{{body}}}");
          }
          css.push_str(&"}".repeat(at.len()));
        }
        self.nested.set(depth + 1);
        self.rules(&css, parent, out);
        self.nested.set(depth);
      }
      "media" | "container" | "supports" if calls(rest) => {
        let query = self.functions(&inline_theme(rest));
        block(out, &format!("@{name} {query}"), parent);
      }
      _ => block(out, prelude, parent),
    }
  }

  // Writes the declarations and the nested rules of the classes of an `@apply`.
  fn applied(&self, classes: &str, out: &mut String) {
    let mut compiled = Vec::new();
    for class in classes.split_ascii_whitespace() {
      let outer = self.cut.replace(false);
      self.limited.set(false);
      match self.compile(class, "&", false) {
        Some(class) => compiled.extend(class.parts()),
        None => self.unapplied(class, self.cut.get()),
      }
      self.cut.set(outer || self.cut.get());
    }
    compiled.sort_by(|a, b| a.0.cmp(&b.0));
    for (at, selector, pairs) in compiled.into_iter().flat_map(|(_, rules)| rules) {
      if at.is_empty() && selector == "&" {
        for (name, value) in pairs {
          let _ = write!(out, "{name}:{value};");
        }
      } else {
        out.push_str(&css(&[(at, selector, pairs)]));
      }
    }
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
mod dump;
#[cfg(test)]
mod tests;
