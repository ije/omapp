use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::{
  cell::RefCell,
  fs, io,
  path::{MAIN_SEPARATOR, Path, PathBuf},
  sync::{Arc, Mutex, mpsc},
};

enum Token {
  Text(String),
  Any,
  Star,
  Tree,
  Directories,
  Class(bool, Vec<(char, char)>),
  Range(i64, i64, u64, usize),
  Group(char, Vec<Vec<Token>>),
}

use Token::*;

fn parse(input: &mut &str, group: char, depth: usize) -> Result<Vec<Token>> {
  ensure!(depth < 64, "Glob groups nested too deeply");
  let mut tokens = Vec::new();
  'token: while let Some(mut c) = input.chars().next() {
    if matches!((group, c), ('{', ',' | '}') | ('(', '|' | ')')) {
      break;
    }
    *input = &input[c.len_utf8()..];
    if c == '{' || ("?*+@!".contains(c) && input.starts_with('(')) {
      let (open, close) = if c == '{' { ('{', '}') } else { ('(', ')') };
      if input.contains(close) {
        if open == '(' {
          *input = &input[1..];
        }
        let mut choices = Vec::new();
        loop {
          choices.push(parse(input, open, depth + 1)?);
          let Some(next) = input.as_bytes().first() else {
            break;
          };
          *input = &input[1..];
          if *next == close as u8 {
            break;
          }
        }
        if c == '{'
          && choices.len() == 1
          && let [Text(text)] = &choices[0][..]
        {
          let mut parts = text.split("..");
          let a = parts.next().unwrap();
          if let Some(b) = parts.next()
            && let Ok(step) = parts.next().unwrap_or("1").parse::<i64>()
            && parts.next().is_none()
          {
            let step = step.unsigned_abs().max(1);
            if let (Ok(start), Ok(end)) = (a.parse(), b.parse()) {
              let padded = [a, b].iter().any(|s| {
                let digits = s.trim_start_matches('-');
                digits.len() > 1 && digits.starts_with('0')
              });
              tokens.push(Range(
                start,
                end,
                step,
                if padded { a.len().max(b.len()) } else { 0 },
              ));
              continue;
            }
            if a.len() == 1
              && b.len() == 1
              && a.as_bytes()[0].is_ascii_alphabetic()
              && b.as_bytes()[0].is_ascii_alphabetic()
            {
              let (start, end) = (a.as_bytes()[0], b.as_bytes()[0]);
              let mut ranges = Vec::new();
              for n in start.min(end)..=start.max(end) {
                if (n.abs_diff(start) as u64).is_multiple_of(step) {
                  ranges.push((n as char, n as char));
                }
              }
              tokens.push(Class(false, ranges));
              continue;
            }
          }
        }
        tokens.push(Group(c, choices));
        continue;
      }
    }
    match c {
      '*' => {
        let boundary = tokens.is_empty()
          || matches!(tokens.last(), Some(Directories))
          || matches!(tokens.last(), Some(Text(s)) if s.ends_with('/'));
        if boundary && *input == "*" {
          *input = "";
          tokens.push(Tree);
        } else if boundary && input.starts_with("*/") {
          *input = &input[2..];
          if !matches!(tokens.last(), Some(Directories)) {
            tokens.push(Directories);
          }
        } else if !matches!(tokens.last(), Some(Star)) {
          tokens.push(Star);
        }
        continue;
      }
      '?' => {
        tokens.push(Any);
        continue;
      }
      '[' if input.contains(']') => {
        let negated = input.starts_with(['^', '!']);
        let mut chars = input[negated as usize..].chars();
        let mut ranges = Vec::new();
        while let Some(mut start) = chars.next() {
          if start == ']' && !ranges.is_empty() {
            *input = chars.as_str();
            tokens.push(Class(negated, ranges));
            continue 'token;
          }
          if start == '\\' {
            start = chars.next().unwrap_or(start);
          }
          let mut end = start;
          if chars.as_str().starts_with('-') && !chars.as_str().starts_with("-]") {
            chars.next();
            end = chars.next().unwrap_or(start);
            if end == '\\' {
              end = chars.next().unwrap_or(end);
            }
          }
          ranges.push((start, end));
        }
      }
      '\\' if !input.is_empty() => {
        c = input.chars().next().unwrap();
        *input = &input[c.len_utf8()..];
      }
      _ => {}
    }
    if let Some(Text(text)) = tokens.last_mut() {
      text.push(c);
    } else {
      tokens.push(Text(c.to_string()));
    }
  }
  Ok(tokens)
}

// Each offset is a possible end of the prefix. Merge equal offsets before the next token.
fn advance(tokens: &[Token], path: &str, mut offsets: Vec<usize>) -> Vec<usize> {
  for token in tokens {
    if offsets.is_empty() {
      break;
    }
    match token {
      Text(s) => offsets.retain_mut(|i| {
        if !path[*i..].starts_with(s) {
          return false;
        }
        *i += s.len();
        true
      }),
      Any | Class(..) => offsets.retain_mut(|i| {
        let Some(c) = path[*i..].chars().next() else {
          return false;
        };
        *i += c.len_utf8();
        if let Class(negated, ranges) = token {
          *negated != ranges.iter().any(|&(lo, hi)| lo <= c && c <= hi)
        } else {
          c != '/'
        }
      }),
      Star | Tree | Directories => {
        let mut next = Vec::new();
        for start in offsets {
          if next.last().is_some_and(|&i| start <= i) {
            continue;
          }
          next.push(start);
          for (at, c) in path[start..].char_indices() {
            if c == '/' && matches!(token, Star) {
              break;
            }
            if c == '/' || !matches!(token, Directories) {
              next.push(start + at + c.len_utf8());
            }
          }
        }
        offsets = next;
      }
      Range(a, b, step, width) => {
        let mut next = Vec::new();
        for start in offsets {
          let part = &path[start..];
          let sign = part.starts_with('-') as usize;
          let digits = &part[sign..];
          for (i, byte) in digits.bytes().take(19).enumerate() {
            if !byte.is_ascii_digit() || *width == 0 && i > 0 && digits.starts_with('0') {
              break;
            }
            let len = sign + i + 1;
            if (*width == 0 || *width == len)
              && let Ok(n) = part[..len].parse::<i64>()
              && *a.min(b) <= n
              && n <= *a.max(b)
              && n.abs_diff(*a).is_multiple_of(*step)
            {
              next.push(start + len);
            }
          }
        }
        next.sort_unstable();
        next.dedup();
        offsets = next;
      }
      Group(op, choices) => {
        let mut accepted = vec![false; path.len() + 1];
        if matches!(op, '?' | '*') {
          for &i in &offsets {
            accepted[i] = true;
          }
        }
        match op {
          '!' => {
            let mut excluded = vec![0; path.len() + 1];
            for start in offsets {
              let end = path[start..].find('/').map_or(path.len(), |i| start + i);
              for seq in choices {
                for i in advance(seq, &path[..end], vec![start]) {
                  excluded[i] = start + 1;
                }
              }
              for i in start..=end {
                accepted[i] |= path.is_char_boundary(i) && excluded[i] != start + 1;
              }
            }
          }
          '*' | '+' => {
            while let Some(start) = offsets.pop() {
              for seq in choices {
                for end in advance(seq, path, vec![start]) {
                  if !std::mem::replace(&mut accepted[end], true) {
                    offsets.push(end);
                  }
                }
              }
            }
          }
          _ => {
            for seq in choices {
              for i in advance(seq, path, offsets.clone()) {
                accepted[i] = true;
              }
            }
          }
        }
        offsets = (0..=path.len()).filter(|&i| accepted[i]).collect();
      }
    }
  }
  offsets
}

struct Pattern {
  negated: bool,
  tree: bool,
  dot: bool,
  tokens: Vec<Token>,
}

impl Pattern {
  fn new(mut pattern: &str) -> Result<Self> {
    let tree = pattern == "**";
    let dot = pattern.starts_with('.');
    let mut negated = false;
    while pattern.starts_with('!') && !pattern.starts_with("!(") {
      negated = !negated;
      pattern = &pattern[1..];
    }
    Ok(Self {
      negated,
      tree,
      dot,
      tokens: parse(&mut pattern, '\0', 0)?,
    })
  }

  fn literal(&self) -> Option<&str> {
    match &self.tokens[..] {
      [Text(s)] if !self.negated => Some(s),
      _ => None,
    }
  }

  fn test(&self, name: &str) -> bool {
    self.negated
      != match self.tokens.as_slice() {
        [Tree] => true,
        [Text(s)] => name == s,
        [Star] => !name.contains('/'),
        [Star, Text(s)] if !s.contains('/') => name.ends_with(s) && !name.contains('/'),
        [Text(s), Star] if !s.contains('/') => name.starts_with(s) && !name.contains('/'),
        [Star, Text(s), Group('{' | '@', choices)]
          if !s.contains('/') && choices.iter().all(|seq| matches!(&seq[..], [Text(_)])) =>
        {
          choices.iter().any(|seq| {
            matches!(&seq[0], Text(end) if name.strip_suffix(end).is_some_and(|rest| rest.ends_with(s)))
          }) && !name.contains('/')
        }
        tokens => advance(tokens, name, vec![0]).last() == Some(&name.len()),
      }
  }
}

pub(super) fn matches(args: &Value) -> Result<Value> {
  thread_local! { static LAST: RefCell<Option<(String, Pattern)>> = const { RefCell::new(None) }; }
  let source = args[0].as_str().context("Expected glob")?;
  let text = args[1].as_str().context("Expected path")?;
  LAST.with_borrow_mut(|cache| {
    if cache.as_ref().is_none_or(|(pattern, _)| pattern != source) {
      *cache = Some((source.to_owned(), Pattern::new(source)?));
    }
    Ok(Value::Bool(cache.as_ref().unwrap().1.test(text)))
  })
}

struct Directory {
  path: PathBuf,
  display: PathBuf,
  active: Vec<usize>,
  links: Vec<PathBuf>,
}

fn literal_hit(path: &Path, only_files: bool, directories: bool) -> io::Result<bool> {
  match fs::metadata(path) {
    Ok(meta) => Ok((!only_files || meta.is_file()) && (!directories || meta.is_dir())),
    Err(err)
      if matches!(
        err.kind(),
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
      ) =>
    {
      Ok(false)
    }
    Err(err) => Err(err),
  }
}

struct Walker {
  cwd: PathBuf,
  parts: Vec<Pattern>,
  dot: bool,
  follow: bool,
  strict: bool,
  only_files: bool,
  directories: bool,
  pending: Mutex<Vec<Directory>>,
}

impl Walker {
  fn walk(self: &Arc<Self>, primary: bool) -> Result<String> {
    let mut output = String::new();
    let mut children = Vec::new();
    let mut helpers = None;
    loop {
      let next = {
        let mut pending = self.pending.lock().unwrap();
        pending.append(&mut children);
        if primary && helpers.is_none() && pending.len() >= 4 {
          let (sender, rx) = mpsc::channel();
          let shared = Arc::new((self.clone(), sender));
          for _ in 0..3 {
            // Never wait for a queued job. The pool may already be full of scans.
            let weak = Arc::downgrade(&shared);
            super::blocking(move || {
              if let Some(job) = weak.upgrade() {
                let _ = job.1.send(job.0.walk(false));
              }
            })?;
          }
          helpers = Some((shared, rx));
        }
        pending.pop()
      };
      let Some(Directory {
        path: dir,
        display,
        active,
        links,
      }) = next
      else {
        break;
      };
      let parts = &self.parts;
      let last = parts.len() - 1;
      let tail = &parts[last];
      if active == [last]
        && let Some(name) = tail.literal()
      {
        if literal_hit(&dir.join(name), self.only_files, self.directories)? {
          if !output.is_empty() {
            output.push('\0');
          }
          output.push_str(&display.join(name).to_string_lossy());
        }
        continue;
      }
      let entries = match fs::read_dir(&dir) {
        Err(e)
          if dir != self.cwd
            && matches!(
              e.kind(),
              io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
            ) =>
        {
          continue;
        }
        entries => entries.with_context(|| format!("Cannot open {}", dir.display()))?,
      };
      let prefix = display.to_string_lossy();
      let separator = !prefix.is_empty() && !prefix.ends_with(MAIN_SEPARATOR);
      let can_finish = active
        .iter()
        .any(|&i| i == last || i + 1 == last && parts[i].tree);
      for entry in entries {
        let entry = entry?;
        let filename = entry.file_name();
        let name = filename.to_string_lossy();
        let hidden = !self.dot && name.starts_with('.');
        let mut ty = entry.file_type()?;
        let symlink = ty.is_symlink();
        let matched = can_finish
          && (!self.only_files || !ty.is_dir())
          && (!hidden || tail.dot)
          && tail.test(&name);
        let mut child = Vec::new();
        if ty.is_dir() || symlink {
          for &i in &active {
            let recursive = parts[i].tree;
            if recursive && !hidden && (!symlink || self.follow) {
              child.push(i);
            }
            let j = i + recursive as usize;
            if j < last
              && (!hidden || parts[j].dot)
              && (!symlink || self.follow || !recursive && parts[j].literal().is_some())
              && parts[j].test(&name)
            {
              child.push(j + 1);
            }
          }
          child.dedup();
        }
        if symlink
          && (!child.is_empty()
            || matched && (self.follow || active.contains(&last) && tail.literal().is_some()))
        {
          match fs::metadata(entry.path()) {
            Ok(meta) => ty = meta.file_type(),
            Err(err) if self.strict => {
              return Err(err)
                .with_context(|| format!("Broken symlink {}", entry.path().display()));
            }
            Err(_) => {}
          }
        }
        if matched && (!self.only_files || ty.is_file()) && (!self.directories || ty.is_dir()) {
          if !output.is_empty() {
            output.push('\0');
          }
          output.push_str(&prefix);
          if separator {
            output.push(MAIN_SEPARATOR);
          }
          output.push_str(&name);
        }
        if ty.is_dir() && !child.is_empty() {
          let mut ancestors = links.clone();
          if symlink {
            let target = fs::canonicalize(entry.path())?;
            if links.contains(&target) || fs::canonicalize(&dir)?.starts_with(&target) {
              continue;
            }
            ancestors.push(target);
          }
          children.push(Directory {
            path: entry.path(),
            display: display.join(filename),
            active: child,
            links: ancestors,
          });
        }
      }
    }
    if let Some((shared, rx)) = helpers {
      drop(shared);
      for names in rx {
        let names = names?;
        if !names.is_empty() {
          if !output.is_empty() {
            output.push('\0');
          }
          output.push_str(&names);
        }
      }
    }
    Ok(output)
  }
}

pub(super) fn scan(args: &Value) -> Result<Value> {
  let pattern = args[0].as_str().context("Expected glob")?;
  let cwd = Path::new(args[1].as_str().context("Expected cwd")?);
  let options = &args[2];
  let only_files = options["onlyFiles"] != false;
  let absolute = options["absolute"] == true;
  let directories = pattern.ends_with('/');
  let mut parts: Vec<Pattern> = Vec::new();
  let mut base = PathBuf::new();
  for name in pattern.split('/').filter(|s| !s.is_empty()) {
    let part = Pattern::new(name)?;
    if parts.is_empty()
      && let Some(literal) = part.literal()
    {
      base.push(literal);
    } else if !part.tree || !parts.last().is_some_and(|p| p.tree) {
      parts.push(part);
    }
  }
  if !base.as_os_str().is_empty() || parts.is_empty() {
    let meta = fs::metadata(cwd)?;
    if !meta.is_dir() {
      return Err(io::Error::from(io::ErrorKind::NotADirectory).into());
    }
  }
  let root = cwd.join(&base);
  let display = if absolute {
    let mut path = cwd.to_owned();
    for part in base.components() {
      if part == std::path::Component::ParentDir {
        path.pop();
      } else {
        path.push(part);
      }
    }
    path
  } else {
    base
  };
  let output = if parts.is_empty() {
    if !pattern.is_empty() && literal_hit(&root, only_files, directories)? {
      display.to_string_lossy().into_owned()
    } else {
      String::new()
    }
  } else {
    let walker = Arc::new(Walker {
      cwd: cwd.to_owned(),
      parts,
      dot: options["dot"] == true,
      follow: options["followSymlinks"] == true,
      strict: options["throwErrorOnBrokenSymlink"] == true,
      only_files,
      directories,
      pending: Mutex::new(vec![Directory {
        path: root,
        display,
        active: vec![0],
        links: Vec::new(),
      }]),
    });
    walker.walk(true)?
  };
  Ok(if args[3] == true {
    crate::engine::payload::write(output.into_bytes())
  } else {
    Value::String(output)
  })
}
