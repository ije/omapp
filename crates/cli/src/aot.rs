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
  let directory = tempfile::Builder::new().prefix("omapp-aot-").tempdir()?;
  // The image keeps the path of each entry from this folder, and stacks show it. A path through a link, like
  // /var on macOS, would keep a path from the root of the build machine.
  let folder = directory.path().canonicalize()?;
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
    // Do not wrap classic scripts: wrappers change their global declarations.
    if name.starts_with("script-")
      && !source.starts_with(loader)
      && !source.starts_with(crate::bundler::PRELOAD_ENTRY)
      && !source.starts_with("(($omappDefine)=>{\n")
    {
      skipped.push((name, "it is a classic page script"));
      continue;
    }
    // the front end is built without Bun's built-in sources, which hold the helper of its own
    // `using`. So `using` becomes try and finally blocks here, with the helper in using.js.
    let mut map = maps
      .iter()
      .position(|(map, _)| map.strip_suffix(".map") == Some(name))
      .map(|index| {
        oxc_sourcemap::SourceMap::from_json_string(&maps[index].1)
          .map(|map| (index, map.into_owned()))
          .map_err(|error| anyhow::anyhow!("Invalid source map of {name}: {error:?}"))
      })
      .transpose()?;
    let (mut lowered, mut lowered_map) = (String::new(), None);
    if source.contains("using ") {
      let allocator = oxc_allocator::Allocator::default();
      let mut program = oxc_parser::Parser::new(&allocator, source, oxc_span::SourceType::cjs())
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
    let allocator = oxc_allocator::Allocator::default();
    let parsed = oxc_parser::Parser::new(&allocator, source, oxc_span::SourceType::cjs()).parse();
    if let Some(error) = parsed.diagnostics.first() {
      bail!("Cannot parse {name} for --aot: {error}");
    }
    let Some((Statement::ExpressionStatement(expression), before)) =
      parsed.program.body.split_last()
    else {
      skipped.push((name, "it does not end with an expression"));
      continue;
    };
    if before
      .iter()
      .any(|statement| !matches!(statement, Statement::ExpressionStatement(_)))
    {
      skipped.push((name, "it has top-level declarations"));
      continue;
    }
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
    // Bun's front end takes `process` and `Bun` for objects that always exist, also on `globalThis`,
    // and a .cjs entry binds the other names. omapp has no global `Bun`, and a page has none of these names.
    // So the runtime passes the global object of the realm as the `globalThis` parameter, and each free
    // reference reads from it: `typeof Bun` is `undefined`.
    let mut edits = Vec::new();
    for (name, references) in scoping.root_unresolved_references() {
      globals.insert(name.to_string());
      if !matches!(
        name.as_str(),
        "process" | "Bun" | "require" | "module" | "exports" | "__filename" | "__dirname"
      ) {
        continue;
      }
      for &reference in references {
        let node = scoping.get_reference(reference).node_id();
        let shorthand = match nodes.parent_kind(node) {
          AstKind::ObjectProperty(property) => property.shorthand,
          AstKind::AssignmentTargetPropertyIdentifier(_) => true,
          _ => false,
        };
        let span = nodes.kind(node).span();
        edits.push((span.start as usize, span.end as usize, shorthand));
      }
    }
    edits.sort_unstable();
    let span = expression.expression.span();
    let (result, end) = (span.start as usize, span.end as usize);
    let mut at = before
      .first()
      .map_or(result, |statement| statement.span().start as usize);
    let mut text = String::with_capacity(end - at + edits.len() * 16 + 64);
    let internal = omapp_runtime::jsc::runtime_scripts().any(|script| script.0 == name);
    if internal {
      text.push_str(NO_SOURCE);
    }
    text.push_str("module.exports=function(globalThis){");
    if using {
      text.push_str(include_str!("using.js"));
    }
    let mut returned = false;
    // Parts of the source as they are in the text: (start in the source, end, start in the text).
    let mut copied = Vec::with_capacity(edits.len() + 2);
    for (from, to, shorthand) in edits.into_iter().chain([(end, end, false)]) {
      if !returned && from >= result {
        copied.push((at, result, text.len()));
        text.push_str(&source[at..result]);
        text.push_str("return (\n");
        (at, returned) = (result, true);
      }
      copied.push((at, from, text.len()));
      text.push_str(&source[at..from]);
      at = from;
      if from == end {
        break;
      }
      if shorthand {
        text.push_str(&source[from..to]);
        text.push(':');
      }
      text.push_str("globalThis.");
    }
    text.push_str("\n);};\n");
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
  let image = directory.path().join("image.bin");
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
  fs::write(
    directory.join("image.s"),
    format!(
      r#".section __AOT_HEADER,__header,regular,no_dead_strip
.p2align 14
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
      "arm64",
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
