use anyhow::{Context, Result, bail, ensure};
use base64::Engine;
use bbtree::unsync::BBTreeMap;
use object::{Object, ObjectSegment, ObjectSymbol};
use oxc_ast::{
  AstKind,
  ast::{Argument, Statement},
};
use oxc_span::GetSpan;
use sha2::{Digest, Sha256};
use std::{
  collections::BTreeSet,
  ffi::{CStr, CString, c_char},
  fs,
  path::Path,
  process::Command,
};

// The front end stores no source for entries that start with this, so their functions show `[native code]`.
const NO_SOURCE: &str = "/*omapp:no-source*/";

// `maps` holds the source maps of the scripts, like `app.js.map`. The maps of compiled scripts are changed to map
// the places in their compiled code, which stacks of AOT code give.
pub fn compile(
  files: &mut BBTreeMap<String, String>,
  maps: &mut [(String, String)],
  runtime: &Path,
) -> Result<tempfile::TempDir> {
  let platform = std::env::consts::OS;
  let library = omapp_runtime::jsc::library_path(runtime, platform)?;
  let engine = omapp_runtime::jsc::aot::engine_library(platform);
  ensure!(
    library.with_file_name(engine).is_file(),
    "--aot needs {engine}; run bash scripts/build-jsc.sh --aot"
  );
  let compiler_name = omapp_runtime::jsc::aot::compiler_library(platform);
  let compiler = library.with_file_name(compiler_name);
  let compiler = unsafe { omapp_runtime::jsc::open_library(&compiler) }.with_context(|| {
    format!(
      "Cannot load {}; run bash scripts/build-jsc.sh --aot",
      compiler.display()
    )
  })?;
  type Compile = unsafe extern "C" fn(
    *const u8,
    usize,
    *const c_char,
    *mut u32,
    usize,
    *mut usize,
    *mut c_char,
    usize,
  ) -> bool;
  let compile = unsafe { *compiler.get::<Compile>(b"JSCompileAOT\0")? };
  let front_name = omapp_runtime::jsc::aot::front_end_library(platform);
  let front = library.with_file_name(front_name);
  let front = unsafe { libloading::Library::new(&front) }.with_context(|| {
    format!(
      "Cannot load {}; run bash scripts/build-jsc.sh --aot",
      front.display()
    )
  })?;
  type FrontEnd = unsafe extern "C" fn(
    *const c_char,
    *const *const c_char,
    usize,
    *mut *mut u8,
    *mut usize,
  ) -> bool;
  type Free = unsafe extern "C" fn(*mut u8, usize);
  type Revision = unsafe extern "C" fn() -> *const c_char;
  let (front_end, free) = unsafe {
    (
      *front.get::<FrontEnd>(b"omapp_aot_front_end\0")?,
      *front.get::<Free>(b"omapp_aot_free\0")?,
    )
  };
  // the front end writes Bun's IR and built-in IDs. The compiler reads them without a version check.
  let revisions = unsafe {
    [
      compiler.get::<Revision>(b"JSGetAOTCompilerRevision\0"),
      front.get::<Revision>(b"omapp_aot_revision\0"),
    ]
    .map(|revision| revision.map(|revision| CStr::from_ptr(revision()).to_owned()))
  };
  ensure!(
    matches!(&revisions, [Ok(compiler), Ok(front)] if compiler == front),
    "{front_name} and {compiler_name} are from different Bun revisions; run bash scripts/build-jsc.sh --aot"
  );
  // Worker threads can outlive the build. Windows has no RTLD_NODELETE.
  #[cfg(windows)]
  std::mem::forget((front, compiler));
  let directory = tempfile::Builder::new().prefix("omapp-aot-").tempdir()?;
  // The image keeps the path of each entry from this folder, and stacks show it. A path through a link, like
  // /var on macOS, would keep a path from the root of the build machine.
  #[cfg(unix)]
  let folder = directory.path().canonicalize()?;
  // Give Bun a drive path without the verbatim prefix of canonicalize().
  #[cfg(windows)]
  let folder = std::path::absolute(directory.path())?;
  fs::write(folder.join("package.json"), r#"{"type":"commonjs"}"#)?;
  fs::write(
    folder.join("tsconfig.json"),
    r#"{"compilerOptions":{"allowJs":true},"include":["host.mjs"]}"#,
  )?;
  let mut wasm = BTreeSet::new();
  if let Some(assets) = files.get("assets.json") {
    let assets: std::collections::BTreeMap<String, std::path::PathBuf> =
      serde_json::from_str(assets)?;
    for (name, path) in assets {
      if name.ends_with(".wasm") {
        let bytes = fs::read(&path).with_context(|| format!("Cannot read {}", path.display()))?;
        if bytes.starts_with(b"\0asm\x01\0\0\0") {
          wasm.insert(bytes);
        }
      }
    }
  }
  let app = omapp_runtime::jsc::script_source(files, true);
  let wrapper = omapp_runtime::jsc::script_source(&BBTreeMap::new(), true);
  let loader = wrapper.strip_suffix("\n},true);").unwrap();
  let mut scripts: Vec<(&str, &str)> = files
    .iter()
    .filter(|(name, _)| name.starts_with("script-") && name.ends_with(".js"))
    .map(|(name, source)| (name.as_str(), source.as_str()))
    .collect();
  scripts.push(("app.js", &app));
  let webgpu =
    omapp_runtime::bundle::Package::parse(files.get("package.json").map(String::as_str))?
      .features
      .has(omapp_runtime::bundle::Feature::WebGpu);
  for script in omapp_runtime::jsc::runtime_scripts() {
    if webgpu || script.0 != "omapp:gpu" {
      scripts.push(script);
    }
  }
  let mut names = Vec::new();
  let mut paths = Vec::new();
  let mut globals = BTreeSet::new();
  let mut skipped = Vec::new();
  for (name, source) in scripts {
    let classic = name.starts_with("script-")
      && !source.starts_with(loader)
      && !source.starts_with(crate::bundler::PRELOAD_ENTRY)
      && !source.starts_with("(($omappDefine)=>{\n");
    let source_type = if classic {
      oxc_span::SourceType::script()
    } else {
      oxc_span::SourceType::cjs()
    };
    let mut map = maps
      .iter()
      .position(|(map, _)| map.strip_suffix(".map") == Some(name))
      .map(|index| {
        oxc_sourcemap::SourceMap::from_json_string(&maps[index].1)
          .map(|map| (index, map.into_owned()))
          .map_err(|error| anyhow::anyhow!("Invalid source map of {name}: {error:?}"))
      })
      .transpose()?;
    // the front end is built without Bun's built-in sources, which hold the helper of its own
    // `using`. So `using` becomes try and finally blocks here, with the helper in using.js.
    let (mut lowered, mut lowered_map) = (String::new(), None);
    if source.contains("using ") {
      let allocator = oxc_allocator::Allocator::default();
      let mut program = oxc_parser::Parser::new(&allocator, source, source_type)
        .parse()
        .program;
      let scoping = oxc_semantic::SemanticBuilder::new()
        .build(&program)
        .semantic
        .into_scoping();
      let mut options = oxc_transformer::TransformOptions::default();
      options.env.es2026.explicit_resource_management = true;
      options.helper_loader.mode = oxc_transformer::HelperLoaderMode::External;
      oxc_transformer::Transformer::new(&allocator, Path::new(name), &options)
        .build_with_scoping(scoping, &mut program);
      let output = oxc_codegen::Codegen::new()
        .with_options(oxc_codegen::CodegenOptions {
          minify: true,
          ascii_only: true,
          source_map_path: map.as_ref().map(|_| name.into()),
          ..Default::default()
        })
        .build(&program);
      lowered = output.code;
      lowered_map = output.map.map(oxc_sourcemap::SourceMap::into_owned);
    }
    let using = lowered.contains("babelHelpers.usingCtx(");
    if using && let (Some(lowered), Some((_, input))) = (lowered_map, &mut map) {
      *input = lowered.compose(std::mem::take(input));
    }
    let source = if using { lowered.as_str() } else { source };
    let internal = omapp_runtime::jsc::runtime_scripts().any(|script| script.0 == name);
    let (text, copied) = match wrap(
      source,
      classic,
      if internal { NO_SOURCE } else { "" },
      if using { include_str!("using.js") } else { "" },
      &mut globals,
      &mut wasm,
    )
    .map_err(|error| anyhow::anyhow!("Cannot parse {name} for --aot: {error}"))?
    {
      Ok(entry) => entry,
      Err(reason) => {
        skipped.push((name, reason));
        continue;
      }
    };
    if let Some((index, map)) = map {
      maps[index].1 = through(map, source, &text, &copied).to_json_string();
    }
    // Stacks of AOT code show the path of the entry.
    let path = folder.join(if internal {
      format!("entry-{}.js", names.len())
    } else {
      name.to_owned()
    });
    fs::write(&path, text)?;
    paths.push(path);
    names.push(name.to_owned());
  }
  ensure!(
    !names.is_empty(),
    "No bundled modules to compile with --aot"
  );
  for (name, reason) in skipped {
    eprintln!(
      "omapp: warning: --aot cannot compile {name}, because {reason}. It runs in the interpreter."
    );
  }
  // This entry only declares host globals for Bun. It never runs.
  let mut host =
    NO_SOURCE.to_owned() + "const unknown=JSON.parse('{}',function(){return this;});\n";
  if !wasm.is_empty() {
    let mut wasm_paths = Vec::with_capacity(wasm.len());
    for (index, bytes) in wasm.iter().enumerate() {
      let name = format!("wasm-{index}.wasm");
      fs::write(folder.join(&name), bytes)?;
      wasm_paths.push(name);
    }
    let engine = omapp_runtime::host::context::JsContext::new(
      omapp_runtime::jsc::JavaScriptCore::load()?,
      Default::default(),
      omapp_runtime::jsc::Role::Main,
    )?;
    let modules = serde_json::to_string(
      &wasm
        .iter()
        .map(|bytes| base64::engine::general_purpose::STANDARD.encode(bytes))
        .collect::<Vec<_>>(),
    )?;
    let valid = engine
            .eval(
                &format!("JSON.stringify({modules}.map(text=>WebAssembly.validate(Uint8Array.from(atob(text),c=>c.charCodeAt(0)))))"),
                "omapp:aot",
            )
            .context("Cannot validate embedded Wasm")?;
    let valid: Vec<bool> = serde_json::from_str(&valid)?;
    ensure!(
      valid.len() == wasm_paths.len(),
      "Invalid Wasm validation result"
    );
    for (name, valid) in wasm_paths.iter().zip(valid) {
      if valid {
        host.push_str(&format!("import './{name}';\n"));
      }
    }
  }
  for name in globals {
    if name != "globalThis" {
      let name = serde_json::to_string(&name)?;
      host.push_str(&format!("globalThis[{name}]=unknown[{name}];\n"));
    }
  }
  let host_path = folder.join("host.mjs");
  fs::write(&host_path, host)?;
  paths.push(host_path);
  let folder = CString::new(folder.as_os_str().as_encoded_bytes())?;
  let entries = paths
    .iter()
    .map(|path| CString::new(path.as_os_str().as_encoded_bytes()))
    .collect::<Result<Vec<_>, _>>()?;
  let entries: Vec<_> = entries.iter().map(|entry| entry.as_ptr()).collect();
  let (mut output, mut length) = (std::ptr::null_mut(), 0);
  let built = unsafe {
    front_end(
      folder.as_ptr(),
      entries.as_ptr(),
      entries.len(),
      &mut output,
      &mut length,
    )
  };
  let program = unsafe { std::slice::from_raw_parts(output, length) }.to_vec();
  unsafe { free(output, length) };
  ensure!(
    built,
    "Cannot compile the app for --aot:\n{}",
    String::from_utf8_lossy(&program)
  );
  let image = directory.path().join(if cfg!(windows) {
    omapp_runtime::jsc::aot::image_name(platform)
  } else {
    "image.bin"
  });
  let image_path = CString::new(image.as_os_str().as_encoded_bytes())?;
  let mut modules = vec![0; paths.len()];
  let mut layout = [0; 2];
  let mut error = vec![0; 8192];
  ensure!(
    unsafe {
      compile(
        program.as_ptr(),
        program.len(),
        image_path.as_ptr(),
        modules.as_mut_ptr(),
        modules.len(),
        layout.as_mut_ptr(),
        error.as_mut_ptr(),
        error.len(),
      )
    },
    "{}",
    unsafe { CStr::from_ptr(error.as_ptr()) }.to_string_lossy()
  );
  let build = Sha256::digest(&program)[..16]
    .iter()
    .map(|byte| format!("{byte:02x}"))
    .collect::<String>();
  let manifest = serde_json::to_vec(&serde_json::json!({
      "version": 1,
      "runtime": omapp_runtime::jsc::RUNTIME_SCRIPTS,
      "build": build,
      "scripts": names
          .iter()
          .zip(modules)
          .map(|(name, module)| (name.clone(), module.into()))
          .collect::<serde_json::Map<_, _>>(),
  }))?;
  for name in &names {
    if let Some(source) = files.get_mut(name) {
      *source = omapp_runtime::jsc::aot::source(&build, name);
    }
  }
  if cfg!(windows) {
    // JSC maps the code from the file. Keep the image at offset zero.
    use std::io::Write;
    let mut file = fs::OpenOptions::new().append(true).open(&image)?;
    file.write_all(&manifest)?;
    file.write_all(&(manifest.len() as u64).to_le_bytes())?;
    return Ok(directory);
  }
  fs::write(directory.path().join("manifest.json"), &manifest)?;
  let link = if cfg!(target_os = "linux") {
    link_elf
  } else {
    link_macho
  };
  link(
    directory.path(),
    layout[0],
    layout[1],
    fs::metadata(&image)?.len() as usize,
    manifest.len(),
  )?;
  Ok(directory)
}

// The text of an entry, and the parts of the source in it: (start in the source, end, start in the text).
type Entry = (String, Vec<(usize, usize, usize)>);

// The text of an AOT entry: a function of the global object that runs `source`, and the parts of the source in it
// as `through` takes them. Gives the reason when the function can't run the script as it is.
//
// A classic script runs in the global scope, which a function can't give. So its top-level `var` and function
// names become properties of the global object before it runs, as for a script, and the code uses those
// properties. Its top-level `let`, `const` and `class` names would be in the global lexical scope, which other
// scripts share, so a script with them is not compiled.
fn wrap(
  source: &str,
  classic: bool,
  prefix: &str,
  head: &str,
  globals: &mut BTreeSet<String>,
  wasm: &mut BTreeSet<Vec<u8>>,
) -> Result<std::result::Result<Entry, &'static str>> {
  use oxc_ast::ast::{
    AssignmentOperator, AssignmentTarget, BindingPattern, Expression, ForStatementLeft,
    VariableDeclarationKind,
  };
  use oxc_semantic::{ScopeFlags, SymbolFlags};
  let allocator = oxc_allocator::Allocator::default();
  let source_type = if classic {
    oxc_span::SourceType::script()
  } else {
    oxc_span::SourceType::cjs()
  };
  let parsed = oxc_parser::Parser::new(&allocator, source, source_type).parse();
  if let Some(error) = parsed.diagnostics.first() {
    bail!("{error}");
  }
  let body = &parsed.program.body;
  let (start, result, end) = if classic {
    (0, None, source.len())
  } else {
    let Some((Statement::ExpressionStatement(expression), before)) = body.split_last() else {
      return Ok(Err("it does not end with an expression"));
    };
    if before
      .iter()
      .any(|statement| !matches!(statement, Statement::ExpressionStatement(_)))
    {
      return Ok(Err("it has top-level declarations"));
    }
    let span = expression.expression.span();
    let start = before
      .first()
      .map_or(span.start, |statement| statement.span().start);
    (start as usize, Some(span.start as usize), span.end as usize)
  };
  let semantic = oxc_semantic::SemanticBuilder::new()
    .with_build_nodes(true)
    .build(&parsed.program);
  // Wrappers can hide Wasm from Bun's scan. Supply its bytes separately so JSC can match them by
  // digest.
  for node in semantic.semantic.nodes().iter() {
    let AstKind::CallExpression(call) = node.kind() else {
      continue;
    };
    if !call.callee.is_specific_id("atob") || call.arguments.len() != 1 {
      continue;
    }
    let text = match &call.arguments[0] {
      Argument::StringLiteral(literal) => literal.value.as_str(),
      Argument::TemplateLiteral(literal) if literal.expressions.is_empty() => literal.quasis[0]
        .value
        .cooked
        .as_ref()
        .and_then(|text| text.as_str()),
      _ => None,
    };
    if let Some(text) = text.filter(|text| text.starts_with("AGFzbQEAAA"))
      && let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(text)
      && bytes.starts_with(b"\0asm\x01\0\0\0")
    {
      wasm.insert(bytes);
    }
  }
  let (scoping, nodes) = (semantic.semantic.scoping(), semantic.semantic.nodes());
  // In the var scope of the script, not in a function or a class static block.
  let top = |mut scope| loop {
    let flags = scoping.scope_flags(scope);
    if flags.intersects(ScopeFlags::Var) {
      break flags.is_top();
    }
    scope = scoping.scope_parent_id(scope).unwrap();
  };
  // (start, end, text): the text replaces the source from start to end.
  let mut edits: Vec<(usize, usize, String)> = Vec::new();
  // Bun's front end takes `process` and `Bun` for objects that always exist, also on `globalThis`,
  // and a .cjs entry binds the other names. omapp has no global `Bun`, and a page has none of these names.
  // So the runtime passes the global object of the realm as the `globalThis` parameter, and each free
  // reference reads from it: `typeof Bun` is `undefined`.
  for (name, references) in scoping.root_unresolved_references() {
    globals.insert(name.to_string());
    // A function has its own `arguments`.
    if classic
      && name.as_str() == "arguments"
      && references.iter().any(|&reference| {
        let scope = nodes
          .get_node(scoping.get_reference(reference).node_id())
          .scope_id();
        scoping.scope_ancestors(scope).all(|scope| {
          let flags = scoping.scope_flags(scope);
          !flags.is_function() || flags.is_arrow()
        })
      })
    {
      return Ok(Err(
        "it is a classic page script. It reads `arguments` outside functions",
      ));
    }
    if !matches!(
      name.as_str(),
      "process" | "Bun" | "require" | "module" | "exports" | "__filename" | "__dirname"
    ) {
      continue;
    }
    for &reference in references {
      let node = scoping.get_reference(reference).node_id();
      let span = nodes.kind(node).span();
      let at = span.start as usize;
      edits.push(match nodes.parent_kind(node) {
        AstKind::ObjectProperty(property) if property.shorthand => {
          (at, at, format!("{name}:globalThis."))
        }
        AstKind::AssignmentTargetPropertyIdentifier(_) => (at, at, format!("{name}:globalThis.")),
        _ => (at, at, "globalThis.".into()),
      });
    }
  }
  let mut declared = String::new();
  if classic {
    let root = scoping.root_scope_id();
    let (mut functions, mut vars) = (Vec::new(), Vec::new());
    for symbol in scoping.iter_bindings_in(root) {
      let flags = scoping.symbol_flags(symbol);
      if flags.intersects(SymbolFlags::BlockScopedVariable | SymbolFlags::Class) {
        return Ok(Err(
          "it is a classic page script. It has top-level `let`, `const` or `class` names, which other scripts share",
        ));
      }
      if flags.is_function() {
        functions.push(symbol);
      } else {
        vars.push(symbol);
      }
    }
    // The wrapper sets `module.exports`, and each name in the script that it rewrites becomes `globalThis.name`.
    if scoping.symbol_names().any(|name| name == "globalThis")
      || functions
        .iter()
        .any(|&symbol| scoping.symbol_name(symbol) == "module")
    {
      return Ok(Err(
        "it is a classic page script. It declares `globalThis`, or a top-level function `module`",
      ));
    }
    let symbols: std::collections::HashSet<_> = functions.iter().chain(&vars).copied().collect();
    let global = |symbol| symbols.contains(&symbol);
    // A function given to a name gets the name. The text keeps it for a property of the global object.
    let named = |edits: &mut Vec<(usize, usize, String)>, name: &str, value: &Expression| {
      if value.is_anonymous_function_definition() {
        let key = serde_json::to_string(name).unwrap();
        let span = value.span();
        edits.push((
          span.start as usize,
          span.start as usize,
          format!("{{[{key}]:"),
        ));
        edits.push((span.end as usize, span.end as usize, format!("}}[{key}]")));
      }
    };
    // A read is `(0,globalThis.name)`, so that a call of it gets no `this`, as a call of a global name. These edits
    // go first: the end of a name can be the end of a function that gets a name below.
    for &symbol in functions.iter().chain(&vars) {
      let name = scoping.symbol_name(symbol);
      for &reference in scoping.get_resolved_reference_ids(symbol) {
        let reference = scoping.get_reference(reference);
        let node = reference.node_id();
        let span = nodes.kind(node).span();
        let (at, end) = (span.start as usize, span.end as usize);
        let label = match nodes.parent_kind(node) {
          AstKind::ObjectProperty(property) if property.shorthand => format!("{name}:"),
          AstKind::AssignmentTargetPropertyIdentifier(_) => format!("{name}:"),
          _ => String::new(),
        };
        if reference.is_write() {
          edits.push((at, at, label + "globalThis."));
        } else {
          edits.push((at, at, label + "(0,globalThis."));
          edits.push((end, end, ")".into()));
        }
      }
    }
    for node in nodes.iter() {
      match node.kind() {
        // The object of a `with` could take a name of the script.
        AstKind::WithStatement(_) if !functions.is_empty() || !vars.is_empty() => {
          return Ok(Err(
            "it is a classic page script. It has a `with` statement and top-level names",
          ));
        }
        AstKind::Function(function)
          if function.is_declaration()
            && !matches!(nodes.parent_kind(node.id()), AstKind::Program(_))
            && top(nodes.parent_node(node.id()).scope_id()) =>
        {
          return Ok(Err(
            "it is a classic page script. It declares a function in a block outside functions",
          ));
        }
        AstKind::VariableDeclaration(declaration)
          if declaration.kind == VariableDeclarationKind::Var && top(node.scope_id()) =>
        {
          let left = match nodes.parent_kind(node.id()) {
            AstKind::ForInStatement(statement) => {
              matches!(&statement.left, ForStatementLeft::VariableDeclaration(left) if left.span == declaration.span)
            }
            AstKind::ForOfStatement(statement) => {
              matches!(&statement.left, ForStatementLeft::VariableDeclaration(left) if left.span == declaration.span)
            }
            _ => false,
          };
          let at = declaration.span.start as usize;
          edits.push((at, at + 3, String::new()));
          for declarator in &declaration.declarations {
            let (from, to) = (declarator.span.start as usize, declarator.span.end as usize);
            match &declarator.init {
              None if !left => {
                edits.push((from, to, "void 0".into()));
              }
              Some(_) if left => {
                return Ok(Err(
                  "it is a classic page script. It has `for (var x = y in z)`",
                ));
              }
              Some(init) => match &declarator.id {
                BindingPattern::BindingIdentifier(binding) => {
                  named(&mut edits, &binding.name, init)
                }
                _ => {
                  edits.push((from, from, "void(".into()));
                  edits.push((to, to, ")".into()));
                }
              },
              None => {}
            }
          }
        }
        AstKind::BindingIdentifier(binding)
          if binding.symbol_id.get().is_some_and(global)
            && !matches!(nodes.parent_kind(node.id()), AstKind::Function(_)) =>
        {
          // A var in a catch block with the name of its parameter sets the parameter.
          if nodes
            .ancestor_kinds(node.id())
            .any(|kind| matches!(kind, AstKind::CatchParameter(_)))
          {
            return Ok(Err(
              "it is a classic page script. It has a `var` with the name of a catch parameter",
            ));
          }
          let at = binding.span.start as usize;
          let mut parents = nodes.ancestor_kinds(node.id());
          let shorthand = match parents.next() {
            Some(AstKind::AssignmentPattern(_)) => parents.next(),
            parent => parent,
          };
          edits.push(match shorthand {
            Some(AstKind::BindingProperty(property)) if property.shorthand => {
              (at, at, format!("{}:globalThis.", binding.name))
            }
            _ => (at, at, "globalThis.".into()),
          });
        }
        AstKind::AssignmentPattern(pattern) => {
          if let BindingPattern::BindingIdentifier(binding) = &pattern.left
            && binding.symbol_id.get().is_some_and(global)
          {
            named(&mut edits, &binding.name, &pattern.right);
          }
        }
        AstKind::AssignmentExpression(assignment)
          if matches!(
            assignment.operator,
            AssignmentOperator::Assign
              | AssignmentOperator::LogicalAnd
              | AssignmentOperator::LogicalOr
              | AssignmentOperator::LogicalNullish
          ) =>
        {
          if let AssignmentTarget::AssignmentTargetIdentifier(target) = &assignment.left
            && scoping
              .get_reference(target.reference_id())
              .symbol_id()
              .is_some_and(global)
          {
            named(&mut edits, &target.name, &assignment.right);
          }
        }
        AstKind::AssignmentTargetWithDefault(target) => {
          if let AssignmentTarget::AssignmentTargetIdentifier(binding) = &target.binding
            && scoping
              .get_reference(binding.reference_id())
              .symbol_id()
              .is_some_and(global)
          {
            named(&mut edits, &binding.name, &target.init);
          }
        }
        AstKind::AssignmentTargetPropertyIdentifier(target) => {
          if let Some(init) = &target.init
            && scoping
              .get_reference(target.binding.reference_id())
              .symbol_id()
              .is_some_and(global)
          {
            named(&mut edits, &target.binding.name, init);
          }
        }
        _ => {}
      }
    }
    // As a script, it first makes its functions and then its other `var` names properties of the global object.
    // A function takes the place of its last declaration.
    functions.sort_by_key(|&symbol| {
      body.iter().rposition(|statement| {
        matches!(statement, Statement::FunctionDeclaration(function)
            if function.id.as_ref().and_then(|id| id.symbol_id.get()) == Some(symbol))
      })
    });
    vars.sort_by_key(|&symbol| scoping.symbol_span(symbol).start);
    if !functions.is_empty() || !vars.is_empty() {
      let list = |symbols: &[_], value: bool| {
        symbols
          .iter()
          .map(|&symbol| {
            let name = scoping.symbol_name(symbol);
            let key = serde_json::to_string(name).unwrap();
            if value {
              format!("[{key},{name}]")
            } else {
              key
            }
          })
          .collect::<Vec<_>>()
          .join(",")
      };
      declared = format!(
        "{}[{}],[{}]);",
        include_str!("declare.js").trim_end(),
        list(&functions, true),
        list(&vars, false)
      );
    }
  }
  let at = body
    .first()
    .map_or(end, |statement| statement.span().start as usize);
  // These go before the edits at the same place.
  let mut first = Vec::new();
  if !declared.is_empty() {
    first.push((at, at, declared));
  }
  if let Some(result) = result {
    first.push((result, result, "return (\n".into()));
  }
  first.append(&mut edits);
  let mut edits = first;
  edits.sort_by_key(|edit| edit.0);
  let mut text = String::with_capacity(end - start + edits.len() * 16 + 64);
  text.push_str(prefix);
  text.push_str("module.exports=function(globalThis){");
  text.push_str(head);
  let mut copied = Vec::with_capacity(edits.len() + 1);
  let mut at = start;
  for (from, to, insert) in edits {
    // An edit inside the text that an edit replaced.
    if from < at {
      continue;
    }
    copied.push((at, from, text.len()));
    text.push_str(&source[at..from]);
    text.push_str(&insert);
    at = to;
  }
  copied.push((at, end, text.len()));
  text.push_str(&source[at..end]);
  text.push_str(if result.is_some() {
    "\n);};\n"
  } else {
    "\n};\n"
  });
  Ok(Ok((text, copied)))
}

// Moves a map of `source` to `text`, which has the `copied` parts of the source at other places.
fn through(
  map: oxc_sourcemap::SourceMap<'static>,
  source: &str,
  text: &str,
  copied: &[(usize, usize, usize)],
) -> oxc_sourcemap::SourceMap<'static> {
  let mut parts = map.into_parts();
  let mut tokens = parts.tokens.into_vec();
  tokens.sort_unstable_by_key(|token| (token.get_dst_line(), token.get_dst_col()));
  let (mut from, mut to) = (Cursor::new(source), Cursor::new(text));
  let mut part = 0;
  let mut moved = Vec::with_capacity(tokens.len());
  for token in tokens {
    let Some(at) = from.find(token.get_dst_line(), token.get_dst_col()) else {
      continue;
    };
    while copied.get(part).is_some_and(|&(_, end, _)| end < at) {
      part += 1;
    }
    let Some(&(start, end, place)) = copied.get(part).filter(|part| part.0 <= at) else {
      continue;
    };
    let mut add = |at: usize| {
      let (line, column) = to.at(at);
      moved.push(oxc_sourcemap::Token::new(
        line,
        column,
        token.get_src_line(),
        token.get_src_col(),
        token.get_source_id(),
        token.get_name_id(),
      ));
    };
    add(place + at - start);
    // A place at the end of a part is also the start of the next part, after the text put between them.
    if at == end
      && let Some(&(next, _, place)) = copied.get(part + 1)
      && next == at
    {
      add(place);
    }
  }
  parts.tokens = moved.into_boxed_slice();
  parts.token_chunks = None;
  parts.into()
}

// Gives the line and the UTF-16 column of a byte offset, or the reverse, for places in order.
struct Cursor<'a> {
  text: &'a str,
  byte: usize,
  line: u32,
  column: u32,
}

impl<'a> Cursor<'a> {
  fn new(text: &'a str) -> Self {
    Self {
      text,
      byte: 0,
      line: 0,
      column: 0,
    }
  }

  fn at(&mut self, byte: usize) -> (u32, u32) {
    for char in self.text[self.byte..byte].chars() {
      if char == '\n' {
        (self.line, self.column) = (self.line + 1, 0);
      } else {
        self.column += char.len_utf16() as u32;
      }
    }
    self.byte = byte;
    (self.line, self.column)
  }

  fn find(&mut self, line: u32, column: u32) -> Option<usize> {
    while self.line < line {
      self.byte += self.text[self.byte..].find('\n')? + 1;
      (self.line, self.column) = (self.line + 1, 0);
    }
    while self.column < column {
      let char = self.text[self.byte..]
        .chars()
        .next()
        .filter(|&char| char != '\n')?;
      self.byte += char.len_utf8();
      self.column += char.len_utf16() as u32;
    }
    Some(self.byte)
  }
}

fn link_macho(
  directory: &Path,
  header: usize,
  executable: usize,
  image_size: usize,
  manifest_size: usize,
) -> Result<()> {
  let (arch, align) = if cfg!(target_arch = "aarch64") {
    ("arm64", 14)
  } else {
    ("x86_64", 12)
  };
  fs::write(
    directory.join("image.s"),
    format!(
      r#".section __AOT_HEADER,__header,regular,no_dead_strip
.p2align {align}
.globl _omapp_aot_image
_omapp_aot_image:
.incbin "image.bin", 0, {header}
.section __AOT_CODE,__code,regular,pure_instructions+no_dead_strip
.incbin "image.bin", {header}, {executable}
.section __AOT_CONST,__const,regular,no_dead_strip
.incbin "image.bin", {data}
.section __DATA_CONST,__const
.p2align 3
.globl _omapp_aot_image_size
_omapp_aot_image_size:
.quad {image_size}
.globl _omapp_aot_manifest_size
_omapp_aot_manifest_size:
.quad {manifest_size}
.globl _omapp_aot_manifest
_omapp_aot_manifest:
.incbin "manifest.json"
"#,
      data = header + executable,
    ),
  )?;
  let output = Command::new("xcrun")
    .current_dir(directory)
    .args([
      "clang",
      "-dynamiclib",
      "-arch",
      arch,
      "-mmacosx-version-min=13.0",
      "-Wl,-install_name,@rpath/app.dylib",
      "-Wl,-segprot,__AOT_HEADER,r,r",
      "-Wl,-segprot,__AOT_CODE,rx,rx",
      "-Wl,-segprot,__AOT_CONST,r,r",
      "image.s",
      "-o",
      "app.dylib",
    ])
    .output()
    .context("--aot needs the Xcode command line tools")?;
  ensure!(
    output.status.success(),
    "Cannot link app.dylib: {}",
    String::from_utf8_lossy(&output.stderr)
  );
  Ok(())
}

// Bun splits an ELF payload at the image's code into three PT_LOAD segments: read-only, executable,
// then read-only. The parts stay contiguous and page-aligned, which is what JavaScriptCore checks.
fn link_elf(
  directory: &Path,
  header: usize,
  executable: usize,
  image_size: usize,
  manifest_size: usize,
) -> Result<()> {
  let align = if cfg!(target_arch = "aarch64") {
    65536
  } else {
    16384
  };
  ensure!(
    header.is_multiple_of(align)
      && executable.is_multiple_of(align)
      && image_size.is_multiple_of(align)
      && header + executable <= image_size
      && executable > 0,
    "AOT image layout is not aligned to {align} bytes"
  );
  let data = header + executable;
  let constants = image_size - data;
  fs::write(
    directory.join("image.s"),
    format!(
      r#".section .aot_header, "a", @progbits
.balign {align}
.globl omapp_aot_image
omapp_aot_image:
.incbin "image.bin", 0, {header}
.section .aot_code, "ax", @progbits
.balign {align}
.incbin "image.bin", {header}, {executable}
.section .aot_const, "a", @progbits
.balign {align}
.incbin "image.bin", {data}, {constants}
.section .rodata
.balign 8
.globl omapp_aot_image_size
omapp_aot_image_size:
.quad {image_size}
.globl omapp_aot_manifest_size
omapp_aot_manifest_size:
.quad {manifest_size}
.globl omapp_aot_manifest
omapp_aot_manifest:
.incbin "manifest.json"
"#
    ),
  )?;
  fs::write(
    directory.join("aot.lds"),
    format!(
      r#"SECTIONS
{{
  .aot_header ALIGN({align}) : {{ KEEP(*(.aot_header)) }}
  .aot_code ALIGN({align}) : {{ KEEP(*(.aot_code)) }}
  .aot_const ALIGN({align}) : {{ KEEP(*(.aot_const)) }}
}}
INSERT AFTER .text;
"#
    ),
  )?;
  let args = [
    "-shared".to_string(),
    "-fPIC".to_string(),
    format!("-Wl,-z,max-page-size={align}"),
    format!("-Wl,-z,common-page-size={align}"),
    "-Wl,-z,noexecstack".to_string(),
    // GNU ld separates code by default on x86 only.
    "-Wl,-z,separate-code".to_string(),
    "-Wl,-T,aot.lds".to_string(),
    "image.s".to_string(),
    "-o".to_string(),
    "app.so".to_string(),
  ];
  let output = Command::new("cc")
    .current_dir(directory)
    .args(&args)
    .output()
    .context("--aot needs a C compiler")?;
  ensure!(
    output.status.success(),
    "Cannot link app.so: {}",
    String::from_utf8_lossy(&output.stderr)
  );
  ensure_elf_layout(&directory.join("app.so"), header, executable, image_size)
}

fn ensure_elf_layout(
  path: &Path,
  header: usize,
  executable: usize,
  image_size: usize,
) -> Result<()> {
  let bytes = fs::read(path)?;
  let file = object::File::parse(bytes.as_slice())
    .with_context(|| format!("Invalid ELF image {}", path.display()))?;
  let start = file
    .dynamic_symbols()
    .find(|symbol| symbol.name() == Ok("omapp_aot_image"))
    .context("app.so does not export omapp_aot_image")?
    .address();
  check_elf_range(&file, start, header as u64, false)?;
  check_elf_range(&file, start + header as u64, executable as u64, true)?;
  check_elf_range(
    &file,
    start + (header + executable) as u64,
    (image_size - header - executable) as u64,
    false,
  )?;
  for name in [
    "omapp_aot_image_size",
    "omapp_aot_manifest",
    "omapp_aot_manifest_size",
  ] {
    ensure!(
      file
        .dynamic_symbols()
        .any(|symbol| symbol.name() == Ok(name)),
      "app.so does not export {name}"
    );
  }
  Ok(())
}

fn check_elf_range(file: &object::File, address: u64, size: u64, executable: bool) -> Result<()> {
  if size == 0 {
    ensure!(!executable, "AOT image has no executable bytes");
    return Ok(());
  }
  let segment = file
    .segments()
    .find(|segment| {
      let object::SegmentFlags::Elf { p_type, .. } = segment.flags() else {
        return false;
      };
      if p_type != object::elf::PT_LOAD {
        return false;
      }
      let begin = segment.address();
      let (_, filesz) = segment.file_range();
      address >= begin && filesz.saturating_sub(address - begin) >= size
    })
    .context("AOT image crosses an ELF segment boundary")?;
  let object::SegmentFlags::Elf { p_flags, .. } = segment.flags() else {
    bail!("app.so is not an ELF image");
  };
  let writable = p_flags.0 & object::elf::PF_W.0 != 0;
  let execute = p_flags.0 & object::elf::PF_X.0 != 0;
  ensure!(!writable, "AOT image segment is writable");
  ensure!(
    execute == executable,
    "AOT image segment protections do not match the image"
  );
  Ok(())
}

#[cfg(test)]
mod tests {
  use super::*;

  // Runs the scripts one after the other, as scripts or in their AOT wrappers, and gives `log` after them.
  fn run_classic(scripts: &[&str], wrapped: bool) -> String {
    let engine = omapp_runtime::host::context::JsContext::new(
      omapp_runtime::jsc::JavaScriptCore::load().unwrap(),
      Default::default(),
      omapp_runtime::jsc::Role::Main,
    )
    .unwrap();
    engine.eval("var log=[]", "setup.js").unwrap();
    for (index, script) in scripts.iter().enumerate() {
      let url = format!("script-{index}.js");
      let result = if wrapped {
        let (text, _) = wrap(
          script,
          true,
          "",
          "",
          &mut BTreeSet::new(),
          &mut BTreeSet::new(),
        )
        .unwrap()
        .unwrap();
        // The runtime calls the entry with no `this`, which JavaScriptCore makes the global object.
        engine.eval(
          &format!("(function(module){{{text}}})(globalThis.$entry={{}});$entry.exports.call(globalThis,globalThis)"),
          &url,
        )
      } else {
        engine.eval(script, &url)
      };
      if let Err(error) = result {
        let error = error.to_string();
        let name = error.split(':').next().unwrap().to_owned();
        engine
          .eval(&format!("log.push('{index} threw {name}')"), "error.js")
          .unwrap();
      }
    }
    engine.eval("JSON.stringify(log)", "log.js").unwrap()
  }

  #[test]
  fn classic_scripts_keep_their_globals_in_aot_wrappers() {
    let scripts = [
      r#""use strict";
log.push(typeof f, typeof v, String(v), f(), this === globalThis, (() => this === globalThis)());
var v = 1, w;
function f() { return this === undefined; }
function callF() { return f(); }
function h() { return typeof h; }
log.push(JSON.stringify(Object.getOwnPropertyDescriptor(globalThis, 'v')), JSON.stringify(Object.getOwnPropertyDescriptor(globalThis, 'f'), (k, x) => typeof x == 'function' ? 'fn' : x));
log.push({v}.v, h(), callF.name);"#,
      r#"log.push(v, f(), typeof g, typeof later, g());
function g() { return this === globalThis; }
var v;
v = 2;
var x = function() {}, y = () => 1, C = class {}, {a, b: [c] = [3], q = () => 0} = {a: 4};
var z; z ||= function() {};
for (var i = 0; i < 2; i++);
for (var k in {p: 1});
for (var [m] of [[5]]);
if (v) var inner = 6;
try { throw 1 } catch (error) { var caught = error; }
log.push(x.name, y.name, C.name, z.name, q.name, a, c, i, k, m, inner, caught, v);
({v} = {v: 9}); [w] = [8];
h = 7;
log.push(v, w, h)
var [p2] = [7]
if (0) {} else var e2 = 3; lbl: var l2 = 4;
log.push(p2, e2, l2);
var later = 1;"#,
      "globalThis.f = function() { return 'replaced'; }; log.push(callF(), typeof later, Object.keys(globalThis).filter(key => 'vwfhgxyCabcqzikminnercaughtlater'.includes(key) && key.length < 7).sort().join());",
      "function undefined() {} log.push('not reached');",
      "var a2 = 1; function NaN() {} log.push('not reached');",
      "log.push(typeof a2);",
      "'use strict'; var undefined; log.push(typeof undefined);",
    ];
    let script = run_classic(&scripts, false);
    assert_eq!(run_classic(&scripts, true), script);
    for part in [
      r#""function","undefined","undefined",true,true,true"#,
      r#""x","y","C","z","q",4,3,2,"p",5,6,1,2"#,
      r#"9,8,7,7,3,4"#,
      r#""replaced","number""#,
      "3 threw TypeError",
      "4 threw TypeError",
      r#""undefined""#,
    ] {
      assert!(script.contains(part), "{part} {script}");
    }
    for (source, reason) in [
      ("let a = 1;", "`let`"),
      ("class A {}", "`let`"),
      ("(() => typeof arguments)();", "`arguments`"),
      ("var a; with (Math) PI;", "`with`"),
      ("if (1) { function a() {} }", "in a block"),
      ("try {} catch (e) { var e = 1; }", "catch parameter"),
      ("function module() {}", "`module`"),
    ] {
      let error = wrap(
        source,
        true,
        "",
        "",
        &mut BTreeSet::new(),
        &mut BTreeSet::new(),
      )
      .unwrap()
      .unwrap_err();
      assert!(error.contains(reason), "{source}: {error}");
    }
    // A function has its own `arguments`, and blocks in functions are not global.
    assert!(
      wrap(
        "function a() { if (1) { function b() {} } return arguments; }",
        true,
        "",
        "",
        &mut BTreeSet::new(),
        &mut BTreeSet::new(),
      )
      .unwrap()
      .is_ok()
    );
  }

  // A runtime script that `wrap` refuses runs in the interpreter of every AOT app.
  #[test]
  fn every_runtime_script_compiles() {
    for (name, source) in omapp_runtime::jsc::runtime_scripts() {
      let entry = wrap(
        source,
        false,
        NO_SOURCE,
        "",
        &mut BTreeSet::new(),
        &mut BTreeSet::new(),
      );
      assert!(
        matches!(entry, Ok(Ok(_))),
        "{name}: {:?}",
        entry.map(|entry| entry.err())
      );
    }
  }

  #[test]
  fn maps_move_with_the_text_put_into_the_source() {
    let source = "x=1;\nf(\u{e9}+y)";
    let text = "W{x=1;\nf(\u{e9}+G.y)";
    let map = oxc_sourcemap::SourceMap::new(
      None,
      vec![],
      None,
      vec!["a.js".into()],
      vec![None],
      vec![
        oxc_sourcemap::Token::new(0, 0, 3, 0, Some(0), None),
        oxc_sourcemap::Token::new(1, 0, 4, 0, Some(0), None),
        oxc_sourcemap::Token::new(1, 4, 4, 9, Some(0), None),
      ]
      .into_boxed_slice(),
      None,
    );
    let map = through(map, source, text, &[(0, 10, 2), (10, 12, 14)]);
    let tokens: Vec<_> = map
      .get_tokens()
      .map(|token| {
        (
          token.get_dst_line(),
          token.get_dst_col(),
          token.get_src_line(),
        )
      })
      .collect();
    assert_eq!(tokens, [(0, 2, 3), (1, 0, 4), (1, 4, 4), (1, 6, 4)]);
  }

  #[test]
  #[cfg(target_os = "linux")]
  fn elf_image_uses_bun_segment_protections() {
    let directory = tempfile::tempdir().unwrap();
    let align = if cfg!(target_arch = "aarch64") {
      65536
    } else {
      16384
    };
    let header = align;
    let executable = align * 2;
    let image_size = align * 4;
    fs::write(directory.path().join("image.bin"), vec![0; image_size]).unwrap();
    fs::write(directory.path().join("manifest.json"), b"{}").unwrap();
    link_elf(directory.path(), header, executable, image_size, 2).unwrap();
  }
}
