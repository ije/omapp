use anyhow::{Context, Result, bail, ensure};
use bbtree::unsync::BBTreeMap;
use emit::bundle;
use module::Module;
use omapp_runtime::{
  dom::Document,
  engine::{LightJs, Role, Waker, script_source},
  host::context::JsContext,
};
use oxc_ast::ast::*;
use resolve::{entry_fields, native_specifier, remote_base, resolve_file, tsconfig};
use serde_json::{Value, json};
use std::{
  cell::{Cell, RefCell},
  collections::{BTreeMap, BTreeSet, HashMap, VecDeque},
  fmt::Write,
  fs,
  path::{Path, PathBuf},
  rc::Rc,
};

#[derive(
  Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum Realm {
  Main,
  Preload,
  Renderer,
  Guest,
  GuestPage,
}

struct Builder {
  realm: Realm,
  modules: Vec<Module>,
  lines: Vec<Option<Rc<str>>>,
  ids: BBTreeMap<PathBuf, usize>,
  // The IDs in the order that the build reached them. A build with no cache numbers modules in this order.
  order: Vec<usize>,
  // The modules that `visit()` found and `drain()` builds next.
  queue: VecDeque<(usize, Entry)>,
  graph: Graph,
  requests: Vec<(PathBuf, String, bool, usize)>,
  preload_modules: Option<Vec<usize>>,
  inlined: usize,
  package_roots: BTreeSet<PathBuf>,
  dynamic: BTreeSet<usize>,
  // A value of a `browser` map resolves without the maps.
  browsing: bool,
  shared: Rc<Shared>,
}

enum Output {
  // A sheet that the HTML of a page links, with no file of its own.
  Linked,
  // A page, with its name and its HTML, which is empty while the page builds.
  Page(String, String),
  // A sheet that a script names, with its name and its text.
  Sheet(String, String),
}

#[derive(Default)]
struct Shared {
  root: PathBuf,
  files: Rc<RefCell<BTreeSet<PathBuf>>>,
  // Loaders and the app share a watch list, but each bundle has its own native addons.
  addons: RefCell<BTreeSet<PathBuf>>,
  // Files outside the usual asset extensions explicitly imported with ?url.
  url_assets: RefCell<BTreeSet<PathBuf>>,
  compiling_loaders: bool,
  production: bool,
  // Node scripts and loaders keep their original file paths and function names in both modes.
  optimize: bool,
  meta_env: Value,
  // The pages and the style sheets for `<link>` elements that the build makes, by their file.
  pages: RefCell<BBTreeMap<PathBuf, Output>>,
  // Counts the made-up names of pages and sheets.
  made_up: Cell<usize>,
  manifests: RefCell<BBTreeMap<PathBuf, Rc<Value>>>,
  workers: RefCell<BBTreeMap<(PathBuf, Realm), usize>>,
  classics: RefCell<BBTreeMap<PathBuf, usize>>,
  // The chunks of the classic scripts that pages name with `src`.
  page_scripts: RefCell<BBTreeMap<PathBuf, usize>>,
  scripts: RefCell<Vec<String>>,
  preload_entries: RefCell<VecDeque<(usize, Vec<Entry>)>>,
  module_chunks: RefCell<HashMap<u64, usize>>,
  cache: Option<Rc<Cache>>,
  features: omapp_runtime::bundle::Features,
  aliases: Option<(PathBuf, Vec<String>)>,
  preload: Option<PathBuf>,
  loaders: Option<Rc<Loaders>>,
  process_entries: RefCell<BTreeSet<PathBuf>>,
  names: RefCell<HashMap<String, PathBuf>>,
  tsconfigs: RefCell<HashMap<PathBuf, Option<Rc<TsConfig>>>>,
  browsers: RefCell<HashMap<PathBuf, resolve::Browser>>,
  webview: Cell<bool>,
  source_maps: bool,
  // The source maps of the scripts of a production build, by file name.
  maps: RefCell<BBTreeMap<String, String>>,
  // The resolutions of a build without a cache.
  resolutions: RefCell<HashMap<ResolutionKey, Resolved>>,
  threads: usize,
  // The platform of a cross build. Native addons must be prebuilt for it.
  cross: Option<crate::build_target::BuildTarget>,
  // The classes that Tailwind found in the source files, by the sources of the stylesheet.
  scans: RefCell<HashMap<tailwind::Sources, Rc<tailwind::Scan>>>,
}

struct TsConfig {
  base: PathBuf,
  paths: serde_json::Map<String, Value>,
  transform: Transform,
}

// The tsconfig.json options that change the code of a module.
#[derive(Clone, Default, PartialEq, Hash, serde::Serialize, serde::Deserialize)]
struct Transform {
  classic: bool,
  factory: Option<String>,
  fragment: Option<String>,
  import_source: Option<String>,
  legacy_decorators: bool,
  decorator_metadata: bool,
  assign_fields: bool,
}

struct Loaders {
  modules: Vec<(String, String)>,
  files: BBTreeMap<String, String>,
  engine: JsContext,
  woken: std::sync::mpsc::Receiver<()>,
}

impl Shared {
  // Keeps the map of a bundle that `script_source()` wraps.
  fn keep_map(&self, name: String, map: Option<String>) {
    if let Some(map) = map.and_then(|map| serde_json::from_str::<Value>(&map).ok()) {
      let mut map = map;
      let rows = script_source(&BBTreeMap::new(), true).matches('\n').count() - 1;
      map["mappings"] = format!(
        "{}{}",
        ";".repeat(rows),
        map["mappings"].as_str().unwrap_or_default()
      )
      .into();
      self.maps.borrow_mut().insert(name, map.to_string());
    }
  }

  // The code of a page that gives the exports of the package preload to the page.
  fn preload_import(&self) -> Option<String> {
    let preload = self.preload.as_ref()?;
    Some(format!(
      "import * as api from {};globalThis.__omappPublishPreload(api);",
      json!(preload)
    ))
  }

  fn resolutions(&self) -> &RefCell<HashMap<ResolutionKey, Resolved>> {
    self
      .cache
      .as_ref()
      .map_or(&self.resolutions, |cache| &cache.resolutions)
  }

  fn resolution(&self, key: &ResolutionKey) -> Option<Resolved> {
    self.resolutions().borrow().get(key).cloned()
  }

  fn remember(&self, key: ResolutionKey, resolved: Resolved) {
    self.resolutions().borrow_mut().insert(key, resolved);
  }

  fn take_graph(&self, key: &(Realm, PathBuf)) -> Graph {
    let Some(cache) = &self.cache else {
      return Graph::default();
    };
    if let Some(graph) = cache.graphs.borrow_mut().remove(key) {
      return graph;
    }
    let file = cache.file(key);
    let graph = file
      .as_ref()
      .and_then(|file| fs::read(file).ok())
      .and_then(|bytes| serde_json::from_slice(&bytes).ok());
    // The sweep removes the graphs that builds used least recently.
    if graph.is_some()
      && let Some(file) = file
      && let Ok(file) = fs::File::options().write(true).open(file)
    {
      let _ = file.set_modified(std::time::SystemTime::now());
    }
    graph.unwrap_or_default()
  }

  // Keeps the graph for the next build. `Cache::flush` writes it to the disk later, off the path of the build.
  fn store_graph(&self, key: (Realm, PathBuf), mut graph: Graph) {
    let Some(cache) = &self.cache else {
      return;
    };
    if std::mem::take(&mut graph.changed)
      && let Some(file) = cache.file(&key)
    {
      cache.dirty.borrow_mut().insert(key.clone(), file);
    }
    cache.graphs.borrow_mut().insert(key, graph);
  }

  // The metadata of a package.json, read once per build.
  fn manifest(&self, file: &Path) -> Result<Rc<Value>> {
    if let Some(metadata) = self.manifests.borrow().get(file) {
      return Ok(metadata.clone());
    }
    self.files.borrow_mut().insert(file.to_owned());
    let metadata = Rc::new(
      serde_json::from_str::<Value>(crate::unmarked(
        &fs::read_to_string(file).with_context(|| format!("Cannot read {}", file.display()))?,
      ))
      .with_context(|| format!("Invalid package metadata in {}", file.display()))?,
    );
    self
      .manifests
      .borrow_mut()
      .insert(file.to_owned(), metadata.clone());
    Ok(metadata)
  }

  // The nearest package above a file that this build read, with its folder.
  fn package_of<'p>(&self, path: &'p Path) -> Option<(&'p Path, Rc<Value>)> {
    let manifests = self.manifests.borrow();
    path
      .ancestors()
      .skip(1)
      .find_map(|root| Some((root, manifests.get(&root.join("package.json"))?.clone())))
  }

  // Adds a script chunk. Returns its index.
  fn script(&self, code: String) -> usize {
    let mut scripts = self.scripts.borrow_mut();
    scripts.push(code);
    scripts.len() - 1
  }

  // The script chunk of a worker or a script file, built once per realm.
  fn chunk(self: &Rc<Self>, path: PathBuf, realm: Realm) -> Result<usize> {
    let key = (path, realm);
    if let Some(index) = self.workers.borrow().get(&key).copied() {
      return Ok(index);
    }
    // Reserve the index first: the chunk can reach itself again.
    let index = self.script(String::new());
    self.workers.borrow_mut().insert(key.clone(), index);
    let entries = vec![(key.0, None, None)];
    if realm == Realm::Preload {
      self
        .preload_entries
        .borrow_mut()
        .push_back((index, entries));
      return Ok(index);
    }
    let (app, map) = bundle(entries, realm, self.clone(), None)?;
    self.keep_map(format!("script-{index}.js"), map);
    let code = script_source(&BBTreeMap::from([("app.js".into(), app)]), true);
    self.scripts.borrow_mut()[index] = match realm {
      Realm::Guest => format!("/*omapp:preload*/{code}"),
      Realm::GuestPage => format!("/*omapp:pageScript*/{code}"),
      _ => code,
    };
    Ok(index)
  }

  // The script chunk of a file that `importScripts()` runs as a classic script, built once.
  fn classic(&self, path: &Path) -> Result<usize> {
    if let Some(&index) = self.classics.borrow().get(path) {
      return Ok(index);
    }
    self.files.borrow_mut().insert(path.to_owned());
    let source =
      fs::read_to_string(path).with_context(|| format!("Cannot read {}", path.display()))?;
    let transform = match self.tsconfig(path.parent().unwrap_or(Path::new(".")))? {
      Some(config) => config.transform.clone(),
      None => Transform::default(),
    };
    let allocator = oxc_allocator::Allocator::default();
    let source_type = oxc_span::SourceType::from_path(path)
      .unwrap_or_default()
      .with_module(false);
    let (mut program, _, _) = visit::prepare(
      &allocator,
      &source,
      source_type,
      path,
      &transform,
      false,
      self.production,
    )?;
    let minify = self.optimize;
    let scoping = minify.then(|| {
      oxc_minifier::Minifier::new(oxc_minifier::MinifierOptions::default())
        .minify(&allocator, &mut program)
        .scoping
    });
    let output = oxc_codegen::Codegen::new()
      .with_options(oxc_codegen::CodegenOptions {
        minify,
        ascii_only: true,
        source_map_path: (!self.production).then(|| path.to_owned()),
        comments: if minify {
          oxc_codegen::CommentOptions::disabled()
        } else {
          oxc_codegen::CommentOptions::default()
        },
        ..oxc_codegen::CodegenOptions::default()
      })
      .with_scoping(scoping.flatten())
      .build(&program);
    let index = self.classic_script(output.code, output.map.map(|map| map.to_data_url()));
    self.classics.borrow_mut().insert(path.to_owned(), index);
    Ok(index)
  }

  fn classic_script(&self, mut code: String, map: Option<String>) -> usize {
    if let Some(map) = map {
      code.push_str("\n//# sourceMappingURL=");
      code.push_str(&map);
    }
    self.script(code)
  }

  // The source of a bundled page, with its scripts bundled.
  fn html(self: &Rc<Self>, path: &Path) -> Result<String> {
    html::html(path, self)?.finish(|entries, realm| {
      if realm == Realm::Preload {
        let index = self.script(String::new());
        self
          .preload_entries
          .borrow_mut()
          .push_back((index, entries));
        return Ok(index);
      }
      let (app, map) = bundle(entries, realm, self.clone(), None)?;
      let index = self.script(script_source(
        &BBTreeMap::from([("app.js".into(), app)]),
        true,
      ));
      self.keep_map(format!("script-{index}.js"), map);
      Ok(index)
    })
  }

  // The path of a page or a style sheet in `app:///` URLs: its app path, so that relative URLs and
  // `location.pathname` work, or a made-up name when the app path can't be a URL path.
  fn app_url(&self, path: &Path, fallback: &str, extension: &str) -> String {
    path
      .strip_prefix(&self.root)
      .ok()
      .and_then(|path| path.to_str())
      .map(|path| path.replace('\\', "/"))
      .filter(|path| {
        path
          .bytes()
          .all(|byte| byte.is_ascii_alphanumeric() || b"._-/".contains(&byte))
          && !path.split('/').any(|part| part.is_empty() || part == "..")
      })
      // `~` can't be in an app path above, so this name is unique.
      .unwrap_or_else(|| {
        let count = self.made_up.get();
        self.made_up.set(count + 1);
        format!("{fallback}{count}.{extension}")
      })
  }

  // The classes and the variables in the source files of a Tailwind stylesheet. `omapp dev` watches the files.
  fn scan(&self, sources: &tailwind::Sources) -> Rc<tailwind::Scan> {
    if let Some(scan) = self.scans.borrow().get(sources) {
      return scan.clone();
    }
    let mut found: [rustc_hash::FxHashSet<&str>; 2] = Default::default();
    let mut read = Vec::new();
    for path in tailwind::files(&self.root, sources) {
      if path.ends_with("*") {
        self.files.borrow_mut().insert(path);
        continue;
      }
      let stamp = fs::metadata(&path)
        .ok()
        .and_then(|file| Some((file.modified().ok()?, file.len())));
      let cache = self.cache.as_ref().zip(stamp);
      let cached = cache.and_then(|(cache, stamp)| {
        let words = cache.words.borrow();
        let (time, size, words) = words.get(&path)?;
        ((*time, *size) == stamp).then(|| words.clone())
      });
      let words = cached.unwrap_or_else(|| {
        let words = tailwind::words(&path);
        if let Some((cache, (time, size))) = cache {
          let entry = (time, size, words.clone());
          cache.words.borrow_mut().insert(path.clone(), entry);
        }
        words
      });
      read.push(words);
      self.files.borrow_mut().insert(path);
    }
    let mut scan = tailwind::Scan::default();
    for words in &read {
      for (found, list) in found.iter_mut().zip([&words.0, &words.1]) {
        found.extend(list.iter().map(|word| &**word));
      }
    }
    let [classes, vars] = found.map(|found| found.into_iter().map(Box::from).collect());
    (scan.classes, scan.vars) = (classes, vars);
    let scan = Rc::new(scan);
    self
      .scans
      .borrow_mut()
      .insert(sources.clone(), scan.clone());
    scan
  }

  // The URL of a style sheet that a `<link>` can load at runtime. Its file in the bundle is `sheet-` and its
  // URL path. A sheet that fails to compile stays out of the bundle, with a warning.
  fn sheet(&self, path: &Path) -> Option<String> {
    if let Some(Output::Sheet(name, _)) = self.pages.borrow().get(path) {
      return Some(format!("app:///{}", &name["sheet-".len()..]));
    }
    let text = match css::css(path, None, &mut Vec::new(), self) {
      Ok(text) => text,
      Err(error) => {
        eprintln!(
          "omapp: warning: {} is not bundled as a style sheet: {error:#}",
          path.display()
        );
        return None;
      }
    };
    let url = self.app_url(path, "sheet~", "css");
    self
      .pages
      .borrow_mut()
      .insert(path.to_owned(), Output::Sheet(format!("sheet-{url}"), text));
    Some(format!("app:///{url}"))
  }

  // A sheet that the HTML of a page links is in that page, and the runtime gives it to a link that a script sets
  // back to its URL. It gets a file of its own only when a script names it, for the pages that don't link it.
  fn linked(&self, path: &Path) {
    self
      .pages
      .borrow_mut()
      .entry(path.to_owned())
      .or_insert(Output::Linked);
  }

  // The name of a bundled page.
  fn page(self: &Rc<Self>, target: PathBuf) -> Result<String> {
    let known = match self.pages.borrow().get(&target) {
      Some(Output::Page(name, _)) => Some(name.clone()),
      _ => None,
    };
    Ok(match known {
      Some(name) => name,
      None => {
        self.files.borrow_mut().insert(target.clone());
        // Reserve the name first: the page's own workers can resolve the page again.
        // Keep the app path, so `location.pathname` is what routers expect.
        let name = self.app_url(&target, "page~", "html");
        self
          .pages
          .borrow_mut()
          .insert(target.clone(), Output::Page(name.clone(), String::new()));
        let source = self.html(&target)?;
        self
          .pages
          .borrow_mut()
          .insert(target, Output::Page(name.clone(), source));
        name
      }
    })
  }

  // File names must be unique: they key `require.cache`, `import.meta.url` and `__filename`.
  fn app_name(&self, path: &Path) -> Result<PathBuf> {
    let relative = app_relative(&self.root, path);
    let name = relative.to_string_lossy().replace('\\', "/");
    let mut names = self.names.borrow_mut();
    let previous = names.entry(name.clone()).or_insert_with(|| path.to_owned());
    ensure!(
      previous == path,
      "Output name collision at {name}: {} and {}",
      previous.display(),
      path.display()
    );
    Ok(relative)
  }

  fn asset_name(&self, path: &Path) -> Option<String> {
    let extension = path
      .extension()
      .filter(|e| is_asset(e))?
      .to_str()?
      .to_ascii_lowercase();
    Some(self.asset_path(path, &extension))
  }

  fn asset_path(&self, path: &Path, extension: &str) -> String {
    let hash = app_relative(&self.root, path)
      .as_os_str()
      .as_encoded_bytes()
      .iter()
      .map(|&byte| {
        if byte == std::path::MAIN_SEPARATOR as u8 {
          b'/'
        } else {
          byte
        }
      })
      .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)
      });
    format!("assets/{hash:016x}.{extension}")
  }

  fn asset(&self, directory: &Path, reference: &str) -> Option<String> {
    let root = &self.root;
    let reference = reference.trim().trim_matches(['"', '\'']);
    if reference.contains(':') || reference.starts_with('#') {
      return None;
    }
    if let Some(base) = remote_base(directory) {
      return base.join(reference).ok().map(String::from);
    }
    let reference = reference.replace('\\', "/");
    if reference.starts_with("//") {
      return None;
    }
    let file = reference.split(['?', '#']).next()?;
    let (base, file) = file
      .strip_prefix('/')
      .map_or((directory, file), |rest| (root.as_path(), rest));
    let path = base
      .join(file)
      .canonicalize()
      .ok()
      .or_else(|| url_file(base, file))
      .filter(|path| !reference.starts_with('/') || path.starts_with(root))?;
    let name = self.asset_name(&path)?;
    self.files.borrow_mut().insert(path);
    Some(format!("app:///{name}"))
  }

  fn local(&self, directory: &Path, reference: &str) -> Result<PathBuf> {
    let root = &self.root;
    // Treat `\` as `/`. Root-relative and absolute paths must stay inside the app folder.
    let reference = reference.replace('\\', "/");
    let rooted = !matches!(
      Path::new(&reference).components().next(),
      Some(
        std::path::Component::Normal(_)
          | std::path::Component::CurDir
          | std::path::Component::ParentDir
      )
    );
    let (base, file) = reference
      .strip_prefix('/')
      .map_or((directory, reference.as_str()), |rest| {
        (root.as_path(), rest)
      });
    let path = base
      .join(file)
      .canonicalize()
      .or_else(|error| url_file(base, file).ok_or(error))
      .with_context(|| format!("Cannot find {reference} from {}", directory.display()))?;
    ensure!(
      !rooted || path.starts_with(root),
      "{reference} is outside the app folder"
    );
    Ok(path)
  }

  // Adds the pages, script chunks, native addons, assets and package metadata to the output.
  fn finish(
    self: &Rc<Self>,
    files: &mut BBTreeMap<String, String>,
    main: Option<&Path>,
  ) -> Result<()> {
    if !self.preload_entries.borrow().is_empty() {
      let mut groups = Vec::new();
      let (app, map) = bundle(Vec::new(), Realm::Preload, self.clone(), Some(&mut groups))?;
      let code = script_source(&BBTreeMap::from([("app.js".into(), app)]), true);
      let index = if groups.len() == 1 {
        let index = groups[0].0;
        self.scripts.borrow_mut()[index] = code;
        index
      } else {
        let registry = self.script(code);
        let mut scripts = self.scripts.borrow_mut();
        for (index, entries) in groups {
          scripts[index] = format!(
            "(globalThis.__omappPreloadModules??=globalThis.__omappChunk('script-{registry}.js'))({});",
            json!(entries)
          );
        }
        registry
      };
      self.keep_map(format!("script-{index}.js"), map);
    }
    // Source launches keep the scripts of fork(), including those of preloads, in a file for children.
    let processes: Vec<_> = self
      .workers
      .borrow()
      .iter()
      .filter(|((_, realm), _)| *realm == Realm::Main)
      .map(|(_, index)| format!("script-{index}.js"))
      .collect();
    if !processes.is_empty() {
      files.insert("processes.json".into(), json!(processes).to_string());
    }
    for (_, output) in self.pages.take() {
      if let Output::Page(name, source) | Output::Sheet(name, source) = output {
        files.insert(name, source);
      }
    }
    for (index, code) in self.scripts.take().into_iter().enumerate() {
      files.insert(format!("script-{index}.js"), code);
    }
    let sources = &mut *self.files.borrow_mut();
    let mut native = BTreeMap::new();
    let addons = self.addons.take();
    // An addon can load shared libraries from its own folder, so they ship with it.
    let mut libraries: Vec<_> = addons
      .iter()
      .filter_map(|path| fs::read_dir(path.parent()?).ok())
      .flatten()
      .flatten()
      .map(|entry| entry.path())
      .filter(|path| omapp_runtime::bundle::shared_library(path))
      .collect();
    // Libraries in other folders or packages, like the libvips of sharp, are in the `@loader_path`, `@rpath` and
    // `$ORIGIN` paths of the addons and their libraries. They keep their place beside the addon in the app.
    let mut pending: Vec<PathBuf> = addons.iter().chain(&libraries).cloned().collect();
    while let Some(file) = pending.pop() {
      use object::{FileKind, read::macho::FatArch};
      let (Ok(data), Some(folder)) = (fs::read(&file), file.parent()) else {
        continue;
      };
      let slices: Vec<&[u8]> = match FileKind::parse(&*data) {
        Ok(FileKind::MachOFat32) => object::read::macho::MachOFatFile32::parse(&*data)
          .map(|fat| {
            fat
              .arches()
              .iter()
              .filter_map(|arch| arch.data(&*data).ok())
              .collect()
          })
          .unwrap_or_default(),
        Ok(FileKind::MachOFat64) => object::read::macho::MachOFatFile64::parse(&*data)
          .map(|fat| {
            fat
              .arches()
              .iter()
              .filter_map(|arch| arch.data(&*data).ok())
              .collect()
          })
          .unwrap_or_default(),
        _ => vec![&data],
      };
      for slice in slices {
        // The names of the linked libraries, and the folders to find them in.
        let (mut names, mut folders) = (Vec::new(), Vec::new());
        match FileKind::parse(slice) {
          Ok(FileKind::MachO64) => {
            let Ok(macho) = object::read::macho::MachOFile64::<object::Endianness>::parse(slice)
            else {
              continue;
            };
            let endian = macho.endian();
            let Ok(mut commands) = macho.macho_load_commands() else {
              continue;
            };
            while let Ok(Some(command)) = commands.next() {
              use object::read::macho::LoadCommandVariant;
              let (rpath, text) = match command.variant() {
                Ok(LoadCommandVariant::Dylib(dylib)) => {
                  (false, command.string(endian, dylib.dylib.name))
                }
                Ok(LoadCommandVariant::Rpath(rpath)) => (true, command.string(endian, rpath.path)),
                _ => continue,
              };
              let Ok(text) = std::str::from_utf8(text.unwrap_or_default()) else {
                continue;
              };
              match (rpath, text.strip_prefix("@loader_path")) {
                (true, Some(path)) => folders.push(folder.join(path.trim_start_matches('/'))),
                (false, Some(path)) => names.push(folder.join(path.trim_start_matches('/'))),
                (false, None) => names.extend(text.strip_prefix("@rpath/").map(PathBuf::from)),
                _ => {}
              }
            }
          }
          Ok(FileKind::Elf64) => {
            let Ok(elf) = object::read::elf::ElfFile64::<object::Endianness>::parse(slice) else {
              continue;
            };
            let Ok(table) = elf
              .elf_section_table()
              .dynamic_table(elf.endian(), elf.data())
            else {
              continue;
            };
            for entry in &table {
              let Some(text) = table
                .string(entry)
                .ok()
                .and_then(|text| std::str::from_utf8(text).ok())
              else {
                continue;
              };
              match entry.tag {
                object::elf::DT_NEEDED => names.push(PathBuf::from(text)),
                object::elf::DT_RUNPATH | object::elf::DT_RPATH => folders.extend(
                  text
                    .split(':')
                    .filter_map(|path| {
                      path
                        .strip_prefix("$ORIGIN")
                        .or_else(|| path.strip_prefix("${ORIGIN}"))
                    })
                    .map(|path| folder.join(path.trim_start_matches('/'))),
                ),
                _ => {}
              }
            }
          }
          _ => continue,
        }
        for name in names {
          // An absolute name ignores the folders.
          let Some(found) = folders
            .iter()
            .map(|folder| folder.join(&name))
            .chain(name.is_absolute().then(|| name.clone()))
            .find_map(|path| path.canonicalize().ok())
          else {
            continue;
          };
          if omapp_runtime::bundle::shared_library(&found)
            && found
              .components()
              .any(|part| part.as_os_str() == "node_modules")
            && !libraries.contains(&found)
          {
            libraries.push(found.clone());
            pending.push(found);
          }
        }
      }
    }
    for path in addons.iter().chain(&libraries) {
      let name = native_specifier(path)?;
      if let Some(previous) = native.insert(name.clone(), path.clone()) {
        ensure!(
          previous == *path,
          "Native addon output collision at {name}: {} and {}",
          previous.display(),
          path.display()
        );
      }
    }
    if !native.is_empty() {
      files.insert("native.json".into(), serde_json::to_string(&native)?);
    }
    // Like Vite, the files of the `public` folder of the app are at the root of `app:///`, as they are.
    let public = self
      .root
      .ancestors()
      .find(|folder| folder.join("package.json").is_file())
      .unwrap_or(&self.root)
      .join("public");
    let mut assets = std::collections::BTreeMap::new();
    let explicit = self.url_assets.take();
    for path in sources.iter().filter(|path| !path.starts_with(&public)) {
      let name = self.asset_name(path).or_else(|| {
        explicit
          .contains(path)
          .then(|| self.asset_path(path, "bin"))
      });
      if let Some(name) = name
        && let Some(previous) = assets.insert(name.clone(), path.clone())
      {
        bail!(
          "Asset output collision at {name}: {} and {}",
          previous.display(),
          path.display()
        );
      }
    }
    let mut pending = vec![public.clone()];
    while let Some(folder) = pending.pop() {
      let Ok(entries) = fs::read_dir(&folder) else {
        continue;
      };
      sources.insert(folder.join("*"));
      for entry in entries.flatten() {
        let path = entry.path();
        if entry.file_name().to_string_lossy().starts_with('.') {
          continue;
        }
        if path.is_dir() {
          pending.push(path);
          continue;
        }
        let name = path
          .strip_prefix(&public)?
          .to_string_lossy()
          .replace('\\', "/");
        ensure!(
          !files.contains_key(&name) && !assets.contains_key(&name),
          "public/{name} has the name of a file of the build"
        );
        sources.insert(path.clone());
        assets.insert(name, path);
      }
    }
    if !assets.is_empty() {
      files.insert("assets.json".into(), serde_json::to_string(&assets)?);
    }
    if let Some(root) = main {
      let mut package = json!({});
      for directory in root.ancestors() {
        let path = directory.join("package.json");
        if !path.try_exists()? {
          continue;
        }
        let source =
          fs::read_to_string(&path).with_context(|| format!("Cannot read {}", path.display()))?;
        package = serde_json::from_str(crate::unmarked(&source))
          .with_context(|| format!("Invalid package metadata in {}", path.display()))?;
        ensure!(
          package.is_object(),
          "Expected an object in {}",
          path.display()
        );
        sources.insert(path);
        break;
      }
      if package.get("name").is_none() {
        let path = root.join("index.html");
        if path.try_exists()? {
          let source =
            fs::read_to_string(&path).with_context(|| format!("Cannot read {}", path.display()))?;
          if let Some(title) = Document::parse(&source)
            .title()
            .filter(|title| !title.is_empty())
          {
            for key in ["name", "productName"] {
              if package.get(key).is_none() {
                let mut candidate = package.clone();
                candidate[key] = title.as_str().into();
                if omapp_runtime::bundle::Package::parse(Some(&candidate.to_string())).is_ok() {
                  package = candidate;
                  break;
                }
              }
            }
          }
          sources.insert(path);
        }
      }
      let source = package.to_string();
      let omapp_runtime::bundle::Package {
        name,
        product_name,
        version,
        identifier,
        ..
      } = omapp_runtime::bundle::Package::parse(Some(&source))?;
      let mut metadata =
        json!({"name":name,"productName":product_name,"version":version,"identifier":identifier});
      if package["type"] == "rust" {
        metadata["type"] = "rust".into();
      }
      if let Some(features) = package.get("features") {
        metadata["features"] = features.clone();
      }
      if self.webview.get() {
        metadata["webview"] = true.into();
      }
      files.insert("package.json".into(), metadata.to_string());
    }
    Ok(())
  }

  fn enabled(&self, feature: omapp_runtime::bundle::Feature) -> bool {
    self.features.has(feature)
  }

  // Unlike Node, bare `imports` keys apply to all modules, including dependencies.
  fn aliased(&self, specifier: &str) -> bool {
    !specifier.starts_with(['.', '/', '#'])
      && self.aliases.as_ref().is_some_and(|(_, keys)| {
        keys.iter().any(|key| match key.split_once('*') {
          Some((prefix, suffix)) => {
            specifier.len() >= prefix.len() + suffix.len()
              && specifier.starts_with(prefix)
              && specifier.ends_with(suffix)
          }
          None => key == specifier,
        })
      })
  }

  // Like TypeScript, only the nearest tsconfig.json counts, even when it has no paths.
  fn tsconfig(&self, directory: &Path) -> Result<Option<Rc<TsConfig>>> {
    if let Some(found) = self.tsconfigs.borrow().get(directory) {
      return Ok(found.clone());
    }
    let file = directory.join("tsconfig.json");
    let found = if file.is_file() {
      let mut read = Vec::new();
      let result = tsconfig(&file, 0, &mut read);
      // Watch the whole `extends` chain, also when it has no `paths` or is invalid.
      for file in &mut read {
        if let Ok(path) = file.canonicalize() {
          *file = path;
        }
      }
      if let Some(cache) = &self.cache {
        cache.tsconfigs.borrow_mut().extend(read.iter().cloned());
      }
      self.files.borrow_mut().extend(read);
      let (paths, base, options) = result.unwrap_or_else(|error| {
        eprintln!("omapp: warning: {error:#}");
        Default::default()
      });
      let text = |key: &str| options.get(key).and_then(Value::as_str).map(str::to_owned);
      let flag = |key: &str| options.get(key).and_then(Value::as_bool);
      // Like esbuild, without `useDefineForClassFields` a target before ES2022 assigns class fields.
      let target = text("target").unwrap_or_default().to_ascii_lowercase();
      let (directory, mut paths) =
        paths.unwrap_or_else(|| (directory.to_owned(), Default::default()));
      // Like TypeScript and esbuild, a bare name can be a file under `baseUrl`.
      if base.is_some()
        && let Value::Array(targets) = paths.entry("*").or_insert_with(|| json!([]))
      {
        targets.push("*".into());
      }
      Some(Rc::new(TsConfig {
        base: base.unwrap_or(directory),
        paths,
        transform: Transform {
          classic: text("jsx").as_deref() == Some("react"),
          factory: text("jsxFactory"),
          fragment: text("jsxFragmentFactory"),
          import_source: text("jsxImportSource"),
          legacy_decorators: flag("experimentalDecorators") == Some(true),
          decorator_metadata: flag("emitDecoratorMetadata") == Some(true),
          assign_fields: flag("useDefineForClassFields").map_or_else(
            || {
              matches!(
                target.as_str(),
                "es3"
                  | "es5"
                  | "es6"
                  | "es2015"
                  | "es2016"
                  | "es2017"
                  | "es2018"
                  | "es2019"
                  | "es2020"
                  | "es2021"
              )
            },
            |define| !define,
          ),
        },
      }))
    } else {
      match directory.parent() {
        Some(parent) => self.tsconfig(parent)?,
        None => None,
      }
    };
    self
      .tsconfigs
      .borrow_mut()
      .insert(directory.to_owned(), found.clone());
    Ok(found)
  }
}

thread_local! {
  // The threads of the builds of this thread. Tests set 1 to compare with a build on many threads.
  static THREADS: Cell<usize> = Cell::new(
    std::thread::available_parallelism().map_or(1, std::num::NonZero::get)
  );
}

// The results of `work` for each item, in order, on up to `threads` threads.
fn parallel<T: Send>(items: &[usize], threads: usize, work: impl Fn(usize) -> T + Sync) -> Vec<T> {
  let threads = threads.min(items.len() / 8).max(1);
  if threads == 1 {
    return items.iter().map(|&item| work(item)).collect();
  }
  let next = std::sync::atomic::AtomicUsize::new(0);
  let mut results: Vec<(usize, T)> = std::thread::scope(|scope| {
    let handles: Vec<_> = (0..threads)
      .map(|_| {
        // Oxc recurses once for each level of nesting in the code.
        std::thread::Builder::new()
          .stack_size(64 << 20)
          .spawn_scoped(scope, || {
            let mut done = Vec::new();
            loop {
              let at = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
              let Some(&item) = items.get(at) else {
                break done;
              };
              done.push((at, work(item)));
            }
          })
          .expect("Cannot start a build thread")
      })
      .collect();
    handles
      .into_iter()
      .flat_map(|handle| {
        handle
          .join()
          .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
      })
      .collect()
  });
  results.sort_unstable_by_key(|(at, _)| *at);
  results.into_iter().map(|(_, result)| result).collect()
}

// Never reuse module IDs: cached code embeds them in `$omappImport(N)` and `$omappN<id>`.
#[derive(Default)]
pub struct Cache {
  pub dev_maps: Option<tempfile::NamedTempFile>,
  map_offsets: RefCell<HashMap<u64, u64>>,
  production: Cell<bool>,
  graphs: RefCell<HashMap<(Realm, PathBuf), Graph>>,
  loaders: RefCell<Option<Rc<Loaders>>>,
  features: Cell<omapp_runtime::bundle::Features>,
  env: RefCell<Value>,
  pub resolutions: RefCell<HashMap<ResolutionKey, Resolved>>,
  // Cached resolutions skip the tsconfig lookup, so each build watches the configs found before.
  pub tsconfigs: RefCell<BTreeSet<PathBuf>>,
  // With `persist`, graphs also live in files of this folder, with a hash of the build options in their names.
  persist: Cell<bool>,
  disk: RefCell<Option<(PathBuf, u64)>>,
  // The graphs to write at the next flush, with their files.
  dirty: RefCell<HashMap<(Realm, PathBuf), PathBuf>>,
  // The words that Tailwind found in each source file, with the time and the size of the file.
  words: RefCell<HashMap<PathBuf, (std::time::SystemTime, u64, tailwind::Words)>>,
}

impl Drop for Cache {
  fn drop(&mut self) {
    self.flush();
  }
}

impl Cache {
  // A cache that keeps the modules of the app on disk, for the next build.
  pub fn persistent() -> Self {
    let cache = Self::default();
    cache.persist.set(true);
    cache
  }

  /// Writes the graphs that changed since the last flush to the disk cache.
  pub fn flush(&self) {
    let dirty = std::mem::take(&mut *self.dirty.borrow_mut());
    let graphs = self.graphs.borrow();
    let mut written = BTreeSet::new();
    for (key, file) in dirty {
      let Some(bytes) = graphs
        .get(&key)
        .and_then(|graph| serde_json::to_vec(graph).ok())
      else {
        continue;
      };
      let folder = file.parent().unwrap();
      // Write a new file and rename it, so a build at the same time reads a whole graph or none.
      let temporary = file.with_extension(format!("{}.tmp", std::process::id()));
      if fs::create_dir_all(folder).is_ok()
        && fs::write(&temporary, &bytes).is_ok()
        && fs::rename(&temporary, &file).is_err()
      {
        let _ = fs::remove_file(&temporary);
      }
      written.insert(file);
    }
    let folders: BTreeSet<_> = written.iter().filter_map(|file| file.parent()).collect();
    // The sweep removes the graphs that builds used least recently.
    for folder in folders {
      let mut files: Vec<_> = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
          let metadata = entry.metadata().ok()?;
          Some((metadata.modified().ok()?, metadata.len(), entry.path()))
        })
        .collect();
      let mut total: u64 = files.iter().map(|(_, size, _)| size).sum();
      files.sort();
      for (_, size, path) in files {
        if total <= DISK_CACHE_LIMIT {
          break;
        }
        if !written.contains(&path) && fs::remove_file(&path).is_ok() {
          total -= size;
        }
      }
    }
  }

  fn file(&self, key: &(Realm, PathBuf)) -> Option<PathBuf> {
    let (folder, salt) = self.disk.borrow().clone()?;
    let hash = hash_of(&(salt, key));
    Some(folder.join(format!("{hash:016x}.json")))
  }
}

// The disk cache keeps at most this many bytes. A build that adds to it removes the least recently used graphs.
const DISK_CACHE_LIMIT: u64 = 512 << 20;

// The file of a relative URL, which can have percent escapes, a query and a fragment.
fn url_file(folder: &Path, reference: &str) -> Option<PathBuf> {
  url::Url::from_directory_path(folder)
    .ok()?
    .join(reference)
    .ok()?
    .to_file_path()
    .ok()?
    .canonicalize()
    .ok()
}

fn hash_of(value: &impl std::hash::Hash) -> u64 {
  use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher};
  BuildHasherDefault::<DefaultHasher>::default().hash_one(value)
}

type Resolved = (PathBuf, Option<PathBuf>, Option<PathBuf>);
// The realm, the folder, the specifier, `require()`, and a resolution without the `browser` maps.
type ResolutionKey = (Realm, PathBuf, String, bool, bool);
type Entry = (PathBuf, Option<String>, Option<html::Position>);

#[derive(Default, serde::Serialize, serde::Deserialize)]
struct Graph {
  ids: HashMap<PathBuf, usize>,
  modules: HashMap<usize, Cached>,
  #[serde(skip)]
  changed: bool,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct Cached {
  // The hash of the file content.
  hash: u64,
  transform: Transform,
  webview: bool,
  compiled: Compiled,
  requests: Vec<(PathBuf, String, bool, usize)>,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
enum Compiled {
  Line(Rc<str>, Option<Rc<DevMap>>),
  Module(Rc<Module>),
}

#[derive(serde::Serialize, serde::Deserialize)]
struct DevMap {
  data: String,
  own_source: bool,
}

fn identifier(name: &str) -> bool {
  name.starts_with(|c: char| c.is_alphabetic() || c == '_' || c == '$')
    && name
      .chars()
      .all(|c| c.is_alphanumeric() || c == '_' || c == '$')
}

// The module of an import attribute type: `text` loads the file like `?raw`, `css` gives a constructed sheet, and
// `json` reads any file as JSON. An HTML text import is the text of its bundled page already.
fn attributed(specifier: &str, kind: Option<&str>) -> String {
  match kind {
    Some("text") if !specifier.ends_with(".html") => format!("{specifier}?raw"),
    Some("css") => format!("{specifier}?sheet"),
    Some("json") if !specifier.ends_with(".json") => format!("{specifier}?json"),
    _ => specifier.to_owned(),
  }
}

fn property<'e, 'a>(object: Option<&'e Expression<'a>>, name: &str) -> Option<&'e Expression<'a>> {
  let Expression::ObjectExpression(object) = object? else {
    return None;
  };
  object
    .properties
    .iter()
    .find_map(|property| match property {
      ObjectPropertyKind::ObjectProperty(property)
        if property.key.is_specific_static_name(name) =>
      {
        Some(&property.value)
      }
      _ => None,
    })
}

impl Builder {
  // The graph cache keeps the map across launches. Only the running CLI knows its offset.
  fn dev_line(&self, line: &Rc<str>, map: Option<&DevMap>) -> Result<Rc<str>> {
    use std::io::{Seek, Write};
    let Some(map) = map else {
      return Ok(line.clone());
    };
    let cache = self
      .shared
      .cache
      .as_ref()
      .context("Missing development cache")?;
    let mut file = cache
      .dev_maps
      .as_ref()
      .context("Missing map file")?
      .as_file();
    let kind = if map.own_source { "own:" } else { "" };
    let map = &map.data;
    let mut offsets = cache.map_offsets.borrow_mut();
    let offset = match offsets.entry(hash_of(&map)) {
      std::collections::hash_map::Entry::Occupied(entry) => *entry.get(),
      std::collections::hash_map::Entry::Vacant(entry) => {
        let offset = file.stream_position()?;
        file.write_all(map.as_bytes())?;
        *entry.insert(offset)
      }
    };
    let body = line
      .strip_suffix("});\n")
      .context("Invalid module definition")?;
    Ok(
      format!(
        "{body},\"map\":\"omapp-map:{kind}{offset}:{}\"}});\n",
        map.len()
      )
      .into(),
    )
  }

  fn script_chunk(&mut self, path: PathBuf) -> Result<usize> {
    let realm = if self.realm == Realm::Renderer {
      Realm::Renderer
    } else {
      Realm::Main
    };
    self.shared.chunk(path, realm)
  }

  fn url_of(&mut self, path: &Path) -> Result<Option<String>> {
    if matches!(
      path.extension().and_then(|e| e.to_str()),
      Some("js" | "mjs" | "cjs" | "ts")
    ) {
      let index = self.script_chunk(path.to_owned())?;
      return Ok(Some(format!("app:///script-{index}.js")));
    }
    if path.extension().is_some_and(|extension| extension == "css") {
      return Ok(self.shared.sheet(path));
    }
    let name = match self.shared.asset_name(path) {
      Some(name) => name,
      None if path.is_file() => {
        self.shared.url_assets.borrow_mut().insert(path.to_owned());
        self.shared.asset_path(path, "bin")
      }
      None => return Ok(None),
    };
    self.shared.files.borrow_mut().insert(path.to_owned());
    Ok(Some(format!("app:///{name}")))
  }

  fn id(&mut self, key: PathBuf) -> usize {
    let next = self.graph.ids.len();
    let id = *self.graph.ids.entry(key.clone()).or_insert_with(|| {
      self.graph.changed = true;
      next
    });
    if self.ids.insert(key, id).is_none() {
      self.order.push(id);
    }
    if let Some(members) = &mut self.preload_modules {
      members.push(id);
    }
    if self.lines.len() <= id {
      self.lines.resize(id + 1, None);
      self.modules.resize_with(id + 1, Module::default);
    }
    id
  }

  fn define(&mut self, id: usize, module: Module) {
    if self.shared.optimize {
      self.modules[id] = module;
    } else {
      let guest = matches!(self.realm, Realm::Guest | Realm::GuestPage);
      self.lines[id] = Some(module.line(id, guest).into());
    }
  }

  fn resolve(&mut self, base: &Path, specifier: &str, require: bool) -> Result<usize> {
    let (path, inline) = self.locate(base, specifier, require)?;
    self.visit((path, inline, None))
  }

  fn runtime_path(&self, path: &Path) -> Result<String> {
    if !self.shared.optimize {
      return Ok(
        std::path::absolute(path)
          .unwrap_or_else(|_| path.to_owned())
          .to_string_lossy()
          .into_owned(),
      );
    }
    Ok(
      self
        .shared
        .app_name(path)?
        .to_string_lossy()
        .replace('\\', "/"),
    )
  }
}

// Text that makes a system web view: a tag name or HTML with such a tag.
fn web_view_tag(text: &str) -> bool {
  text == "iframe" || text.contains("<iframe")
}

fn app_relative(root: &Path, path: &Path) -> PathBuf {
  let common = root
    .ancestors()
    .find(|directory| path.starts_with(directory));
  let mut relative: PathBuf = root
    .components()
    .skip(common.map_or(0, |common| common.components().count()))
    .filter(|component| matches!(component, std::path::Component::Normal(_)))
    .map(|_| std::path::Component::ParentDir)
    .collect();
  for component in path
    .strip_prefix(common.unwrap_or(Path::new("")))
    .unwrap_or(path)
    .components()
  {
    match component {
      std::path::Component::Prefix(prefix) => relative.push(
        prefix
          .as_os_str()
          .to_string_lossy()
          .replace([':', '\\', '/', '?'], ""),
      ),
      std::path::Component::Normal(name) => relative.push(name),
      _ => {}
    }
  }
  relative
}

// A glob of `import.meta.glob()` and of npm `files`: `*` and `?` stay in one path segment, and `**/` spans segments.
pub(crate) fn glob(pattern: &[u8], text: &[u8]) -> bool {
  match pattern {
    [] => text.is_empty(),
    [b'*', b'*', b'/', rest @ ..] => {
      (0..=text.len()).any(|i| (i == 0 || text[i - 1] == b'/') && glob(rest, &text[i..]))
    }
    [b'*', b'*', rest @ ..] => (0..=text.len()).any(|i| glob(rest, &text[i..])),
    [b'*', rest @ ..] => (0..=text.len())
      .take_while(|&i| i == 0 || text[i - 1] != b'/')
      .any(|i| glob(rest, &text[i..])),
    [b'?', rest @ ..] => text.first().is_some_and(|&c| c != b'/') && glob(rest, &text[1..]),
    [b'[', rest @ ..] => {
      let negate = matches!(rest.first(), Some(b'!' | b'^'));
      let class = &rest[usize::from(negate)..];
      // A `]` right after `[` or `[!` is a literal, and a `[` without `]` matches itself.
      let Some(end) = class.iter().skip(1).position(|&c| c == b']').map(|i| i + 1) else {
        return text.first() == Some(&b'[') && glob(rest, &text[1..]);
      };
      let Some(&c) = text.first().filter(|&&c| c != b'/') else {
        return false;
      };
      let set = &class[..end];
      let mut found = false;
      let mut i = 0;
      while i < set.len() && !found {
        if i + 2 < set.len() && set[i + 1] == b'-' {
          found = (set[i]..=set[i + 2]).contains(&c);
          i += 3;
        } else {
          found = set[i] == c;
          i += 1;
        }
      }
      found != negate && glob(&class[end + 1..], &text[1..])
    }
    [c, rest @ ..] => text.first() == Some(c) && glob(rest, &text[1..]),
  }
}

fn expand_braces(pattern: &str) -> Vec<String> {
  match (pattern.find('{'), pattern.find('}')) {
    (Some(open), Some(close)) if open < close => pattern[open + 1..close]
      .split(',')
      .flat_map(|part| {
        expand_braces(&format!(
          "{}{part}{}",
          &pattern[..open],
          &pattern[close + 1..]
        ))
      })
      .collect(),
    _ => vec![pattern.to_owned()],
  }
}

// Oxc diagnostics with the file, line and column in characters, and the line of each label. A long line shows only
// the part around its label.
fn report(diagnostics: oxc_diagnostics::Diagnostics, name: &Path, source: &str) -> anyhow::Error {
  const AROUND: usize = 60;
  let mut text = String::new();
  for diagnostic in diagnostics.iter() {
    let _ = writeln!(text, "  x {}", diagnostic.message);
    for label in &diagnostic.labels {
      let start = (label.span().start as usize).min(source.len());
      let end = (label.span().end as usize).clamp(start, source.len());
      let Some(line_start) = source
        .get(..start)
        .map(|before| before.rfind('\n').map_or(0, |at| at + 1))
      else {
        continue;
      };
      let line_end = source[start..]
        .find('\n')
        .map_or(source.len(), |at| start + at);
      let line = &source[line_start..line_end];
      let row = source[..line_start].matches('\n').count() + 1;
      let column = source[line_start..start].chars().count();
      let width = source[start..end.min(line_end)].chars().count().max(1);
      let skip = column.saturating_sub(AROUND);
      let shown: String = line
        .chars()
        .skip(skip)
        .take(2 * AROUND + width.min(AROUND))
        .collect();
      let cut = |cut: bool| if cut { "..." } else { "" };
      let more = line.chars().count() > skip + shown.chars().count();
      let _ = writeln!(text, "   ,-[{}:{row}:{}]", name.display(), column + 1);
      let _ = writeln!(text, " {row} | {}{shown}{}", cut(skip > 0), cut(more));
      let _ = writeln!(
        text,
        "   : {}{} {}",
        " ".repeat(column - skip + cut(skip > 0).len()),
        "^".repeat(width.min(AROUND)),
        label.label().unwrap_or_default()
      );
    }
    if let Some(help) = &diagnostic.help {
      let _ = writeln!(text, "  help: {help}");
    }
  }
  anyhow::anyhow!("{}", text.trim_end())
}

// JSON for a script of the bundle, which stays ASCII.
fn ascii_json(value: &Value) -> String {
  let json = value.to_string();
  let mut result = String::with_capacity(json.len());
  let mut start = 0;
  for (index, matched) in json.match_indices(|c: char| !c.is_ascii()) {
    result.push_str(&json[start..index]);
    start = index + matched.len();
    for unit in matched.encode_utf16() {
      let _ = write!(result, "\\u{unit:04x}");
    }
  }
  result.push_str(&json[start..]);
  result
}

#[cfg(test)]
pub fn compile(
  entry: &Path,
  realm: Realm,
  inline: Option<String>,
  files: Rc<RefCell<BTreeSet<PathBuf>>>,
  production: bool,
  cache: Option<Rc<Cache>>,
) -> Result<BBTreeMap<String, String>> {
  compile_with_options(
    entry,
    realm,
    inline,
    files,
    Options {
      production,
      cache,
      ..Default::default()
    },
  )
}

#[derive(Default)]
pub struct Options {
  pub production: bool,
  pub as_node: bool,
  pub cache: Option<Rc<Cache>>,
  pub maps: bool,
  pub cross: Option<crate::build_target::BuildTarget>,
}

pub fn compile_with_options(
  entry: &Path,
  realm: Realm,
  inline: Option<String>,
  files: Rc<RefCell<BTreeSet<PathBuf>>>,
  options: Options,
) -> Result<BBTreeMap<String, String>> {
  let Options {
    production,
    as_node,
    cache,
    maps,
    cross,
  } = options;
  let optimize = production && !as_node;
  let root = entry.parent().context("Missing entry directory")?;
  let root = root.canonicalize().unwrap_or_else(|_| root.to_owned());
  let manifest = root
    .ancestors()
    .map(|directory| directory.join("package.json"))
    .find(|path| path.is_file());
  // Watch these even when the build fails below.
  files
    .borrow_mut()
    .extend(manifest.iter().cloned().chain([entry.to_owned()]));
  if let Some(cache) = &cache {
    if cache.production.replace(production) != production {
      cache.resolutions.borrow_mut().clear();
      cache.graphs.borrow_mut().clear();
      cache.loaders.take();
      cache.disk.take();
    }
    files
      .borrow_mut()
      .extend(cache.tsconfigs.borrow().iter().cloned());
  }
  let package = manifest.as_ref().map(fs::read_to_string).transpose()?;
  let package = package.as_deref().map(crate::unmarked);
  let metadata: Value =
    serde_json::from_str(package.unwrap_or("{}")).context("Invalid package.json")?;
  let rust = entry.extension().is_some_and(|ext| ext == "rs") && realm == Realm::Main;
  let root = if rust {
    ensure!(
      metadata["type"] == "rust",
      "A Rust main needs type: rust in package.json"
    );
    manifest.as_ref().unwrap().parent().unwrap().to_owned()
  } else {
    root
  };
  let preload = metadata
    .get("preload")
    .map(|value| {
      let value = value
        .as_str()
        .filter(|value| !value.is_empty())
        .context("package.json preload must be a non-empty string")?;
      resolve_file(
        &manifest.as_ref().unwrap().parent().unwrap().join(value),
        entry_fields(false, false),
        None,
      )
      .context("Cannot resolve package.json preload")
    })
    .transpose()?;
  let aliases = metadata
    .get("imports")
    .and_then(Value::as_object)
    .and_then(|imports| {
      let keys: Vec<_> = imports
        .keys()
        .filter(|key| !key.starts_with('#'))
        .cloned()
        .collect();
      Some((manifest.as_ref()?.parent()?.to_owned(), keys))
    })
    .filter(|(_, keys)| !keys.is_empty());
  let features = omapp_runtime::bundle::Features::parse(package)?;
  if features.has(omapp_runtime::bundle::Feature::ReactCompiler)
    && let Some(react) = root.ancestors().find_map(|directory| {
      fs::read_to_string(directory.join("node_modules/react/package.json")).ok()
    })
  {
    let react: Value =
      serde_json::from_str(crate::unmarked(&react)).context("Invalid React package.json")?;
    let version = react["version"].as_str().unwrap_or_default();
    ensure!(
      version
        .split('.')
        .next()
        .and_then(|major| major.parse::<u32>().ok())
        .is_some_and(|major| major >= 19)
        || version.starts_with("0.0.0-"),
      "The reactCompiler feature needs React 19 or later, but node_modules has React {version}"
    );
  }
  let mut loaders = None;
  if let Some(value) = metadata.get("loaders") {
    let mut modules = Vec::new();
    let mut code = String::new();
    for (index, (suffix, module)) in value
      .as_object()
      .context("package.json loaders must map file extensions to modules")?
      .iter()
      .enumerate()
    {
      let module = module
        .as_str()
        .filter(|module| !module.is_empty() && suffix.len() > 1 && suffix.starts_with('.'))
        .with_context(|| {
          format!("package.json loaders must map file extensions like .vue to modules: {suffix}")
        })?;
      write!(code, "import l{index} from {};", json!(module))?;
      modules.push((suffix.clone(), module.to_owned()));
    }
    write!(
      code,
      "const loaders=[{}];let result;globalThis.__omappLoad=(index,args)=>{{result=undefined;Promise.resolve(loaders[index]).then(loader=>{{if(typeof loader?.load!=='function')throw new TypeError('A loader must export default an object with a load() function');return loader.load(args);}}).then(value=>{{result=JSON.stringify({{value}});}},error=>{{result=JSON.stringify({{error:String(error)+(error?.stack?'\\n'+error.stack:'')}});}});}};globalThis.__omappLoaded=()=>result;",
      (0..modules.len())
        .map(|index| format!("l{index}"))
        .collect::<Vec<_>>()
        .join(",")
    )?;
    // The inline entry needs a synthetic path that no loader can import.
    let entry = manifest
      .as_ref()
      .unwrap()
      .with_file_name("package.json#loaders");
    let shared = Rc::new(Shared {
      features,
      compiling_loaders: true,
      production,
      aliases: aliases.clone(),
      root: root.clone(),
      files: files.clone(),
      meta_env: meta_env(production, None),
      cache: cache.clone(),
      ..Shared::default()
    });
    let mut output = BBTreeMap::from([(
      "app.js".into(),
      bundle(
        vec![(entry.clone(), Some(code), None)],
        Realm::Main,
        shared.clone(),
        None,
      )?
      .0,
    )]);
    shared.finish(&mut output, entry.parent())?;
    let cached = cache
      .as_ref()
      .and_then(|cache| cache.loaders.borrow().clone())
      .filter(|loaders| loaders.modules == modules && loaders.files == output);
    loaders = Some(match cached {
      Some(loaders) => loaders,
      None => {
        let (wake, woken) = std::sync::mpsc::channel();
        Waker::install(move || {
          let _ = wake.send(());
        });
        let host = omapp_runtime::host::Host::new(omapp_runtime::bundle::AppInfo {
          production,
          ..Default::default()
        });
        let engine = JsContext::new(LightJs::load()?, Rc::new(RefCell::new(host)), Role::Main)?;
        engine
          .load_bundle(&output, "omapp:loaders")
          .context("Cannot start the package.json loaders")?;
        Rc::new(Loaders {
          modules,
          files: output,
          engine,
          woken,
        })
      }
    });
  }
  let (dotenv, paths) = env_files(&root, production);
  files.borrow_mut().extend(paths);
  // Bundles get only public names. As in Vite, the environment of the build wins over the files.
  let public = |key: &str| key.starts_with("PUBLIC_") || key.starts_with("VITE_");
  let mut meta_env = meta_env(production, metadata.get("env"));
  if let Some(env) = meta_env.as_object_mut() {
    env.extend(
      dotenv
        .into_iter()
        .chain(
          std::env::vars_os()
            .filter_map(|(key, value)| Some((key.into_string().ok()?, value.into_string().ok()?))),
        )
        .filter(|(key, _)| public(key))
        .map(|(key, value)| (key, value.into())),
    );
  }
  if let Some(cache) = &cache {
    let previous = cache.loaders.replace(loaders.clone());
    // Loader or feature changes must invalidate cached modules.
    if previous.as_ref().map(Rc::as_ptr) != loaders.as_ref().map(Rc::as_ptr) {
      cache
        .graphs
        .borrow_mut()
        .retain(|(_, entry), _| entry.ends_with("package.json#loaders"));
    }
    // Cached modules inline `import.meta.env`.
    if cache.features.replace(features) != features || *cache.env.borrow() != meta_env {
      cache.env.replace(meta_env.clone());
      cache.graphs.borrow_mut().clear();
    }
    if cache.persist.get() {
      let folder = manifest
        .as_ref()
        .and_then(|manifest| manifest.parent())
        .unwrap_or(&root)
        .join("node_modules");
      let folder = if folder.is_dir() {
        folder.join(".cache/omapp")
      } else {
        omapp_runtime::bundle::cache_folder().join("omapp/modules")
      };
      // A CLI built from changed source can keep its version, so its executable is part of the key too.
      let executable = std::env::current_exe()
        .and_then(fs::metadata)
        .ok()
        .and_then(|metadata| Some((metadata.modified().ok()?, metadata.len())));
      let salt = hash_of(&(
        env!("CARGO_PKG_VERSION"),
        executable,
        // Cached code has asset names and URLs that are relative to the root.
        &root,
        production,
        optimize,
        maps && optimize,
        cache.dev_maps.is_some(),
        cross.map(|target| (target.platform, target.arch)),
        format!("{features:?}"),
        meta_env.to_string(),
        cache.loaders.borrow().as_ref().map(|loaders| {
          (
            loaders.modules.clone(),
            loaders.files.values().cloned().collect::<Vec<_>>(),
          )
        }),
      ));
      cache.disk.replace(Some((folder, salt)));
    }
  }
  let shared = Rc::new(Shared {
    features,
    aliases,
    preload,
    loaders,
    meta_env,
    root: root.clone(),
    files,
    production,
    optimize,
    cache,
    source_maps: maps && optimize,
    threads: THREADS.get(),
    cross,
    ..Shared::default()
  });
  shared
    .process_entries
    .borrow_mut()
    .extend(entry.canonicalize());
  let mut output = BBTreeMap::new();
  let main = if rust {
    let defaults = [json!("index.html")];
    let pages = match metadata.get("pages") {
      Some(value) => value
        .as_array()
        .context("package.json pages must be an array")?
        .as_slice(),
      None => {
        let index = shared.root.join("index.html");
        shared.files.borrow_mut().insert(index.clone());
        if index.try_exists()? {
          defaults.as_slice()
        } else {
          &[]
        }
      }
    };
    for page in pages {
      let name = page
        .as_str()
        .context("Expected a page path")?
        .trim_start_matches("./");
      let relative = Path::new(name);
      ensure!(
        name.ends_with(".html")
          && !name.contains(['\\', '?', '#'])
          && relative
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_))),
        "Invalid page path {name:?}"
      );
      ensure!(!output.contains_key(name), "Duplicate page {name:?}");
      let path = shared.root.join(relative);
      shared.files.borrow_mut().insert(path.clone());
      ensure!(
        path
          .canonicalize()
          .with_context(|| format!("Cannot find page {name:?}"))?
          .starts_with(&root),
        "Page outside app: {name}"
      );
      output.insert(name.into(), shared.html(&path)?);
    }
    Some(root.as_path())
  } else {
    let (app, map) = bundle(
      vec![(entry.to_owned(), inline, None)],
      realm,
      shared.clone(),
      None,
    )?;
    output.insert("app.js".into(), app);
    shared.keep_map("app.js".into(), map);
    entry.parent().filter(|_| realm == Realm::Main)
  };
  shared.finish(&mut output, main)?;
  for (name, map) in std::mem::take(&mut *shared.maps.borrow_mut()) {
    output.insert(format!("{name}.map"), map);
  }
  Ok(output)
}

pub fn mode(production: bool) -> &'static str {
  if production {
    "production"
  } else {
    "development"
  }
}

fn meta_env(production: bool, values: Option<&Value>) -> Value {
  let mut env = json!({
      "MODE": mode(production),
      "DEV": !production,
      "PROD": production,
      "SSR": false,
      "BASE_URL": "/",
  });
  if let (Some(env), Some(values)) = (env.as_object_mut(), values.and_then(Value::as_object)) {
    env.extend(
      values
        .iter()
        .map(|(key, value)| (key.clone(), value.clone())),
    );
  }
  env
}

// The variables of the `.env`, `.env.local`, `.env.[mode]` and `.env.[mode].local` files beside the nearest
// package.json, where a later file wins, and the paths of these files.
pub fn env_files(folder: &Path, production: bool) -> (BTreeMap<String, String>, Vec<PathBuf>) {
  let folder = folder
    .ancestors()
    .find(|folder| folder.join("package.json").is_file())
    .unwrap_or(folder);
  let mode = mode(production);
  let mut env = BTreeMap::new();
  let paths: Vec<_> = [
    ".env".to_owned(),
    ".env.local".to_owned(),
    format!(".env.{mode}"),
    format!(".env.{mode}.local"),
  ]
  .into_iter()
  .map(|name| folder.join(name))
  .collect();
  for path in &paths {
    if let Ok(text) = fs::read_to_string(path) {
      parse_env(&text, &mut env);
    }
  }
  (env, paths)
}

// A `.env` file, as dotenv 17 reads it.
fn parse_env(text: &str, env: &mut BTreeMap<String, String>) {
  let text = text
    .trim_start_matches('\u{feff}')
    .replace("\r\n", "\n")
    .replace('\r', "\n");
  let mut rest = text.as_str();
  while !rest.is_empty() {
    let line = rest.trim_start();
    let line = line
      .strip_prefix("export")
      .filter(|after| after.starts_with([' ', '\t']))
      .map_or(line, str::trim_start);
    let key = line
      .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-')))
      .unwrap_or(line.len());
    let (name, after) = line.split_at(key);
    let after = after.trim_start_matches([' ', '\t']);
    let value = match after.strip_prefix('=') {
      Some(value) => Some(value),
      None => after
        .strip_prefix(':')
        .filter(|value| value.starts_with([' ', '\t'])),
    };
    let (Some(value), false) = (value, name.is_empty()) else {
      rest = line.split_once('\n').map_or("", |(_, next)| next);
      continue;
    };
    let value = value.trim_start_matches([' ', '\t']);
    // A quoted value can span lines and holds escaped quotes. Without its closing quote, it is read unquoted.
    let quoted = value
      .chars()
      .next()
      .filter(|c| matches!(c, '"' | '\'' | '`'))
      .and_then(|quote| {
        let mut escaped = false;
        let end = value[1..].char_indices().find_map(|(at, c)| {
          let end = c == quote && !escaped;
          escaped = c == '\\' && !escaped;
          end.then_some(at + 1)
        })?;
        Some((quote, &value[1..end], &value[end + 1..]))
      });
    let (value, after) = match quoted {
      Some(('"', body, after)) => (body.replace("\\n", "\n").replace("\\r", "\r"), after),
      Some((_, body, after)) => (body.to_owned(), after),
      None => {
        let end = value.find(['#', '\n']).unwrap_or(value.len());
        (value[..end].trim().to_owned(), &value[end..])
      }
    };
    env.insert(name.to_owned(), value);
    rest = after.split_once('\n').map_or("", |(_, next)| next);
  }
}

pub(crate) fn is_asset(extension: &std::ffi::OsStr) -> bool {
  extension.to_str().is_some_and(|extension| {
    matches!(
      extension.to_ascii_lowercase().as_str(),
      "png"
        | "jpg"
        | "jpeg"
        | "gif"
        | "webp"
        | "avif"
        | "bmp"
        | "ico"
        | "svg"
        | "ttf"
        | "otf"
        | "woff"
        | "woff2"
        | "mp4"
        | "m4v"
        | "m4a"
        | "mov"
        | "webm"
        | "mkv"
        | "ogg"
        | "oga"
        | "ogv"
        | "opus"
        | "mp3"
        | "wav"
        | "flac"
        | "aac"
        | "vtt"
        | "wasm"
        | "glb"
        | "bcmap"
        | "pfb"
        | "pdf"
        | "txt"
        | "csv"
        | "eot"
    )
  })
}

// `OMAPP_TRACE_BUILD=1` adds the time of each build phase. A phase pauses the phase that it interrupts.
pub(crate) mod trace {
  use std::{
    cell::Cell,
    sync::{
      LazyLock,
      atomic::{AtomicU64, Ordering},
    },
    time::Instant,
  };

  pub(crate) const RESOLVE: usize = 1;
  pub(crate) const PARSE: usize = 2;
  pub(crate) const CSS: usize = 3;
  pub(crate) const LINK: usize = 4;
  pub(crate) const MINIFY: usize = 5;
  pub(crate) const WRITE: usize = 6;
  const NAMES: [&str; 7] = [
    "other",
    "resolve",
    "parse/transform",
    "css/html",
    "link",
    "minify/emit",
    "write",
  ];
  static ON: LazyLock<bool> = LazyLock::new(|| std::env::var_os("OMAPP_TRACE_BUILD").is_some());
  static TOTALS: [AtomicU64; 7] = [const { AtomicU64::new(0) }; 7];
  thread_local! {
    static CURRENT: Cell<(usize, Instant)> = Cell::new((0, Instant::now()));
  }

  fn switch(to: usize) -> usize {
    CURRENT.with(|current| {
      let (from, at) = current.get();
      let now = Instant::now();
      TOTALS[from].fetch_add((now - at).as_nanos() as u64, Ordering::Relaxed);
      current.set((to, now));
      from
    })
  }

  pub(crate) struct Phase(Option<usize>);

  pub(crate) fn phase(phase: usize) -> Phase {
    Phase((*ON).then(|| switch(phase)))
  }

  impl Drop for Phase {
    fn drop(&mut self) {
      if let Some(previous) = self.0 {
        switch(previous);
      }
    }
  }

  pub(crate) fn print(total: std::time::Duration) {
    if !*ON {
      return;
    }
    switch(0);
    let mut rest = total.as_nanos() as u64;
    for (name, total) in NAMES.iter().zip(&TOTALS).skip(1) {
      let total = total.swap(0, Ordering::Relaxed);
      rest = rest.saturating_sub(total);
      eprintln!("omapp: {name:>16} {:>8.1} ms", total as f64 / 1e6);
    }
    eprintln!("omapp: {:>16} {:>8.1} ms", NAMES[0], rest as f64 / 1e6);
  }
}

mod css;
mod emit;
mod html;
mod module;
mod resolve;
mod tailwind;
mod visit;

#[cfg(test)]
mod tests;
