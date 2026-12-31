use crate::css::{
  properties::Prop, properties::Registry, properties::Style, properties::Vars,
  properties::physical, value::color::serialize as serialize_color,
  value::color::system as system_color, value::grammar::computed, value::grammar::fold,
  value::grammar::registered_matches, value::grammar::syntax_matches, value::shorthand::expand,
  value::tokens::calls, value::tokens::components, value::tokens::write_number,
};
use crate::css::{
  sheet::MediaQuery, sheet::Rule, sheet::Stylesheet, sheet::parser::if_condition,
  value::units::Lengths,
};
use crate::style::used::dark;
use rustc_hash::FxHashMap;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
pub(crate) fn var(vars: &Vars, prop: Prop) -> Option<&Rc<str>> {
  vars
    .binary_search_by_key(&prop, |entry| entry.0)
    .ok()
    .map(|index| &vars[index].1)
}

// The next `var(` outside quoted strings.
pub(crate) fn next_var(value: &str) -> Option<usize> {
  let bytes = value.as_bytes();
  let mut index = 0;
  loop {
    index += memchr::memchr3(b'v', b'"', b'\'', bytes.get(index..)?)?;
    match bytes[index] {
      b'v' if bytes[index..].starts_with(b"var(") => return Some(index),
      b'v' => index += 1,
      quote => {
        index += 1;
        while let Some(&byte) = bytes.get(index)
          && byte != quote
        {
          index += if byte == b'\\' { 2 } else { 1 };
        }
        index += 1;
      }
    }
  }
}

// Notes the custom properties that `value` reads. True when it reads the media, through `if(media())`.
pub(crate) fn references(
  value: &str,
  names: &mut Option<Vec<Prop>>,
  missing: &mut Vec<Box<str>>,
) -> bool {
  let mut note = |name: &str, names: &mut Option<Vec<Prop>>| {
    let Some(list) = names.as_mut() else {
      return;
    };
    match Prop::find(name) {
      Some(prop) => list.push(prop),
      None if !missing.iter().any(|old| **old == *name) => missing.push(name.into()),
      None => {}
    }
  };
  let mut rest = value;
  while names.is_some()
    && let Some(start) = next_var(rest)
  {
    rest = &rest[start + 4..];
    note(
      rest[..rest.find([',', ')']).unwrap_or(rest.len())].trim(),
      names,
    );
  }
  if !IFS.load(Relaxed) || !conditional(value) {
    return false;
  }
  // A function reads custom properties that its call does not name.
  if FUNCTIONS.with_borrow(|functions| !functions.is_empty()) && value.contains("--") {
    let mut rest = value;
    while let Some((start, size, kind)) = next_call(rest) {
      if kind == 2 {
        *names = None;
        return true;
      }
      rest = &rest[start + size..];
    }
  }
  for (_, args, _) in calls(value, "style(") {
    note(
      args.split([':', ')']).next().unwrap_or_default().trim(),
      names,
    );
  }
  value.contains("media(")
}

// Set when a sheet or a style has an `if()` or a dashed function call, so pages without one skip the search for them.
pub(crate) static IFS: AtomicBool = AtomicBool::new(false);

// Set when a custom property has `sibling-index()`, `sibling-count()` or `random()`: then each `var()` can read the
// place of the element.
pub(crate) static SIBLING_VARS: AtomicBool = AtomicBool::new(false);
// Set when a value has `random()`: then each element that reads its place has its own values.
pub(crate) static RANDOMS: AtomicBool = AtomicBool::new(false);

// Replaces each `random()` with a `calc()` at a point of its range. `pick` gives the point for the key of the call, or
// for its index in the value when it has none. None means that a call is invalid.
pub(crate) fn randoms<'a>(
  value: &'a str,
  pick: &dyn Fn(Option<&str>, usize) -> f64,
) -> Option<String> {
  let mut out = String::with_capacity(value.len());
  let mut from = 0;
  for (index, (start, args, end)) in calls(value, "random(").enumerate() {
    let parts: Vec<&str> = split_top(args, ',').map(str::trim).collect();
    let (key, [min, max]) = match parts[..] {
      [min, max] => (None, [min, max]),
      [key, min, max] => (Some(key), [min, max]),
      _ => return None,
    };
    let point = match key {
      None | Some("auto") => pick(None, index),
      Some(key) if key.starts_with("--") && !key.contains(char::is_whitespace) => {
        pick(Some(key), 0)
      }
      Some(key) => key
        .strip_prefix("fixed")
        .filter(|rest| rest.starts_with(char::is_whitespace))
        .and_then(|rest| rest.trim().parse::<f64>().ok())
        .filter(|point| (0. ..=1.).contains(point))?,
    };
    if [min, max]
      .iter()
      .any(|part| part.is_empty() || part.starts_with("by "))
    {
      return None;
    }
    out.push_str(&value[from..start]);
    let split = |part: &'a str| {
      let at = (part.find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '-' | '+'))))
        .unwrap_or(part.len());
      Some((part[..at].parse::<f64>().ok()?, &part[at..]))
        .filter(|(_, unit)| unit.chars().all(|c| c.is_ascii_alphabetic() || c == '%'))
    };
    match (split(min), split(max)) {
      (Some((low, unit)), Some((high, other))) if unit == other => {
        write_number(low + (high - low) * point, &mut out);
        out.push_str(unit);
      }
      _ => out.push_str(&format!("calc({min} + ({max} - {min}) * {point})")),
    }
    from = end;
  }
  out.push_str(&value[from..]);
  Some(out)
}

// A point in [0, 1) for these inputs, new for each run of the app.
pub(crate) fn random_point(key: impl std::hash::Hash) -> f64 {
  use std::hash::BuildHasher;
  static STATE: std::sync::OnceLock<std::collections::hash_map::RandomState> =
    std::sync::OnceLock::new();
  (STATE.get_or_init(Default::default).hash_one(key) >> 11) as f64 / (1u64 << 53) as f64
}

thread_local! {
  // The viewport and the theme bits of the styles that compute now, for `if(media())`.
  pub(crate) static MEDIA: Cell<([f32; 2], u32)> = const { Cell::new(([0.; 2], 0)) };
  // The `@function` rules of the document.
  pub(crate) static FUNCTIONS: RefCell<Rc<Functions>> = RefCell::default();
  static CONDITIONS: RefCell<FxHashMap<Box<str>, Option<Rc<MediaQuery>>>> = RefCell::default();
}

// The next `var(`, `if(` or dashed function call outside quoted strings: its start, the length of its name with
// the `(`, and its kind: 0 for `var()`, 1 for `if()`, 2 for a dashed function and 3 for `random()`.
pub(crate) fn next_call(value: &str) -> Option<(usize, usize, u8)> {
  let bytes = value.as_bytes();
  let mut index = 0;
  loop {
    index += memchr::memchr3(b'(', b'"', b'\'', bytes.get(index..)?)?;
    match bytes[index] {
      b'(' => {
        let mut start = index;
        while start > 0
          && matches!(bytes[start - 1], b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | 0x80..)
        {
          start -= 1;
        }
        let name = &bytes[start..index];
        index += 1;
        let kind = match name {
          b"var" => 0,
          _ if name.eq_ignore_ascii_case(b"if") => 1,
          [b'-', b'-', _, ..] => 2,
          _ if name.eq_ignore_ascii_case(b"random") => 3,
          _ => continue,
        };
        return Some((start, index - start, kind));
      }
      quote => {
        index += 1;
        while let Some(&byte) = bytes.get(index)
          && byte != quote
        {
          index += if byte == b'\\' { 2 } else { 1 };
        }
        index += 1;
      }
    }
  }
}

// The functions in `value` that compute for each element: bit 1 for `if()` or a dashed function, which make it
// compute like a `var()`, and bit 2 for `random()`.
pub(crate) fn functions(value: &str) -> u8 {
  let (mut rest, mut bits) = (value, 0);
  while let Some((start, size, kind)) = next_call(rest) {
    bits |= match kind {
      1 | 2 => 1,
      3 => 2,
      _ => 0,
    };
    rest = &rest[start + size..];
  }
  bits
}

pub(crate) fn conditional(value: &str) -> bool {
  functions(value) & 1 != 0
}

pub(crate) type Functions = FxHashMap<String, Rc<Function>>;
type Queries = Vec<Rc<Vec<MediaQuery>>>;

// An `@function` rule.
#[derive(Debug)]
pub(crate) struct Function {
  source: [String; 3],
  // The name, the syntax or an empty text, and the default value.
  params: Vec<(Prop, String, Option<String>)>,
  returns: String,
  // The `@media` queries that each declaration needs, its name, and its value, in order.
  body: Vec<(Queries, String, String)>,
}

impl PartialEq for Function {
  fn eq(&self, other: &Self) -> bool {
    self.source == other.source
  }
}

impl Function {
  pub(crate) fn new(params: &str, returns: &str, body: &str) -> Self {
    let syntax = |text: &str| {
      let text = text.trim();
      (text
        .get(..5)
        .is_some_and(|start| start.eq_ignore_ascii_case("type(")))
      .then(|| text[5..].strip_suffix(')'))
      .flatten()
      .unwrap_or(text)
      .trim()
      .to_owned()
    };
    let source = [params, returns, body].map(str::to_owned);
    let params = split_top(params, ',')
      .filter(|param| !param.trim().is_empty())
      .map(|param| {
        let head = split_top(param, ':').next().unwrap_or_default();
        let default = param
          .get(head.len() + 1..)
          .map(|value| value.trim().to_owned());
        let head = head.trim();
        let (name, kind) = head.split_once(char::is_whitespace).unwrap_or((head, ""));
        (Prop::new(name), syntax(kind), default)
      })
      .collect();
    let mut function = Function {
      source,
      params,
      returns: syntax(returns),
      body: Vec::new(),
    };
    function.read(body, &mut Vec::new());
    function
  }

  fn read(&mut self, body: &str, queries: &mut Queries) {
    let (mut depth, mut quote, mut escaped, mut from) = (0, None, false, 0);
    let mut prelude = None;
    for (index, c) in body.char_indices().chain([(body.len(), ';')]) {
      match c {
        _ if escaped => escaped = false,
        '\\' => escaped = true,
        _ if quote.is_some() => quote = quote.filter(|&quote| quote != c),
        '"' | '\'' => quote = Some(c),
        '{' if depth == 0 && body[from..index].trim_start().starts_with('@') => {
          prelude = Some(body[from..index].trim());
          depth += 1;
          from = index + 1;
        }
        '(' | '[' | '{' => depth += 1,
        '}' if depth == 1 && prelude.is_some() => {
          depth = 0;
          let (inner, prelude) = (&body[from..index], prelude.take().unwrap_or_default());
          from = index + 1;
          let rules = Stylesheet::parse(&format!("{prelude}{{}}"));
          match rules.0.first().map(|rule| &**rule) {
            Some(Rule::Media(list, _)) => {
              queries.push(Rc::new(list.clone()));
              self.read(inner, queries);
              queries.pop();
            }
            Some(Rule::Supports(_, true, _)) => self.read(inner, queries),
            _ => {}
          }
        }
        ')' | ']' | '}' => depth -= 1,
        ';' if depth == 0 => {
          if let Some((name, value)) = body[from..index].split_once(':') {
            let value = value.trim();
            let value = value.strip_suffix("!important").unwrap_or(value).trim();
            self
              .body
              .push((queries.clone(), name.trim().to_owned(), value.to_owned()));
          }
          from = index + 1;
        }
        _ => {}
      }
    }
  }

  // Writes the result of a call with these arguments, or gives false when it is invalid.
  fn call(
    &self,
    args: &str,
    lookup: &mut dyn FnMut(Prop) -> Option<Rc<str>>,
    out: &mut String,
    nesting: u8,
  ) -> bool {
    let args: Vec<&str> = match args.trim().is_empty() {
      true => Vec::new(),
      false => split_top(args, ',').collect(),
    };
    if args.len() > self.params.len() {
      return false;
    }
    let typed = |syntax: &str, value: String| match syntax {
      "" | "*" => Some(value),
      _ => registered_matches(syntax, &value).then(|| computed(syntax, &value, None).0),
    };
    // Each name of the function hides the custom property of the element, also when it is invalid.
    let mut scope: Vec<(Prop, Option<Rc<str>>)> = Vec::with_capacity(self.params.len());
    for (index, (name, syntax, default)) in self.params.iter().enumerate() {
      let value = match args.get(index).map(|arg| arg.trim()) {
        Some(arg) => {
          let arg = (arg.strip_prefix('{').and_then(|arg| arg.strip_suffix('}'))).unwrap_or(arg);
          let mut text = String::new();
          substitute(arg.trim(), lookup, &mut text, nesting).then_some(text)
        }
        None => default.as_ref().and_then(|value| {
          let mut text = String::new();
          substitute(
            value,
            &mut |prop| read(&scope, prop, lookup),
            &mut text,
            nesting,
          )
          .then_some(text)
        }),
      };
      let value = value.and_then(|value| typed(syntax, value)).map(Rc::from);
      scope.push((*name, value));
    }
    let matched = |queries: &[Rc<Vec<MediaQuery>>]| {
      let ([width, height], theme) = MEDIA.get();
      queries
        .iter()
        .all(|list| MediaQuery::list(list, [width, height], theme & 32 != 0, theme))
    };
    let mut result = None;
    for (queries, name, value) in &self.body {
      if !matched(queries) {
        continue;
      }
      if name == "result" {
        result = Some(value);
      } else if name.starts_with("--") {
        let mut text = String::new();
        let value = substitute(
          value,
          &mut |prop| read(&scope, prop, lookup),
          &mut text,
          nesting,
        )
        .then(|| Rc::from(text));
        scope.push((Prop::new(name), value));
      }
    }
    let mut text = String::new();
    if result.is_none_or(|value| {
      !substitute(
        value,
        &mut |prop| read(&scope, prop, lookup),
        &mut text,
        nesting,
      )
    }) {
      return false;
    }
    match typed(&self.returns, text) {
      Some(text) => {
        out.push_str(&text);
        true
      }
      None => false,
    }
  }
}

fn read(
  scope: &[(Prop, Option<Rc<str>>)],
  prop: Prop,
  lookup: &mut dyn FnMut(Prop) -> Option<Rc<str>>,
) -> Option<Rc<str>> {
  match scope.iter().rev().find(|(name, _)| *name == prop) {
    Some((_, value)) => value.clone(),
    None => lookup(prop),
  }
}

// The parts of `text` between each `separator` outside blocks and strings.
fn split_top(text: &str, separator: char) -> impl Iterator<Item = &str> {
  let (mut depth, mut quote, mut escaped, mut from) = (0, None, false, 0);
  let mut chars = text.char_indices().chain([(text.len(), separator)]);
  std::iter::from_fn(move || {
    for (index, c) in chars.by_ref() {
      match c {
        _ if escaped => escaped = false,
        '\\' => escaped = true,
        _ if quote.is_some() => quote = quote.filter(|&quote| quote != c),
        '"' | '\'' => quote = Some(c),
        '(' | '[' | '{' => depth += 1,
        ')' | ']' | '}' => depth -= 1,
        _ if c == separator && (depth == 0 || index == text.len()) => {
          let part = &text[from..index];
          from = index + 1;
          return Some(part);
        }
        _ => {}
      }
    }
    None
  })
}

// Whether the branches of each `if()` in `value` have a valid form.
pub(crate) fn valid_ifs(value: &str) -> bool {
  calls(value, "if(").all(|(_, args, _)| {
    let mut branches: Vec<_> = split_top(args, ';').collect();
    if branches.len() > 1 && branches.last().is_some_and(|last| last.trim().is_empty()) {
      branches.pop();
    }
    branches.iter().all(|branch| {
      split_top(branch, ':').next().is_some_and(|test| {
        test.len() < branch.len()
          && (test.trim().eq_ignore_ascii_case("else") || condition(test.trim()).is_some())
      })
    })
  })
}

fn condition(test: &str) -> Option<Rc<MediaQuery>> {
  if let Some(found) = CONDITIONS.with_borrow(|cache| cache.get(test).cloned()) {
    return found;
  }
  // A `supports()` test can have conditions of its own, so the cache is free here.
  let parsed = if_condition(test).map(Rc::new);
  CONDITIONS.with_borrow_mut(|cache| {
    if cache.len() > 1024 {
      cache.clear();
    }
    cache.insert(test.into(), parsed.clone());
  });
  parsed
}

fn test(query: &MediaQuery, lookup: &mut dyn FnMut(Prop) -> Option<Rc<str>>) -> bool {
  match query {
    MediaQuery::All => true,
    MediaQuery::Style(name, value) => Prop::find(name)
      .and_then(lookup)
      .is_some_and(|found| value.is_empty() || found.trim() == value),
    MediaQuery::Not(query) => !test(query, lookup),
    MediaQuery::And(items) => items.iter().all(|item| test(item, lookup)),
    MediaQuery::Or(items) => items.iter().any(|item| test(item, lookup)),
    MediaQuery::Typed(_, query) => {
      let ([width, height], theme) = MEDIA.get();
      let lengths = Lengths::new(16., width, height);
      query.matches(width, height, theme & 32 != 0, theme, lengths) == Some(true)
    }
    _ => false,
  }
}

// `var()` results stop at this many bytes, like in browsers, so references that fan out cannot grow exponentially.
pub(crate) const SUBSTITUTION_LIMIT: usize = 1 << 20;

pub(crate) fn substitute(
  value: &str,
  lookup: &mut dyn FnMut(Prop) -> Option<Rc<str>>,
  out: &mut String,
  nesting: u8,
) -> bool {
  let word = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | '%' | '#');
  let ifs = IFS.load(Relaxed);
  let mut rest = value;
  while let Some((start, size, kind)) = match ifs {
    true => next_call(rest),
    false => next_var(rest).map(|start| (start, 4, 0)),
  } {
    if kind == 3
      || kind == 0
        && rest[..start].ends_with(|c: char| c.is_alphanumeric() || matches!(c, '-' | '_'))
    {
      out.push_str(&rest[..start + size]);
      rest = &rest[start + size..];
      continue;
    }
    out.push_str(&rest[..start]);
    let body = &rest[start + size..];
    let (mut depth, mut comma, mut end, mut quote, mut escaped) = (1, None, None, None, false);
    for (index, c) in body.char_indices() {
      if escaped {
        escaped = false;
        continue;
      }
      match c {
        '\\' => escaped = true,
        _ if quote.is_some() => {
          if quote == Some(c) {
            quote = None;
          }
        }
        '"' | '\'' => quote = Some(c),
        '(' => depth += 1,
        ')' => {
          depth -= 1;
          if depth == 0 {
            end = Some(index);
            break;
          }
        }
        ',' if depth == 1 && comma.is_none() => comma = Some(index),
        _ => {}
      }
    }
    let Some(end) = end else {
      return false;
    };
    let mark = out.len();
    if kind == 2 {
      let function =
        FUNCTIONS.with_borrow(|functions| functions.get(&rest[start..start + size - 1]).cloned());
      match function {
        Some(function) if nesting < 32 => {
          if !function.call(&body[..end], lookup, out, nesting + 1) {
            return false;
          }
        }
        _ => return false,
      }
    } else if kind == 1 {
      // The first branch whose test is true gives the value, and no branch gives nothing.
      let chosen = split_top(&body[..end], ';').find_map(|branch| {
        let test_text = split_top(branch, ':').next()?;
        let text = test_text.trim();
        (text.eq_ignore_ascii_case("else")
          || condition(text).is_some_and(|query| test(&query, lookup)))
        .then(|| {
          branch
            .get(test_text.len() + 1..)
            .unwrap_or_default()
            .trim_start()
        })
      });
      if let Some(chosen) = chosen
        && (nesting >= 32 || !substitute(chosen, lookup, out, nesting + 1))
      {
        return false;
      }
    } else {
      let name = body[..comma.unwrap_or(end)].trim();
      match name
        .starts_with("--")
        .then(|| Prop::find(name))
        .flatten()
        .and_then(&mut *lookup)
      {
        Some(resolved) => out.push_str(&resolved),
        None => match comma {
          // Nested fallbacks recurse, and so do the references in them, so their depth is capped.
          Some(comma)
            if nesting < 32
              && substitute(body[comma + 1..end].trim(), lookup, out, nesting + 1) => {}
          _ => return false,
        },
      }
    }
    rest = &body[end + 1..];
    // `var()` substitutes tokens, so `var(--a)var(--b)` stays two values.
    if out[mark..].starts_with(word) && out[..mark].ends_with(|c: char| word(c) || c == ')') {
      out.insert(mark, ' ');
    }
    if out.ends_with(|c: char| word(c) || c == ')') && rest.starts_with(word) {
      out.push(' ');
    }
    if out.len() > SUBSTITUTION_LIMIT {
      return false;
    }
  }
  out.push_str(rest);
  true
}

// Replaces each `attr()` with the attribute of the node: as a string, a number with the unit it names, or a value
// of the syntax in `type()`, else its fallback. None means that the value is invalid.
pub(crate) fn substitute_attributes(
  value: &str,
  attribute: &dyn Fn(&str) -> Option<String>,
) -> Option<String> {
  let mut out = String::with_capacity(value.len());
  let mut from = 0;
  for (start, args, end) in calls(value, "attr(") {
    let mut depth = 0;
    let comma = args.char_indices().find(|&(_, c)| {
      depth += i32::from(c == '(') - i32::from(c == ')');
      c == ',' && depth == 0
    });
    let (head, fallback) = match comma {
      Some((at, _)) => (&args[..at], Some(args[at + 1..].trim())),
      None => (args, None),
    };
    let parts = components(head, ' ');
    let name = parts.first()?.trim();
    let kind = parts.get(1).map(|kind| kind.trim().to_ascii_lowercase());
    let found = attribute(name).and_then(|text| match kind.as_deref() {
      None | Some("raw-string" | "string") => Some(format!(
        "\"{}\"",
        text
          .replace('\\', "\\\\")
          .replace('"', "\\\"")
          .replace('\n', "\\a ")
      )),
      Some(kind) => match kind
        .strip_prefix("type(")
        .and_then(|kind| kind.strip_suffix(')'))
      {
        Some(syntax) => registered_matches(syntax, text.trim()).then(|| text.trim().to_owned()),
        None => {
          let number = text.trim();
          (number.parse::<f64>().is_ok_and(f64::is_finite)
            && syntax_matches(
              "<length>|<angle>|<time>|<percentage>|<resolution>|<flex>",
              &format!("{number}{kind}"),
            ))
          .then(|| format!("{number}{kind}"))
        }
      },
    });
    out.push_str(&value[from..start]);
    match (found, fallback) {
      (Some(found), _) => out.push_str(&found),
      (None, Some(fallback)) => out.push_str(&substitute_attributes(fallback, attribute)?),
      (None, None) if kind.is_none() && attribute(name).is_none() => out.push_str("\"\""),
      (None, None) => return None,
    }
    from = end;
  }
  out.push_str(&value[from..]);
  Some(out)
}

pub(crate) struct Substitution<'a> {
  pub(crate) declared: &'a [(Prop, Rc<str>)],
  pub(crate) state: Vec<(u8, usize, Option<Rc<str>>)>,
  pub(crate) inherited: &'a Vars,
  pub(crate) parent: Option<&'a Style>,
  pub(crate) vars: Option<&'a Vars>,
  pub(crate) registry: &'a Registry,
  pub(crate) depth: usize,
  pub(crate) cycle: usize,
}

impl Substitution<'_> {
  pub(crate) fn get(&mut self, prop: Prop) -> Option<Rc<str>> {
    let Ok(index) = self.declared.binary_search_by_key(&prop, |entry| entry.0) else {
      return var(self.inherited, prop)
        .cloned()
        .or_else(|| self.registry.get(&prop)?.2.clone());
    };
    match self.state[index].0 {
      2 => return self.state[index].2.clone(),
      1 => {
        self.cycle = self.cycle.min(self.state[index].1);
        return None;
      }
      _ => {}
    }
    let raw = self.declared[index].1.clone();
    let registered = self.registry.get(&prop);
    let (parent, vars) = (self.parent, self.vars);
    let initial = || registered.and_then(|(_, _, initial)| initial.clone());
    let inherit = || {
      match vars {
        Some(vars) => var(vars, prop).cloned(),
        None => parent.and_then(|parent| parent.value(prop).cloned()),
      }
      .or_else(initial)
    };
    let unset = || {
      if registered.is_some_and(|(_, inherits, _)| !inherits) {
        initial()
      } else {
        inherit()
      }
    };
    let value = match &*raw {
      "inherit" => inherit(),
      "initial" => initial(),
      "unset" | "revert" | "revert-layer" => unset(),
      _ => {
        let mut value = Some(raw.clone());
        if raw.contains("var(") || IFS.load(Relaxed) && conditional(&raw) {
          // Each nested reference recurses, so chains are invalid past this depth.
          if self.depth > 128 {
            value = None;
          } else {
            let (depth, outer) = (self.depth, self.cycle);
            self.state[index] = (1, depth, None);
            (self.depth, self.cycle) = (depth + 1, usize::MAX);
            let mut out = String::new();
            let ok = substitute(&raw, &mut |prop| self.get(prop), &mut out, 0);
            let reached = self.cycle;
            self.depth = depth;
            self.cycle = outer.min(if reached < depth { reached } else { usize::MAX });
            // A cycle is invalid at computed-value time, so a registered property in it is unset.
            value = (ok && reached > depth).then(|| out.into());
            // A keyword from a fallback acts as a written one.
            let word = value.as_deref().unwrap_or_default().trim();
            let is = |keyword: &str| word.eq_ignore_ascii_case(keyword);
            let wide = if is("inherit") {
              Some(inherit())
            } else if is("initial") {
              Some(initial())
            } else if is("unset") || is("revert") || is("revert-layer") {
              Some(unset())
            } else {
              None
            };
            if let Some(value) = wide {
              self.state[index] = (2, 0, value.clone());
              return value;
            }
          }
        }
        match (value, registered) {
          (Some(value), Some((syntax, ..))) if syntax.trim() != "*" => {
            match registered_matches(syntax, &value) {
              true => Some(computed(syntax, &value, None).0.into()),
              false => unset(),
            }
          }
          (None, Some(_)) => unset(),
          (value, _) => value,
        }
      }
    };
    self.state[index] = (2, 0, value.clone());
    value
  }
}

pub(crate) fn resolve_style(
  style: &mut Style,
  parent: Option<&Style>,
  parent_vars: Option<&Vars>,
  declared: &[(Prop, Rc<str>)],
  registry: &Registry,
  theme: u32,
) {
  if !declared.is_empty() {
    // Only custom properties are declared or referenced here.
    let inherited = style.vars().clone();
    let mut resolver = Substitution {
      declared,
      state: vec![(0, 0, None); declared.len()],
      inherited: &inherited,
      parent,
      vars: parent_vars,
      registry,
      depth: 0,
      cycle: usize::MAX,
    };
    let values: Vec<_> = declared
      .iter()
      .map(|&(prop, _)| (prop, resolver.get(prop)))
      .collect();
    if values
      .iter()
      .any(|(prop, value)| var(&inherited, *prop) != value.as_ref())
    {
      let mut vars = (**style.vars()).clone();
      for (prop, value) in values {
        match (vars.binary_search_by_key(&prop, |entry| entry.0), value) {
          (Ok(index), Some(value)) => vars[index].1 = value,
          (Err(index), Some(value)) => vars.insert(index, (prop, value)),
          (Ok(index), None) => {
            vars.remove(index);
          }
          (Err(_), None) => {}
        }
      }
      style.set_vars(Rc::new(vars));
    }
  }
  let ifs = IFS.load(Relaxed);
  // The longhands of a `var()` shorthand share one pending value, so it is substituted and expanded once.
  let mut values: Vec<(Rc<str>, Option<String>, Option<Vec<_>>)> = Vec::new();
  let resolved: Vec<_> = style
    .own()
    .filter(|(_, value)| next_var(value).is_some() || ifs && conditional(value))
    .map(|(prop, value)| {
      let shared = value
        .starts_with('\u{1}')
        .then(|| values.iter().position(|(raw, ..)| raw == value))
        .flatten();
      let index = shared.unwrap_or_else(|| {
        let mut out = String::new();
        let ok = substitute(
          value,
          &mut |name| {
            style
              .value(name)
              .cloned()
              .or_else(|| registry.get(&name)?.2.clone())
          },
          &mut out,
          0,
        );
        values.push((value.clone(), ok.then_some(out), None));
        values.len() - 1
      });
      (prop, index)
    })
    .collect();
  for (prop, index) in resolved {
    let (raw, substituted, expanded) = &mut values[index];
    let value = match substituted
      .as_deref()
      .and_then(|value| value.strip_prefix('\u{1}')?.split_once('\u{1}'))
    {
      Some((shorthand, value)) => expanded
        .get_or_insert_with(|| {
          let mut expanded = Vec::new();
          if !crate::css::sheet::parser::invalid(shorthand, value) {
            expand(shorthand, value.trim(), &mut expanded);
          }
          (expanded.into_iter())
            .map(|(name, value)| (Prop::find(&name), name, value))
            .collect()
        })
        .iter()
        .find(|(found, name, _)| {
          name == prop.name() || found.is_some_and(|name| physical(name, style) == prop)
        })
        .map(|(_, _, value)| value.clone()),
      // Values that start with U+0001 can be shared by other properties.
      None if raw.starts_with('\u{1}') => substituted.clone(),
      None => substituted.take(),
    }
    .filter(|value| !crate::css::sheet::parser::invalid(prop.name(), value))
    .map(|value| fold(prop.name(), &value).unwrap_or(value));
    match value.map(Rc::from).or_else(|| {
      parent
        .filter(|_| prop.inherited())
        .and_then(|parent| parent.value(prop).cloned())
    }) {
      Some(value) => style.insert(prop, value),
      None => {
        style.remove(prop);
      }
    }
  }
  let dark = dark(style, theme);
  let colored = |prop: Prop| {
    let name = prop.name();
    name.ends_with("color")
      || crate::css::properties::terminal_color(name)
      || matches!(prop, Prop::FILL | Prop::STROKE)
  };
  let mixed = |value: &str| {
    value.starts_with("color-mix(")
      || value.contains("(from ")
      || value.starts_with("contrast-color(")
  };
  // Color functions of other properties resolve after `color`, so this pass only notes them.
  let mut mixes = false;
  style.retain(|prop, slot| {
    if slot.contains("light-dark(") {
      // Mark removed ranges, then copy once. Repeated in-place replacements are quadratic.
      let bytes = slot.as_bytes();
      let mut dropped = vec![0i32; bytes.len() + 1];
      let mut open: Vec<(usize, Option<usize>, u32)> = Vec::new();
      let (mut quote, mut index) = (0u8, 0);
      while index < bytes.len() {
        match bytes[index] {
          b'\\' => index += 1,
          byte if quote != 0 => quote = if byte == quote { 0 } else { quote },
          byte @ (b'"' | b'\'') => quote = byte,
          b'(' => open.push((index, None, 0)),
          b',' => {
            if let Some((_, comma, commas)) = open.last_mut() {
              comma.get_or_insert(index);
              *commas += 1;
            }
          }
          b')' => {
            if let Some((start, Some(comma), 1)) = open.pop()
              && slot[..start].ends_with("light-dark")
            {
              let parts = [start + 1..comma, comma + 1..index];
              if parts
                .iter()
                .all(|part| !slot[part.clone()].trim().is_empty())
              {
                let kept = parts[usize::from(dark)].clone();
                let text = &slot[kept.clone()];
                dropped[start - 10] += 1;
                dropped[kept.start + text.len() - text.trim_start().len()] -= 1;
                dropped[kept.start + text.trim_end().len()] += 1;
                dropped[index + 1] -= 1;
              }
            }
          }
          _ => {}
        }
        index += 1;
      }
      let mut value = String::with_capacity(slot.len());
      let (mut depth, mut from) = (0, 0);
      for (index, &change) in dropped
        .iter()
        .enumerate()
        .filter(|(_, change)| **change != 0)
      {
        if depth == 0 {
          value.push_str(&slot[from..index]);
        }
        depth += change;
        if depth == 0 {
          from = index;
        }
      }
      value.push_str(&slot[from..]);
      *slot = value.into();
    }
    if colored(prop) {
      if slot
        .as_bytes()
        .first()
        .is_some_and(|byte| byte.is_ascii_alphabetic() || *byte == b'-')
        && let Some(system) = system_color(slot, dark)
      {
        *slot = system.into();
        return true;
      }
      mixes |= prop != Prop::COLOR && mixed(slot);
    }
    // Readers take the light value of a system color, so in a dark scheme each one in a value becomes its dark value.
    if dark
      && (colored(prop)
        || matches!(
          prop,
          Prop::BOX_SHADOW
            | Prop::TEXT_SHADOW
            | Prop::BACKGROUND_IMAGE
            | Prop::MASK_IMAGE
            | Prop::WEBKIT_MASK_IMAGE
            | Prop::BORDER_IMAGE_SOURCE
            | Prop::LIST_STYLE_IMAGE
            | Prop::FILTER
            | Prop::WEBKIT_FILTER
            | Prop::BACKDROP_FILTER
            | Prop::WEBKIT_BACKDROP_FILTER
        ))
    {
      let bytes = slot.as_bytes();
      let (mut value, mut from, mut index) = (None::<String>, 0, 0);
      while index < bytes.len() {
        let byte = bytes[index];
        if matches!(byte, b'"' | b'\'') {
          index += 1
            + bytes[index + 1..]
              .iter()
              .position(|&end| end == byte)
              .map_or(bytes.len(), |end| end + 1);
          continue;
        }
        if !byte.is_ascii_alphabetic() && byte != b'-' {
          index += 1;
          continue;
        }
        let start = index;
        while bytes
          .get(index)
          .is_some_and(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
        {
          index += 1;
        }
        let word = &slot[start..index];
        if bytes.get(index) == Some(&b'(') && word.eq_ignore_ascii_case("url") {
          index += bytes[index..]
            .iter()
            .position(|&end| end == b')')
            .unwrap_or(bytes.len() - index);
        } else if let Some(system) = system_color(word, true) {
          let value = value.get_or_insert_with(|| String::with_capacity(slot.len()));
          value.push_str(&slot[from..start]);
          value.push_str(&system);
          from = index;
        }
      }
      if let Some(mut value) = value {
        value.push_str(&slot[from..]);
        *slot = value.into();
      }
    }
    true
  });
  if !style.contains(Prop::COLOR) && parent.is_some_and(|parent| !parent.contains(Prop::COLOR)) {
    style.insert(
      Prop::COLOR,
      system_color("canvastext", dark).unwrap_or_default(),
    );
  }
  let convert = |value: &str, current: &str| {
    if !mixed(value) {
      return None;
    }
    serialize_color(&value.to_ascii_lowercase().replace("currentcolor", current))
  };
  let inherited = parent
    .and_then(|parent| parent.get(Prop::COLOR))
    .unwrap_or("canvastext");
  if let Some(value) = style
    .get(Prop::COLOR)
    .and_then(|value| convert(value, inherited))
  {
    style.insert(Prop::COLOR, value);
  }
  if !mixes {
    return;
  }
  let current = style
    .get(Prop::COLOR)
    .filter(|value| !value.eq_ignore_ascii_case("currentcolor"))
    .unwrap_or(inherited)
    .to_owned();
  style.retain(|prop, value| {
    if prop != Prop::COLOR
      && colored(prop)
      && let Some(converted) = convert(value, &current)
    {
      *value = converted.into();
    }
    true
  });
}
