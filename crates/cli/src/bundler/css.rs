use super::{
  Shared,
  resolve::{exported, remote},
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;
use std::{
  fmt::Write,
  fs,
  path::{Path, PathBuf},
};

fn css_package(directory: &Path, name: &str) -> Result<PathBuf> {
  let count = if name.starts_with('@') { 2 } else { 1 };
  let package = name.split('/').take(count).collect::<Vec<_>>().join("/");
  let subpath = name[package.len()..].trim_start_matches('/');
  let root = directory
    .ancestors()
    .map(|directory| directory.join("node_modules").join(&package))
    .find(|path| path.is_dir())
    .with_context(|| format!("Cannot resolve CSS import {name}"))?;
  let metadata: Value = fs::read_to_string(root.join("package.json"))
    .ok()
    .and_then(|source| serde_json::from_str(crate::unmarked(&source)).ok())
    .unwrap_or_default();
  // Like Tailwind's resolver, `exports` uses the `style` condition, and a package without a match falls back
  // to plain paths.
  if let Some(entry) = metadata.get("exports").and_then(|exports| {
    let key = if subpath.is_empty() {
      "."
    } else {
      &format!("./{subpath}")
    };
    exported(
      exports,
      key,
      &|name| matches!(name, "style" | "default"),
      false,
    )
    .ok()
    .filter(|entry| entry.starts_with("./") && entry.ends_with(".css"))
  }) {
    return Ok(root.join(entry));
  }
  if !subpath.is_empty() {
    return Ok(root.join(subpath));
  }
  let entry = metadata["style"]
    .as_str()
    .or_else(|| {
      metadata["main"]
        .as_str()
        .filter(|main| main.ends_with(".css"))
    })
    .unwrap_or("index.css");
  Ok(root.join(entry))
}

pub(super) fn css(
  path: &Path,
  inline: Option<String>,
  stack: &mut Vec<PathBuf>,
  shared: &Shared,
) -> Result<String> {
  let _phase = super::trace::phase(super::trace::CSS);
  ensure!(
    !stack.contains(&path.to_owned()),
    "CSS import cycle: {}",
    path.display()
  );
  stack.push(path.to_owned());
  let source = match inline {
    Some(source) => source,
    None => {
      shared.files.borrow_mut().insert(path.to_owned());
      ensure!(
        path
          .extension()
          .is_some_and(|extension| extension.eq_ignore_ascii_case("css")),
        "Stylesheets must be .css files: {}",
        path.display()
      );
      fs::read_to_string(path)?
    }
  };
  let source = urls(
    crate::unmarked(&source),
    path.parent().context("Missing CSS directory")?,
    shared,
  );
  let mut result = String::new();
  let mut rest = source.as_str();
  loop {
    let bytes = rest.as_bytes();
    let mut pos = 0;
    let mut quote = 0;
    let mut depth = 0;
    let (mut found, mut source) = (None, None);
    while pos < bytes.len() {
      let byte = bytes[pos];
      if quote != 0 {
        if byte == b'\\' {
          pos += 2;
          continue;
        }
        if byte == quote {
          quote = 0;
        }
      } else if byte == b'\'' || byte == b'"' {
        quote = byte;
      } else if bytes[pos..].starts_with(b"/*") {
        pos += 2;
        pos += bytes[pos..]
          .windows(2)
          .position(|w| w == b"*/")
          .map_or(bytes.len() - pos, |end| end + 2);
        continue;
      } else if byte == b'{' {
        depth += 1;
      } else if byte == b'}' {
        depth -= 1;
      } else if depth == 0
        && bytes[pos..]
          .get(..7)
          .is_some_and(|name| name.eq_ignore_ascii_case(b"@import"))
      {
        found = Some((pos, 7));
        break;
      } else if depth == 0 && byte == b'@' {
        let word = |name: &[u8]| {
          bytes[pos..]
            .get(..name.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(name))
            && !bytes
              .get(pos + name.len())
              .is_some_and(|&next| next.is_ascii_alphanumeric() || next == b'-')
        };
        // Tailwind's `@reference` is an import with the `reference` option.
        if word(b"@reference") {
          found = Some((pos, 10));
          break;
        }
        // Tailwind reads the paths of `@source` from the folder of the file.
        if word(b"@source")
          && let Some(end) = rest[pos..].find(';')
        {
          let text = rest[pos + 7..pos + end].trim();
          let (not, text) = match text.strip_prefix("not ") {
            Some(text) => ("not ", text.trim()),
            None => ("", text),
          };
          if text.len() > 2 && text.starts_with(['"', '\'']) && text.ends_with(&text[..1]) {
            source = Some((
              pos,
              pos + end,
              format!(
                "@source {not}\"{}\"",
                absolute(path.parent().unwrap(), &text[1..text.len() - 1])
              ),
            ));
            break;
          }
        }
        if word(b"@plugin") || word(b"@config") {
          let end = rest[pos..]
            .find([';', '{'])
            .map_or(rest.len(), |end| pos + end);
          bail!(
            "Tailwind `{}` is not supported: omapp does not run JavaScript plugins and configs: {}",
            rest[pos..end].trim(),
            path.display()
          );
        }
      }
      pos += 1;
    }
    if let Some((start, end, text)) = source {
      result.push_str(&rest[..start]);
      result.push_str(&text);
      rest = &rest[end..];
      continue;
    }
    let Some((start, length)) = found else {
      break;
    };
    result.push_str(&rest[..start]);
    rest = &rest[start + length..];
    // A `;` in a string, in parentheses or in a comment doesn't end the rule.
    let bytes = rest.as_bytes();
    let (mut end, mut quote, mut depth) = (0, 0, 0);
    while end < bytes.len() && (quote != 0 || depth > 0 || bytes[end] != b';') {
      match bytes[end] {
        b'\\' => end += 1,
        byte if quote != 0 => quote = if byte == quote { 0 } else { quote },
        byte @ (b'"' | b'\'') => quote = byte,
        b'(' => depth += 1,
        b')' => depth -= 1,
        b'/' if depth == 0 && bytes.get(end + 1) == Some(&b'*') => {
          end = rest[end + 2..]
            .find("*/")
            .map_or(bytes.len(), |close| end + close + 3);
        }
        _ => {}
      }
      end += 1;
    }
    ensure!(end < bytes.len(), "CSS @import needs a semicolon");
    let spec = rest[..end].trim();
    let (spec, options) = match spec.strip_prefix("url(") {
      Some(inner) => {
        let close = inner.find(')').context("Expected a closing parenthesis")?;
        (inner[..close].trim(), inner[close + 1..].trim())
      }
      None => match spec.as_bytes().first() {
        Some(&quote @ (b'\'' | b'"')) => {
          let close = spec[1..]
            .find(quote as char)
            .context("Expected a string literal")?;
          (&spec[..close + 2], spec[close + 2..].trim())
        }
        _ => (spec, ""),
      },
    };
    let spec = if spec.starts_with(['\'', '"']) {
      spec
    } else {
      &format!("'{spec}'")
    };
    ensure!(
      spec.len() >= 2 && spec.starts_with(['\'', '"']) && spec.ends_with(&spec[..1]),
      "Expected a string literal"
    );
    let name = &spec[1..spec.len() - 1];
    ensure!(
      !name.contains('\\'),
      "Escaped CSS imports are not supported"
    );
    if name == "tailwindcss"
      || name.strip_prefix("tailwindcss/").is_some_and(|part| {
        matches!(
          part.strip_suffix(".css").unwrap_or(part),
          "index" | "theme" | "preflight" | "utilities"
        )
      })
    {
      // The folder of `source("…")` is from the folder of the file.
      let mut options = options.to_owned();
      if let Some(start) = options.find("source(")
        && let Some(end) = options[start..].find(')')
      {
        let folder = options[start + 7..start + end].trim();
        if folder.len() > 2 && folder.starts_with(['"', '\'']) {
          let folder = absolute(path.parent().unwrap(), &folder[1..folder.len() - 1]);
          options.replace_range(start + 7..start + end, &format!("\"{folder}\""));
        }
      }
      let space = if options.is_empty() { "" } else { " " };
      let import = format!("@import \"{name}\"{space}{options};");
      let reference = length == 10
        || options
          .split_ascii_whitespace()
          .any(|word| word == "reference");
      result.push_str(&match reference {
        true => configuration(&import, ""),
        false => import,
      });
      rest = &rest[end + 1..];
      continue;
    }
    let directory = path.parent().unwrap();
    let mut imported = match remote(
      directory,
      name,
      shared.enabled(omapp_runtime::bundle::Feature::HttpImport),
    )? {
      Some((target, text)) => css(&target, Some(text), stack, shared)?,
      None => {
        // Like browsers, a name without `./` is a relative URL. Like esbuild, a package is the fallback.
        let target = if name.starts_with(['.', '/'])
          || Path::new(name).is_absolute()
          || directory.join(name).is_file()
        {
          shared.local(directory, name)?
        } else if name.contains(['%', '?', '#'])
          && let Some(path) = super::url_file(directory, name)
          && path.is_file()
        {
          path
        } else {
          css_package(directory, name)?
            .canonicalize()
            .with_context(|| format!("Cannot resolve CSS import {name}"))?
        };
        css(&target, None, stack, shared)?
      }
    };
    let starts = |text: &str, word: &str| {
      text
        .get(..word.len())
        .is_some_and(|start| start.eq_ignore_ascii_case(word))
    };
    let group = |text: &str| -> Option<usize> {
      let mut depth = 0;
      for (index, c) in text.char_indices() {
        match c {
          '(' => depth += 1,
          ')' if depth == 1 => return Some(index),
          ')' => depth -= 1,
          _ => {}
        }
      }
      None
    };
    // Tailwind's options apply to the theme and the Tailwind imports of the file.
    let (mut theme, mut tailwind, mut media) = (String::new(), String::new(), String::new());
    let (mut words, mut reference) = (Vec::new(), length == 10);
    let (mut start, mut depth) = (0, 0);
    for (index, c) in options.char_indices() {
      depth += i32::from(c == '(') - i32::from(c == ')');
      if c.is_whitespace() && depth == 0 {
        words.push(&options[start..index]);
        start = index + 1;
      }
    }
    words.push(&options[start..]);
    for word in words.into_iter().filter(|word| !word.is_empty()) {
      let target = match word.strip_prefix("theme(") {
        Some(inner) => {
          let inner = inner.strip_suffix(')').unwrap_or(inner);
          reference |= inner
            .split_ascii_whitespace()
            .any(|word| word == "reference");
          let _ = write!(theme, " {inner} ");
          &mut tailwind
        }
        None if word.starts_with("prefix(") => {
          let _ = write!(theme, " {word} ");
          &mut tailwind
        }
        None if word == "important" => &mut tailwind,
        None if word == "reference" => {
          reference = true;
          continue;
        }
        None if word.starts_with("source(") => continue,
        None => &mut media,
      };
      let _ = write!(target, " {word}");
    }
    let mut options = media.trim();
    let mut layer = None;
    if starts(options, "layer(") {
      let close = group(options).context("Expected a closing parenthesis")?;
      layer = Some(options[6..close].trim().to_owned());
    }
    if !theme.is_empty() || !tailwind.is_empty() || layer.is_some() {
      imported = annotate(&imported, &theme, &tailwind, layer.as_deref());
    }
    if reference {
      // A referenced file gives its theme, utilities and variants, and no rules.
      result.push_str("@reference \"\";");
      result.push_str(&configuration(&imported, &theme));
      rest = &rest[end + 1..];
      continue;
    }
    if let Some(layer) = &layer {
      let close = group(options).context("Expected a closing parenthesis")?;
      // Tailwind's imports stay outside of the layer, with its name.
      let (imports, rest) = imported.split_at(match imported.rfind("@import \"tailwindcss") {
        Some(last) => last + imported[last..].find(';').map_or(0, |end| end + 1),
        None => 0,
      });
      imported = format!("{imports}@layer {layer}{{{rest}}}");
      options = options[close + 1..].trim();
    } else if starts(options, "layer")
      && !options[5..].starts_with(|c: char| c.is_alphanumeric() || c == '-')
    {
      imported = format!("@layer{{{imported}}}");
      options = options[5..].trim();
    }
    if starts(options, "supports(") {
      let close = group(options).context("Expected a closing parenthesis")?;
      imported = format!("@supports ({}){{{imported}}}", options[9..close].trim());
      options = options[close + 1..].trim();
    }
    if !options.is_empty() {
      imported = format!("@media {options}{{{imported}}}");
    }
    result.push_str(&imported);
    rest = &rest[end + 1..];
  }
  result.push_str(rest);
  ensure!(
    !result.to_ascii_lowercase().contains("</style"),
    "CSS cannot contain </style>: {}",
    path.display()
  );
  stack.pop();
  let glass = match &shared.cross {
    Some(target) => target.platform == "macos",
    None => cfg!(target_os = "macos"),
  };
  if stack.is_empty()
    && let Some(compiled) = super::tailwind::compile(&result, glass, |sources| shared.scan(sources))
      .map_err(|error| anyhow::anyhow!("{error}: {}", path.display()))?
  {
    result = compiled;
  }
  Ok(result)
}

// A path of a stylesheet from its folder, without `.` and `..` parts. It can be a glob.
fn absolute(directory: &Path, path: &str) -> String {
  let mut result = PathBuf::new();
  for part in directory.join(path).components() {
    match part {
      std::path::Component::ParentDir => _ = result.pop(),
      std::path::Component::CurDir => {}
      part => result.push(part),
    }
  }
  result.to_string_lossy().replace('\\', "/")
}

// The rules of a stylesheet that configure Tailwind, with the theme as a reference.
fn configuration(source: &str, theme: &str) -> String {
  let bytes = source.as_bytes();
  let (mut result, mut start, mut pos, mut quote, mut depth, mut open) =
    (String::new(), 0, 0, 0, 0, 0);
  while pos < bytes.len() {
    let byte = bytes[pos];
    pos += 1;
    if quote != 0 {
      pos += usize::from(byte == b'\\');
      quote = if byte == quote { 0 } else { quote };
      continue;
    }
    if bytes[pos - 1..].starts_with(b"/*") {
      let end = source[pos..].find("*/");
      pos = end.map_or(bytes.len(), |end| pos + end + 2);
      if depth == 0 && source[start..pos].trim_start().starts_with("/*") {
        start = pos;
      }
      continue;
    }
    match byte {
      b'"' | b'\'' => quote = byte,
      b'{' => {
        if depth == 0 {
          open = pos;
        }
        depth += 1;
      }
      b'}' => depth -= 1,
      _ => {}
    }
    if depth > 0 || !matches!(byte, b';' | b'}') {
      continue;
    }
    let item = source[start..pos].trim();
    let name = item.split(|c: char| c.is_whitespace() || "({;".contains(c));
    match name.into_iter().next().unwrap_or_default() {
      "@theme" if byte == b'}' => {
        let _ = write!(result, "@theme{theme} reference{}", &item[6..]);
      }
      "@utility" | "@custom-variant" => result.push_str(item),
      "@variant" if byte == b';' || item.contains("@slot") => result.push_str(item),
      "@import" if item.contains("\"tailwindcss") => {
        result.push_str("@reference \"tailwindcss\";");
        if let Some(prefix) = item.find("prefix(").map(|at| &item[at..]) {
          let end = prefix.find(')').map_or(prefix.len(), |end| end + 1);
          let _ = write!(result, "@theme {} reference{{}}", &prefix[..end]);
        }
      }
      "@layer" if byte == b'}' => {
        result.push_str(&configuration(&source[open..pos - 1], theme));
      }
      _ => {}
    }
    start = pos;
  }
  result
}

// Adds the options of an import to the `@theme` rules and the Tailwind imports of its file.
fn annotate(source: &str, theme: &str, tailwind: &str, layer: Option<&str>) -> String {
  let bytes = source.as_bytes();
  let (mut result, mut copied, mut pos, mut quote) = (String::new(), 0, 0, 0);
  while pos < bytes.len() {
    let byte = bytes[pos];
    if quote != 0 {
      pos += usize::from(byte == b'\\');
      quote = if byte == quote { 0 } else { quote };
    } else if matches!(byte, b'"' | b'\'') {
      quote = byte;
    } else if bytes[pos..].starts_with(b"/*") {
      pos = source[pos..]
        .find("*/")
        .map_or(bytes.len(), |end| pos + end + 2);
      continue;
    } else if bytes[pos..].starts_with(b"@theme") {
      result.push_str(&source[copied..pos + 6]);
      result.push_str(theme);
      copied = pos + 6;
    } else if bytes[pos..].starts_with(b"@import \"tailwindcss")
      && let Some(end) = source[pos..].find(';')
    {
      result.push_str(&source[copied..pos + end]);
      result.push_str(tailwind);
      if let Some(layer) = layer {
        let _ = write!(result, " layer({layer})");
      }
      copied = pos + end;
      pos = copied;
    }
    pos += 1;
  }
  result.push_str(&source[copied.min(source.len())..]);
  result
}

pub(super) fn urls(source: &str, directory: &Path, shared: &Shared) -> String {
  let bytes = source.as_bytes();
  let string = |start: usize| {
    let mut end = start + 1;
    while end < bytes.len() && bytes[end] != bytes[start] && bytes[end] != b'\n' {
      end += if bytes[end] == b'\\' { 2 } else { 1 };
    }
    (end + 1).min(bytes.len())
  };
  let (mut result, mut copied, mut pos) = (String::with_capacity(source.len()), 0, 0);
  // The parentheses around a position, and whether each is of an `image-set()`, whose strings are URLs.
  let mut groups = Vec::new();
  while pos < bytes.len() {
    if bytes[pos..].starts_with(b"/*") {
      pos = source[pos + 2..]
        .find("*/")
        .map_or(bytes.len(), |end| pos + end + 4);
    } else if matches!(bytes[pos], b'"' | b'\'') {
      let end = string(pos);
      if groups.last() == Some(&true)
        && let Some(url) = shared.asset(directory, &source[pos..end])
      {
        result.push_str(&source[copied..pos]);
        result.push_str("url(\"");
        result.push_str(&url);
        result.push_str("\")");
        copied = end;
      }
      pos = end;
    } else if matches!(bytes[pos], b'(' | b')') {
      match bytes[pos] {
        b'(' => groups.push(pos >= 9 && bytes[pos - 9..pos].eq_ignore_ascii_case(b"image-set")),
        _ => _ = groups.pop(),
      }
      pos += 1;
    } else if bytes[pos..].len() >= 4 && bytes[pos..pos + 4].eq_ignore_ascii_case(b"url(") {
      groups.push(false);
      let start = pos + 4;
      let mut end = start;
      while end < bytes.len() && bytes[end].is_ascii_whitespace() {
        end += 1;
      }
      if end < bytes.len() && matches!(bytes[end], b'"' | b'\'') {
        end = string(end);
      }
      pos = source[end..]
        .find(')')
        .map_or(bytes.len(), |close| end + close);
      if let Some(url) = shared.asset(directory, &source[start..pos]) {
        result.push_str(&source[copied..start]);
        result.push('"');
        result.push_str(&url);
        result.push('"');
        copied = pos;
      }
    } else {
      pos += 1;
    }
  }
  result.push_str(&source[copied..]);
  result
}

// A class of a CSS Modules file: its scoped name, a global name, or a class of another file.
#[derive(Clone, PartialEq)]
pub(super) enum Composed {
  Name(String),
  Imported(String, String),
}

// Scopes the classes, ids and keyframes of a CSS Modules file, like postcss-modules. Gives the new text and the
// names that each local name exports, in source order.
#[allow(clippy::type_complexity)]
pub(super) fn css_module(
  source: &str,
  hash: &str,
) -> Result<(String, Vec<(String, Vec<Composed>)>)> {
  let ident = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '\\') || !c.is_ascii();
  let word = |text: &str| -> usize {
    let mut chars = text.char_indices();
    while let Some((at, c)) = chars.next() {
      if c == '\\' {
        chars.next();
      } else if !ident(c) {
        return at;
      }
    }
    text.len()
  };
  // Comments go first, so each prelude and declaration starts with its own text.
  let mut text = String::with_capacity(source.len());
  let (bytes, mut copied, mut pos) = (source.as_bytes(), 0, 0);
  while pos < bytes.len() {
    match bytes[pos] {
      quote @ (b'"' | b'\'') => {
        pos += 1;
        while pos < bytes.len() && bytes[pos] != quote {
          pos += if bytes[pos] == b'\\' { 2 } else { 1 };
        }
        pos += 1;
      }
      // `/*` in a `url()` without quotes is part of the URL.
      b'('
        if pos >= 3
          && bytes[pos - 3..pos].eq_ignore_ascii_case(b"url")
          && !source[pos + 1..].trim_start().starts_with(['"', '\'']) =>
      {
        pos = source[pos..].find(')').map_or(bytes.len(), |end| pos + end);
      }
      b'/' if bytes.get(pos + 1) == Some(&b'*') => {
        text.push_str(&source[copied..pos]);
        pos = source[pos + 2..]
          .find("*/")
          .map_or(bytes.len(), |end| pos + end + 4);
        copied = pos;
        if text.ends_with(ident) && source[pos..].starts_with(|c| ident(c) || c == '(') {
          text.push(' ');
        }
      }
      _ => pos += 1,
    }
  }
  text.push_str(&source[copied..]);
  let source = text.as_str();
  let scoped = |name: &str| format!("_{name}_{hash}");
  let mut names: Vec<(String, Vec<Composed>)> = Vec::new();
  let add = |names: &mut Vec<(String, Vec<Composed>)>, name: &str| {
    if !names.iter().any(|(local, _)| local == name) {
      names.push((name.to_owned(), vec![Composed::Name(scoped(name))]));
    }
  };
  // Keyframes names first, so `animation` before `@keyframes` finds them.
  let mut keyframes = Vec::new();
  for (at, _) in source.match_indices("keyframes") {
    if source[..at].ends_with('@') || source[..at].ends_with("@-webkit-") {
      let rest = source[at + 9..].trim_start();
      let name = &rest[..word(rest)];
      if !name.is_empty() {
        keyframes.push(name.to_owned());
      }
    }
  }
  // Kinds of open blocks: true for keyframes, whose inner preludes are no selectors.
  let mut blocks: Vec<bool> = Vec::new();
  let mut classes: Vec<String> = Vec::new();
  let mut result = String::with_capacity(source.len() + source.len() / 4);
  let (bytes, mut start, mut pos, mut depth) = (source.as_bytes(), 0, 0, 0);
  while pos < bytes.len() {
    match bytes[pos] {
      quote @ (b'"' | b'\'') => {
        pos += 1;
        while pos < bytes.len() && bytes[pos] != quote {
          pos += if bytes[pos] == b'\\' { 2 } else { 1 };
        }
      }
      b'(' => depth += 1,
      b')' => depth -= 1,
      b'{' if depth == 0 => {
        let prelude = &source[start..pos];
        let trimmed = prelude.trim_start();
        if blocks.last() == Some(&true) {
          result.push_str(prelude);
          blocks.push(false);
        } else if let Some(rest) = trimmed
          .strip_prefix("@keyframes")
          .or_else(|| trimmed.strip_prefix("@-webkit-keyframes"))
        {
          let name = rest.trim();
          let name = match name
            .strip_prefix(":global(")
            .and_then(|name| name.strip_suffix(')'))
          {
            Some(global) => global.trim().to_owned(),
            None => scoped(
              name
                .strip_prefix(":local(")
                .and_then(|name| name.strip_suffix(')'))
                .unwrap_or(name)
                .trim(),
            ),
          };
          result.push_str(&prelude[..prelude.len() - rest.len()]);
          result.push(' ');
          result.push_str(&name);
          blocks.push(true);
        } else if trimmed.starts_with('@') {
          result.push_str(prelude);
          blocks.push(false);
        } else {
          classes.clear();
          let mut global = false;
          let mut rest = prelude;
          while let Some(c) = rest.chars().next() {
            let lower = rest.get(..8).map(str::to_ascii_lowercase);
            if let Some(kind) = [":global(", ":local("].into_iter().find(|kind| {
              lower
                .as_deref()
                .is_some_and(|lower| lower.starts_with(kind))
            }) {
              // The part in the parentheses keeps or scopes its names, and the wrapper goes away.
              let inner = &rest[kind.len()..];
              let mut level = 1;
              let end = inner
                .char_indices()
                .find(|&(_, c)| {
                  level += i32::from(c == '(') - i32::from(c == ')');
                  level == 0
                })
                .map_or(inner.len(), |(at, _)| at);
              let part = &inner[..end];
              if kind == ":global(" {
                result.push_str(part);
              } else {
                let mut text = String::new();
                let mut part = part;
                while let Some(c) = part.chars().next() {
                  if matches!(c, '.' | '#') && part[1..].starts_with(ident) {
                    let name = &part[1..1 + word(&part[1..])];
                    add(&mut names, name);
                    classes.push(name.to_owned());
                    text.push(c);
                    text.push_str(&scoped(name));
                    part = &part[1 + name.len()..];
                  } else {
                    text.push(c);
                    part = &part[c.len_utf8()..];
                  }
                }
                result.push_str(&text);
              }
              rest = inner.get(end + 1..).unwrap_or("");
              continue;
            }
            if let Some(kind) = [":global", ":local"]
              .into_iter()
              .find(|kind| rest.starts_with(kind) && !rest[kind.len()..].starts_with(ident))
            {
              global = kind == ":global";
              rest = rest[kind.len()..].trim_start();
              continue;
            }
            match c {
              ',' => global = false,
              '[' => {
                let end = rest.find(']').map_or(rest.len(), |at| at + 1);
                result.push_str(&rest[..end]);
                rest = &rest[end..];
                continue;
              }
              '"' | '\'' => {
                let end = rest[1..].find(c).map_or(rest.len(), |at| at + 2);
                result.push_str(&rest[..end]);
                rest = &rest[end..];
                continue;
              }
              '.' | '#' if !global && rest[1..].starts_with(ident) => {
                let name = &rest[1..1 + word(&rest[1..])];
                add(&mut names, name);
                classes.push(name.to_owned());
                result.push(c);
                result.push_str(&scoped(name));
                rest = &rest[1 + name.len()..];
                continue;
              }
              _ => {}
            }
            result.push(c);
            rest = &rest[c.len_utf8()..];
          }
          blocks.push(false);
        }
        result.push('{');
        start = pos + 1;
      }
      b';' | b'}' if depth == 0 => {
        let declaration = &source[start..pos];
        let (property, value) = declaration.split_once(':').unwrap_or((declaration, ""));
        let property = property.trim().to_ascii_lowercase();
        if blocks.last() == Some(&false) && property == "composes" {
          let value = value.trim();
          let (list, from) = match value.rsplit_once(" from ") {
            Some((list, from)) => (list, Some(from.trim().trim_matches(['"', '\'']))),
            None => (value, None),
          };
          for class in &classes {
            let entry = &mut names
              .iter_mut()
              .find(|(local, _)| local == class)
              .unwrap()
              .1;
            for name in list.split_ascii_whitespace() {
              entry.push(match from {
                Some("global") => Composed::Name(name.to_owned()),
                Some(file) => Composed::Imported(file.to_owned(), name.to_owned()),
                None => Composed::Name(scoped(name)),
              });
            }
          }
          // Like postcss-modules, the declaration only adds names: it goes away.
        } else if matches!(property.as_str(), "animation" | "animation-name") {
          let (head, _) = declaration.split_at(declaration.len() - value.len());
          result.push_str(head);
          let mut rest = value;
          while !rest.is_empty() {
            let at = rest.find(ident).unwrap_or(rest.len());
            result.push_str(&rest[..at]);
            rest = &rest[at..];
            let end = word(rest).max(rest.chars().next().map_or(0, char::len_utf8));
            let name = &rest[..end];
            if keyframes.iter().any(|keyframe| keyframe == name) {
              result.push_str(&scoped(name));
            } else {
              result.push_str(name);
            }
            rest = &rest[end..];
          }
        } else {
          result.push_str(declaration);
        }
        if bytes[pos] == b'}' {
          blocks.pop();
          result.push('}');
        } else if property != "composes" {
          result.push(';');
        }
        start = pos + 1;
      }
      _ => {}
    }
    pos += 1;
  }
  result.push_str(&source[start..]);
  // Every name in a composes list must be a class of this file, and adds the classes that this class composes.
  let suffix = format!("_{hash}");
  for index in 0..names.len() {
    let mut at = 1;
    while at < names[index].1.len() {
      if let Composed::Name(name) = &names[index].1[at]
        && let Some(local) = name
          .strip_prefix('_')
          .and_then(|name| name.strip_suffix(&suffix))
      {
        let (_, composed) = names
          .iter()
          .find(|(other, _)| other == local)
          .with_context(|| format!("composes names {local}, which is not a class of this file"))?;
        for composed in composed.clone() {
          if !names[index].1.contains(&composed) {
            names[index].1.push(composed);
          }
        }
      }
      at += 1;
    }
  }
  Ok((result, names))
}
