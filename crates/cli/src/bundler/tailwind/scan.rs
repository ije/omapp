use super::{Sources, value::braces};
use crate::bundler::glob;
use std::{
  collections::BTreeSet,
  fs,
  path::{Path, PathBuf},
  rc::Rc,
};

// What the source files of a stylesheet can use: the words that can be classes, and the variables that `var()` reads.
#[derive(Default)]
pub(crate) struct Scan {
  pub(crate) classes: Vec<Box<str>>,
  pub(crate) vars: Vec<Box<str>>,
}

// The longest arbitrary value, and the longest class.
const GROUP: usize = 1024;
const CLASS: usize = 4096;

// Folders that hold no sources, like the ones that Tailwind skips.
const FOLDERS: &[&str] = &[
  ".git",
  ".hg",
  ".jj",
  ".next",
  ".nuxt",
  ".parcel-cache",
  ".pnpm-store",
  ".svelte-kit",
  ".svn",
  ".turbo",
  ".venv",
  ".vercel",
  ".yarn",
  "__pycache__",
  "node_modules",
  "venv",
];

// Stylesheets, lock files, logs and the usual binary files.
const EXTENSIONS: &[&str] = &[
  "7z", "a", "ai", "avi", "avif", "bin", "bmp", "bz2", "css", "db", "dll", "dmg", "dylib", "eot",
  "exe", "fig", "flac", "gif", "gz", "icns", "ico", "iso", "jar", "jpeg", "jpg", "less", "lock",
  "lockb", "log", "map", "mkv", "mov", "mp3", "mp4", "node", "o", "ogg", "otf", "pdf", "png",
  "psd", "rar", "rlib", "rmeta", "sass", "scss", "sketch", "so", "sqlite", "sqlite3", "styl",
  "tar", "tgz", "tiff", "ttf", "wasm", "wav", "webm", "webp", "woff", "woff2", "xz", "zip",
];

const FILES: &[&str] = &[
  ".DS_Store",
  ".gitignore",
  ".npmrc",
  "package-lock.json",
  "pnpm-lock.yaml",
];

// Finds the words of a source file that can be classes, like Tailwind's extractor: runs of class characters, with
// arbitrary values in brackets or parentheses. `found` also gets the names of the variables in `var(--…)`, with
// true.
pub(crate) fn extract<'a>(text: &'a str, found: &mut impl FnMut(&'a str, bool)) {
  let bytes = text.as_bytes();
  let digit = |at: usize| bytes.get(at).is_some_and(u8::is_ascii_digit);
  let word = |at: usize| match bytes[at] {
    b'-' | b'_' | b':' | b'/' | b'!' | b'@' | b'*' | b'%' => true,
    b'.' => at > 0 && digit(at - 1) && digit(at + 1),
    byte => byte.is_ascii_alphanumeric(),
  };
  // Where the group that opens at `open` closes. A group has no white space.
  let close = |open: usize| -> Option<usize> {
    let mut stack = vec![];
    let mut at = open;
    while at < bytes.len().min(open + GROUP) {
      match bytes[at] {
        b'\\' => at += 1,
        quote @ (b'"' | b'\'' | b'`') => {
          at += 1;
          while *bytes.get(at)? != quote {
            if bytes[at].is_ascii_whitespace() {
              return None;
            }
            at += 1 + usize::from(bytes[at] == b'\\');
          }
        }
        b'[' => stack.push(b']'),
        b'(' => stack.push(b')'),
        b'{' => stack.push(b'}'),
        byte @ (b']' | b')' | b'}') => {
          if stack.pop() != Some(byte) {
            return None;
          }
          if stack.is_empty() {
            return Some(at);
          }
        }
        byte if byte.is_ascii_whitespace() => return None,
        _ => {}
      }
      at += 1;
    }
    None
  };
  let (mut pos, mut groups) = (0, Vec::new());
  while pos < bytes.len() {
    let start = pos;
    loop {
      let before = if pos > start { bytes[pos - 1] } else { b':' };
      match bytes.get(pos) {
        Some(b'[') if matches!(before, b'-' | b':' | b'/' | b'@' | b'!') => {}
        Some(b'(') if pos > start && matches!(before, b'-' | b'/') => {}
        Some(_) if word(pos) => {
          pos += 1;
          continue;
        }
        _ => break,
      }
      let Some(end) = close(pos) else {
        break;
      };
      groups.push((pos + 1, end));
      pos = end + 1;
    }
    if pos == start {
      pos += 1;
      continue;
    }
    let class = text[start..pos].trim_matches(':').trim_end_matches('/');
    if class.starts_with("--") && text[..start].ends_with("var(") {
      found(&class[2..], true);
    } else if !class.is_empty() && class.len() <= CLASS {
      found(class, false);
      // Svelte's `class:flex={…}`.
      if let Some(class) = class.strip_prefix("class:") {
        found(class, false);
      }
    }
    for (start, end) in groups.drain(..) {
      extract(&text[start..end], found);
    }
  }
}

// The classes and the variables of a file. A binary file has none.
pub(crate) type Words = Rc<(Vec<Box<str>>, Vec<Box<str>>)>;

pub(crate) fn words(path: &Path) -> Words {
  let mut found: [rustc_hash::FxHashSet<&str>; 2] = Default::default();
  let bytes = fs::read(path).unwrap_or_default();
  if !bytes[..bytes.len().min(1024)].contains(&0)
    && let Ok(text) = std::str::from_utf8(&bytes)
  {
    extract(text, &mut |word, var| {
      _ = found[usize::from(var)].insert(word)
    });
  }
  let [classes, vars] = found.map(|found| found.into_iter().map(Box::from).collect());
  Rc::new((classes, vars))
}

// A rule of a `.gitignore` file: its pattern, and whether it brings files back, matches folders only, or
// matches paths from its folder.
struct Ignore {
  pattern: String,
  negated: bool,
  folder: bool,
  anchored: bool,
}

fn ignores(folder: &Path) -> Vec<Ignore> {
  let Ok(text) = fs::read_to_string(folder.join(".gitignore")) else {
    return Vec::new();
  };
  (text.lines())
    .map(str::trim)
    .filter(|line| !line.is_empty() && !line.starts_with('#'))
    .map(|line| {
      let (negated, line) = match line.strip_prefix('!') {
        Some(line) => (true, line),
        None => (false, line),
      };
      let (folder, line) = match line.strip_suffix('/') {
        Some(line) => (true, line),
        None => (false, line),
      };
      Ignore {
        pattern: line.trim_start_matches('/').to_owned(),
        negated,
        folder,
        anchored: line.contains('/'),
      }
    })
    .collect()
}

fn slashed(path: &Path) -> String {
  path.to_string_lossy().replace('\\', "/")
}

struct Walk<'a> {
  // The rules of the `.gitignore` files around a folder, the nearest last. Empty for a `@source` path, which
  // Git can ignore.
  rules: Vec<(PathBuf, Vec<Ignore>)>,
  git: bool,
  not: &'a [String],
  // The glob of a `@source` that the files must match.
  pattern: Option<&'a str>,
  found: &'a mut BTreeSet<PathBuf>,
}

impl Walk<'_> {
  fn ignored(&self, path: &Path, name: &str, folder: bool) -> bool {
    for (base, rules) in self.rules.iter().rev() {
      let relative = slashed(path.strip_prefix(base).unwrap_or(path));
      for rule in rules.iter().rev() {
        let text = if rule.anchored { &relative } else { name };
        if (folder || !rule.folder) && glob(rule.pattern.as_bytes(), text.as_bytes()) {
          return !rule.negated;
        }
      }
    }
    false
  }

  fn excluded(&self, path: &Path) -> bool {
    let text = slashed(path);
    self.not.iter().any(|not| {
      path.starts_with(not)
        || glob(not.as_bytes(), text.as_bytes())
        || glob(format!("{not}/**").as_bytes(), text.as_bytes())
    })
  }

  fn file(&mut self, path: PathBuf, name: &str) {
    let extension = path.extension().and_then(|extension| extension.to_str());
    if FILES.contains(&name)
      || extension
        .is_some_and(|extension| EXTENSIONS.contains(&extension.to_ascii_lowercase().as_str()))
      || self.excluded(&path)
    {
      return;
    }
    if let Some(pattern) = self.pattern {
      let text = slashed(&path);
      if !glob(pattern.as_bytes(), text.as_bytes())
        && !glob(format!("{pattern}/**").as_bytes(), text.as_bytes())
      {
        return;
      }
    }
    self.found.insert(path);
  }

  fn folder(&mut self, folder: &Path) {
    let Ok(entries) = fs::read_dir(folder) else {
      return;
    };
    // The build output of omapp and cache folders, like `target` of Cargo, hold no sources.
    if folder.join(".omapp-build").exists() || folder.join("CACHEDIR.TAG").exists() {
      return;
    }
    // `omapp dev` builds again when a file is added to a folder of this mark.
    self.found.insert(folder.join("*"));
    if self.git {
      self.rules.push((folder.to_owned(), ignores(folder)));
    }
    for entry in entries.flatten() {
      let (path, name) = (entry.path(), entry.file_name());
      let (Some(name), Ok(kind)) = (name.to_str(), entry.file_type()) else {
        continue;
      };
      if kind.is_symlink() || self.ignored(&path, name, kind.is_dir()) {
        continue;
      }
      if kind.is_file() {
        self.file(path, name);
      } else if !FOLDERS.contains(&name) && !self.excluded(&path) {
        self.folder(&path);
      }
    }
    if self.git {
      self.rules.pop();
    }
  }
}

// The files that Tailwind reads for classes: the ones of the project that Git does not ignore, and the ones of
// `@source`.
pub(crate) fn files(root: &Path, sources: &Sources) -> BTreeSet<PathBuf> {
  let mut found = BTreeSet::new();
  let not: Vec<String> = (sources.paths.iter())
    .filter(|(not, _)| *not)
    .flat_map(|(_, path)| braces(path))
    .collect();
  let base = match &sources.base {
    Some(base) => base.as_deref().map(Path::new),
    None => Some(root),
  };
  if let Some(base) = base {
    // The `.gitignore` files above the folder count too, up to the root of the repository.
    let top = (base.ancestors())
      .position(|folder| folder.join(".git").exists())
      .unwrap_or(0);
    let mut rules: Vec<_> = (base.ancestors().skip(1).take(top))
      .map(|folder| (folder.to_owned(), ignores(folder)))
      .collect();
    rules.reverse();
    let mut walk = Walk {
      rules,
      git: true,
      not: &not,
      pattern: None,
      found: &mut found,
    };
    walk.folder(base);
  }
  for (_, path) in sources.paths.iter().filter(|(not, _)| !not) {
    for pattern in braces(path) {
      let wild = |part: &str| part.contains(['*', '?', '[']);
      let mut walk = Walk {
        rules: Vec::new(),
        git: false,
        not: &not,
        pattern: wild(&pattern).then_some(&pattern),
        found: &mut found,
      };
      // The folder in front of the first wildcard.
      let fixed: PathBuf = (pattern.split_inclusive('/'))
        .take_while(|part| !wild(part))
        .collect();
      let fixed = match wild(&pattern) {
        true => fixed.as_path(),
        false => Path::new(&pattern),
      };
      if fixed.is_file() {
        let name = fixed.file_name().unwrap_or_default().to_string_lossy();
        walk.file(fixed.to_owned(), &name);
      } else {
        walk.folder(fixed);
      }
    }
  }
  found
}
