use super::{Builder, Realm, Shared};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{
  cell::RefCell,
  collections::HashMap,
  fs,
  path::{Path, PathBuf},
  rc::Rc,
};

// A cross build with no prebuild for the target. It fails the build also in packages, where other unresolved
// modules fail at run time.
#[derive(Debug)]
pub(super) struct MissingPrebuild(String);

impl std::fmt::Display for MissingPrebuild {
  fn fmt(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
    formatter.write_str(&self.0)
  }
}

impl std::error::Error for MissingPrebuild {}

// The options of a tsconfig.json after its `extends` chain: `paths` with the folder they are relative to without
// `baseUrl`, `baseUrl`, and `compilerOptions`. Each value comes from the nearest config that sets it.
pub(super) type TsConfig = (
  Option<(PathBuf, serde_json::Map<String, Value>)>,
  Option<PathBuf>,
  serde_json::Map<String, Value>,
);

pub(super) fn tsconfig(file: &Path, depth: usize, read: &mut Vec<PathBuf>) -> Result<TsConfig> {
  ensure!(
    depth < 16,
    "tsconfig.json extends itself: {}",
    file.display()
  );
  read.push(file.to_owned());
  let source =
    fs::read_to_string(file).with_context(|| format!("Cannot read {}", file.display()))?;
  let mut json = String::with_capacity(source.len());
  let mut chars = crate::unmarked(&source).chars().peekable();
  while let Some(c) = chars.next() {
    match c {
      '"' => {
        json.push(c);
        while let Some(c) = chars.next() {
          json.push(c);
          if c == '\\' {
            json.extend(chars.next());
          } else if c == '"' {
            break;
          }
        }
      }
      '/' if chars.next_if_eq(&'/').is_some() => while chars.next_if(|&c| c != '\n').is_some() {},
      '/' if chars.next_if_eq(&'*').is_some() => {
        while let Some(c) = chars.next() {
          if c == '*' && chars.next_if_eq(&'/').is_some() {
            break;
          }
        }
      }
      '}' | ']' => {
        let end = json.trim_end().len();
        if json[..end].ends_with(',') {
          json.truncate(end - 1);
        }
        json.push(c);
      }
      _ => json.push(c),
    }
  }
  let mut config: Value =
    serde_json::from_str(&json).with_context(|| format!("Invalid {}", file.display()))?;
  let directory = file.parent().context("Missing tsconfig.json folder")?;
  let mut options = match config["compilerOptions"].take() {
    Value::Object(options) => options,
    _ => serde_json::Map::new(),
  };
  let mut paths = options
    .remove("paths")
    .and_then(|paths| Some((directory.to_owned(), paths.as_object()?.clone())));
  let mut base = options
    .remove("baseUrl")
    .and_then(|url| Some(directory.join(url.as_str()?)));
  // In an array, a later config wins over an earlier one.
  let parents = match &config["extends"] {
    Value::String(parent) => vec![parent.as_str()],
    Value::Array(parents) => parents.iter().rev().filter_map(Value::as_str).collect(),
    _ => Vec::new(),
  };
  for parent in parents {
    let file = if parent.starts_with('.') || Path::new(parent).is_absolute() {
      let mut file = directory.join(parent);
      if file.extension().is_none_or(|extension| extension != "json") {
        file.as_mut_os_string().push(".json");
      }
      file
    } else {
      let found = directory
        .ancestors()
        .map(|folder| folder.join("node_modules").join(parent))
        .find(|path| path.exists())
        .and_then(|package| {
          let mut json = package.clone().into_os_string();
          json.push(".json");
          [package.clone(), json.into(), package.join("tsconfig.json")]
            .into_iter()
            .find(|path| path.is_file())
        });
      let Some(found) = found else {
        eprintln!(
          "omapp: warning: cannot find {parent}, which {} extends",
          file.display()
        );
        continue;
      };
      found
    };
    // Like esbuild, a config that can't be read only warns.
    let (inherited, inherited_base, inherited_options) = match tsconfig(&file, depth + 1, read) {
      Ok(inherited) => inherited,
      Err(error) => {
        eprintln!("omapp: warning: {error:#}");
        continue;
      }
    };
    paths = paths.or(inherited);
    base = base.or(inherited_base);
    for (key, value) in inherited_options {
      options.entry(key).or_insert(value);
    }
  }
  // A solution config (Vite templates) only names other configs. Use the first one that maps paths.
  if paths.is_none() && base.is_none() {
    for reference in config["references"].as_array().into_iter().flatten() {
      let Some(reference) = reference["path"].as_str() else {
        continue;
      };
      let file = directory.join(reference);
      let file = if file.is_dir() {
        file.join("tsconfig.json")
      } else {
        file
      };
      if let Ok((Some(inherited), inherited_base, inherited_options)) =
        tsconfig(&file, depth + 1, read)
      {
        paths = Some(inherited);
        base = inherited_base;
        for (key, value) in inherited_options {
          options.entry(key).or_insert(value);
        }
        break;
      }
    }
  }
  Ok((paths, base, options))
}

pub(super) const ELECTRON: &[&str] = &[
  "app",
  "BaseWindow",
  "BrowserWindow",
  "View",
  "WebContentsView",
  "webContents",
  "webFrameMain",
  "serve",
  "Glob",
  "contextBridge",
  "ipcMain",
  "ipcRenderer",
  "clipboard",
  "shell",
  "dialog",
  "nativeTheme",
  "safeStorage",
  "Notification",
  "Menu",
  "MenuItem",
  "Tray",
  "globalShortcut",
  "session",
  "powerMonitor",
  "screen",
  "powerSaveBlocker",
  "systemPreferences",
  "webUtils",
  "net",
  "nativeImage",
  "protocol",
  "webFrame",
  "autoUpdater",
  "desktopCapturer",
  "crashReporter",
  "ClipboardItem",
  "utilityProcess",
  "terminal",
  "MessageChannelMain",
  "MessagePortMain",
  "TouchBar",
  "ShareMenu",
  "ImageView",
  "pushNotifications",
  "inAppPurchase",
  "ServiceWorkerMain",
  "sharedTexture",
];

// The lines of builtins.txt by the name of their module.
pub(super) static BUILTINS: std::sync::LazyLock<HashMap<&str, &str>> =
  std::sync::LazyLock::new(|| {
    include_str!("builtins.txt")
      .lines()
      .map(|line| (line.split(' ').next().unwrap(), line))
      .collect()
  });
pub(super) const PACKAGES: &[&str] = &["omapp", "electron", "node-pty", "ws", "undici"];

pub(super) fn in_packages(path: &Path) -> bool {
  path
    .components()
    .any(|part| part.as_os_str() == "node_modules")
}

impl Builder {
  pub(super) fn locate(
    &mut self,
    base: &Path,
    specifier: &str,
    require: bool,
  ) -> Result<(PathBuf, Option<String>)> {
    let _phase = super::trace::phase(super::trace::RESOLVE);
    let fields = entry_fields(self.realm == Realm::Renderer, require);
    if self.realm == Realm::Renderer
      && !self.browsing
      && !specifier.starts_with(['.', '/', '#'])
      && let Some((root, map)) = self.browser(base)?
      && let Some((_, _, value)) = map.iter().find(|(key, _, _)| key == specifier)
    {
      return self.browse(&root, base, value, require);
    }
    let builtin = |name: &str| BUILTINS.get(name).filter(|_| !PACKAGES.contains(&name));
    let normalized;
    let specifier = if !specifier.starts_with("node:")
      && builtin(specifier).is_some()
      && (self.realm != Realm::Renderer
        || !base.ancestors().any(|directory| {
          directory
            .join("node_modules")
            .join(specifier.split('/').next().unwrap())
            .is_dir()
        })) {
      normalized = format!("node:{specifier}");
      normalized.as_str()
    } else {
      specifier
    };
    if PACKAGES.contains(&specifier) || specifier.starts_with("node:") {
      if matches!(self.realm, Realm::Guest | Realm::GuestPage) {
        ensure!(
          self.realm == Realm::Guest && matches!(specifier, "electron" | "omapp"),
          "{specifier} is unavailable in a sandboxed web view"
        );
        return Ok((
          PathBuf::from("omapp:guest"),
          Some(
            "export const {ipcRenderer,contextBridge,webFrame}=globalThis.__omapp;export default {ipcRenderer,contextBridge,webFrame}"
              .into(),
          ),
        ));
      }
      // Like Vite, a package of page code gets an empty module for a Node.js built-in.
      if self.realm == Realm::Renderer && specifier.starts_with("node:") && in_packages(base) {
        eprintln!(
          "omapp: warning: {specifier} is empty in page scripts (imported from {})",
          base.display()
        );
        return Ok((PathBuf::from(EMPTY), None));
      }
      ensure!(
        self.realm != Realm::Renderer,
        "{specifier} is unavailable in page scripts. Use a preload script."
      );
      ensure!(
        self.realm == Realm::Main
          || specifier.starts_with("node:")
          || matches!(specifier, "electron" | "omapp"),
        "Window APIs are only available in the main context"
      );
      let path = PathBuf::from(format!("omapp:{specifier}"));
      if self.ids.contains_key(&path) {
        return Ok((path, None));
      }
      let (object, names) = if matches!(specifier, "electron" | "omapp") {
        ("globalThis.__omapp", ELECTRON.to_vec())
      } else {
        let line = match specifier.strip_prefix("node:") {
          Some(name) => builtin(name).or_else(|| builtin(specifier)),
          None => BUILTINS.get(specifier),
        }
        .with_context(|| format!("Unsupported built-in module: {specifier}"))?;
        let mut parts = line.split(' ').skip(1);
        (parts.next().unwrap_or_default(), parts.collect())
      };
      // Node's require(esm) returns the 'module.exports' export, so CommonJS gets the module object itself.
      let source = format!(
        "const api={object};export default api;export{{api as 'module.exports'}};{}",
        names
          .iter()
          .map(|name| format!("export const {name}=api.{name};"))
          .collect::<String>()
      );
      return Ok((path, Some(source)));
    }
    // node-gyp-build and bindings look for the addon at run time, where a bundle has no package folder. The build
    // finds the addons of the package that asks, as they would, and the module loads the one that the call names.
    if matches!(specifier, "node-gyp-build" | "bindings") && self.realm != Realm::Renderer {
      let root = base
        .ancestors()
        .find(|folder| folder.join("package.json").is_file())
        .unwrap_or(base);
      let path = PathBuf::from(format!("omapp:{specifier}:{}", root.display()));
      if self.ids.contains_key(&path) {
        return Ok((path, None));
      }
      let addons = |folder: PathBuf| {
        let mut files: Vec<_> = fs::read_dir(&folder)
          .into_iter()
          .flatten()
          .flatten()
          .map(|entry| entry.path())
          .filter(|path| {
            path
              .extension()
              .is_some_and(|extension| extension == "node")
          })
          .collect();
        files.sort();
        files
      };
      let load = |file: &Path| format!("require({})", json!(file.to_string_lossy()));
      let source = if specifier == "node-gyp-build" {
        let (platform, arch) = self
          .shared
          .cross
          .map_or((std::env::consts::OS, std::env::consts::ARCH), |target| {
            (target.platform, target.arch)
          });
        let platform = match platform {
          "macos" => "darwin",
          "windows" => "win32",
          os => os,
        };
        let arch = match arch {
          "aarch64" => "arm64",
          "x86_64" => "x64",
          arch => arch,
        };
        // Like node-gyp-build: a local build first, then the prebuild for this platform, best one for Node-API. A
        // local build is for the build machine, so a cross build takes only prebuilds.
        let mut prebuilds = addons(root.join(format!("prebuilds/{platform}-{arch}")));
        prebuilds.sort_by_key(|file| {
          let name = file.file_name().unwrap().to_string_lossy();
          (!name.contains("napi"), name.contains("musl"))
        });
        let found = ["build/Release", "build/Debug"]
          .iter()
          .filter(|_| self.shared.cross.is_none())
          .find_map(|folder| addons(root.join(folder)).into_iter().next())
          .or_else(|| prebuilds.into_iter().next());
        let missing = format!(
          "No native build was found for platform={platform} arch={arch} in {}",
          root.display()
        );
        match found {
          Some(file) => format!("export default()=>{};", load(&file)),
          None if self.shared.cross.is_some() => return Err(MissingPrebuild(missing).into()),
          None => format!("export default()=>{{throw new Error({})}};", json!(missing)),
        }
      } else {
        let mut cases = String::new();
        let mut names = std::collections::HashSet::new();
        for folder in [
          "build",
          "build/Debug",
          "build/Release",
          "out/Debug",
          "Debug",
          "out/Release",
          "Release",
          "build/default",
        ] {
          for file in addons(root.join(folder)) {
            if names.insert(file.file_name().unwrap().to_owned()) {
              cases += &format!(
                "case {}:return {};",
                json!(file.file_name().unwrap().to_string_lossy()),
                load(&file)
              );
            }
          }
        }
        format!(
          "export default options=>{{let name=typeof options==='string'?options:options.bindings;if(!name.endsWith('.node'))name+='.node';switch(name){{{cases}}}throw new Error('Could not locate the bindings file '+name+' in '+{});}};",
          json!(root.display().to_string())
        )
      };
      return Ok((path, Some(source)));
    }
    // The helpers of TypeScript's experimental decorators.
    if let Some(source) = match specifier.strip_prefix("@oxc-project/runtime/helpers/") {
      Some("decorate") => Some(
        "export default function(decorators,target,key,desc){var c=arguments.length,r=c<3?target:desc===null?desc=Object.getOwnPropertyDescriptor(target,key):desc,d;if(typeof Reflect==='object'&&typeof Reflect.decorate==='function')r=Reflect.decorate(decorators,target,key,desc);else for(var i=decorators.length-1;i>=0;i--)if(d=decorators[i])r=(c<3?d(r):c>3?d(target,key,r):d(target,key))||r;return c>3&&r&&Object.defineProperty(target,key,r),r}",
      ),
      Some("decorateParam") => Some(
        "export default function(index,decorator){return function(target,key){decorator(target,key,index)}}",
      ),
      Some("decorateMetadata") => Some(
        "export default function(key,value){if(typeof Reflect==='object'&&typeof Reflect.metadata==='function')return Reflect.metadata(key,value)}",
      ),
      _ => None,
    } {
      return Ok((
        PathBuf::from(format!("omapp:{specifier}")),
        Some(source.into()),
      ));
    }
    if let Some((path, source)) = remote(
      base,
      specifier,
      self
        .shared
        .enabled(omapp_runtime::bundle::Feature::HttpImport),
    )? {
      return Ok((path, Some(source)));
    }
    if let Some((file, query)) = specifier.split_once('?') {
      let mut flags = query.split('&');
      let mut kind = flags.next().unwrap_or_default();
      if matches!(kind, "worker" | "sharedworker") && flags.any(|flag| flag == "url") {
        kind = "url";
      }
      if matches!(
        kind,
        "url" | "raw" | "sheet" | "json" | "worker" | "sharedworker" | "guest"
      ) || kind == "inline" && file.ends_with(".css")
        || kind == "asset" && self.realm != Realm::Renderer
      {
        let (path, _) = self.locate(base, file, require)?;
        let source = match kind {
          "url" => {
            let url = self
              .url_of(&path)?
              .with_context(|| format!("Cannot bundle {} as a URL", path.display()))?;
            format!("export default {};", json!(url))
          }
          // Like electron-vite, the path of the file in the app.
          "asset" => {
            let url = self
              .url_of(&path)?
              .with_context(|| format!("Cannot bundle {} as an asset", path.display()))?;
            format!(
              "import{{fileURLToPath}}from'node:url';export default fileURLToPath({});",
              json!(url)
            )
          }
          // The preload script of a `<webview>`.
          "guest" => {
            let index = self.shared.chunk(path.clone(), Realm::Guest)?;
            format!("export default \"app:///script-{index}.js\";")
          }
          "raw" => {
            self.shared.files.borrow_mut().insert(path.clone());
            format!("export default {};", json!(fs::read_to_string(&path)?))
          }
          "inline" => format!(
            "export default {};",
            json!(super::css::css(&path, None, &mut Vec::new(), &self.shared)?)
          ),
          "sheet" => {
            ensure!(
              self.realm == Realm::Renderer,
              "CSS module imports are only supported in pages"
            );
            self.shared.files.borrow_mut().insert(path.clone());
            format!(
              "const sheet=new CSSStyleSheet();sheet.replaceSync({});export default sheet;",
              json!(super::css::css(&path, None, &mut Vec::new(), &self.shared)?)
            )
          }
          "json" => {
            self.shared.files.borrow_mut().insert(path.clone());
            let value: Value = serde_json::from_str(crate::unmarked(&fs::read_to_string(&path)?))
              .with_context(|| format!("Invalid JSON in {}", path.display()))?;
            format!("export default JSON.parse({});", json!(value.to_string()))
          }
          _ => format!(
            "export default function(options){{return new {}(new URL({},import.meta.url),options);}}",
            if kind == "worker" {
              "Worker"
            } else {
              "SharedWorker"
            },
            json!(format!(
              "./{}",
              path.file_name().unwrap_or_default().to_string_lossy()
            ))
          ),
        };
        let mut name = path.into_os_string();
        name.push(format!("?{kind}"));
        return Ok((PathBuf::from(name), Some(source)));
      }
    }
    let resolution = (
      self.realm,
      base.to_owned(),
      specifier.to_owned(),
      require,
      self.browsing,
    );
    let cached = self.shared.resolution(&resolution);
    if let Some((target, root, manifest)) = cached {
      self.package_roots.extend(root);
      self.shared.files.borrow_mut().extend(manifest);
      return Ok((target, None));
    }
    if specifier.starts_with('.') || Path::new(specifier).is_absolute() {
      let path = base.join(specifier);
      let package = in_packages(&path);
      let path = self.mapped(resolve_file(&path, fields, Some(&self.shared))?, require)?;
      // A file of a package that a link takes out of node_modules is in the package too.
      let root = path
        .parent()
        .filter(|_| package && !in_packages(&path))
        .map(Path::to_owned);
      self.package_roots.extend(root.clone());
      self.shared.remember(resolution, (path.clone(), root, None));
      return Ok((path, None));
    }
    if !specifier.starts_with('#')
      && !in_packages(base)
      && let Some(config) = self.shared.tsconfig(base)?
      && let Some((star, targets)) = config
        .paths
        .iter()
        .filter_map(|(pattern, targets)| match pattern.split_once('*') {
          Some((prefix, suffix)) => (specifier.len() >= prefix.len() + suffix.len()
            && specifier.starts_with(prefix)
            && specifier.ends_with(suffix))
          .then(|| {
            let star = &specifier[prefix.len()..specifier.len() - suffix.len()];
            (Some(star), prefix.len(), targets)
          }),
          None => (pattern == specifier).then_some((None, usize::MAX, targets)),
        })
        .max_by_key(|(_, length, _)| *length)
        .map(|(star, _, targets)| (star, targets))
      && let Some(path) = targets.as_array().into_iter().flatten().find_map(|target| {
        let target = target.as_str()?;
        let target = star.map_or_else(|| target.to_owned(), |star| target.replace('*', star));
        resolve_file(&config.base.join(target), fields, Some(&self.shared)).ok()
      })
    {
      self.shared.remember(resolution, (path.clone(), None, None));
      return Ok((path, None));
    }
    let alias = self.shared.aliased(specifier);
    let imports = alias || specifier.starts_with('#');
    // A package that imports itself by its name is no dependency of the importer.
    let mut own = false;
    let (directory, key) =
      if let Some((directory, _)) = self.shared.aliases.as_ref().filter(|_| alias) {
        (directory.canonicalize()?, specifier.to_owned())
      } else if imports {
        (
          base
            .ancestors()
            .find(|directory| directory.join("package.json").is_file())
            .with_context(|| format!("Cannot resolve {specifier} from {}", base.display()))?
            .canonicalize()?,
          specifier.to_owned(),
        )
      } else {
        let components: Vec<_> = specifier.split('/').collect();
        let count = if specifier.starts_with('@') { 2 } else { 1 };
        ensure!(components.len() >= count, "Invalid package name");
        let package = components[..count].join("/");
        let subpath = components[count..].join("/");
        // Like Node, a package with `exports` finds itself by its name before node_modules.
        let scope = base
          .ancestors()
          .find(|p| p.join("package.json").is_file())
          .filter(|scope| {
            self
              .shared
              .manifest(&scope.join("package.json"))
              .is_ok_and(|manifest| {
                manifest["name"] == package.as_str() && manifest.get("exports").is_some()
              })
          });
        own = scope.is_some();
        (
          scope
            .map(Path::to_owned)
            .or_else(|| {
              base
                .ancestors()
                .map(|p| p.join("node_modules").join(&package))
                .find(|p| p.is_dir())
            })
            .with_context(|| {
              format!(
                "Cannot find the package {package} in node_modules of {} or of a parent folder",
                base.display()
              )
            })?
            .canonicalize()?,
          if subpath.is_empty() {
            ".".to_owned()
          } else {
            format!("./{subpath}")
          },
        )
      };
    if !imports && !own {
      self.package_roots.insert(directory.clone());
    }
    let package_file = directory.join("package.json");
    let metadata = self.shared.manifest(&package_file)?;
    let entry = if let Some(exports) = metadata.get(if imports { "imports" } else { "exports" }) {
      let renderer = self.realm == Realm::Renderer;
      let mode = super::mode(self.shared.production);
      // The package decides the order. Like esbuild, `module` applies to `require()` too, so a package has one copy.
      let condition = |name: &str| match name {
        "default" => true,
        "browser" => renderer,
        "node" | "module-sync" | "node-addons" => !renderer,
        "require" => require,
        "import" => !require,
        "module" => true,
        _ => name == mode,
      };
      let value = exported(exports, &key, &condition, imports)
        .with_context(|| format!("Cannot resolve {key} in {}", package_file.display()))?;
      if imports && !value.starts_with(['.', '/', '#']) {
        ensure!(
          !self.shared.aliased(&value),
          "{specifier} maps to {value}, which package.json imports maps again"
        );
        return self.locate(&directory, &value, require);
      }
      ensure!(value.starts_with("./"), "Package export must start with ./");
      value
    } else if imports {
      bail!(
        "Cannot resolve {specifier}: {} has no imports",
        package_file.display()
      );
    } else if key != "." {
      key
    } else {
      fields
        .iter()
        .find_map(|field| {
          metadata
            .get(*field)
            .and_then(Value::as_str)
            .filter(|entry| {
              resolve_file(&directory.join(entry), fields, Some(&self.shared)).is_ok()
            })
        })
        .unwrap_or(".")
        .to_owned()
    };
    let target = resolve_file(&directory.join(entry), fields, Some(&self.shared))?;
    // Only package exports must stay inside their folder. App imports can reach symlinked packages.
    ensure!(
      imports || target.starts_with(&directory),
      "Package export escapes its directory"
    );
    let target = self.mapped(target, require)?;
    self.shared.remember(
      resolution,
      (
        target.clone(),
        (!imports && !own).then_some(directory),
        Some(package_file),
      ),
    );
    Ok((target, None))
  }
}

impl Builder {
  // The object form of the `browser` field of the nearest package.json, for page code. Keys that name files come
  // with their resolved file.
  fn browser(&self, folder: &Path) -> Result<Browser> {
    if let Some(found) = self.shared.browsers.borrow().get(folder) {
      return Ok(found.clone());
    }
    let found = match folder
      .ancestors()
      .find(|root| root.join("package.json").is_file())
    {
      // The map of a package resolves its keys once, for all its folders.
      Some(root) if root != folder => self.browser(root)?,
      // Like esbuild, a package.json with no map and no name, like `{"type":"module"}` in a folder of a package,
      // keeps the map of the package.
      Some(root)
        if {
          let manifest = self.shared.manifest(&root.join("package.json"))?;
          !manifest["browser"].is_object() && manifest.get("name").is_none()
        } && let Some(parent) = root.parent()
          && !parent.ends_with("node_modules")
          && !parent
            .file_name()
            .is_some_and(|name| name.as_encoded_bytes().starts_with(b"@")) =>
      {
        self.browser(parent)?
      }
      Some(root) => {
        let manifest = self.shared.manifest(&root.join("package.json"))?;
        manifest["browser"].as_object().map(|map| {
          let map = map
            .iter()
            .map(|(key, value)| {
              let file = resolve_file(
                &root.join(key),
                entry_fields(true, false),
                Some(&self.shared),
              )
              .ok();
              (key.clone(), file, value.clone())
            })
            .collect();
          (root.to_owned(), Rc::new(map))
        })
      }
      None => None,
    };
    self
      .shared
      .browsers
      .borrow_mut()
      .insert(folder.to_owned(), found.clone());
    Ok(found)
  }

  // The module that a value of a `browser` map names. Its own resolution skips the maps, so maps can't loop.
  fn browse(
    &mut self,
    root: &Path,
    base: &Path,
    value: &Value,
    require: bool,
  ) -> Result<(PathBuf, Option<String>)> {
    match value {
      Value::String(value) if value.starts_with('.') => Ok((
        resolve_file(
          &root.join(value),
          entry_fields(true, require),
          Some(&self.shared),
        )?,
        None,
      )),
      Value::String(value) => {
        self.browsing = true;
        let found = self.locate(base, value, require);
        self.browsing = false;
        found
      }
      Value::Bool(false) => Ok((PathBuf::from(EMPTY), None)),
      _ => bail!("Invalid browser field value {value} in {}", root.display()),
    }
  }

  // A file in page code, after the `browser` map of its package.
  fn mapped(&mut self, file: PathBuf, require: bool) -> Result<PathBuf> {
    if self.realm != Realm::Renderer || self.browsing {
      return Ok(file);
    }
    let Some((root, map)) = self.browser(file.parent().unwrap_or(&file))? else {
      return Ok(file);
    };
    let Some((_, _, value)) = map.iter().find(|(_, key, _)| key.as_ref() == Some(&file)) else {
      return Ok(file);
    };
    let (path, inline) = self.browse(&root, &root, value, require)?;
    ensure!(
      inline.is_none(),
      "The browser field of {} maps a file to a built-in module",
      root.display()
    );
    Ok(path)
  }
}

// The module of a `false` in a `browser` map.
pub(super) const EMPTY: &str = "omapp:empty";

pub(super) type BrowserMap = Vec<(String, Option<PathBuf>, Value)>;
// The folder of a package.json and its `browser` map.
pub(super) type Browser = Option<(PathBuf, Rc<BrowserMap>)>;

pub(super) fn native_specifier(path: &Path) -> Result<String> {
  let components: Vec<_> = path.components().collect();
  if let Some(index) = components
    .iter()
    .rposition(|component| component.as_os_str() == "node_modules")
  {
    return Ok(
      components[index + 1..]
        .iter()
        .map(|component| component.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/"),
    );
  }
  for directory in path.parent().unwrap().ancestors() {
    let manifest = directory.join("package.json");
    if !manifest.is_file() {
      continue;
    }
    let metadata: Value = serde_json::from_str(crate::unmarked(&fs::read_to_string(manifest)?))?;
    if let Some(name) = metadata["name"].as_str() {
      let parts: Vec<_> = name.split('/').collect();
      ensure!(
        !name.contains('\\')
          && parts
            .iter()
            .all(|part| !part.is_empty() && *part != "." && *part != "..")
          && (parts.len() == 1 || (parts.len() == 2 && name.starts_with('@'))),
        "Invalid package name for native addon: {name}"
      );
      return Ok(format!(
        "{name}/{}",
        path
          .strip_prefix(directory)?
          .to_string_lossy()
          .replace('\\', "/")
      ));
    }
  }
  let directory = path.parent().context("Native addon has no parent")?;
  let package = directory
    .file_name()
    .context("Native addon needs a package directory")?
    .to_string_lossy();
  Ok(format!(
    "{package}/{}",
    path.file_name().unwrap().to_string_lossy()
  ))
}

// Node ignores `module`. Like esbuild, node realms prefer `main` and require() never uses `module`.
pub(super) fn entry_fields(renderer: bool, require: bool) -> &'static [&'static str] {
  match (renderer, require) {
    (true, true) => &["browser", "main"],
    (true, false) => &["browser", "module", "main"],
    (false, true) => &["main"],
    (false, false) => &["main", "module"],
  }
}

// With `shared`, the build reads the package.json of a folder once and watches it.
// The extensions that a path without one can have, in the order that they are tried.
pub(super) const MODULE_EXTENSIONS: [&str; 9] = [
  "ts", "tsx", "mts", "js", "jsx", "mjs", "cjs", "json", "node",
];
// Like esbuild, a package that also ships its TypeScript sources runs its JavaScript.
pub(super) const PACKAGE_EXTENSIONS: [&str; 9] = [
  "js", "jsx", "mjs", "cjs", "ts", "tsx", "mts", "json", "node",
];

pub(super) fn resolve_file(
  path: &Path,
  fields: &[&str],
  shared: Option<&Shared>,
) -> Result<PathBuf> {
  if path.is_file() {
    return exact_case(path, path.canonicalize()?);
  }
  let typescript = path
    .extension()
    .is_some_and(|extension| matches!(extension.to_str(), Some("js" | "jsx" | "mjs" | "cjs")));
  let extensions = if in_packages(path) {
    PACKAGE_EXTENSIONS
  } else {
    MODULE_EXTENSIONS
  };
  for candidate in extensions
    .iter()
    .map(|extension| {
      let mut candidate = path.as_os_str().to_owned();
      candidate.push(".");
      candidate.push(extension);
      PathBuf::from(candidate)
    })
    .chain(
      ["ts", "tsx", "mts", "cts"]
        .iter()
        .filter(|_| typescript)
        .map(|extension| path.with_extension(extension)),
    )
  {
    if candidate.is_file() {
      return exact_case(&candidate, candidate.canonicalize()?);
    }
  }
  if path.is_dir() {
    let manifest = path.join("package.json");
    if let Some(metadata) = match shared {
      Some(shared) if manifest.is_file() => shared.manifest(&manifest).ok(),
      Some(_) => None,
      None => fs::read_to_string(&manifest)
        .ok()
        .and_then(|source| serde_json::from_str(crate::unmarked(&source)).ok())
        .map(Rc::new),
    } && let Some(entry) = fields
      .iter()
      .find_map(|key| metadata.get(*key).and_then(Value::as_str))
      && !matches!(entry.trim_end_matches('/'), "" | ".")
      && let Ok(target) = resolve_file(&path.join(entry), fields, shared)
    {
      return Ok(target);
    }
    for extension in extensions {
      let candidate = path.join(format!("index.{extension}"));
      if candidate.is_file() {
        return exact_case(&candidate, candidate.canonicalize()?);
      }
    }
  }
  bail!(
    "Cannot resolve {}: tried the extensions .ts .tsx .mts .js .jsx .mjs .cjs .json .node{}{}",
    path.display(),
    if typescript {
      ", .ts in place of .js"
    } else {
      ""
    },
    if path.is_dir() {
      ", the package.json entry and index files of the folder"
    } else {
      ""
    }
  )
}

// macOS and Windows find a file with another letter case, and Linux doesn't. So a wrong case fails here too.
fn exact_case(path: &Path, real: PathBuf) -> Result<PathBuf> {
  for (asked, found) in path.components().rev().zip(real.components().rev()) {
    let (std::path::Component::Normal(asked), std::path::Component::Normal(found)) = (asked, found)
    else {
      break;
    };
    if asked != found {
      ensure!(
        !asked.eq_ignore_ascii_case(found),
        "Cannot resolve {}: the file is {}, with another letter case",
        path.display(),
        real.display()
      );
      break;
    }
  }
  Ok(real)
}

pub(super) fn exported(
  exports: &Value,
  key: &str,
  condition: &dyn Fn(&str) -> bool,
  imports: bool,
) -> Result<String> {
  let mut replacement = None;
  let selected = if let Some(map) = exports
    .as_object()
    .filter(|map| imports || map.keys().any(|k| k.starts_with(['.', '#'])))
  {
    if let Some(value) = map.get(key) {
      value
    } else {
      let (prefix, suffix, value) = map
        .iter()
        .filter_map(|(pattern, value)| {
          let (prefix, suffix) = pattern.split_once('*')?;
          (key.starts_with(prefix)
            && key.ends_with(suffix)
            && key.len() >= prefix.len() + suffix.len())
          .then_some((prefix, suffix, value))
        })
        .max_by_key(|(prefix, suffix, _)| (prefix.len(), suffix.len()))
        .with_context(|| format!("Package does not export {key}"))?;
      replacement = Some(&key[prefix.len()..key.len() - suffix.len()]);
      value
    }
  } else {
    ensure!(key == ".", "Package does not export {key}");
    exports
  };
  let mut candidates = vec![selected];
  let mut path = None;
  while let Some(value) = candidates.pop() {
    match value {
      Value::String(value) => {
        path = Some(value.as_str());
        break;
      }
      Value::Array(values) => candidates.extend(values.iter().rev()),
      Value::Object(values) => candidates.extend(
        values
          .iter()
          .filter(|(key, _)| condition(key))
          .map(|(_, value)| value)
          .rev(),
      ),
      Value::Null => break,
      _ => {}
    }
  }
  let value = path.context("Package has no supported export condition")?;
  Ok(match replacement {
    Some(replacement) => value.replace('*', replacement),
    None => value.to_owned(),
  })
}

thread_local! {
    static DOWNLOADS: RefCell<HashMap<String, String>> = RefCell::default();
}

pub(super) fn is_remote(path: &Path) -> bool {
  path
    .to_str()
    .is_some_and(|path| path.starts_with("https://") || path.starts_with("http://"))
}

pub(super) fn remote_base(directory: &Path) -> Option<url::Url> {
  is_remote(directory)
    .then(|| url::Url::parse(&format!("{}/", directory.to_str()?)).ok())
    .flatten()
}

pub(super) fn remote(
  directory: &Path,
  reference: &str,
  http: bool,
) -> Result<Option<(PathBuf, String)>> {
  let mut url = match remote_base(directory) {
    Some(base) => {
      ensure!(
        reference.contains(':') || reference.starts_with(['.', '/']),
        "Bare import {reference:?} is not supported in remote files: {base}"
      );
      base.join(reference)?
    }
    None if reference.contains("://") || reference.starts_with("//") => {
      url::Url::parse(reference).with_context(|| format!("Invalid URL: {reference}"))?
    }
    None => return Ok(None),
  };
  ensure!(
    matches!(url.scheme(), "http" | "https"),
    "Only local files and HTTP URLs can be imported: {url}"
  );
  ensure!(
    http,
    "Importing {url} needs the httpImport feature. Add \"httpImport\" to \"features\" in package.json"
  );
  url.set_fragment(None);
  let source = match DOWNLOADS.with_borrow(|downloads| downloads.get(url.as_str()).cloned()) {
    Some(source) => source,
    None => {
      let source = String::from_utf8(omapp_runtime::download(url.as_str())?)
        .with_context(|| format!("{url} is not UTF-8"))?;
      DOWNLOADS.with_borrow_mut(|downloads| downloads.insert(url.to_string(), source.clone()));
      source
    }
  };
  let mut path = url.to_string();
  // Keep an empty fragment on directory URLs: `parent()` removes the trailing slash.
  if url.path().ends_with('/') && url.query().is_none() {
    path.push('#');
  }
  Ok(Some((PathBuf::from(path), source)))
}
