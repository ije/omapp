use super::{
  Entry, Realm, Shared,
  css::{css, urls},
  report,
  resolve::{in_packages, remote},
};
use anyhow::{Context, Result};
use omapp_runtime::dom::Document;
use oxc_sourcemap::{SourceMap, SourceMapBuilder, Token};
use std::fmt::Write;
use std::{
  collections::HashMap,
  fs,
  path::{Path, PathBuf},
  rc::Rc,
};

// A page, with the groups of scripts that the caller bundles: the realm, the script node that loads the
// chunk, and the entries.
pub(super) struct Page {
  doc: Document,
  groups: Vec<(Realm, usize, Vec<Entry>)>,
}

#[derive(Clone, Copy, Default)]
pub(super) struct Position {
  line: u32,
  column: u32,
}

impl Position {
  fn advance(&mut self, text: &str) {
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
      if matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}') {
        if c == '\r' && chars.as_str().starts_with('\n') {
          chars.next();
        }
        self.line += 1;
        self.column = 0;
      } else {
        self.column += c.len_utf16() as u32;
      }
    }
  }

  pub(super) fn offset(map: SourceMap<'_>, origin: Option<Self>) -> SourceMap<'_> {
    let Some(origin) = origin else { return map };
    let mut parts = map.into_parts();
    // The source is the HTML file. Don't embed a different fragment of it for each script.
    parts.source_contents.clear();
    for token in &mut parts.tokens {
      let line = token.get_src_line();
      *token = Token::new(
        token.get_dst_line(),
        token.get_dst_col(),
        origin.line + line,
        token.get_src_col() + if line == 0 { origin.column } else { 0 },
        token.get_source_id(),
        token.get_name_id(),
      );
    }
    SourceMap::from_parts(parts)
  }
}

pub(super) fn html(path: &Path, shared: &Rc<Shared>) -> Result<Page> {
  let _phase = super::trace::phase(super::trace::CSS);
  let mut positions = HashMap::new();
  let html = fs::read_to_string(path)?;
  let mut doc = if shared.production {
    Document::parse(&html)
  } else {
    let mut position = Position::default();
    let mut last = 0;
    Document::parse_with_scripts(&html, &mut |id, prefix| {
      position.advance(&prefix[last..]);
      last = prefix.len();
      positions.insert(id, position);
    })
  };
  let parent = path.parent().context("Missing HTML directory")?;
  let http = shared.enabled(omapp_runtime::bundle::Feature::HttpImport);
  let mut blocking = Vec::new();
  let classic_entry = |chunk| {
    (
      PathBuf::from(format!("app:///script-{chunk}.js")),
      None,
      None,
    )
  };
  let mut scripts: [Vec<(usize, Entry)>; 2] = Default::default();
  if !in_packages(path) && doc.nodes.iter().any(|node| node.tag == "iframe") {
    shared.webview.set(true);
  }
  // The code of inline event handler attributes, and the attribute names.
  let mut handlers: Vec<String> = Vec::new();
  let mut names = std::collections::BTreeSet::new();
  for index in 0..doc.nodes.len() {
    for (name, code) in &doc.nodes[index].attrs {
      if name.len() > 2
        && name.starts_with("on")
        && name.bytes().all(|byte| byte.is_ascii_lowercase())
      {
        names.insert(name.clone());
        if !handlers.contains(code) {
          handlers.push(code.clone());
        }
      }
    }
    let text = matches!(doc.nodes[index].tag.as_str(), "style" | "script")
      .then(|| doc.text(index))
      .unwrap_or_default();
    let child = doc.nodes.len();
    let node = &mut doc.nodes[index];
    if let Some(style) = node.attrs.get_mut("style") {
      *style = urls(style, parent, shared);
    }
    // A local page in a frame is a page of the build too.
    if node.tag == "iframe"
      && let Some(source) = node.attrs.get_mut("src")
      && let at = source.find(['?', '#']).unwrap_or(source.len())
      && source[..at].ends_with(".html")
      && !source.contains(':')
      && let Ok(target) = shared.local(parent, &source[..at])
    {
      *source = format!("app:///{}{}", shared.page(target)?, &source[at..]);
    }
    let references: &[&str] = match node.tag.as_str() {
      "img" | "audio" | "source" | "track" | "iframe" => &["src"],
      "video" => &["src", "poster"],
      "object" => &["data"],
      "use" => &["href", "xlink:href"],
      "link"
        if node.attrs.get("rel").is_some_and(|rel| {
          rel
            .split_ascii_whitespace()
            .any(|token| token.eq_ignore_ascii_case("icon"))
        }) =>
      {
        &["href"]
      }
      _ => &[],
    };
    for name in references {
      if let Some(source) = node.attrs.get_mut(name)
        && let Some(url) = shared.asset(parent, source)
      {
        // The fragment names an element of an SVG file.
        let fragment = source.find('#').map_or("", |at| &source[at..]);
        *source = url + fragment;
      }
    }
    if matches!(node.tag.as_str(), "img" | "source")
      && let Some(srcset) = node.attrs.get_mut("srcset")
    {
      let mut result = String::with_capacity(srcset.len());
      let mut rest = srcset.as_str();
      while let Some(start) = rest.find(|c: char| !c.is_ascii_whitespace() && c != ',') {
        let candidate = &rest[start..];
        let end = candidate
          .find(|c: char| c.is_ascii_whitespace())
          .unwrap_or(candidate.len());
        let url = candidate[..end].trim_end_matches(',');
        result.push_str(&rest[..start]);
        result.push_str(&shared.asset(parent, url).unwrap_or_else(|| url.into()));
        let descriptors = &candidate[url.len()..];
        let next = if url.len() < end {
          0
        } else {
          descriptors
            .find(',')
            .map_or(descriptors.len(), |comma| comma + 1)
        };
        result.push_str(&descriptors[..next]);
        rest = &descriptors[next..];
      }
      result.push_str(rest);
      *srcset = result;
    }
    let mut sheet = None;
    if node.tag == "style" {
      sheet = Some(css(path, Some(text), &mut Vec::new(), shared)?);
    } else if node.tag == "link"
      && node.attrs.get("rel").is_some_and(|rel| {
        let mut tokens = rel.split_ascii_whitespace();
        tokens
          .clone()
          .any(|token| token.eq_ignore_ascii_case("stylesheet"))
          && !tokens.any(|token| token.eq_ignore_ascii_case("alternate"))
      })
    {
      let href = node.attrs.get("href").context("Stylesheet has no href")?;
      let text = match remote(parent, href, http)? {
        Some((path, text)) => css(&path, Some(text), &mut Vec::new(), shared)?,
        None => {
          let path = shared.local(parent, href)?;
          let text = css(&path, None, &mut Vec::new(), shared)?;
          shared.linked(&path);
          text
        }
      };
      node
        .attrs
        .insert(omapp_runtime::bundle::LINK_SHEET.into(), text);
    } else if node.tag == "link"
      && let Some(href) = node.attrs.get("href")
      && node.attrs.get("rel").is_some_and(|rel| {
        rel
          .split_ascii_whitespace()
          .any(|token| token.eq_ignore_ascii_case("stylesheet"))
      })
      && let Ok(path) = shared.local(parent, href)
    {
      // An alternate sheet loads when a script makes it a stylesheet.
      shared.sheet(&path);
    } else if node.tag == "script" {
      let (classic, preload) = match node
        .attrs
        .get("type")
        .map(|kind| kind.trim().to_ascii_lowercase())
        .as_deref()
      {
        None | Some("" | "text/javascript" | "application/javascript") => (true, false),
        Some("module") => (false, false),
        Some("preload") => (false, true),
        _ => continue,
      };
      let src = if preload {
        node.attrs.remove("src")
      } else {
        node.attrs.get("src").cloned()
      };
      node.children.clear();
      if classic && node.attrs.contains_key("nomodule") {
        continue;
      }
      let deferred =
        src.is_some() && (node.attrs.contains_key("defer") || node.attrs.contains_key("async"));
      let entry = match src {
        Some(src) => match remote(parent, &src, http)? {
          Some((path, source)) => (path, Some(source), None),
          None => (shared.local(parent, &src)?, None, None),
        },
        None => (path.to_owned(), Some(text), positions.remove(&index)),
      };
      if !classic {
        scripts[usize::from(preload)].push((index, entry));
        continue;
      }
      let (file, inline, origin) = entry;
      let external = node.attrs.contains_key("src");
      if external && let Some(&chunk) = shared.page_scripts.borrow().get(&file) {
        let list = if deferred {
          &mut scripts[0]
        } else {
          &mut blocking
        };
        list.push((index, classic_entry(chunk)));
        continue;
      }
      let source = match inline {
        Some(source) => source,
        None => {
          let source =
            fs::read_to_string(&file).with_context(|| format!("Cannot read {}", file.display()))?;
          shared.files.borrow_mut().insert(file.clone());
          source
        }
      };
      // Classic scripts don't go through the module visit, so their marks come from the text.
      if !in_packages(&file)
        && [
          "WebContentsView",
          "<iframe",
          "iframe'",
          "iframe\"",
          "iframe`",
        ]
        .iter()
        .any(|mark| source.contains(mark))
      {
        shared.webview.set(true);
      }
      let allocator = oxc_allocator::Allocator::default();
      let parser = oxc_parser::Parser::new(&allocator, &source, oxc_span::SourceType::script());
      let parsed = if shared.production {
        parser.parse()
      } else {
        parser
          .with_config(oxc_parser::config::TokensParserConfig)
          .parse()
      };
      // In dev, only this script fails when it runs, as in a browser.
      if !parsed.diagnostics.is_empty() {
        let error = report(parsed.diagnostics, &file, &source);
        if shared.production {
          return Err(error);
        }
        eprintln!("omapp: warning: {error:#}");
      }
      // Classic scripts run as written. Map the parser's tokens without printing the code again.
      let map = (!parsed.tokens.is_empty()
        && !parsed.program.comments.iter().any(|comment| {
          comment
            .content_span()
            .source_text(&source)
            .strip_prefix(['#', '@'])
            .is_some_and(|text| text.trim_start().starts_with("sourceMappingURL=data:"))
        }))
      .then(|| {
        let mut builder = SourceMapBuilder::default();
        let name = file.to_string_lossy();
        let id = builder.set_source_and_content(&name, &source);
        let mut position = Position::default();
        let mut last = 0;
        for token in &parsed.tokens {
          let start = token.start() as usize;
          position.advance(&source[last..start]);
          last = start;
          let Position { line, column } = position;
          builder.add_token(line, column, line, column, Some(id), None);
        }
        Position::offset(builder.into_sourcemap(), origin).to_data_url()
      });
      let chunk = shared.classic_script(source, map);
      if external {
        shared.page_scripts.borrow_mut().insert(file, chunk);
      }
      let entry = classic_entry(chunk);
      if deferred {
        scripts[0].push((index, entry));
      } else {
        blocking.push((index, entry));
      }
    }
    if let Some(sheet) = sheet {
      node.children = vec![child];
      let mut text = omapp_runtime::dom::Node::default();
      text.tag = "#text".into();
      text.text = sheet;
      text.parent = Some(index);
      doc.nodes.push(text);
    }
  }
  // Like browsers, a handler attribute is a function with the element, its form owner and the document in its
  // scope. A script that runs before the others sets the handlers of the page HTML.
  if !names.is_empty() {
    let mut source = String::from("(()=>{const h=new Map([");
    for code in handlers {
      let function = format!("function(event){{{code}\n}}");
      let allocator = oxc_allocator::Allocator::default();
      let wrapped = format!("({function})");
      // The body must be one function body, so it can't close the function and add code after it.
      let valid = oxc_parser::Parser::new(&allocator, &wrapped, oxc_span::SourceType::script())
        .parse_expression()
        .is_ok_and(|expression| {
          matches!(
            expression.get_inner_expression(),
            oxc_ast::ast::Expression::FunctionExpression(_)
          )
        });
      if !valid {
        let error = anyhow::anyhow!(
          "Invalid event handler attribute in {}: {code}",
          path.display()
        );
        if shared.production {
          return Err(error);
        }
        eprintln!("omapp: warning: {error:#}");
        continue;
      }
      let _ = write!(
        source,
        "[{},function($omappD,$omappF,$omappE){{with($omappD)with($omappF)with($omappE)return {function}}}],",
        serde_json::to_string(&code)?
      );
    }
    let selector = names
      .iter()
      .map(|name| format!("[{name}]"))
      .collect::<Vec<_>>()
      .join(",");
    let _ = write!(
      source,
      "]);const w=new Set({});for(const e of document.querySelectorAll({}))for(const a of e.attributes){{const f=h.get(a.value);if(!f||!/^on[a-z]+$/.test(a.name))continue;const t=(e.localName==='body'||e.localName==='frameset')&&w.has(a.name)?window:e;t[a.name]=f(document,e.form??{{}},e)}}}})();",
      serde_json::to_string(&[
        "onafterprint",
        "onbeforeprint",
        "onbeforeunload",
        "onblur",
        "onerror",
        "onfocus",
        "onhashchange",
        "onlanguagechange",
        "onload",
        "onmessage",
        "onmessageerror",
        "onoffline",
        "ononline",
        "onpagehide",
        "onpageshow",
        "onpopstate",
        "onrejectionhandled",
        "onresize",
        "onscroll",
        "onstorage",
        "onunhandledrejection",
        "onunload",
      ])?,
      serde_json::to_string(&selector)?
    );
    let parent = doc
      .nodes
      .iter()
      .position(|node| node.tag == "head")
      .unwrap_or(0);
    let index = doc.nodes.len();
    let mut node = omapp_runtime::dom::Node::default();
    node.tag = "script".into();
    node.parent = Some(parent);
    doc.nodes.push(node);
    doc.nodes[parent].children.insert(0, index);
    let chunk = shared.script(source);
    blocking.insert(0, (index, classic_entry(chunk)));
  }
  scripts[0].splice(0..0, blocking);
  if let Some(preload) = shared.preload_import() {
    let parent = doc
      .nodes
      .iter()
      .position(|node| node.tag == "head")
      .unwrap_or(0);
    let index = doc.nodes.len();
    let mut node = omapp_runtime::dom::Node::default();
    node.tag = "script".into();
    node.attrs.insert("type".into(), "preload".into());
    node.parent = Some(parent);
    doc.nodes.push(node);
    doc.nodes[parent].children.insert(0, index);
    scripts[1].insert(
      0,
      (index, (PathBuf::from("omapp:preload"), Some(preload), None)),
    );
  }
  let mut groups = Vec::new();
  for (realm, list) in [Realm::Renderer, Realm::Preload].into_iter().zip(scripts) {
    let Some(&(mut first, _)) = list.first() else {
      continue;
    };
    let mut order = HashMap::new();
    if realm == Realm::Renderer {
      let parent = doc.nodes[first].parent.unwrap_or(0);
      let mut node = omapp_runtime::dom::Node::default();
      node.tag = "script".into();
      node.attrs.insert("type".into(), "module".into());
      node.parent = Some(parent);
      doc.nodes.push(node);
      let at = doc.nodes[parent]
        .children
        .iter()
        .position(|&child| child == first)
        .unwrap_or(0);
      first = doc.nodes.len() - 1;
      doc.nodes[parent].children.insert(at, first);
      let mut pending = vec![0];
      while let Some(id) = pending.pop() {
        if doc.nodes[id].tag == "script" {
          order.insert(id, order.len());
        }
        pending.extend(doc.nodes[id].children.iter().rev());
      }
    }
    let entries = list
      .into_iter()
      .map(|(node, mut entry)| {
        if let Some(name) = entry.0.to_str().filter(|name| name.starts_with("app:///")) {
          entry.0 = PathBuf::from(format!("{name}#{}", order[&node]));
        }
        entry
      })
      .collect();
    groups.push((realm, first, entries));
  }
  Ok(Page { doc, groups })
}

impl Page {
  // Serializes the page, with the script chunk that `bundle` gives each group.
  pub(super) fn finish(
    mut self,
    mut bundle: impl FnMut(Vec<Entry>, Realm) -> Result<usize>,
  ) -> Result<String> {
    for (realm, first, entries) in std::mem::take(&mut self.groups) {
      let chunk = bundle(entries, realm)?;
      self.doc.nodes[first]
        .attrs
        .insert("src".into(), format!("app:///script-{chunk}.js"));
    }
    // The runtime parses this text again, and the parser drops one newline at the start of these elements.
    let starts: Vec<usize> = (0..self.doc.nodes.len())
      .filter(|&id| {
        matches!(
          self.doc.nodes[id].tag.as_str(),
          "pre" | "textarea" | "listing"
        )
      })
      .filter_map(|id| self.doc.nodes[id].children.first().copied())
      .filter(|&child| {
        self.doc.nodes[child].tag == "#text" && self.doc.nodes[child].text.starts_with('\n')
      })
      .collect();
    for child in starts {
      self.doc.nodes[child].text.insert(0, '\n');
    }
    Ok(self.doc.serialize(0))
  }
}
