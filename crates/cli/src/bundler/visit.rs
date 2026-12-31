use super::{
  Builder, Cached, Compiled, Entry, Realm, Transform, attributed,
  css::{Composed, css, css_module},
  expand_braces, glob, is_asset,
  module::{Awaits, Export, Import, Imports, Module, TopLevelAwait, Writes},
  property, report,
  resolve::{
    ELECTRON, EMPTY, PACKAGES, entry_fields, in_packages, is_remote, native_specifier, resolve_file,
  },
  web_view_tag,
};
use anyhow::{Context, Result, bail, ensure};
use oxc_allocator::{Allocator, ArenaVec, TakeIn};
use oxc_ast::{ast::*, builder::AstBuilder};
use oxc_ast_visit::{Visit, VisitMut, walk, walk_mut};
use oxc_codegen::{Codegen, CodegenOptions};
use oxc_parser::Parser;
use oxc_react_compiler::{CompileResult, PluginOptions};
use oxc_semantic::SemanticBuilder;
use oxc_span::{GetSpan, SourceType};
use oxc_transformer::{JsxRuntime, TransformOptions, Transformer};
use serde_json::{Value, json};
use std::{
  collections::{BTreeSet, HashMap, VecDeque},
  fmt::Write,
  fs,
  path::{Path, PathBuf},
  rc::Rc,
};

// The `type` of a `with` clause.
fn clause_type<'c>(clause: Option<&'c WithClause>) -> Option<&'c str> {
  clause?
    .with_entries
    .iter()
    .find(|entry| entry.key.as_js_str().as_str() == Some("type"))?
    .value
    .value
    .as_str()
}

impl Builder {
  pub(super) fn visit(&mut self, entry: Entry) -> Result<usize> {
    let (path, inline, _) = &entry;
    let inline_html = inline.is_some() && path.extension().is_some_and(|e| e == "html");
    let key = if inline_html {
      self.inlined += 1;
      let mut key = path.clone().into_os_string();
      key.push(format!("#{}", self.inlined));
      PathBuf::from(key)
    } else {
      path.clone()
    };
    if let Some(&id) = self.ids.get(&key) {
      return Ok(id);
    }
    let id = self.id(key);
    self.queue.push_back((id, entry));
    Ok(id)
  }

  // Builds the modules that `visit()` found. A loop, not recursion, so a long import chain needs no large stack.
  pub(super) fn drain(&mut self) -> Result<()> {
    let threads = self.shared.threads;
    let (jobs, queue) = std::sync::mpsc::channel::<(Job, std::sync::mpsc::Sender<Done>)>();
    let queue = std::sync::Mutex::new(queue);
    std::thread::scope(|scope| {
      let jobs = jobs;
      let mut workers = 0;
      let mut pending = VecDeque::new();
      while !self.queue.is_empty() {
        // Prepare only the next modules in link order. Drop each tree as soon as it is linked.
        if threads > 1 && (workers > 0 || self.queue.len() > 1) {
          while workers < threads.min(self.queue.len()) {
            let queue = &queue;
            std::thread::Builder::new()
              .stack_size(64 << 20)
              .spawn_scoped(scope, move || {
                loop {
                  let Ok((job, reply)) = queue.lock().unwrap().recv() else {
                    break;
                  };
                  let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| job.run()));
                  if let Ok(done) = result {
                    let _ = reply.send(done);
                  }
                }
              })?;
            workers += 1;
          }
          for (id, (path, inline, _)) in self.queue.iter().take(threads).skip(pending.len()) {
            let result = if inline.is_none() && path.is_absolute() && plain(&self.shared, path) {
              let (transform, react) = self.options(path)?;
              let (reply, result) = std::sync::mpsc::channel();
              let job = Job {
                path: path.clone(),
                transform,
                react,
                production: self.shared.production,
                hash: self.shared.cache.is_some(),
                cached: self.graph.modules.get(id).map(|cached| cached.hash),
              };
              jobs.send((job, reply)).expect("Build threads stopped");
              Some(result)
            } else {
              None
            };
            pending.push_back(result);
          }
        }
        let (id, entry) = self.queue.pop_front().unwrap();
        let (hash, prepared) = pending
          .pop_front()
          .flatten()
          .and_then(|result| result.recv().ok())
          .unwrap_or_default();
        self.build(id, entry, hash, prepared)?;
      }
      Ok(())
    })
  }

  fn options(&self, path: &Path) -> Result<(Transform, bool)> {
    let dependency = in_packages(path)
      || path == Path::new(EMPTY)
      || path
        .ancestors()
        .any(|root| self.package_roots.contains(root));
    let config = if dependency || !path.is_absolute() {
      None
    } else {
      self
        .shared
        .tsconfig(path.parent().unwrap_or(Path::new(".")))?
    };
    let transform = config.map_or_else(Transform::default, |config| config.transform.clone());
    let react = self.realm == Realm::Renderer
      && !dependency
      && self
        .shared
        .enabled(omapp_runtime::bundle::Feature::ReactCompiler);
    Ok((transform, react))
  }

  fn build(
    &mut self,
    id: usize,
    (path, inline, origin): Entry,
    hash: Option<u64>,
    prepared: Option<Prepared>,
  ) -> Result<()> {
    let inline_html = inline.is_some() && path.extension().is_some_and(|e| e == "html");
    if self.realm == Realm::Renderer && self.shared.preload.as_ref() == Some(&path) {
      self.define(
        id,
        Module {
          preload: true,
          linked: true,
          ..Module::default()
        },
      );
      return Ok(());
    }
    if inline.is_none()
      && path
        .extension()
        .is_some_and(|extension| extension == "node")
    {
      ensure!(
        self.realm != Realm::Renderer,
        "Native addons are unavailable in page scripts. Use a preload script."
      );
      self.shared.files.borrow_mut().insert(path.clone());
      let (name, file) = if self.shared.compiling_loaders {
        let file = self.runtime_path(&path)?;
        (file.clone(), Some(file))
      } else {
        let name = native_specifier(&path)?;
        self.shared.addons.borrow_mut().insert(path);
        (name, None)
      };
      self.define(
        id,
        Module {
          code: format!(
            "module.exports=globalThis.__omappLoadAddon({});",
            json!(name)
          ),
          commonjs: true,
          file,
          ..Module::default()
        },
      );
      return Ok(());
    }
    // Like the module, the cache keys on the content of the file, so a change in the same second is no hit.
    let hash = hash.or_else(|| {
      (self.shared.cache.is_some() && inline.is_none())
        .then(|| fs::read(&path).ok().map(|source| super::hash_of(&source)))
        .flatten()
    });
    let folder = path.parent().unwrap_or(Path::new("."));
    let (transform, react) = self.options(&path)?;
    let cached = self
      .graph
      .modules
      .get(&id)
      .filter(|cached| Some(cached.hash) == hash && cached.transform == transform)
      .cloned();
    if let Some(cached) = cached {
      self
        .shared
        .webview
        .set(self.shared.webview.get() | cached.webview);
      self.shared.files.borrow_mut().insert(path.clone());
      let mut valid = true;
      for (base, specifier, require, dep) in &cached.requests {
        if self.resolve(base, specifier, *require).ok() != Some(*dep) {
          valid = false;
          break;
        }
      }
      match cached.compiled {
        Compiled::Line(line, map) if valid && !self.shared.optimize => {
          self.lines[id] = Some(self.dev_line(&line, map.as_deref())?);
          return Ok(());
        }
        Compiled::Module(module) if valid && self.shared.optimize => {
          let mut module = Module::clone(&module);
          module.pure = self.pure(&path)?;
          if module.commonjs {
            module.file = Some(self.runtime_path(&path)?);
          }
          self
            .dynamic
            .extend(module.imported.iter().chain(&module.required));
          self.modules[id] = module;
          return Ok(());
        }
        _ => {}
      }
    }
    let _phase = super::trace::phase(super::trace::PARSE);
    let outer = std::mem::take(&mut self.requests);
    let mut loaded = None;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let loader = self
      .shared
      .loaders
      .clone()
      .filter(|_| inline.is_none())
      .and_then(|loaders| {
        let (index, (_, module)) = loaders
          .modules
          .iter()
          .enumerate()
          .filter(|(_, (suffix, _))| name.ends_with(suffix.as_str()))
          .max_by_key(|(_, (suffix, _))| suffix.len())?;
        Some((index, module.clone(), loaders))
      });
    let prepared =
      prepared.filter(|prepared| prepared.transform == transform && prepared.react == react);
    let (allocator, source, ready) = match prepared {
      Some(prepared) => {
        self.shared.files.borrow_mut().insert(path.clone());
        let ready = (prepared.program, prepared.scoping, prepared.types);
        (prepared.allocator, prepared.source, Some(ready))
      }
      None => (Box::<Allocator>::default(), String::new(), None),
    };
    let source = if ready.is_some() {
      source
    } else if let Some(source) = inline {
      source
    } else if path == Path::new(EMPTY) {
      "module.exports={};".into()
    } else if let Some((index, module, loaders)) = loader {
      self.shared.files.borrow_mut().insert(path.clone());
      let (code, source_type, map) = (|| -> Result<_> {
        let content = fs::read_to_string(&path)?;
        let args = json!({
          "filename": path.to_string_lossy(),
          "content": content,
          "isDev": !self.shared.production,
        });
        loaders
          .engine
          .call("__omappLoad", &[&index.to_string(), &args.to_string()])?;
        let mut delay = 0;
        let result = loop {
          let result = loaders.engine.call("__omappLoaded", &[])?;
          if result != "undefined" {
            break result;
          }
          if delay < 0 {
            ensure!(
              loaders.engine.call("__omappAlive", &[])? == "true",
              "load() did not settle"
            );
            let _ = loaders.woken.recv();
          } else if delay > 0 {
            let _ = loaders
              .woken
              .recv_timeout(std::time::Duration::from_millis(delay as u64));
          }
          delay = loaders.engine.tick()?;
        };
        let mut result: Value = serde_json::from_str(&result)?;
        if let Some(error) = result["error"].as_str() {
          bail!("{error}");
        }
        let value = result["value"].take();
        let source_type = match value["type"].as_str() {
          Some("js") => SourceType::mjs(),
          Some("jsx") => SourceType::jsx(),
          Some("ts") => SourceType::ts(),
          Some("tsx") => SourceType::tsx(),
          _ => bail!("load() must return a type of js, jsx, ts or tsx"),
        };
        let code = value["code"]
          .as_str()
          .context("load() must return code as a string")?;
        let map = match &value["map"] {
          Value::Null => None,
          Value::String(map) => Some(map.clone()),
          map => Some(map.to_string()),
        };
        Ok((code.to_owned(), source_type, map))
      })()
      .with_context(|| format!("Loader {module} failed on {}", path.display()))?;
      loaded = Some((source_type, map));
      code
    } else {
      self.shared.files.borrow_mut().insert(path.clone());
      match path.extension().and_then(|e| e.to_str()).unwrap_or("") {
        "html" => {
          ensure!(
            self.realm == Realm::Main,
            "HTML imports are only supported in main"
          );
          format!(
            "export default {};",
            serde_json::to_string(&self.shared.html(&path)?)?
          )
        }
        "css" if name.ends_with(".module.css") => {
          let text = css(&path, None, &mut Vec::new(), &self.shared)?;
          let hash = super::app_relative(&self.shared.root, &path)
            .as_os_str()
            .as_encoded_bytes()
            .iter()
            .fold(0xcbf2_9ce4_8422_2325_u64, |hash, &byte| {
              (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)
            });
          let (text, names) = css_module(&text, &format!("{:06x}", hash & 0xff_ffff))?;
          let mut code = String::new();
          let mut files: Vec<&str> = Vec::new();
          let mut classes = String::new();
          for (local, list) in &names {
            let _ = write!(classes, "{}:", json!(local));
            for (index, composed) in list.iter().enumerate() {
              let space = if index == 0 { "" } else { "+' '+" };
              match composed {
                Composed::Name(name) => {
                  let _ = write!(classes, "{space}{}", json!(name));
                }
                Composed::Imported(file, name) => {
                  let at = files
                    .iter()
                    .position(|known| known == file)
                    .unwrap_or_else(|| {
                      let _ = write!(code, "import c{} from {};", files.len(), json!(file));
                      files.push(file);
                      files.len() - 1
                    });
                  let _ = write!(classes, "{space}c{at}[{}]", json!(name));
                }
              }
            }
            classes.push(',');
          }
          if self.realm == Realm::Renderer {
            let _ = write!(
              code,
              "const sheet=document.createElement('style');sheet.textContent={};document.head.append(sheet);",
              json!(text)
            );
          }
          let _ = write!(code, "const classes={{{classes}}};export default classes;");
          for (index, (local, _)) in names
            .iter()
            .filter(|(local, _)| super::identifier(local) && local != "default")
            .enumerate()
          {
            let _ = write!(
              code,
              "const k{index}=classes[{}];export{{k{index} as {}}};",
              json!(local),
              json!(local)
            );
          }
          code
        }
        "css" if self.realm == Realm::Renderer => {
          let text = json!(css(&path, None, &mut Vec::new(), &self.shared)?);
          // `omapp dev` finds the sheets of a page in this code, to swap their text.
          if !self.shared.production {
            self.requests = outer;
            self.define(
              id,
              Module {
                code: format!(
                  "const $omappDefault=$omappImport.style({});",
                  json!([path.to_string_lossy(), text])
                ),
                exports: vec![("default".into(), Export::Local("$omappDefault".into()))],
                linked: true,
                ..Module::default()
              },
            );
            return Ok(());
          }
          format!(
            "const sheet=document.createElement('style');sheet.textContent={text};document.head.append(sheet);export default {text};"
          )
        }
        "css" => "export default '';".to_owned(),
        "json" => {
          let value: Value = serde_json::from_str(crate::unmarked(&fs::read_to_string(&path)?))
            .with_context(|| format!("Invalid JSON in {}", path.display()))?;
          // Like esbuild, each top-level key that is a name is a named export too.
          let mut code = format!(
            "const json=JSON.parse({});export{{json as default,json as 'module.exports'}};",
            serde_json::to_string(&value.to_string())?
          );
          for (index, key) in value
            .as_object()
            .into_iter()
            .flat_map(|object| object.keys())
            .filter(|key| super::identifier(key) && *key != "default")
            .enumerate()
          {
            let _ = write!(
              code,
              "const k{index}=json.{key};export{{k{index} as {key:?}}};"
            );
          }
          code
        }
        _ if let Some(name) = self.shared.asset_name(&path) => {
          format!("export default {};", json!(format!("app:///{name}")))
        }
        _ => {
          fs::read_to_string(&path).with_context(|| format!("Cannot read {}", path.display()))?
        }
      }
    };
    let source_type = if inline_html {
      SourceType::tsx()
    } else if let Some((source_type, _)) = loaded {
      source_type
    } else {
      SourceType::from_path(&path).unwrap_or(SourceType::mjs())
    };
    let (mut program, scoping, types) = match ready {
      Some(ready) => ready,
      None => prepare(
        &allocator,
        &source,
        source_type,
        &path,
        &transform,
        react,
        self.shared.production,
      )?,
    };
    let esm = program.body.iter().any(Statement::is_module_declaration);
    let references = scoping.root_unresolved_references();
    let mut top = TopLevelAwait(0, None);
    top.visit_program(&program);
    let asynchronous = top.0;
    let module_extension = path.extension().is_some_and(|e| e == "mjs" || e == "mts");
    if let Some(offset) = top.1
      && (esm || asynchronous > 0 || module_extension)
    {
      bail!(
        "Top-level return cannot be used inside an ECMAScript module, at {}",
        place(&path, &source, offset)
      );
    }
    // Like esbuild, a file with no `import`, `export` or top-level `await` that names `module` or `exports` is
    // CommonJS. `typeof require` and `require('x')` work in an ES module, so they don't count. Other uses of
    // `require`, `__dirname` and `__filename` count too: only the CommonJS wrapper gives them outside main.
    let commonjs = !esm
      && asynchronous == 0
      && !module_extension
      && (top.1.is_some()
        || path.extension().is_some_and(|e| e == "cjs" || e == "cts")
        || ["module", "exports", "__dirname", "__filename"]
          .iter()
          .any(|name| references.contains_key(*name))
        || references.get("require").is_some_and(|ids| {
          struct Free<'r>(&'r [oxc_semantic::ReferenceId], usize);
          impl<'a> Visit<'a> for Free<'_> {
            fn visit_unary_expression(&mut self, unary: &UnaryExpression<'a>) {
              if unary.operator != UnaryOperator::Typeof
                || !matches!(&unary.argument, Expression::Identifier(name) if self.0.contains(&name.reference_id()))
              {
                walk::walk_unary_expression(self, unary);
              }
            }
            fn visit_call_expression(&mut self, call: &CallExpression<'a>) {
              if matches!(&call.callee, Expression::Identifier(name) if self.0.contains(&name.reference_id()))
                && matches!(call.arguments.as_slice(), [Argument::StringLiteral(_)])
              {
                return;
              }
              walk::walk_call_expression(self, call);
            }
            fn visit_identifier_reference(&mut self, name: &IdentifierReference<'a>) {
              self.1 += usize::from(self.0.contains(&name.reference_id()));
            }
          }
          let mut free = Free(ids, 0);
          free.visit_program(&program);
          free.1 > 0
        }));
    // Direct `eval` needs import names in scope, so only those modules keep the `with` scope.
    let linked = !commonjs && !references.contains_key("eval");
    let mut linker = Linker {
      builder: self,
      allocator: &allocator,
      ast: AstBuilder::from_program(&allocator, &program),
      scoping: &scoping,
      path: &path,
      folder,
      source: &source,
      commonjs,
      // CSS keeps no record of its `@import` and `url()` files, so it can't be cached.
      cacheable: hash.is_some() && !path.extension().is_some_and(|e| e == "html" || e == "css"),
      imported: Vec::new(),
      eager: Vec::new(),
      required: Vec::new(),
      requires: Vec::new(),
      lenient: in_packages(&path)
        || is_remote(&path)
        || path.as_os_str().as_encoded_bytes().starts_with(b"omapp:"),
      spawners: HashMap::new(),
      paths: HashMap::new(),
      followed: false,
      dead: false,
      views: Vec::new(),
      guests: Vec::new(),
      resolved: serde_json::Map::new(),
      dynamic_require: false,
      error: None,
      webview: (!in_packages(&path) && !path.to_string_lossy().starts_with("omapp:"))
        .then_some(false),
    };
    for statement in &program.body {
      match statement {
        Statement::VariableDeclaration(declaration) => linker.record(declaration),
        Statement::ImportDeclaration(import) => {
          for specifier in import.specifiers.iter().flatten() {
            let (local, export) = match specifier {
              ImportDeclarationSpecifier::ImportSpecifier(specifier) => {
                (&specifier.local, Some(specifier.imported.name()))
              }
              ImportDeclarationSpecifier::ImportDefaultSpecifier(specifier) => {
                (&specifier.local, None)
              }
              ImportDeclarationSpecifier::ImportNamespaceSpecifier(specifier) => {
                (&specifier.local, None)
              }
            };
            if let Some(module) = import.source.value.as_str()
              && let Some(name) = spawner(module, export.as_deref())
            {
              linker.spawners.insert(local.symbol_id(), name);
            }
          }
        }
        _ => {}
      }
    }
    linker.visit_program(&mut program);
    if let Some(error) = linker.error {
      return Err(error);
    }
    // Native compilers often compute the name of their platform package in require().
    if linker.dynamic_require
      && linker.builder.shared.compiling_loaders
      && let Some(file) = folder
        .ancestors()
        .map(|dir| dir.join("package.json"))
        .find(|file| file.is_file())
      && let Some(optional) =
        linker.builder.shared.manifest(&file)?["optionalDependencies"].as_object()
    {
      linker.cacheable = false;
      for name in optional.keys() {
        if let Ok((addon, None)) = linker.builder.locate(folder, name, true)
          && addon.extension().is_some_and(|ext| ext == "node")
        {
          linker
            .resolved
            .insert(name.clone(), linker.builder.runtime_path(&addon)?.into());
          linker.builder.visit((addon, None, None))?;
        }
      }
    }
    let (cacheable, imported, eager, mut required, resolved, webview) = (
      linker.cacheable,
      linker.imported,
      linker.eager,
      linker.required,
      linker.resolved,
      linker.webview == Some(true),
    );
    self.shared.webview.set(self.shared.webview.get() | webview);
    let ast = AstBuilder::from_program(&allocator, &program);
    let mut imports = Vec::new();
    let mut exports = Vec::new();
    let mut stars = Vec::new();
    let mut bindings = HashMap::new();
    let mut aliases = Vec::new();
    let mut defers = Vec::new();
    // In source order, the order that the modules run in.
    let mut deps = Vec::new();
    // Eager `import.meta.glob()` modules run before this one, like static imports.
    for (dep, name) in eager {
      if !deps.contains(&dep) {
        deps.push(dep);
      }
      if !imports.iter().any(|import: &Import| import.dep == dep) {
        imports.push(Import {
          dep,
          local: Some(format!("$omappN{dep}")),
          name: "*".into(),
        });
      }
      // A named import checks that the module has the export, as a static import does.
      if let Some(name) = name {
        imports.push(Import {
          dep,
          local: Some(format!("$omappG{}", imports.len())),
          name,
        });
      }
    }
    let mut body = ArenaVec::new_in(&ast);
    let code = source.as_str();
    for statement in program.body {
      let source = match &statement {
        Statement::ImportDeclaration(s) => Some((&s.source, s.with_clause.as_deref())),
        Statement::ExportFromDeclaration(s) => Some((&s.source, s.with_clause.as_deref())),
        Statement::ExportAllDeclaration(s) => Some((&s.source, s.with_clause.as_deref())),
        _ => None,
      };
      let resolved = match source {
        Some((source, clause)) => {
          let specifier = attributed(
            source.value.as_str().context("Invalid module path")?,
            clause_type(clause),
          );
          let (target, inline) = self.locate(folder, &specifier, false).with_context(|| {
            format!(
              "Cannot resolve {specifier:?} imported in {}",
              place(&path, code, source.span.start)
            )
          })?;
          let dep = self.visit((target, inline, None))?;
          self
            .requests
            .push((folder.to_owned(), specifier.clone(), false, dep));
          let defer = matches!(&statement, Statement::ImportDeclaration(import) if import.phase == Some(ImportPhase::Defer));
          if !defer && !deps.contains(&dep) {
            deps.push(dep);
          }
          Some((dep, specifier))
        }
        None => None,
      };
      match (statement, resolved) {
        (Statement::ImportDeclaration(import), Some((dep, source))) => {
          // A deferred module runs when its namespace is first read, so it is no dependency.
          if import.phase == Some(ImportPhase::Defer) {
            self.dynamic.insert(dep);
            required.push(dep);
            defers.push(dep);
            for specifier in import.unbox().specifiers.into_iter().flatten() {
              let code = allocator.alloc_str(&format!(
                "const {}=$omappImport.defer({dep});",
                specifier.local().name
              ));
              let parsed = Parser::new(&allocator, code, SourceType::mjs()).parse();
              body.splice(0..0, parsed.program.body);
            }
            continue;
          }
          imports.push(Import {
            dep,
            local: None,
            name: "*".into(),
          });
          for specifier in import.unbox().specifiers.into_iter().flatten() {
            let symbol = specifier.local().symbol_id();
            if types.contains(&symbol) {
              continue;
            }
            let local = specifier.local().name.to_string();
            let name = match specifier {
              ImportDeclarationSpecifier::ImportSpecifier(specifier) => {
                let name = specifier.imported.name().to_string();
                ensure!(
                  !matches!(source.as_str(), "electron" | "omapp")
                    || ELECTRON.contains(&name.as_str()),
                  "{source}.{name} is not supported (imported in {})",
                  path.display()
                );
                name
              }
              ImportDeclarationSpecifier::ImportDefaultSpecifier(_) => "default".into(),
              ImportDeclarationSpecifier::ImportNamespaceSpecifier(_) => "*".into(),
            };
            bindings.insert(symbol, (dep, name.clone()));
            imports.push(Import {
              dep,
              local: Some(local),
              name,
            });
          }
        }
        (Statement::ExportDeclaration(export), _) => {
          let declaration = export.unbox().declaration;
          let names = match &declaration {
            Declaration::VariableDeclaration(variable) => variable
              .declarations
              .iter()
              .flat_map(|declaration| declaration.id.get_binding_identifiers())
              .map(|id| id.name.to_string())
              .collect::<Vec<_>>(),
            Declaration::FunctionDeclaration(function) => vec![
              function
                .id
                .as_ref()
                .context("Missing export name")?
                .name
                .to_string(),
            ],
            Declaration::ClassDeclaration(class) => vec![
              class
                .id
                .as_ref()
                .context("Missing export name")?
                .name
                .to_string(),
            ],
            _ => bail!("Unsupported export in {}", path.display()),
          };
          for name in names {
            exports.push((name.clone(), Export::Local(name)));
          }
          body.push(Statement::from(declaration));
        }
        (Statement::ExportNamedDeclaration(export), _) => {
          for specifier in &export.specifiers {
            if let ModuleExportName::IdentifierReference(ident) = &specifier.local
              && let Some(symbol) = ident
                .reference_id
                .get()
                .and_then(|reference| scoping.get_reference(reference).symbol_id())
            {
              aliases.push((exports.len(), symbol));
            }
            exports.push((
              specifier.exported.name().to_string(),
              Export::Local(specifier.local.name().to_string()),
            ));
          }
        }
        (Statement::ExportFromDeclaration(export), Some((dep, source))) => {
          imports.push(Import {
            dep,
            local: None,
            name: "*".into(),
          });
          for specifier in &export.specifiers {
            let local = format!("$omappRe{}", imports.len());
            let name = specifier.local.name().to_string();
            ensure!(
              !matches!(source.as_str(), "electron" | "omapp")
                || name == "default"
                || ELECTRON.contains(&name.as_str()),
              "{source}.{name} is not supported (exported in {})",
              path.display()
            );
            let value = if linked {
              Export::Reexport(dep, name.clone())
            } else {
              Export::Local(local.clone())
            };
            imports.push(Import {
              dep,
              local: Some(local),
              name,
            });
            exports.push((specifier.exported.name().to_string(), value));
          }
        }
        (Statement::ExportAllDeclaration(export), Some((dep, _))) => {
          if let Some(name) = &export.exported {
            let local = format!("$omappRe{}", imports.len());
            let value = if linked {
              Export::Reexport(dep, "*".into())
            } else {
              Export::Local(local.clone())
            };
            imports.push(Import {
              dep,
              local: Some(local),
              name: "*".into(),
            });
            exports.push((name.name().to_string(), value));
          } else {
            stars.push(dep);
          }
        }
        (Statement::ExportDefaultDeclaration(export), _) => {
          let span = export.span;
          // An anonymous function or class gets the name `default`, unless a class has a static `name`.
          let named = |class: &Class| {
            class.body.body.iter().any(|element| {
              element.r#static()
                && element
                  .static_name()
                  .is_some_and(|name| name.as_str() == Some("name"))
            })
          };
          let (statement, anonymous) = match export.unbox().declaration {
            ExportDefaultDeclarationKind::FunctionDeclaration(mut function) => {
              let anonymous = function.id.is_none();
              let id = function
                .id
                .get_or_insert_with(|| BindingIdentifier::new(span, "$omappDefault", &ast));
              exports.push(("default".into(), Export::Local(id.name.to_string())));
              (Statement::FunctionDeclaration(function), anonymous)
            }
            ExportDefaultDeclarationKind::ClassDeclaration(mut class) => {
              let anonymous = class.id.is_none() && !named(&class);
              let id = class
                .id
                .get_or_insert_with(|| BindingIdentifier::new(span, "$omappDefault", &ast));
              exports.push(("default".into(), Export::Local(id.name.to_string())));
              (Statement::ClassDeclaration(class), anonymous)
            }
            declaration => {
              let expression = declaration.into_expression();
              let anonymous = expression.is_anonymous_function_definition()
                && !matches!(expression.without_parentheses(), Expression::ClassExpression(class) if named(class));
              exports.push(("default".into(), Export::Local("$omappDefault".into())));
              let declaration = Statement::new_variable_declaration(
                span,
                VariableDeclarationKind::Const,
                ArenaVec::from_array_in(
                  [VariableDeclarator::new(
                    span,
                    BindingPattern::BindingIdentifier(BindingIdentifier::boxed(
                      span,
                      "$omappDefault",
                      &ast,
                    )),
                    None,
                    Some(expression),
                    false,
                    &ast,
                  )],
                  &ast,
                ),
                false,
                &ast,
              );
              (declaration, anonymous)
            }
          };
          body.push(statement);
          if anonymous {
            let code =
              "Object.defineProperty($omappDefault,'name',{value:'default',configurable:true});";
            let mut program = Parser::new(&allocator, code, SourceType::mjs())
              .parse()
              .program;
            Spans(span).visit_program(&mut program);
            body.extend(program.body);
          }
        }
        (statement, _) => body.push(statement),
      }
    }
    if asynchronous == 1 {
      let mut awaits = Awaits(AstBuilder::from_counter(&allocator, program.next_node_id));
      for statement in body.iter_mut() {
        awaits.visit_statement(statement);
      }
    }
    if linked {
      let mut imports = Imports {
        ast: AstBuilder::from_counter(&allocator, program.next_node_id),
        allocator: &allocator,
        scoping: &scoping,
        bindings: &bindings,
      };
      for statement in body.iter_mut() {
        imports.visit_statement(statement);
      }
      for (index, symbol) in aliases {
        if let Some((dep, name)) = bindings.get(&symbol) {
          exports[index].1 = Export::Reexport(*dep, name.clone());
        }
      }
    }
    program.body = body;
    program.hashbang = None;
    let mut live = BTreeSet::new();
    if self.shared.optimize && linked {
      let mut writes = Writes {
        scoping: &scoping,
        late: false,
        live: BTreeSet::new(),
      };
      writes.visit_program(&program);
      live = writes.live;
    }
    let output = Codegen::new()
      .with_options(CodegenOptions {
        ascii_only: true,
        source_map_path: (!self.shared.optimize || self.shared.source_maps).then(|| path.clone()),
        ..CodegenOptions::default()
      })
      .build(&program);
    let mut module = Module {
      code: output.code,
      deps,
      imports,
      exports,
      stars,
      live,
      imported,
      required,
      defers,
      commonjs,
      interop: commonjs && self.realm == Realm::Renderer,
      linked,
      asynchronous,
      builtin: path
        .to_str()
        .and_then(|path| path.strip_prefix("omapp:"))
        .is_some_and(|specifier| specifier.starts_with("node:") || PACKAGES.contains(&specifier)),
      ..Module::default()
    };
    if commonjs {
      module.file = Some(self.runtime_path(&path)?);
      module.resolved = resolved;
    }
    if let Some(map) = output.map {
      let map = super::html::Position::offset(map, origin);
      let map = match loaded.as_ref().and_then(|(_, map)| map.as_deref()) {
        Some(input) => map
          .compose(
            oxc_sourcemap::SourceMap::from_json_string(input)
              .map_err(|error| anyhow::anyhow!("{error:?}"))
              .with_context(|| {
                format!("Invalid source map from the loader of {}", path.display())
              })?,
          )
          .to_json_string(),
        None => map.to_json_string(),
      };
      let mut map: Value = serde_json::from_str(&map)?;
      // The runtime adds one line before the module body, so the source map starts with an empty line.
      map["mappings"] = format!(";{}", map["mappings"].as_str().unwrap()).into();
      module.map = Some(map);
      module.url = Some(if is_remote(&path) {
        path.to_string_lossy().trim_end_matches('#').into()
      } else {
        url::Url::from_file_path(std::path::absolute(&path)?)
          .map(String::from)
          .unwrap_or_else(|_| path.to_string_lossy().into())
      });
    }
    let requests = std::mem::replace(&mut self.requests, outer);
    let compiled = if self.shared.optimize {
      module.pure = self.pure(&path)?;
      let compiled = cacheable.then(|| Compiled::Module(Rc::new(module.clone())));
      self.modules[id] = module;
      compiled
    } else {
      let map = if !matches!(self.realm, Realm::Guest | Realm::GuestPage)
        && self
          .shared
          .cache
          .as_ref()
          .is_some_and(|cache| cache.dev_maps.is_some())
      {
        module.map.take().map(|mut map| {
          // Devtools only needs the original paths and the position table.
          let sources = map["sources"].take();
          let own_source = sources.as_array().is_some_and(|sources| sources.len() == 1)
            && module
              .url
              .as_deref()
              .and_then(|url| url.strip_prefix("file://"))
              .is_some_and(|path| sources[0] == path);
          Rc::new(super::DevMap {
            own_source,
            data: json!({"sources": sources, "mappings": map["mappings"].take()}).to_string(),
          })
        })
      } else {
        None
      };
      let guest = matches!(self.realm, Realm::Guest | Realm::GuestPage);
      let line: Rc<str> = module.line(id, guest).into();
      self.lines[id] = Some(self.dev_line(&line, map.as_deref())?);
      cacheable.then_some(Compiled::Line(line, map))
    };
    if let (Some(compiled), Some(hash)) = (compiled, hash) {
      self.graph.changed = true;
      self.graph.modules.insert(
        id,
        Cached {
          hash,
          transform,
          webview,
          compiled,
          requests,
        },
      );
    }
    Ok(())
  }
}

impl Builder {
  // Whether the package of a module says that it has no side effects.
  fn pure(&self, path: &Path) -> Result<bool> {
    let package = self.shared.package_of(path);
    Ok(
      match package
        .as_ref()
        .map(|(root, manifest)| (*root, &manifest["sideEffects"]))
      {
        Some((_, Value::Bool(false))) => true,
        Some((root, Value::Array(patterns))) => {
          let relative = path
            .strip_prefix(root)?
            .to_string_lossy()
            .replace('\\', "/");
          !patterns
            .iter()
            .filter_map(Value::as_str)
            .flat_map(expand_braces)
            .any(|pattern| {
              let pattern = pattern.trim_start_matches("./");
              if pattern.contains('/') {
                glob(pattern.as_bytes(), relative.as_bytes())
              } else {
                glob(format!("**/{pattern}").as_bytes(), relative.as_bytes())
              }
            })
        }
        _ => false,
      },
    )
  }
}

// Parses and transforms a module. Build threads run it ahead for the files that a bundle reads.
pub(super) fn prepare<'a>(
  allocator: &'a Allocator,
  source: &'a str,
  source_type: SourceType,
  path: &Path,
  transform: &Transform,
  react: bool,
  production: bool,
) -> Result<(
  Program<'a>,
  oxc_semantic::Scoping,
  Vec<oxc_semantic::SymbolId>,
)> {
  // Node.js allows a top-level `return` in CommonJS. The builder refuses it in ES modules.
  let parsed = Parser::new(allocator, source, source_type)
    .with_options(oxc_parser::ParseOptions {
      allow_return_outside_function: true,
      ..Default::default()
    })
    .parse();
  if !parsed.diagnostics.is_empty() {
    return Err(report(parsed.diagnostics, path, source));
  }
  let mut program = parsed.program;
  // oxc doesn't lower standard decorators.
  if !transform.legacy_decorators && source.contains('@') {
    struct First(Option<u32>);
    impl<'a> Visit<'a> for First {
      fn visit_decorator(&mut self, decorator: &Decorator<'a>) {
        self.0.get_or_insert(decorator.span.start);
      }
    }
    let mut first = First(None);
    first.visit_program(&program);
    if let Some(offset) = first.0 {
      bail!(
        "Standard decorators are not supported, at {}. For TypeScript decorators, set \"experimentalDecorators\": true in tsconfig.json",
        place(path, source, offset)
      );
    }
  }
  let semantic = SemanticBuilder::new()
    .with_check_syntax_error(true)
    .with_enum_eval(true)
    .with_build_nodes(react)
    .build(&program);
  if !semantic.diagnostics.is_empty() {
    return Err(report(semantic.diagnostics, path, source));
  }
  // The React Compiler must run on the program as parsed, before any other transform.
  let compiled = react.then(|| {
    oxc_react_compiler::compile(
      &program,
      &semantic.semantic,
      allocator,
      PluginOptions::default(),
    )
  });
  let mut scoping = semantic.semantic.into_scoping();
  // The React compiler can erase type references and assign new symbol IDs.
  let type_names: Vec<_> = program
    .body
    .iter()
    .filter_map(|statement| match statement {
      Statement::ImportDeclaration(import) => import.specifiers.as_ref(),
      _ => None,
    })
    .flatten()
    .filter_map(|specifier| {
      let local = specifier.local();
      let symbol = local.symbol_id();
      let mut references = scoping.get_resolved_references(symbol).peekable();
      (references.peek().is_some() && references.all(|r| r.is_type())).then_some(local.name)
    })
    .collect();
  match compiled {
    Some(CompileResult::Success {
      output: Some(output),
      ..
    }) => {
      output.transform(&mut program);
      scoping = SemanticBuilder::new()
        .with_enum_eval(true)
        .build(&program)
        .semantic
        .into_scoping();
    }
    Some(CompileResult::Fatal { diagnostics }) => {
      return Err(report(diagnostics, path, source));
    }
    _ => {}
  }
  for name in scoping.symbol_names().chain(
    scoping
      .root_unresolved_references()
      .keys()
      .map(|name| name.as_str()),
  ) {
    ensure!(
      !name.starts_with("$omapp"),
      "Reserved omapp identifier: {name}"
    );
  }
  let types = type_names
    .into_iter()
    .filter_map(|name| scoping.get_root_binding(name))
    .collect();
  let mut options = TransformOptions::default();
  options.jsx.development = !production;
  options.typescript.only_remove_type_imports = true;
  if transform.classic {
    options.jsx.runtime = JsxRuntime::Classic;
    options.jsx.pragma = transform.factory.clone();
    options.jsx.pragma_frag = transform.fragment.clone();
    if let Some(factory) = &transform.factory {
      options.typescript.jsx_pragma = factory.clone().into();
    }
    if let Some(fragment) = &transform.fragment {
      options.typescript.jsx_pragma_frag = fragment.clone().into();
    }
  }
  options.jsx.import_source = transform.import_source.clone();
  options.decorator.legacy = transform.legacy_decorators;
  options.decorator.emit_decorator_metadata = transform.decorator_metadata;
  options.assumptions.set_public_class_fields = transform.assign_fields;
  options.typescript.remove_class_fields_without_initializer = transform.assign_fields;
  let transformed =
    Transformer::new(allocator, path, &options).build_with_scoping(scoping, &mut program);
  if !transformed.diagnostics.is_empty() {
    return Err(report(transformed.diagnostics, path, source));
  }
  Ok((program, transformed.scoping, types))
}

// A module that a build thread parsed and transformed ahead.
struct Prepared {
  // The program points into the source and the allocator, so it must drop first.
  program: Program<'static>,
  scoping: oxc_semantic::Scoping,
  types: Vec<oxc_semantic::SymbolId>,
  source: String,
  allocator: Box<Allocator>,
  transform: Transform,
  react: bool,
}

// SAFETY: one thread at a time holds a prepared module, and nothing outside of it points into it.
unsafe impl Send for Prepared {}

// A file that a module reads as it is, with no loader.
fn plain(shared: &super::Shared, path: &Path) -> bool {
  let name = path.file_name().unwrap_or_default().to_string_lossy();
  path != Path::new(EMPTY)
    && !matches!(
      path.extension().and_then(|e| e.to_str()),
      Some("html" | "css" | "json" | "node")
    )
    && shared.asset_name(path).is_none()
    && shared.loaders.as_ref().is_none_or(|loaders| {
      !loaders
        .modules
        .iter()
        .any(|(suffix, _)| name.ends_with(suffix.as_str()))
    })
}

struct Job {
  path: PathBuf,
  transform: Transform,
  react: bool,
  production: bool,
  // With a cache, the hash of the file, and the hash of its cached module.
  hash: bool,
  cached: Option<u64>,
}

// A prepared module, or none when the file is the same as in the cache, with the hash of the file.
type Done = (Option<u64>, Option<Prepared>);

impl Job {
  fn run(self) -> Done {
    let _phase = super::trace::phase(super::trace::PARSE);
    let Ok(source) = fs::read(&self.path) else {
      return (None, None);
    };
    let hash = self.hash.then(|| super::hash_of(&source));
    if hash.is_some() && hash == self.cached {
      return (hash, None);
    }
    let Ok(source) = String::from_utf8(source) else {
      return (hash, None);
    };
    let allocator = Box::<Allocator>::default();
    let source_type = SourceType::from_path(&self.path).unwrap_or(SourceType::mjs());
    let Ok((program, scoping, types)) = prepare(
      &allocator,
      &source,
      source_type,
      &self.path,
      &self.transform,
      self.react,
      self.production,
    ) else {
      return (hash, None);
    };
    // SAFETY: the program points only into `source` and `allocator`, which move to the heap places that it keeps.
    let program = unsafe { std::mem::transmute::<Program<'_>, Program<'static>>(program) };
    let prepared = Prepared {
      program,
      scoping,
      types,
      source,
      allocator,
      transform: self.transform,
      react: self.react,
    };
    (hash, Some(prepared))
  }
}

// Gives new code the span of the code it replaces.
struct Spans(oxc_span::Span);

impl VisitMut<'_> for Spans {
  fn visit_span(&mut self, span: &mut oxc_span::Span) {
    *span = self.0;
  }
}

#[derive(Default)]
struct Glob {
  eager: bool,
  exhaustive: bool,
  import: Option<String>,
  query: String,
  base: Option<String>,
  // `require()` calls in place of `import()`, for a computed `require()` name.
  require: bool,
}

struct Linker<'a, 'b> {
  builder: &'b mut Builder,
  allocator: &'a Allocator,
  ast: AstBuilder<'a>,
  scoping: &'b oxc_semantic::Scoping,
  path: &'b Path,
  folder: &'b Path,
  source: &'b str,
  commonjs: bool,
  cacheable: bool,
  imported: Vec<usize>,
  eager: Vec<(usize, Option<String>)>,
  required: Vec<usize>,
  resolved: serde_json::Map<String, Value>,
  dynamic_require: bool,
  requires: Vec<oxc_semantic::SymbolId>,
  // The bindings of `Worker`, `fork` and `utilityProcess`, and of the modules that have them.
  // A package can't fail the build for a name that the build can't read.
  lenient: bool,
  spawners: HashMap<oxc_semantic::SymbolId, &'static str>,
  // The paths that `const` bindings hold, and the options of system web views.
  paths: HashMap<oxc_semantic::SymbolId, PathBuf>,
  followed: bool,
  // Inside a branch that the build mode turns off, like `if (process.env.NODE_ENV === 'development')`.
  dead: bool,
  views: Vec<oxc_span::Span>,
  // The `webPreferences` of the `will-attach-webview` listeners.
  guests: Vec<oxc_semantic::SymbolId>,
  error: Option<anyhow::Error>,
  // Whether app code names a system web view. In packages only a JSX call that makes an `<iframe>` counts,
  // because React DOM and others name all HTML tags.
  webview: Option<bool>,
}

impl<'a> Linker<'a, '_> {
  fn page(&mut self, target: PathBuf) -> Result<&'a str> {
    self.cacheable = false;
    let name = self.builder.shared.page(target)?;
    Ok(self.allocator.alloc_str(&format!("app:///{name}")))
  }

  // The object of `import.meta.glob()`, as Vite makes it: keys relative to the base, and functions that import
  // the files, or with `eager` the modules.
  fn glob(
    &mut self,
    patterns: &[String],
    options: &Glob,
    span: oxc_span::Span,
  ) -> Result<Expression<'a>> {
    self.cacheable = false;
    let root = self.builder.shared.root.clone();
    let here = self.folder.canonicalize()?;
    let base = match &options.base {
      Some(base) => match base.strip_prefix('/') {
        Some(base) => root.join(base),
        None => self.folder.join(base),
      }
      .canonicalize()
      .with_context(|| format!("Cannot find the import.meta.glob base {base}"))?,
      None => here.clone(),
    };
    let relative = |from: &Path, path: &Path| {
      let relative = super::app_relative(from, path)
        .to_string_lossy()
        .replace('\\', "/");
      if relative.starts_with("../") {
        relative
      } else {
        format!("./{relative}")
      }
    };
    let mut found = std::collections::BTreeMap::new();
    for pattern in patterns {
      let (negative, pattern) = match pattern.strip_prefix('!') {
        Some(pattern) => (true, pattern),
        None => (false, pattern.as_str()),
      };
      ensure!(
        pattern.starts_with(['.', '/']),
        "An import.meta.glob pattern must start with ./, ../ or /: {pattern} in {}",
        self.path.display()
      );
      for pattern in expand_braces(pattern) {
        let (rooted, pattern) = match pattern.strip_prefix('/') {
          Some(pattern) => (true, pattern.to_owned()),
          None => (false, pattern),
        };
        // The folders before the first segment with a wildcard are fixed.
        let segments: Vec<&str> = pattern.split('/').collect();
        let fixed = segments
          .iter()
          .position(|segment| segment.contains(['*', '?', '[']))
          .unwrap_or(segments.len() - 1);
        let mut folder = if rooted { root.clone() } else { base.clone() };
        for segment in &segments[..fixed] {
          folder.push(segment);
        }
        let rest = segments[fixed..].join("/");
        let deep = rest.contains('/') || rest.contains("**");
        let mut pending = vec![(folder, String::new())];
        while let Some((folder, prefix)) = pending.pop() {
          let Ok(entries) = fs::read_dir(&folder) else {
            continue;
          };
          // `omapp dev` rebuilds when a file is added to a folder of this mark.
          self
            .builder
            .shared
            .files
            .borrow_mut()
            .insert(folder.join("*"));
          for entry in entries.flatten() {
            let Ok(name) = entry.file_name().into_string() else {
              continue;
            };
            if !options.exhaustive && (name.starts_with('.') || name == "node_modules") {
              continue;
            }
            let path = folder.join(&name);
            let name = format!("{prefix}{name}");
            // A computed `require()` takes only the files that it can load, and a folder by its index file.
            let module = |name: &str| {
              name.rsplit_once('.').is_some_and(|(stem, extension)| {
                super::resolve::PACKAGE_EXTENSIONS.contains(&extension)
                  && !(matches!(extension, "ts" | "mts") && stem.ends_with(".d"))
              })
            };
            if path.is_dir() {
              if deep {
                pending.push((path, format!("{name}/")));
              } else if options.require
                && !negative
                && glob(rest.as_bytes(), name.as_bytes())
                && let Some(index) = super::resolve::PACKAGE_EXTENSIONS
                  .iter()
                  .map(|extension| path.join(format!("index.{extension}")))
                  .find(|index| index.is_file())
                && let Ok(index) = index.canonicalize()
              {
                let key = relative(&base, &index);
                found.insert(index, key);
              }
            } else if glob(rest.as_bytes(), name.as_bytes())
              && (!options.require || module(&name))
              && let Ok(path) = path.canonicalize()
              && path != self.path
              && Some(&path) != self.path.canonicalize().ok().as_ref()
            {
              if negative {
                found.remove(&path);
              } else {
                let key = if rooted {
                  format!(
                    "/{}",
                    super::app_relative(&root, &path)
                      .to_string_lossy()
                      .replace('\\', "/")
                  )
                } else {
                  relative(&base, &path)
                };
                found.insert(path, key);
              }
            }
          }
        }
      }
    }
    let mut entries: Vec<_> = found.into_iter().collect();
    entries.sort_by(|a, b| a.1.cmp(&b.1));
    // Like Node, a computed `require()` also finds a file by its name without the extension, and a folder by its
    // index file, in the order that Node tries them.
    let mut aliases = HashMap::<String, (usize, usize)>::new();
    if options.require {
      for (index, (_, key)) in entries.iter().enumerate() {
        let Some((stem, extension)) = key.rsplit_once('.') else {
          continue;
        };
        let Some(rank) = super::resolve::PACKAGE_EXTENSIONS
          .iter()
          .position(|known| *known == extension)
        else {
          continue;
        };
        for (alias, rank) in [
          (Some(stem), rank),
          (stem.strip_suffix("/index"), 100 + rank),
        ] {
          if let Some(alias) = alias
            && entries
              .binary_search_by(|entry| entry.1.as_str().cmp(alias))
              .is_err()
            && aliases.get(alias).is_none_or(|known| known.0 > rank)
          {
            aliases.insert(alias.to_owned(), (rank, index));
          }
        }
      }
    }
    let mut keys = vec![Vec::new(); entries.len()];
    for (alias, (_, index)) in aliases {
      keys[index].push(alias);
    }
    let mut code = String::from("({");
    for ((path, key), mut keys) in entries.into_iter().zip(keys) {
      keys.push(key);
      let specifier = format!("{}{}", relative(&here, &path), options.query);
      let dep = self
        .builder
        .resolve(self.folder, &specifier, options.require)?;
      self.builder.requests.push((
        self.folder.to_owned(),
        specifier.clone(),
        options.require,
        dep,
      ));
      let member = options
        .import
        .as_ref()
        .map(|name| format!("[{}]", json!(name)))
        .unwrap_or_default();
      if options.require {
        self.builder.dynamic.insert(dep);
        self.required.push(dep);
        let specifier = if self.builder.realm == Realm::Renderer {
          String::new()
        } else {
          format!(",{}", json!(specifier))
        };
        for key in keys {
          let _ = write!(code, "{}:()=>$omappRequire({dep}{specifier}),", json!(key));
        }
      } else if options.eager {
        let import = (dep, options.import.clone().filter(|name| name != "*"));
        if !self.eager.contains(&import) {
          self.eager.push(import);
        }
        let _ = write!(code, "{}:$omappN{dep}{member},", json!(keys[0]));
      } else {
        self.builder.dynamic.insert(dep);
        self.imported.push(dep);
        let then = if member.is_empty() {
          String::new()
        } else {
          format!(".then(m=>m{member})")
        };
        let _ = write!(code, "{}:()=>$omappImport({dep}){then},", json!(keys[0]));
      }
    }
    code.push_str("})");
    self.parse(span, &code)
  }

  // The specifier of a module that a path names, like `new URL('./a.mjs', import.meta.url)` or
  // `join(__dirname, './a.cjs')`.
  fn local_specifier(&mut self, source: &Expression<'a>) -> Option<&'a str> {
    let mut path = PathBuf::new();
    for component in self.local_path(source)?.components() {
      match component {
        std::path::Component::ParentDir => {
          path.pop();
        }
        std::path::Component::CurDir => {}
        component => path.push(component),
      }
    }
    // The bundle keeps the specifier, so it has no path of the build machine. A path out of the folder is a real
    // path, like the file that a package name resolves to, which can change with no change of this module.
    let relative = match path.strip_prefix(self.folder) {
      Ok(relative) => relative.to_owned(),
      Err(_) => {
        self.cacheable = false;
        super::app_relative(&self.folder.canonicalize().ok()?, &path)
      }
    };
    let relative = relative.to_str()?.replace('\\', "/");
    Some(self.allocator.alloc_str(&if relative.starts_with("../") {
      relative
    } else {
      format!("./{relative}")
    }))
  }

  fn code(&self, span: oxc_span::Span) -> &str {
    self
      .source
      .get(span.start as usize..span.end as usize)
      .unwrap_or_default()
  }

  // The build can't add a module when it can't read its name, so the code would fail when it runs. `feature` lets
  // `import()` load a URL then.
  fn unknown(&self, span: oxc_span::Span, feature: Option<&str>) -> anyhow::Error {
    anyhow::anyhow!(
      "Unknown import {} in {}: the build must read the module name. Use a string literal or a path from import.meta.url or __dirname{}",
      self.code(span),
      place(self.path, self.source, span.start),
      feature.map_or_else(String::new, |feature| format!(
        ", or enable the {feature} feature to import a URL when the code runs"
      ))
    )
  }

  fn global(&self, ident: &IdentifierReference<'a>) -> bool {
    self
      .scoping
      .get_reference(ident.reference_id())
      .symbol_id()
      .is_none()
  }

  // The new code takes the span of the code it replaces: its own spans can point past the end of the source.
  fn parse(&self, span: oxc_span::Span, code: &str) -> Result<Expression<'a>> {
    let mut expression = Parser::new(
      self.allocator,
      self.allocator.alloc_str(code),
      SourceType::mjs(),
    )
    .parse_expression()
    .map_err(|_| anyhow::anyhow!("Cannot rewrite {code} in {}", self.path.display()))?;
    Spans(span).visit_expression(&mut expression);
    Ok(expression)
  }

  // Keeps the paths of `const` bindings and the `require()` bindings of worker and child process functions, so code
  // can name them before or after.
  fn record(&mut self, declaration: &VariableDeclaration<'a>) {
    for declarator in &declaration.declarations {
      if let Some(Expression::CallExpression(call)) = declarator.init.as_ref()
        && let Expression::Identifier(callee) = &call.callee
        && callee.name == "require"
        && self.global(callee)
        && let [Argument::StringLiteral(module)] = call.arguments.as_slice()
        && let Some(module) = module.value.as_str()
      {
        match &declarator.id {
          BindingPattern::BindingIdentifier(name) => {
            if let Some(module) = spawner(module, None) {
              self.spawners.insert(name.symbol_id(), module);
            }
          }
          BindingPattern::ObjectPattern(pattern) => {
            for property in &pattern.properties {
              if let BindingPattern::BindingIdentifier(local) = &property.value
                && let Some(export) = property.key.static_name()
                && let Some(name) = spawner(module, export.as_js_str().as_str())
              {
                self.spawners.insert(local.symbol_id(), name);
              }
            }
          }
          _ => {}
        }
      }
      if declaration.kind == VariableDeclarationKind::Const
        && let (BindingPattern::BindingIdentifier(name), Some(init)) =
          (&declarator.id, declarator.init.as_ref())
        && let Some(path) = self.local_path(init)
      {
        self.paths.insert(name.symbol_id(), path);
      }
    }
  }

  fn local_path(&mut self, expression: &Expression<'a>) -> Option<PathBuf> {
    let folder = self.folder.to_owned();
    // A `?worker` stub module has the path of its worker file with the query.
    let file = || {
      self
        .path
        .to_str()
        .and_then(|path| {
          path
            .strip_suffix("?worker")
            .or_else(|| path.strip_suffix("?sharedworker"))
        })
        .map_or_else(|| self.path.to_owned(), PathBuf::from)
    };
    let meta =
      |object: &Expression<'a>| matches!(object.get_inner_expression(), Expression::ImportMeta(_));
    let relative = |text: Option<&'a str>| {
      text.filter(|text| !text.contains(':') && !text.starts_with(['/', '\\']))
    };
    let literal = |argument: &Argument<'a>| match argument {
      Argument::StringLiteral(text) => relative(text.value.as_str()),
      _ => None,
    };
    match expression.get_inner_expression() {
      Expression::Identifier(name) if self.global(name) => match name.name.as_str() {
        "__filename" => Some(file()),
        "__dirname" => Some(folder),
        _ => None,
      },
      Expression::Identifier(name) => {
        let symbol = self
          .scoping
          .get_reference(name.reference_id())
          .symbol_id()?;
        let path = self.paths.get(&symbol).cloned();
        self.followed |= path.is_some();
        path
      }
      Expression::StaticMemberExpression(member) => match member.property.name.as_str() {
        "url" | "filename" if meta(&member.object) => Some(file()),
        "dirname" if meta(&member.object) => Some(folder),
        "href" | "pathname" => self.local_path(&member.object),
        _ => None,
      },
      Expression::NewExpression(url) if url.callee.is_specific_id("URL") => {
        match url.arguments.as_slice() {
          [file] => self.local_path(file.as_expression()?),
          [specifier, base] => Some(
            self
              .local_path(base.as_expression()?)
              .filter(|base| base.is_file())?
              .parent()?
              .join(literal(specifier)?),
          ),
          _ => None,
        }
      }
      Expression::BinaryExpression(sum) if sum.operator == BinaryOperator::Addition => {
        let Expression::StringLiteral(tail) = &sum.right else {
          return None;
        };
        Some(
          self
            .local_path(&sum.left)?
            .join(relative(tail.value.as_str()?.strip_prefix('/'))?),
        )
      }
      Expression::TemplateLiteral(template) => {
        let ([folder], [head, tail]) =
          (template.expressions.as_slice(), template.quasis.as_slice())
        else {
          return None;
        };
        let tail = tail.value.cooked.as_ref()?.as_str()?.strip_prefix('/');
        Some(
          self
            .local_path(folder)
            .filter(|_| head.value.raw.is_empty())?
            .join(relative(tail)?),
        )
      }
      Expression::CallExpression(call) => {
        let (name, object) = match call.callee.get_inner_expression() {
          Expression::Identifier(name) => (name.name.as_str(), None),
          Expression::StaticMemberExpression(member) => {
            (member.property.name.as_str(), Some(&member.object))
          }
          _ => return None,
        };
        let first = call.arguments.first();
        match (name, call.arguments.len()) {
          ("resolve", 1)
            if object.is_some_and(|object| meta(object) || object.is_specific_id("require")) =>
          {
            let specifier = literal(first?)?;
            if specifier.starts_with('.') {
              return Some(folder.join(specifier));
            }
            // other names are packages, not files next to this one.
            let require = !object.is_some_and(meta);
            match self.builder.locate(&folder, specifier, require) {
              Ok((path, None)) if path.is_file() => Some(path),
              _ => None,
            }
          }
          ("toString", 0) => self.local_path(object?),
          ("String" | "fileURLToPath", 1) => self.local_path(first?.as_expression()?),
          ("dirname", 1) => self
            .local_path(first?.as_expression()?)?
            .parent()
            .map(Path::to_owned),
          ("join" | "resolve", _) => {
            let mut path = self.local_path(first?.as_expression()?)?;
            for argument in &call.arguments[1..] {
              path.push(literal(argument)?);
            }
            Some(path)
          }
          _ => None,
        }
      }
      _ => None,
    }
  }
}

impl<'a> VisitMut<'a> for Linker<'a, '_> {
  fn visit_variable_declarator(&mut self, declarator: &mut VariableDeclarator<'a>) {
    if let (BindingPattern::BindingIdentifier(name), Some(Expression::CallExpression(call))) =
      (&declarator.id, declarator.init.as_ref())
      && self.builder.realm != Realm::Renderer
      && match call.callee.get_inner_expression() {
        Expression::Identifier(callee) => callee.name == "createRequire",
        Expression::StaticMemberExpression(callee) => callee.property.name == "createRequire",
        _ => false,
      }
    {
      self.requires.push(name.symbol_id());
    }
    walk_mut::walk_variable_declarator(self, declarator);
  }

  fn visit_if_statement(&mut self, statement: &mut IfStatement<'a>) {
    self.visit_expression(&mut statement.test);
    let (dead, test) = (self.dead, truthy(&statement.test));
    self.dead = dead || test == Some(false);
    self.visit_statement(&mut statement.consequent);
    if let Some(alternate) = &mut statement.alternate {
      self.dead = dead || test == Some(true);
      self.visit_statement(alternate);
    }
    self.dead = dead;
  }

  fn visit_conditional_expression(&mut self, conditional: &mut ConditionalExpression<'a>) {
    self.visit_expression(&mut conditional.test);
    let (dead, test) = (self.dead, truthy(&conditional.test));
    self.dead = dead || test == Some(false);
    self.visit_expression(&mut conditional.consequent);
    self.dead = dead || test == Some(true);
    self.visit_expression(&mut conditional.alternate);
    self.dead = dead;
  }

  fn visit_logical_expression(&mut self, logical: &mut LogicalExpression<'a>) {
    self.visit_expression(&mut logical.left);
    let dead = self.dead;
    self.dead = dead
      || match logical.operator {
        LogicalOperator::And => truthy(&logical.left) == Some(false),
        LogicalOperator::Or => truthy(&logical.left) == Some(true),
        LogicalOperator::Coalesce => false,
      };
    self.visit_expression(&mut logical.right);
    self.dead = dead;
  }

  fn visit_variable_declaration(&mut self, declaration: &mut VariableDeclaration<'a>) {
    self.record(declaration);
    walk_mut::walk_variable_declaration(self, declaration);
  }

  fn visit_import_specifier(&mut self, specifier: &mut ImportSpecifier<'a>) {
    let imported = specifier.imported.name();
    if imported == "WebContentsView"
      && let Some(webview) = &mut self.webview
    {
      *webview = true;
    }
  }

  fn visit_identifier_name(&mut self, name: &mut IdentifierName<'a>) {
    if name.name == "WebContentsView"
      && let Some(webview) = &mut self.webview
    {
      *webview = true;
    }
  }

  fn visit_identifier_reference(&mut self, name: &mut IdentifierReference<'a>) {
    if name.name == "WebContentsView"
      && let Some(webview) = &mut self.webview
    {
      *webview = true;
    }
  }

  fn visit_call_expression(&mut self, call: &mut CallExpression<'a>) {
    // TypeScript's UMD wrapper passes the CommonJS bindings to a factory.
    if self.commonjs
      && matches!(
        call.callee.get_inner_expression(),
        Expression::FunctionExpression(_)
      )
      && let [Argument::FunctionExpression(factory)] = call.arguments.as_slice()
      && let [require, exports, ..] = factory.params.items.as_slice()
      && let BindingPattern::BindingIdentifier(local) = &require.pattern
      && local.name == "require"
      && matches!(&exports.pattern, BindingPattern::BindingIdentifier(id) if id.name == "exports")
    {
      self.requires.push(local.symbol_id());
    }
    if let [Argument::StringLiteral(event), listener] = call.arguments.as_slice()
      && event.value == "will-attach-webview"
      && let Some(preferences) = match listener {
        Argument::ArrowFunctionExpression(listener) => listener.params.items.get(1),
        Argument::FunctionExpression(listener) => listener.params.items.get(1),
        _ => None,
      }
      && let BindingPattern::BindingIdentifier(name) = &preferences.pattern
    {
      self.guests.push(name.symbol_id());
    }
    let callee = match &call.callee {
      Expression::Identifier(name) => Some(name.name.as_str()),
      Expression::StaticMemberExpression(member) => Some(member.property.name.as_str()),
      _ => None,
    };
    let jsx = matches!(
      callee,
      Some("jsx" | "jsxs" | "jsxDEV" | "_jsx" | "_jsxs" | "_jsxDEV" | "h")
    ) || callee == Some("createElement")
      && !matches!(&call.callee, Expression::StaticMemberExpression(member)
        if matches!(&member.object, Expression::Identifier(object) if object.name != "React"));
    if jsx
      && matches!(call.arguments.first(), Some(Argument::StringLiteral(tag)) if tag.value == "iframe")
    {
      self.webview = Some(true);
    }
    walk_mut::walk_call_expression(self, call);
  }

  fn visit_string_literal(&mut self, literal: &mut StringLiteral<'a>) {
    if let Some(webview) = &mut self.webview {
      *webview |= literal.value.as_str().is_some_and(web_view_tag);
    }
  }

  fn visit_template_element(&mut self, element: &mut TemplateElement<'a>) {
    if let Some(webview) = &mut self.webview {
      *webview |= web_view_tag(&element.value.raw);
    }
  }

  fn visit_property_key(&mut self, key: &mut PropertyKey<'a>) {
    if !matches!(
      key,
      PropertyKey::StringLiteral(_) | PropertyKey::TemplateLiteral(_)
    ) {
      walk_mut::walk_property_key(self, key);
    }
  }

  fn visit_expression(&mut self, expression: &mut Expression<'a>) {
    if self.error.is_some() {
      return;
    }
    let result = (|| -> Result<()> {
      let span = expression.span();
      if self.builder.realm == Realm::Renderer
        && !is_remote(self.path)
        && let Some(value) = match &*expression {
          Expression::StringLiteral(literal) => literal.value.as_str(),
          Expression::TemplateLiteral(template) if template.expressions.is_empty() => template
            .quasis[0]
            .value
            .cooked
            .as_ref()
            .and_then(|v| v.as_str()),
          _ => None,
        }
        && value.starts_with('/')
      {
        // A root-relative path of an app file names the bundled file. A `srcset` list of such paths, each with a
        // density or width, names each one.
        let builder = &mut self.builder;
        let mut asset = |file: &str, sheets: bool| -> Result<Option<String>> {
          let Some(file) = file.strip_prefix('/') else {
            return Ok(None);
          };
          if !Path::new(file)
            .extension()
            .is_some_and(|extension| is_asset(extension) || sheets && extension == "css")
          {
            return Ok(None);
          }
          match builder.shared.root.join(file).canonicalize() {
            Ok(path) if path.starts_with(&builder.shared.root) => builder.url_of(&path),
            _ => Ok(None),
          }
        };
        let mut urls = asset(value, true)?.unwrap_or_default();
        if urls.is_empty() {
          let mut candidates = Vec::new();
          for candidate in value.split(',') {
            let url = match candidate.split_whitespace().collect::<Vec<_>>()[..] {
              [file, descriptor]
                if descriptor
                  .strip_suffix(['x', 'w'])
                  .is_some_and(|number| number.parse::<f32>().is_ok_and(|number| number > 0.)) =>
              {
                asset(file, false)?.map(|url| candidate.replacen(file, &url, 1))
              }
              _ => None,
            };
            let Some(url) = url else {
              candidates.clear();
              break;
            };
            candidates.push(url);
          }
          urls = candidates.join(",");
        }
        if !urls.is_empty() {
          self.cacheable = false;
          let value = self.allocator.alloc_str(&urls);
          *expression = Expression::new_string_literal(span, value, None, &self.ast);
          return Ok(());
        }
      }
      // As in a browser, `importScripts()` runs an app file as a classic script, so its top-level names are globals.
      if self.builder.realm == Realm::Renderer
        && let Expression::CallExpression(call) = &mut *expression
        && let Expression::Identifier(callee) = &call.callee
        && callee.name == "importScripts"
        && self.global(callee)
      {
        for index in 0..call.arguments.len() {
          // A relative URL in a worker is relative to the worker file.
          let path = match &call.arguments[index] {
            Argument::StringLiteral(text) => text
              .value
              .as_str()
              .filter(|text| !text.contains(':') && !text.starts_with("//"))
              .map(|text| match text.strip_prefix('/') {
                Some(text) => self.builder.shared.root.join(text),
                None => self.folder.join(text),
              }),
            argument => argument
              .as_expression()
              .and_then(|argument| self.local_path(argument)),
          };
          let Some(path) = path else {
            continue;
          };
          let path = resolve_file(&path, entry_fields(true, false), Some(&self.builder.shared))
            .with_context(|| format!("Cannot find the script {}", path.display()))?;
          self.cacheable = false;
          let index_of = self.builder.shared.classic(&path)?;
          let value = self
            .allocator
            .alloc_str(&format!("app:///script-{index_of}.js"));
          let span = call.arguments[index].span();
          call.arguments[index] =
            Expression::new_string_literal(span, value, None, &self.ast).into();
        }
      }
      let (scoping, spawners) = (self.scoping, &self.spawners);
      let bound = |name: &IdentifierReference<'a>| {
        let symbol = scoping.get_reference(name.reference_id()).symbol_id();
        (
          symbol.is_none(),
          symbol.and_then(|symbol| spawners.get(&symbol).copied()),
        )
      };
      let name = |callee: &Expression<'a>| match callee.get_inner_expression() {
        Expression::Identifier(name) => Some(bound(name).1.unwrap_or(name.name.as_str())),
        Expression::StaticMemberExpression(member) => Some(member.property.name.as_str()),
        _ => None,
      };
      // Whether the callee is `Worker` of `worker_threads`, or `fork` of `child_process` or `utilityProcess`, and not
      // another function with such a name.
      let spawns = |callee: &Expression<'a>| match callee.get_inner_expression() {
        Expression::Identifier(name) => match bound(name) {
          (global, None) => global && name.name == "Worker",
          (_, Some(name)) => matches!(name, "Worker" | "fork"),
        },
        Expression::StaticMemberExpression(member) => {
          let owner = match member.object.get_inner_expression() {
            Expression::Identifier(object) => bound(object).1,
            Expression::StaticMemberExpression(object)
              if object.property.name == "utilityProcess"
                && matches!(object.object.get_inner_expression(), Expression::Identifier(module) if bound(module).1 == Some("electron")) =>
            {
              Some("utilityProcess")
            }
            _ => None,
          };
          matches!(
            (owner, member.property.name.as_str()),
            (Some("worker_threads"), "Worker") | (Some("child_process" | "utilityProcess"), "fork")
          )
        }
        _ => false,
      };
      let view = match &*expression {
        Expression::NewExpression(view)
          if matches!(name(&view.callee), Some("WebContentsView" | "BrowserView")) =>
        {
          match view.arguments.first() {
            Some(Argument::ObjectExpression(options)) => Some(options.span),
            _ => None,
          }
        }
        _ => None,
      };
      let script = match expression {
        Expression::NewExpression(worker)
          if matches!(name(&worker.callee), Some("Worker" | "SharedWorker")) =>
        {
          let strict = spawns(&worker.callee);
          Some((&mut worker.arguments, strict))
        }
        // With `execPath`, another program like `node` runs the file as it is.
        Expression::CallExpression(fork)
          if self.builder.realm != Realm::Renderer
            && name(&fork.callee) == Some("fork")
            && !fork.arguments.iter().any(|argument| {
              matches!(argument, Argument::ObjectExpression(options) if options.properties.iter().any(|property| {
                matches!(property, ObjectPropertyKind::ObjectProperty(property) if property.key.is_specific_static_name("execPath"))
              }))
            }) =>
        {
          let strict = spawns(&fork.callee);
          Some((&mut fork.arguments, strict))
        }
        _ => None,
      };
      self.followed = false;
      if let Some((arguments, strict)) = script
        && !self.dead
        && let Some(source) = arguments.first().and_then(Argument::as_expression)
      {
        // Main and preload code of the app can start only a script of the bundle.
        let strict = strict && !self.lenient && self.builder.realm != Realm::Renderer;
        let source_span = source.span();
        match self.local_path(source) {
          Some(path) => match resolve_file(
            &path,
            entry_fields(self.builder.realm == Realm::Renderer, false),
            Some(&self.builder.shared),
          ) {
            Ok(path) => {
              self.cacheable = false;
              let index = self.builder.script_chunk(path)?;
              let value = self
                .allocator
                .alloc_str(&format!("app:///script-{index}.js"));
              arguments[0] =
                Expression::new_string_literal(source_span, value, None, &self.ast).into();
            }
            // In other code, a missing file behind a `const` keeps the code as written, as before the build
            // followed them.
            Err(_) if self.followed && !strict => {}
            Err(error) => {
              return Err(error.context(format!("Cannot find the worker {}", path.display())));
            }
          },
          // `eval: true` gives the code of the worker as a string, like `eval()`.
          None
            if strict
              && !matches!(arguments.get(1), Some(Argument::ObjectExpression(options)) if options.properties.iter().any(|property| {
                matches!(property, ObjectPropertyKind::ObjectProperty(property) if property.key.is_specific_static_name("eval")
                  && matches!(&property.value, Expression::BooleanLiteral(value) if value.value))
              }))
              && !self
                .builder
                .shared
                .enabled(omapp_runtime::bundle::Feature::JsExecute) =>
          {
            bail!(
              "Unknown script {} in {}: the build must read the script path. Use a path from import.meta.url or __dirname, or enable the jsExecute feature to run a script that is not in the bundle",
              self.code(span),
              place(self.path, self.source, span.start)
            );
          }
          None => {}
        }
      }
      fn named<'e, 'a>(
        object: &'e mut ObjectExpression<'a>,
        name: &str,
      ) -> Option<&'e mut Expression<'a>> {
        object
          .properties
          .iter_mut()
          .find_map(|property| match property {
            ObjectPropertyKind::ObjectProperty(property)
              if property.key.is_specific_static_name(name) =>
            {
              Some(&mut property.value)
            }
            _ => None,
          })
      }
      self.views.extend(view);
      let guest = self.views.contains(&expression.span());
      if self.builder.realm == Realm::Main
        && let Expression::ObjectExpression(options) = &mut *expression
        && let Some(Expression::ObjectExpression(preferences)) = named(options, "webPreferences")
      {
        for (key, realm) in [
          ("preload", if guest { Realm::Guest } else { Realm::Preload }),
          ("pageScript", Realm::GuestPage),
        ] {
          if !guest && key == "pageScript" {
            continue;
          }
          let Some(preload) = named(preferences, key) else {
            continue;
          };
          if preload.is_null() || preload.is_undefined() {
            continue;
          }
          let app = !self
            .path
            .components()
            .any(|part| part.as_os_str() == "node_modules");
          match self.local_path(preload).map(|path| {
            (
              resolve_file(
                &path,
                entry_fields(false, false),
                Some(&self.builder.shared),
              ),
              path,
            )
          }) {
            Some((Ok(path), _)) => {
              self.cacheable = false;
              let index = self.builder.shared.chunk(path, realm)?;
              let value = self
                .allocator
                .alloc_str(&format!("app:///script-{index}.js"));
              *preload = Expression::new_string_literal(preload.span(), value, None, &self.ast);
            }
            Some((Err(error), path)) if app => {
              return Err(error.context(format!("Cannot find the preload {}", path.display())));
            }
            None
              if app
                && !matches!(preload, Expression::StringLiteral(literal) if literal.value.starts_with("app:///")) =>
            {
              eprintln!(
                "omapp: warning: the build can't read the webPreferences.{key} path in {}, so it does not run",
                self.path.display()
              )
            }
            _ => {}
          }
        }
      }
      if self.builder.realm == Realm::Main
        && let Expression::AssignmentExpression(assignment) = &mut *expression
        && let AssignmentTarget::StaticMemberExpression(member) = &assignment.left
        && member.property.name == "preload"
        && let Expression::Identifier(object) = &member.object
        && self
          .scoping
          .get_reference(object.reference_id())
          .symbol_id()
          .is_some_and(|symbol| self.guests.contains(&symbol))
      {
        let mut values = vec![&mut assignment.right];
        while let Some(value) = values.pop() {
          if let Expression::ConditionalExpression(choice) = value {
            let ConditionalExpression {
              consequent,
              alternate,
              ..
            } = &mut **choice;
            values.extend([consequent, alternate]);
          } else if let Some(path) = self.local_path(value) {
            let path = resolve_file(
              &path,
              entry_fields(false, false),
              Some(&self.builder.shared),
            )
            .with_context(|| format!("Cannot find the preload {}", path.display()))?;
            self.cacheable = false;
            let index = self.builder.shared.chunk(path, Realm::Guest)?;
            let name = self
              .allocator
              .alloc_str(&format!("app:///script-{index}.js"));
            *value = Expression::new_string_literal(value.span(), name, None, &self.ast);
          }
        }
      }
      if let Expression::NewExpression(url) = expression
        && url.callee.is_specific_id("URL")
        && let [
          Argument::StringLiteral(specifier),
          Argument::StaticMemberExpression(base),
        ] = url.arguments.as_slice()
        && base.property.name == "url"
        && matches!(
          base.object.get_inner_expression(),
          Expression::ImportMeta(_)
        )
        && let Some(path) = specifier.value.as_str()
        && !path.starts_with('/')
        && let Some(asset) = self.builder.shared.asset(self.folder, path)
      {
        self.cacheable = false;
        let value = self.allocator.alloc_str(&asset);
        url.arguments[0] =
          Expression::new_string_literal(specifier.span, value, None, &self.ast).into();
      }
      // Pages have no Node.js globals, as with esbuild and Vite, so packages take their browser code.
      if matches!(self.builder.realm, Realm::Renderer | Realm::GuestPage)
        && let Expression::UnaryExpression(unary) = &*expression
        && unary.operator == UnaryOperator::Typeof
        && let Expression::Identifier(name) = &unary.argument
        && matches!(name.name.as_str(), "__dirname" | "__filename")
        && self.global(name)
      {
        *expression = Expression::new_string_literal(span, "undefined", None, &self.ast);
      }
      if !self.commonjs
        && let Expression::Identifier(name) = expression
        && matches!(name.name.as_str(), "__dirname" | "__filename")
        && self.builder.realm == Realm::Main
        && self.global(name)
      {
        *expression = self.parse(
          span,
          if name.name == "__dirname" {
            "import.meta.dirname"
          } else {
            "import.meta.filename"
          },
        )?;
        self.visit_expression(expression);
        return Ok(());
      }
      if let Expression::StaticMemberExpression(member) = expression
        && member.property.name == "main"
        && matches!(
          member.object.get_inner_expression(),
          Expression::ImportMeta(_)
        )
      {
        self.cacheable = false;
        let main = self
          .builder
          .shared
          .process_entries
          .borrow()
          .contains(self.path);
        *expression = Expression::new_boolean_literal(span, main, &self.ast);
        return Ok(());
      }
      if let Expression::StaticMemberExpression(member) = expression {
        if member.property.name == "NODE_ENV"
          && let Expression::StaticMemberExpression(env) = member.object.get_inner_expression()
          && env.property.name == "env"
          && let Expression::Identifier(process) = env.object.get_inner_expression()
          && process.name == "process"
          && self.global(process)
        {
          *expression = Expression::new_string_literal(
            span,
            super::mode(self.builder.shared.production),
            None,
            &self.ast,
          );
          return Ok(());
        }
        if let Expression::StaticMemberExpression(env) = member.object.get_inner_expression()
          && env.property.name == "env"
          && matches!(env.object.get_inner_expression(), Expression::ImportMeta(_))
        {
          let code = self.builder.shared.meta_env[member.property.name.as_str()].to_string();
          *expression = self.parse(span, if code == "null" { "void 0" } else { &code })?;
          return Ok(());
        }
        if matches!(
          member.object.get_inner_expression(),
          Expression::ImportMeta(_)
        ) && matches!(
          member.property.name.as_str(),
          "url" | "filename" | "dirname"
        ) {
          let url = if is_remote(self.path) {
            self.path.to_string_lossy().trim_end_matches('#').to_owned()
          } else if self.builder.shared.optimize {
            let relative = self.builder.shared.app_name(self.path)?;
            let mut url = String::from("app:///");
            for &byte in relative.as_os_str().as_encoded_bytes() {
              match byte {
                b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                  url.push(byte as char)
                }
                _ if byte == std::path::MAIN_SEPARATOR as u8 => url.push('/'),
                _ => {
                  let _ = write!(url, "%{byte:02X}");
                }
              }
            }
            url
          } else {
            url::Url::from_file_path(std::path::absolute(self.path)?)
              .map_err(|_| anyhow::anyhow!("Cannot create a file URL for {}", self.path.display()))?
              .into()
          };
          let code = match member.property.name.as_str() {
            "url" => {
              let value = self.allocator.alloc_str(&url);
              *expression = Expression::new_string_literal(span, value, None, &self.ast);
              return Ok(());
            }
            _ if self.builder.realm == Realm::Renderer || is_remote(self.path) => {
              "void 0".to_owned()
            }
            "filename" => {
              format!("globalThis.__omapp.url.fileURLToPath({})", json!(url))
            }
            _ => format!(
              "globalThis.__omapp.path.dirname(globalThis.__omapp.url.fileURLToPath({}))",
              json!(url)
            ),
          };
          *expression = self.parse(span, &code)?;
          return Ok(());
        }
        ensure!(
          self.commonjs
            || self.lenient
            || member.property.name != "exports"
            || !matches!(&member.object, Expression::Identifier(module) if module.name == "module"
                            && self.global(module)),
          "ESM only: module is not supported in {}",
          self.path.display()
        );
      }
      if let Expression::CallExpression(call) = expression
        && let Expression::StaticMemberExpression(member) = call.callee.get_inner_expression()
        && matches!(
          member.object.get_inner_expression(),
          Expression::ImportMeta(_)
        )
        && member.property.name == "resolve"
      {
        // The build can't know other paths, so they fail when the code runs, like an unresolved require().
        let throw = |message: String| {
          format!(
            "(()=>{{throw Object.assign(new Error({}),{{code:'ERR_MODULE_NOT_FOUND'}})}})()",
            json!(message)
          )
        };
        let [Argument::StringLiteral(specifier)] = call.arguments.as_slice() else {
          *expression = self.parse(
            span,
            &throw(format!(
              "import.meta.resolve needs one string literal in {}",
              self.path.display()
            )),
          )?;
          return Ok(());
        };
        ensure!(
          self.builder.realm == Realm::Main,
          "HTML files can only be resolved in main"
        );
        let specifier = specifier.value.as_str().context("Invalid HTML path")?;
        ensure!(
          !specifier.contains("://") && !specifier.starts_with("//"),
          "import.meta.resolve needs a local path"
        );
        let target = if specifier.starts_with('.') || Path::new(specifier).is_absolute() {
          self.folder.join(specifier)
        } else {
          match self.builder.locate(self.folder, specifier, false) {
            Ok((path, None)) => path,
            Ok((path, Some(_))) => {
              let value = self.allocator.alloc_str(
                path
                  .to_str()
                  .and_then(|path| path.strip_prefix("omapp:"))
                  .unwrap_or(specifier),
              );
              *expression = Expression::new_string_literal(span, value, None, &self.ast);
              return Ok(());
            }
            Err(error) if !in_packages(self.path) => {
              return Err(error.context(format!(
                "Cannot resolve {specifier:?} imported in {}",
                place(self.path, self.source, span.start)
              )));
            }
            Err(error) => {
              self.cacheable = false;
              *expression = self.parse(span, &throw(format!("{error:#}")))?;
              return Ok(());
            }
          }
        };
        if !target.extension().is_some_and(|e| e == "html") {
          let target = target
            .canonicalize()
            .with_context(|| format!("Cannot resolve {}", target.display()))?;
          self.cacheable = false;
          self
            .builder
            .shared
            .process_entries
            .borrow_mut()
            .insert(target.clone());
          let index = self.builder.script_chunk(target)?;
          let value = self
            .allocator
            .alloc_str(&format!("app:///script-{index}.js"));
          *expression = Expression::new_string_literal(span, value, None, &self.ast);
          return Ok(());
        }
        let target = target
          .canonicalize()
          .with_context(|| format!("Cannot resolve {}", target.display()))?;
        let value = self.page(target)?;
        *expression = Expression::new_string_literal(span, value, None, &self.ast);
        return Ok(());
      }
      if let Expression::CallExpression(call) = expression
        && let Expression::StaticMemberExpression(member) = call.callee.get_inner_expression()
        && matches!(
          member.object.get_inner_expression(),
          Expression::ImportMeta(_)
        )
        && member.property.name == "glob"
      {
        let invalid = || {
          anyhow::anyhow!(
            "import.meta.glob needs string literals and an object literal of literal options in {}",
            self.path.display()
          )
        };
        let text = |expression: &Expression<'a>| match expression {
          Expression::StringLiteral(text) => text.value.as_str().map(str::to_owned),
          _ => None,
        };
        let patterns = match call.arguments.first() {
          Some(Argument::ArrayExpression(list)) => list
            .elements
            .iter()
            .map(|element| element.as_expression().and_then(text).ok_or_else(invalid))
            .collect::<Result<Vec<_>>>()?,
          Some(argument) => vec![
            argument
              .as_expression()
              .and_then(text)
              .ok_or_else(invalid)?,
          ],
          None => return Err(invalid()),
        };
        let mut options = Glob::default();
        if let Some(argument) = call.arguments.get(1) {
          let Argument::ObjectExpression(object) = argument else {
            return Err(invalid());
          };
          for property in &object.properties {
            let ObjectPropertyKind::ObjectProperty(property) = property else {
              return Err(invalid());
            };
            let key = property
              .key
              .static_name()
              .and_then(|name| name.as_js_str().as_str().map(str::to_owned))
              .ok_or_else(invalid)?;
            match (key.as_str(), &property.value) {
              ("eager", Expression::BooleanLiteral(value)) => options.eager = value.value,
              ("exhaustive", Expression::BooleanLiteral(value)) => options.exhaustive = value.value,
              ("import", value) => options.import = Some(text(value).ok_or_else(invalid)?),
              ("base", value) => options.base = Some(text(value).ok_or_else(invalid)?),
              // Like Vite, `as` is a query that also imports `default`.
              ("as", value) => {
                options.query = format!("?{}", text(value).ok_or_else(invalid)?);
                options.import.get_or_insert_with(|| "default".into());
              }
              ("query", Expression::ObjectExpression(query)) => {
                for (index, property) in query.properties.iter().enumerate() {
                  let ObjectPropertyKind::ObjectProperty(property) = property else {
                    return Err(invalid());
                  };
                  let name = property
                    .key
                    .static_name()
                    .and_then(|name| name.as_js_str().as_str().map(str::to_owned))
                    .ok_or_else(invalid)?;
                  options.query.push(if index == 0 { '?' } else { '&' });
                  match &property.value {
                    Expression::BooleanLiteral(value) if value.value => {
                      options.query.push_str(&name)
                    }
                    value => {
                      let _ = write!(options.query, "{name}={}", text(value).ok_or_else(invalid)?);
                    }
                  }
                }
              }
              ("query", value) => {
                let query = text(value).ok_or_else(invalid)?;
                options.query = if query.starts_with('?') {
                  query
                } else {
                  format!("?{query}")
                };
              }
              _ => bail!(
                "Unsupported import.meta.glob option {key} in {}",
                self.path.display()
              ),
            }
          }
        }
        *expression = self.glob(&patterns, &options, span)?;
        return Ok(());
      }
      if self.commonjs
        && let Expression::CallExpression(call) = expression
        && let Expression::StaticMemberExpression(member) = call.callee.get_inner_expression()
        && member.property.name == "resolve"
        && let Expression::Identifier(require) = member.object.get_inner_expression()
        && require.name == "require"
        && self.global(require)
        && let Some(Argument::StringLiteral(specifier)) = call.arguments.first()
        && let Some(specifier) = specifier.value.as_str()
      {
        self.cacheable = false;
        if let Ok((path, None)) = self.builder.locate(self.folder, specifier, true)
          && !path.as_os_str().as_encoded_bytes().starts_with(b"omapp:")
        {
          let path = self.builder.runtime_path(&path)?;
          self.resolved.insert(specifier.to_owned(), path.into());
        }
      }
      if let Expression::CallExpression(call) = expression
        && self.builder.realm == Realm::Main
        && let Expression::StaticMemberExpression(member) = call.callee.get_inner_expression()
        && member.property.name == "loadFile"
        && let Some(argument) = call.arguments.first().and_then(Argument::as_expression)
        && let Some(path) = match argument {
          Expression::StringLiteral(specifier) => specifier
            .value
            .as_str()
            .filter(|path| !path.contains(':') && !Path::new(path).is_absolute())
            .map(|path| self.builder.shared.root.join(path)),
          _ => self.local_path(argument),
        }
        && path
          .extension()
          .is_some_and(|extension| extension == "html" || extension == "htm")
        && let Ok(target) = path.canonicalize()
      {
        let span = argument.span();
        let value = self.page(target)?;
        call.arguments[0] = Expression::new_string_literal(span, value, None, &self.ast).into();
        walk_mut::walk_expression(self, expression);
        return Ok(());
      }
      let loads = match expression {
        Expression::ImportExpression(_) => true,
        Expression::CallExpression(call) => {
          matches!(call.callee.get_inner_expression(), Expression::Identifier(callee)
            if (callee.name == "require" && self.global(callee))
              || self.scoping.get_reference(callee.reference_id()).symbol_id().is_some_and(|symbol| self.requires.contains(&symbol)))
        }
        _ => false,
      };
      // A branch that the build mode turns off loads no module.
      if self.dead && loads {
        *expression = self.parse(span, "void 0")?;
        return Ok(());
      }
      // A name with no `${}` is a string.
      let text = |source: &Expression<'a>| match source {
        Expression::StringLiteral(text) => text.value.as_str(),
        Expression::TemplateLiteral(text) if text.expressions.is_empty() => {
          text.quasis[0].value.cooked.as_ref()?.as_str()
        }
        _ => None,
      };
      // App code must name its modules. A package can't fail the build, so like Vite and esbuild,
      // `import(`./locales/${name}.json`)` and `require('./locales/' + name + '.json')` load one of the files that the
      // name can be.
      let computed = match expression {
        Expression::ImportExpression(import) if import.phase.is_none() => {
          Some((false, &mut import.source))
        }
        Expression::CallExpression(call)
          if loads && call.arguments.len() == 1 && call.arguments[0].is_expression() =>
        {
          Some((true, call.arguments[0].to_expression_mut()))
        }
        _ => None,
      };
      if self.lenient
        && !is_remote(self.path)
        && let Some((require, source)) = computed
        && let Some(pattern) = pattern(source.get_inner_expression())
        && (pattern.starts_with("./") || pattern.starts_with("../"))
        // Like esbuild, a `require()` takes the modules of the folder. Like Vite, an `import()` needs an extension.
        && (require || pattern.rsplit('/').next().is_some_and(|name| {
          name
            .rsplit_once('*')
            .is_some_and(|(_, tail)| tail.contains('.'))
            || !name.contains('*')
        }))
        && !pattern.contains(['?', '[', '{'])
      {
        let glob = self.glob(
          &[pattern],
          &Glob {
            require,
            ..Glob::default()
          },
          span,
        )?;
        let mut source = source.take_in(&self.ast);
        self.visit_expression(&mut source);
        let pick = self.parse(
          span,
          if require {
            "((map,key)=>{if(map[key])return map[key]();throw Object.assign(new Error(`Cannot find module '${key}'`),{code:'MODULE_NOT_FOUND'})})"
          } else {
            "((map,key)=>map[key]?map[key]():Promise.reject(new TypeError('Unknown variable dynamic import: '+key)))"
          },
        )?;
        *expression = Expression::new_call_expression(
          span,
          pick,
          None,
          ArenaVec::from_array_in([glob.into(), source.into()], &self.ast),
          false,
          &self.ast,
        );
        return Ok(());
      }
      let defer = matches!(expression, Expression::ImportExpression(import) if import.phase == Some(ImportPhase::Defer));
      let import = match expression {
        Expression::ImportExpression(import) => {
          let source = import.source.get_inner_expression();
          let literal = text(source);
          // A package can name a file that it does not ship. Then the import fails when the code runs.
          match literal
            .filter(|specifier| !specifier.starts_with("data:"))
            .or_else(|| {
              self.local_specifier(source).filter(|specifier| {
                !self.lenient || self.builder.locate(self.folder, specifier, false).is_ok()
              })
            }) {
            Some(specifier) => {
              let kind = match property(property(import.options.as_ref(), "with"), "type") {
                Some(Expression::StringLiteral(kind)) => kind.value.as_str(),
                _ => None,
              };
              Some((
                "$omappImport",
                self.allocator.alloc_str(&attributed(specifier, kind)),
              ))
            }
            None => {
              let (data, shared) = (literal.is_some(), &self.builder.shared);
              let feature = if data {
                "jsExecute"
              } else {
                "jsExecute or httpImport"
              };
              let enabled = shared.enabled(omapp_runtime::bundle::Feature::JsExecute)
                || (!data && shared.enabled(omapp_runtime::bundle::Feature::HttpImport));
              // Unresolved imports in node_modules fail at run time, so unused paths do not
              // break the build.
              if !enabled && in_packages(self.path) {
                *expression = self.parse(
                  span,
                  &format!(
                    "Promise.reject(new Error({}))",
                    json!(format!(
                      "import() without a string literal needs the {feature} feature"
                    ))
                  ),
                )?;
                return Ok(());
              }
              // With a feature, a computed name can be a URL, but never a file of the app: a name that starts
              // with `.` or `/`, or that is made from a path of this file.
              let base = match source {
                Expression::NewExpression(url) if url.callee.is_specific_id("URL") => {
                  url.arguments.get(1)
                }
                Expression::CallExpression(call) => call.arguments.first(),
                _ => None,
              };
              if !data
                && (!enabled
                  || !self.lenient
                    && (head(source).is_some_and(|name| name.starts_with(['.', '/']))
                      || base
                        .and_then(Argument::as_expression)
                        .is_some_and(|base| self.local_path(base).is_some())))
              {
                return Err(self.unknown(span, (!enabled).then_some(feature)));
              }
              ensure!(
                enabled,
                "import() of a data: URL needs the {feature} feature in {}",
                self.path.display()
              );
              None
            }
          }
        }
        // Like esbuild, an ES module can require() too.
        Expression::CallExpression(call) if loads => {
          let specifier = match call.arguments.as_slice() {
            [source] => source
              .as_expression()
              .and_then(|source| text(source).or_else(|| self.local_specifier(source))),
            _ => None,
          };
          // At run time, `require()` finds only built-in modules and the modules of the bundle.
          if specifier.is_none() {
            if !self.lenient {
              return Err(self.unknown(span, None));
            }
            self.dynamic_require = self.commonjs;
          }
          specifier.map(|specifier| ("$omappRequire", specifier))
        }
        Expression::ImportMeta(_) => {
          *expression = self.parse(span, &format!("({{env:{}}})", self.builder.shared.meta_env))?;
          return Ok(());
        }
        _ => None,
      };
      if let Some((name, specifier)) = import {
        let base = self.folder;
        // Packages load optional dependencies with both require() and import().
        let require = name == "$omappRequire";
        let dep = match self.builder.locate(base, specifier, require) {
          Ok((path, inline)) => self.builder.visit((path, inline, None))?,
          Err(error)
            // An addon that is not built for this platform, like one of a workspace package, fails when the code runs.
            if !in_packages(self.path) && !(require && specifier.ends_with(".node"))
              || error.is::<super::resolve::MissingPrebuild>() =>
          {
            return Err(error.context(format!(
              "Cannot resolve {specifier:?} imported in {}",
              place(self.path, self.source, span.start)
            )));
          }
          Err(_) => {
            self.cacheable = false;
            if require {
              walk_mut::walk_expression(self, expression);
            } else {
              *expression = self.parse(
                span,
                &format!(
                  "Promise.reject(Object.assign(new Error({}),{{code:'ERR_MODULE_NOT_FOUND'}}))",
                  json!(format!("Cannot find module '{specifier}'"))
                ),
              )?;
            }
            return Ok(());
          }
        };
        self
          .builder
          .requests
          .push((base.to_owned(), specifier.to_owned(), require, dep));
        self.builder.dynamic.insert(dep);
        if name == "$omappRequire" {
          &mut self.required
        } else {
          &mut self.imported
        }
        .push(dep);
        let number = |value| Expression::new_numeric_literal(span, value, None, &self.ast).into();
        let mut arguments = ArenaVec::from_array_in([number(dep as f64)], &self.ast);
        if defer {
          arguments.push(number(1.));
        }
        // `Module._load` hooks of Node.js get the specifier.
        if name == "$omappRequire" && self.builder.realm != Realm::Renderer {
          let specifier = self.allocator.alloc_str(specifier);
          arguments.push(Expression::new_string_literal(span, specifier, None, &self.ast).into());
        }
        *expression = Expression::new_call_expression(
          span,
          Expression::new_identifier(span, name, &self.ast),
          None,
          arguments,
          false,
          &self.ast,
        );
        return Ok(());
      }
      walk_mut::walk_expression(self, expression);
      Ok(())
    })();
    if let Err(error) = result {
      self.error = Some(error);
    }
  }
}

// The glob of a computed module name: a template literal or a `+` chain of strings, with `*` for each expression.
// None when the name has no expression.
fn pattern(expression: &Expression) -> Option<String> {
  let mut parts = Vec::new();
  let mut pending = vec![expression];
  while let Some(expression) = pending.pop() {
    match expression.get_inner_expression() {
      Expression::BinaryExpression(binary) if binary.operator == BinaryOperator::Addition => {
        pending.extend([&binary.right, &binary.left]);
      }
      Expression::StringLiteral(literal) => parts.push(literal.value.as_str()?),
      Expression::TemplateLiteral(template) => {
        for (index, quasi) in template.quasis.iter().enumerate() {
          if index > 0 {
            parts.push("*");
          }
          parts.push(quasi.value.cooked.as_ref()?.as_str()?);
        }
      }
      _ => parts.push("*"),
    }
  }
  if !parts.contains(&"*") {
    return None;
  }
  let mut pattern = parts.concat();
  while pattern.contains("**") {
    pattern = pattern.replace("**", "*");
  }
  Some(pattern)
}

// The first characters of a computed module name, when they are a string.
fn head<'e>(expression: &'e Expression) -> Option<&'e str> {
  match expression.get_inner_expression() {
    Expression::BinaryExpression(sum) if sum.operator == BinaryOperator::Addition => {
      head(&sum.left)
    }
    Expression::StringLiteral(text) => text.value.as_str(),
    Expression::TemplateLiteral(text) => text.quasis.first()?.value.cooked.as_ref()?.as_str(),
    _ => None,
  }
}

// The name of `Worker`, `fork` or `utilityProcess` when `export` of `module` is one of them, or the name of their
// module for the whole module.
fn spawner(module: &str, export: Option<&str>) -> Option<&'static str> {
  match (module.trim_start_matches("node:"), export) {
    ("worker_threads", Some("Worker")) => Some("Worker"),
    ("child_process", Some("fork")) => Some("fork"),
    ("electron" | "omapp", Some("utilityProcess")) => Some("utilityProcess"),
    ("worker_threads", None) => Some("worker_threads"),
    ("child_process", None) => Some("child_process"),
    ("electron" | "omapp", None) => Some("electron"),
    _ => None,
  }
}

// The value of a test that the build knows, like `process.env.NODE_ENV === 'production'` after its replacement.
fn truthy(expression: &Expression) -> Option<bool> {
  match expression.get_inner_expression() {
    Expression::BooleanLiteral(value) => Some(value.value),
    Expression::UnaryExpression(not) if not.operator == UnaryOperator::LogicalNot => {
      truthy(&not.argument).map(|value| !value)
    }
    Expression::LogicalExpression(logical) => {
      let (left, right) = (truthy(&logical.left), truthy(&logical.right));
      let short = match logical.operator {
        LogicalOperator::And => false,
        LogicalOperator::Or => true,
        LogicalOperator::Coalesce => return None,
      };
      if left == Some(short) || right == Some(short) {
        Some(short)
      } else {
        left.and(right).map(|_| !short)
      }
    }
    Expression::BinaryExpression(binary) => {
      let (Expression::StringLiteral(left), Expression::StringLiteral(right)) = (
        binary.left.get_inner_expression(),
        binary.right.get_inner_expression(),
      ) else {
        return None;
      };
      match binary.operator {
        BinaryOperator::Equality | BinaryOperator::StrictEquality => {
          Some(left.value == right.value)
        }
        BinaryOperator::Inequality | BinaryOperator::StrictInequality => {
          Some(left.value != right.value)
        }
        _ => None,
      }
    }
    _ => None,
  }
}

// `path:line:column` of a byte offset in the source.
fn place(path: &Path, source: &str, offset: u32) -> String {
  let before = source.get(..offset as usize).unwrap_or(source);
  let line = before.matches('\n').count() + 1;
  let column = before.len() - before.rfind('\n').map_or(0, |at| at + 1) + 1;
  format!("{}:{line}:{column}", path.display())
}
