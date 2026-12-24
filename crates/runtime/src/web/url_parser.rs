//! The WHATWG URL parser of the JS `URL` API (https://url.spec.whatwg.org/).

use anyhow::Context;
use std::{borrow::Cow, fmt::Write};

// The serialized URL is always ASCII, so the byte offsets are also UTF-16 offsets. `at` holds the end
// of the scheme, the start and end of the username, the password and the hostname, the end of the port
// (the start of the path), the end of the path and the end of the query. Without a host, all the
// authority offsets are at the start of the path, after a `/.` prefix if there is one.
pub(crate) struct Url {
  pub(crate) href: String,
  at: [usize; 10],
}

impl Url {
  fn scheme(&self) -> &str {
    &self.href[..self.at[0]]
  }

  fn has_host(&self) -> bool {
    self.href[self.at[0] + 1..].starts_with("//")
  }

  fn opaque(&self) -> bool {
    !self.has_host() && !self.href[self.at[7]..].starts_with('/')
  }
}

const fn encode_set(base: [bool; 128], extra: &[u8]) -> [bool; 128] {
  let (mut table, mut i) = (base, 0);
  while i < extra.len() {
    table[extra[i] as usize] = true;
    i += 1;
  }
  table
}

const C0: [bool; 128] = {
  let mut table = [false; 128];
  let mut i = 0;
  while i < 0x20 {
    table[i] = true;
    i += 1;
  }
  table[0x7f] = true;
  table
};
const FRAGMENT: [bool; 128] = encode_set(C0, b" \"<>`");
const QUERY: [bool; 128] = encode_set(C0, b" \"#<>");
const SPECIAL_QUERY: [bool; 128] = encode_set(QUERY, b"'");
const PATH: [bool; 128] = encode_set(QUERY, b"?^`{}");
const USERINFO: [bool; 128] = encode_set(PATH, b"/:;=@[\\]|");

fn encode(out: &mut String, input: &str, set: &[bool; 128]) {
  let mut start = 0;
  for (i, b) in input.bytes().enumerate() {
    if b >= 128 || set[b as usize] {
      if start < i {
        out.push_str(&input[start..i]);
      }
      out.push('%');
      out.push(char::from(b"0123456789ABCDEF"[(b >> 4) as usize]));
      out.push(char::from(b"0123456789ABCDEF"[(b & 15) as usize]));
      start = i + 1;
    }
  }
  if start < input.len() {
    out.push_str(&input[start..]);
  }
}

// With `standard`, the schemes that main registered as standard parse like the special ones, as in Chrome.
fn special(scheme: &str, standard: bool) -> bool {
  matches!(scheme, "http" | "https" | "ws" | "wss" | "ftp" | "file")
    || standard && super::net::scheme::standard(scheme)
}

fn drive(segment: &[u8], normalized: bool) -> bool {
  segment.len() == 2
    && segment[0].is_ascii_alphabetic()
    && (segment[1] == b':' || (!normalized && segment[1] == b'|'))
}

fn starts_with_drive(input: &str) -> bool {
  let b = input.as_bytes();
  b.len() >= 2
    && drive(&b[..2], false)
    && (b.len() == 2 || matches!(b[2], b'/' | b'\\' | b'?' | b'#'))
}

// The end of the host in the host state, and if it ends at a port.
fn host_end(input: &str, special: bool) -> (usize, bool) {
  let mut bracket = false;
  for (i, b) in input.bytes().enumerate() {
    match b {
      b':' if !bracket => return (i, true),
      b'/' | b'?' | b'#' => return (i, false),
      b'\\' if special => return (i, false),
      b'[' => bracket = true,
      b']' => bracket = false,
      _ => {}
    }
  }
  (input.len(), false)
}

fn without_tabs(input: &str) -> Cow<'_, str> {
  if input.contains(['\t', '\n', '\r']) {
    Cow::Owned(input.replace(['\t', '\n', '\r'], ""))
  } else {
    Cow::Borrowed(input)
  }
}

struct Parser {
  out: String,
  at: [usize; 10],
  special: bool,
  host: bool,
}

impl Parser {
  // The host parser. It appends the serialized host.
  fn host(&mut self, input: &str) -> Option<()> {
    if let Some(inner) = input.strip_prefix('[') {
      let b = inner.strip_suffix(']')?.as_bytes();
      let at = |i: usize| b.get(i).copied();
      let (mut a, mut piece, mut compress, mut i) = ([0u16; 8], 0, None, 0);
      if at(0) == Some(b':') {
        if at(1) != Some(b':') {
          return None;
        }
        (i, piece, compress) = (2, 1, Some(1));
      }
      while at(i).is_some() {
        if piece == 8 {
          return None;
        }
        if at(i) == Some(b':') {
          if compress.is_some() {
            return None;
          }
          i += 1;
          piece += 1;
          compress = Some(piece);
          continue;
        }
        let (mut value, mut len) = (0u16, 0);
        while let Some(digit) = at(i)
          .filter(|_| len < 4)
          .and_then(|c| char::from(c).to_digit(16))
        {
          value = value * 16 + digit as u16;
          i += 1;
          len += 1;
        }
        match at(i) {
          Some(b'.') => {
            if len == 0 || piece > 6 {
              return None;
            }
            i -= len;
            let mut seen = 0;
            while let Some(c) = at(i) {
              if seen > 0 {
                if c != b'.' || seen == 4 {
                  return None;
                }
                i += 1;
              }
              let mut part: Option<u16> = None;
              while let Some(c @ b'0'..=b'9') = at(i) {
                part = Some(match part {
                  None => (c - b'0') as u16,
                  Some(0) => return None,
                  Some(part) => part * 10 + (c - b'0') as u16,
                });
                if part > Some(255) {
                  return None;
                }
                i += 1;
              }
              a[piece] = a[piece] * 0x100 + part?;
              seen += 1;
              if seen == 2 || seen == 4 {
                piece += 1;
              }
            }
            if seen != 4 {
              return None;
            }
            break;
          }
          Some(b':') => {
            i += 1;
            at(i)?;
          }
          Some(_) => return None,
          None => {}
        }
        a[piece] = value;
        piece += 1;
      }
      if let Some(compress) = compress {
        let mut swaps = piece - compress;
        piece = 7;
        while piece != 0 && swaps > 0 {
          a.swap(piece, compress + swaps - 1);
          piece -= 1;
          swaps -= 1;
        }
      } else if piece != 8 {
        return None;
      }
      // The first longest run of two or more zero pieces becomes `::`.
      let (mut zeros, mut zeros_len, mut i) = (8, 1, 0);
      while i < 8 {
        let start = i;
        while i < 8 && a[i] == 0 {
          i += 1;
        }
        if i - start > zeros_len {
          (zeros, zeros_len) = (start, i - start);
        }
        i += 1;
      }
      self.out.push('[');
      let mut i = 0;
      while i < 8 {
        if i == zeros {
          self.out.push_str(if i == 0 { "::" } else { ":" });
          i += zeros_len;
          continue;
        }
        let _ = write!(self.out, "{:x}", a[i]);
        if i < 7 {
          self.out.push(':');
        }
        i += 1;
      }
      self.out.push(']');
      return Some(());
    }
    if !self.special {
      if input.bytes().any(|b| {
        matches!(
          b,
          0 | b'\t'
            | b'\n'
            | b'\r'
            | b' '
            | b'#'
            | b'/'
            | b':'
            | b'<'
            | b'>'
            | b'?'
            | b'@'
            | b'['
            | b'\\'
            | b']'
            | b'^'
            | b'|'
        )
      }) {
        return None;
      }
      encode(&mut self.out, input, &C0);
      return Some(());
    }
    let domain = percent_encoding::percent_decode_str(input).decode_utf8_lossy();
    let start = self.out.len();
    // An ASCII domain only gets lower-cased, also when its `xn--` labels are not valid, as in the tests of
    // the URL Standard and in Node.js.
    if domain.is_ascii() {
      self
        .out
        .extend(domain.chars().map(|c| c.to_ascii_lowercase()));
    } else {
      let ascii = idna::domain_to_ascii_cow(domain.as_bytes(), idna::AsciiDenyList::URL).ok()?;
      if ascii.is_empty() {
        return None;
      }
      self.out.push_str(&ascii);
    }
    let host = &self.out[start..];
    if host.bytes().any(|b| {
      b <= b' '
        || matches!(
          b,
          b'#'
            | b'%'
            | b'/'
            | b':'
            | b'<'
            | b'>'
            | b'?'
            | b'@'
            | b'['
            | b'\\'
            | b']'
            | b'^'
            | b'|'
            | 0x7f
        )
    }) {
      return None;
    }
    let number = |part: &str| -> Option<u64> {
      let (digits, radix) =
        if let Some(hex) = part.strip_prefix("0x").or_else(|| part.strip_prefix("0X")) {
          (hex, 16)
        } else if part.len() > 1 && part.starts_with('0') {
          (&part[1..], 8)
        } else if part.is_empty() {
          return None;
        } else {
          (part, 10)
        };
      digits.chars().try_fold(0u64, |n, c| {
        Some(
          n.saturating_mul(radix as u64)
            .saturating_add(c.to_digit(radix)? as u64),
        )
      })
    };
    let trimmed = host
      .strip_suffix('.')
      .filter(|rest| !rest.is_empty())
      .unwrap_or(host);
    let last = trimmed.rsplit('.').next().unwrap_or_default();
    if last.is_empty() || !(last.bytes().all(|b| b.is_ascii_digit()) || number(last).is_some()) {
      return Some(());
    }
    // The host ends in a number, so it must be an IPv4 address.
    let (mut parts, mut len) = ([0u64; 4], 0);
    for part in trimmed.split('.') {
      if len == 4 {
        return None;
      }
      parts[len] = number(part)?;
      len += 1;
    }
    if parts[..len - 1].iter().any(|&part| part > 255)
      || parts[len - 1] >= 256u64.pow(5 - len as u32)
    {
      return None;
    }
    let ip = parts[..len - 1]
      .iter()
      .enumerate()
      .fold(parts[len - 1], |ip, (i, &part)| {
        ip + (part << (8 * (3 - i)))
      });
    self.out.truncate(start);
    let _ = write!(self.out, "{}", std::net::Ipv4Addr::from(ip as u32));
    Some(())
  }

  // Copies the userinfo, host and port of `base`, which has the same scheme.
  fn authority_of(&mut self, base: &Url) {
    self.host = base.has_host();
    if self.host {
      self.out.push_str(&base.href[base.at[0] + 1..base.at[7]]);
      self.at[1..8].copy_from_slice(&base.at[1..8]);
    } else {
      self.at[1..8].fill(self.out.len());
    }
  }

  fn shorten(&mut self) {
    let path = &self.out[self.at[7]..];
    if &self.out[..self.at[0]] == "file" && path.len() == 3 && drive(&path.as_bytes()[1..], true) {
      return;
    }
    if let Some(i) = path.rfind('/') {
      self.out.truncate(self.at[7] + i);
    }
  }

  // The path state. It returns the rest of the input from the `?` or `#`.
  fn path<'a>(&mut self, mut input: &'a str, setter: bool) -> &'a str {
    let file = &self.out[..self.at[0]] == "file";
    loop {
      let end = input
        .bytes()
        .position(|b| {
          b == b'/' || (self.special && b == b'\\') || (!setter && (b == b'?' || b == b'#'))
        })
        .unwrap_or(input.len());
      let slash = matches!(input.as_bytes().get(end), Some(b'/' | b'\\'));
      let start = self.out.len();
      self.out.push('/');
      encode(&mut self.out, &input[..end], &PATH);
      let segment = &self.out.as_bytes()[start + 1..];
      let dot = |s: &[u8]| s == b"." || s.eq_ignore_ascii_case(b"%2e");
      let single = dot(segment);
      let windows = file && start == self.at[7] && drive(segment, false);
      if segment.len() <= 6 && (1..segment.len()).any(|i| dot(&segment[..i]) && dot(&segment[i..]))
      {
        self.out.truncate(start);
        self.shorten();
        if !slash {
          self.out.push('/');
        }
      } else if single {
        self.out.truncate(start);
        if !slash {
          self.out.push('/');
        }
      } else if windows {
        self.out.replace_range(start + 2..start + 3, ":");
      }
      if !slash {
        return &input[end..];
      }
      input = &input[end + 1..];
    }
  }

  fn path_start<'a>(&mut self, input: &'a str, setter: bool) -> &'a str {
    if self.special {
      self.path(input.strip_prefix(['/', '\\']).unwrap_or(input), setter)
    } else if input.is_empty() {
      if setter && !self.host {
        self.out.push('/');
      }
      input
    } else if !setter && input.starts_with(['?', '#']) {
      input
    } else {
      self.path(input.strip_prefix('/').unwrap_or(input), setter)
    }
  }

  // The authority state, after the slashes.
  fn authority(mut self, input: &str) -> Option<Url> {
    self.host = true;
    self.out.push_str("//");
    self.at[1] = self.out.len();
    let special = self.special;
    let end = input
      .bytes()
      .position(|b| matches!(b, b'/' | b'?' | b'#') || (special && b == b'\\'))
      .unwrap_or(input.len());
    let input = match input[..end].rfind('@') {
      Some(i) if i + 1 == end => return None,
      Some(i) => {
        let (user, pass) = input[..i].split_once(':').unwrap_or((&input[..i], ""));
        encode(&mut self.out, user, &USERINFO);
        self.at[2] = self.out.len();
        if !pass.is_empty() {
          self.out.push(':');
        }
        self.at[3] = self.out.len();
        encode(&mut self.out, pass, &USERINFO);
        self.at[4] = self.out.len();
        if self.at[4] > self.at[1] {
          self.out.push('@');
        }
        &input[i + 1..]
      }
      None => {
        self.at[2..5].fill(self.out.len());
        input
      }
    };
    let (end, colon) = host_end(input, special);
    if end == 0 && (colon || special) {
      return None;
    }
    self.at[5] = self.out.len();
    self.host(&input[..end])?;
    self.at[6] = self.out.len();
    let mut rest = &input[end..];
    if colon {
      let digits = rest[1..].bytes().take_while(u8::is_ascii_digit).count();
      let port = &rest[1..1 + digits];
      rest = &rest[1 + digits..];
      if rest
        .bytes()
        .next()
        .is_some_and(|b| !(matches!(b, b'/' | b'?' | b'#') || (special && b == b'\\')))
      {
        return None;
      }
      if !port.is_empty() {
        let port = port.bytes().try_fold(0u32, |n, b| {
          Some(n * 10 + (b - b'0') as u32).filter(|&n| n <= 65535)
        })?;
        let default = match &self.out[..self.at[0]] {
          "http" | "ws" => Some(80),
          "https" | "wss" => Some(443),
          "ftp" => Some(21),
          _ => None,
        };
        if default != Some(port) {
          self.out.push(':');
          self.out.push_str(&port.to_string());
        }
      }
    }
    self.at[7] = self.out.len();
    let rest = self.path_start(rest, false);
    Some(self.finish(rest, ""))
  }

  // The relative state, with the scheme of `base` in the output.
  fn relative(mut self, input: &str, base: &Url) -> Option<Url> {
    let special = self.special;
    let b = input.as_bytes();
    let slash = |c: Option<&u8>| c == Some(&b'/') || (special && c == Some(&b'\\'));
    if slash(b.first()) {
      if slash(b.get(1)) {
        return self.authority(if special {
          input.trim_start_matches(['/', '\\'])
        } else {
          &input[2..]
        });
      }
      self.authority_of(base);
      let rest = self.path(&input[1..], false);
      return Some(self.finish(rest, ""));
    }
    self.authority_of(base);
    self.out.push_str(&base.href[base.at[7]..base.at[8]]);
    if matches!(b.first(), None | Some(b'?' | b'#')) {
      return Some(self.finish(input, &base.href[base.at[8]..base.at[9]]));
    }
    self.shorten();
    let rest = self.path(input, false);
    Some(self.finish(rest, ""))
  }

  // The file state, with `file:` in the output. `base` is a file URL.
  fn file(mut self, input: &str, base: Option<&Url>) -> Option<Url> {
    let b = input.as_bytes();
    let slash = |c: Option<&u8>| matches!(c, Some(b'/' | b'\\'));
    if slash(b.first()) && slash(b.get(1)) {
      self.host = true;
      self.out.push_str("//");
      self.at[1..6].fill(self.out.len());
      let input = &input[2..];
      let end = input.find(['/', '\\', '?', '#']).unwrap_or(input.len());
      if drive(&input.as_bytes()[..end], false) {
        self.at[6..8].fill(self.out.len());
        let rest = self.path(input, false);
        return Some(self.finish(rest, ""));
      }
      if end > 0 {
        self.host(&input[..end])?;
        if &self.out[self.at[5]..] == "localhost" {
          self.out.truncate(self.at[5]);
        }
      }
      self.at[6..8].fill(self.out.len());
      let rest = self.path_start(&input[end..], false);
      return Some(self.finish(rest, ""));
    }
    match base {
      Some(base) => self.authority_of(base),
      None => {
        self.host = true;
        self.out.push_str("//");
        self.at[1..8].fill(self.out.len());
      }
    }
    if slash(b.first()) {
      if let Some(base) = base
        && !starts_with_drive(&input[1..])
        && let Some(first) = base.href[base.at[7]..base.at[8]].get(1..3)
        && drive(first.as_bytes(), true)
        && matches!(
          base.href.as_bytes().get(base.at[7] + 3),
          None | Some(b'/' | b'?' | b'#')
        )
      {
        self.out.push('/');
        self.out.push_str(first);
      }
      let rest = self.path(&input[1..], false);
      return Some(self.finish(rest, ""));
    }
    let Some(base) = base else {
      let rest = self.path(input, false);
      return Some(self.finish(rest, ""));
    };
    self.out.push_str(&base.href[base.at[7]..base.at[8]]);
    if matches!(b.first(), None | Some(b'?' | b'#')) {
      return Some(self.finish(input, &base.href[base.at[8]..base.at[9]]));
    }
    if starts_with_drive(input) {
      self.out.truncate(self.at[7]);
    } else {
      self.shorten();
    }
    let rest = self.path(input, false);
    Some(self.finish(rest, ""))
  }

  // Writes the query and the fragment. `rest` is empty or starts with `?` or `#`. Without a `?`, the
  // query is `query`.
  fn finish(mut self, rest: &str, query: &str) -> Url {
    if !self.host && self.out[self.at[7]..].starts_with("//") {
      self.out.insert_str(self.at[7], "/.");
      self.at[1..8].iter_mut().for_each(|at| *at += 2);
    }
    self.at[8] = self.out.len();
    let (search, hash) = rest
      .split_once('#')
      .map_or((rest, None), |(search, hash)| (search, Some(hash)));
    match search.strip_prefix('?') {
      Some(search) => {
        self.out.push('?');
        encode(
          &mut self.out,
          search,
          if self.special { &SPECIAL_QUERY } else { &QUERY },
        );
      }
      None => self.out.push_str(query),
    }
    self.at[9] = self.out.len();
    if let Some(hash) = hash {
      self.out.push('#');
      encode(&mut self.out, hash, &FRAGMENT);
    }
    Url {
      href: self.out,
      at: self.at,
    }
  }
}

pub(crate) fn parse(input: &str, base: Option<&Url>, standard: bool) -> Option<Url> {
  let input = without_tabs(input.trim_matches(|c: char| c <= ' '));
  let mut p = Parser {
    out: String::with_capacity(input.len() + 1),
    at: [0; 10],
    special: false,
    host: false,
  };
  let b = input.as_bytes();
  let scheme = b
    .iter()
    .position(|&c| !(c.is_ascii_alphanumeric() || matches!(c, b'+' | b'-' | b'.')))
    .filter(|&n| n > 0 && b[0].is_ascii_alphabetic() && b[n] == b':');
  let Some(n) = scheme else {
    let base = base?;
    if base.opaque() {
      if !input.starts_with('#') {
        return None;
      }
      p.out.push_str(&base.href[..base.at[8]]);
      p.at = base.at;
      return Some(p.finish(&input, &base.href[base.at[8]..base.at[9]]));
    }
    p.out.push_str(&base.href[..base.at[0] + 1]);
    p.at[0] = base.at[0];
    p.special = special(base.scheme(), standard);
    return if base.scheme() == "file" {
      p.file(&input, Some(base))
    } else {
      p.relative(&input, base)
    };
  };
  p.out
    .extend(input[..n].chars().map(|c| c.to_ascii_lowercase()));
  p.out.push(':');
  p.at[0] = n;
  p.special = special(&p.out[..n], standard);
  let rest = &input[n + 1..];
  if &p.out[..n] == "file" {
    return p.file(rest, base.filter(|base| base.scheme() == "file"));
  }
  if p.special {
    return match base.filter(|base| base.scheme() == &p.out[..n]) {
      Some(base) => p.relative(rest, base),
      None => p.authority(rest.trim_start_matches(['/', '\\'])),
    };
  }
  if let Some(rest) = rest.strip_prefix("//") {
    return p.authority(rest);
  }
  p.at[1..8].fill(p.out.len());
  if let Some(rest) = rest.strip_prefix('/') {
    let rest = p.path(rest, false);
    return Some(p.finish(rest, ""));
  }
  let end = rest.find(['?', '#']).unwrap_or(rest.len());
  match rest[..end].strip_suffix(' ') {
    Some(path) if end < rest.len() => {
      encode(&mut p.out, path, &C0);
      p.out.push_str("%20");
    }
    _ => encode(&mut p.out, &rest[..end], &C0),
  }
  Some(p.finish(&rest[end..], ""))
}

// The `URL` setters. It returns the new href, or `None` when the URL does not change.
fn set(url: &Url, key: &str, value: &str, standard: bool) -> Option<String> {
  let (href, at) = (&url.href, &url.at);
  let special = special(url.scheme(), standard);
  let credentials = at[2] > at[1] || at[4] > at[3];
  let port = at[7] > at[6];
  let no_userinfo = !url.has_host() || at[5] == at[6] || url.scheme() == "file";
  let mut out = String::with_capacity(href.len() + value.len());
  match key {
    "protocol" => {
      let value = without_tabs(value);
      let b = value.as_bytes();
      let n = b
        .iter()
        .position(|&c| !(c.is_ascii_alphanumeric() || matches!(c, b'+' | b'-' | b'.')))
        .unwrap_or(b.len());
      if !b.first()?.is_ascii_alphabetic() || b.get(n).is_some_and(|&c| c != b':') {
        return None;
      }
      let scheme = value[..n].to_ascii_lowercase();
      if self::special(&scheme, standard) != special
        || (scheme == "file" && (credentials || port))
        || (url.scheme() == "file" && at[5] == at[6])
      {
        return None;
      }
      out.push_str(&scheme);
      out.push_str(&href[at[0]..]);
    }
    "username" | "password" => {
      if no_userinfo {
        return None;
      }
      out.push_str(&href[..at[1]]);
      if key == "username" {
        encode(&mut out, value, &USERINFO);
      } else {
        out.push_str(&href[at[1]..at[2]]);
      }
      let user_end = out.len();
      out.push(':');
      if key == "password" {
        encode(&mut out, value, &USERINFO);
      } else {
        out.push_str(&href[at[3]..at[4]]);
      }
      if out.len() == user_end + 1 {
        out.pop();
      }
      if out.len() > at[1] {
        out.push('@');
      }
      out.push_str(&href[at[5]..]);
    }
    "host" | "hostname" => {
      if url.opaque() {
        return None;
      }
      let value = without_tabs(value);
      let mut p = Parser {
        out,
        at: *at,
        special,
        host: true,
      };
      p.out.push_str(&href[..at[0] + 1]);
      p.out.push_str("//");
      if url.has_host() {
        p.out.push_str(&href[at[1]..at[5]]);
      }
      if url.scheme() == "file" {
        let end = value.find(['/', '\\', '?', '#']).unwrap_or(value.len());
        let start = p.out.len();
        if end > 0 {
          p.host(&value[..end])?;
          if &p.out[start..] == "localhost" {
            p.out.truncate(start);
          }
        }
      } else {
        let (end, colon) = host_end(&value, special);
        if (end == 0 && (colon || special || credentials || port)) || (colon && key == "hostname") {
          return None;
        }
        p.host(&value[..end])?;
        let digits = if colon { &value[end + 1..] } else { "" };
        let digits = &digits[..digits.bytes().take_while(u8::is_ascii_digit).count()];
        if !digits.is_empty()
          && digits
            .bytes()
            .try_fold(0u32, |n, b| {
              Some(n * 10 + (b - b'0') as u32).filter(|&n| n <= 65535)
            })
            .is_some()
        {
          p.out.push(':');
          p.out.push_str(digits);
        } else {
          p.out.push_str(&href[at[6]..at[7]]);
        }
      }
      p.out.push_str(&href[at[7]..]);
      out = p.out;
    }
    "port" => {
      if no_userinfo {
        return None;
      }
      out.push_str(&href[..at[6]]);
      if !value.is_empty() {
        let value = without_tabs(value);
        let digits = &value[..value.bytes().take_while(u8::is_ascii_digit).count()];
        digits.bytes().try_fold(0u32, |n, b| {
          Some(n * 10 + (b - b'0') as u32).filter(|&n| n <= 65535)
        })?;
        if digits.is_empty() {
          return None;
        }
        out.push(':');
        out.push_str(digits);
      }
      out.push_str(&href[at[7]..]);
    }
    "pathname" => {
      if url.opaque() {
        return None;
      }
      let value = without_tabs(value);
      let mut p = Parser {
        out,
        at: *at,
        special,
        host: url.has_host(),
      };
      p.out
        .push_str(&href[..if p.host { at[7] } else { at[0] + 1 }]);
      p.at[7] = p.out.len();
      p.path_start(&value, true);
      if !p.host && p.out[p.at[7]..].starts_with("//") {
        p.out.insert_str(p.at[7], "/.");
      }
      p.out.push_str(&href[at[8]..]);
      out = p.out;
    }
    "search" => {
      out.push_str(&href[..at[8]]);
      if !value.is_empty() {
        out.push('?');
        let search = without_tabs(value.strip_prefix('?').unwrap_or(value));
        encode(
          &mut out,
          &search,
          if special { &SPECIAL_QUERY } else { &QUERY },
        );
      }
      out.push_str(&href[at[9]..]);
    }
    "hash" => {
      out.push_str(&href[..at[9]]);
      if !value.is_empty() {
        out.push('#');
        encode(
          &mut out,
          &without_tabs(value.strip_prefix('#').unwrap_or(value)),
          &FRAGMENT,
        );
      }
    }
    _ => return None,
  }
  Some(out)
}

// `codec.url(input, base, key, value)` returns the href and the offsets of its parts. With a key, it
// parses `input` and then sets the part.
pub(crate) unsafe extern "C" fn parts<const STANDARD: bool>(
  ctx: crate::jsc::Ptr,
  _: crate::jsc::Ptr,
  _: crate::jsc::Ptr,
  count: usize,
  args: *const crate::jsc::Ptr,
  exception: *mut crate::jsc::Ptr,
) -> crate::jsc::Ptr {
  crate::jsc::encoding::native(ctx, count, args, exception, |api, arg| {
    let text = |index| {
      api
        .chars(ctx, arg(index))
        .map(|chars| api.utf8_string(chars))
    };
    let input = text(0).context("Expected URL")?;
    let base = match text(1) {
      Some(base) => Some(parse(&base, None, STANDARD).context("Invalid URL")?),
      None => None,
    };
    let mut url = parse(&input, base.as_ref(), STANDARD).context("Invalid URL")?;
    if let (Some(key), Some(value)) = (text(2), text(3)) {
      url = if key == "href" {
        parse(&value, None, STANDARD).context("Invalid URL")?
      } else {
        set(&url, &key, &value, STANDARD)
          .and_then(|href| parse(&href, None, STANDARD))
          .unwrap_or(url)
      };
    }
    let mut items = [std::ptr::null_mut(); 11];
    items[0] = api.utf8(ctx, url.href.as_bytes())?;
    for (item, at) in items[1..].iter_mut().zip(url.at) {
      *item = api.make_number(ctx, at as f64);
    }
    Ok(api.array(ctx, &items))
  })
}
