use crate::{build_target::BuildTarget, bundler, packaging};
use anyhow::{Context, Result};
use std::{
  path::{Path, PathBuf},
  rc::Rc,
  time::Instant,
};

#[allow(clippy::too_many_arguments)]
pub fn run(
  entry: &Path,
  out: &Path,
  runtime: &Path,
  rust: Option<&Path>,
  target: BuildTarget,
  aot: bool,
  sourcemap: bool,
  analyze: bool,
) -> Result<()> {
  let started = Instant::now();
  if rust.is_none() {
    target.validate_binary(runtime).context(
      "Invalid runtime. Build the workspace or set OMAPP_RUNTIME to a matching executable",
    )?;
  }
  let mut files = bundler::compile_with_options(
    entry,
    bundler::Realm::Main,
    None,
    Rc::default(),
    bundler::Options {
      production: true,
      cache: Some(Rc::new(bundler::Cache::persistent())),
      maps: sourcemap || analyze,
      cross: (target != BuildTarget::new(std::env::consts::OS, std::env::consts::ARCH)?)
        .then_some(target),
      ..Default::default()
    },
  )?;
  files.remove("processes.json");
  let mut maps: Vec<_> = files
    .iter()
    .filter(|(name, _)| name.ends_with(".js.map"))
    .map(|(name, map)| (name.clone(), map.clone()))
    .collect();
  for (name, _) in &maps {
    files.remove(name);
  }
  if let Some(source) = files.get("native.json") {
    let addons: std::collections::BTreeMap<String, PathBuf> = serde_json::from_str(source)?;
    for path in addons.values() {
      target
        .validate_binary(path)
        .context("Native addon does not match the build target")?;
    }
  }
  let root = rust
    .or_else(|| entry.parent())
    .context("Missing project directory")?;
  let binary = rust
    .map(|root| crate::rust::build(root, entry, true, target))
    .transpose()?;
  if let Some(path) = &binary {
    target.validate_binary(path)?;
  }
  let features =
    omapp_runtime::bundle::Features::parse(files.get("package.json").map(String::as_str))?;
  let dynamic = [
    omapp_runtime::bundle::Feature::JsExecute,
    omapp_runtime::bundle::Feature::HttpImport,
  ]
  .into_iter()
  .find(|&feature| features.has(feature))
  .map(omapp_runtime::bundle::Feature::name);
  if aot && let Some(feature) = dynamic {
    eprintln!(
      "omapp: warning: --aot is ignored, because the {feature} feature runs code that is not compiled"
    );
  }
  let compiled = (aot && dynamic.is_none())
    .then(|| crate::aot::compile(&mut files, &mut maps, runtime))
    .transpose()?;
  let write = bundler::trace::phase(bundler::trace::WRITE);
  let bytes = packaging::package_app(
    out,
    &files,
    runtime,
    root,
    target,
    binary.as_deref(),
    compiled
      .as_ref()
      .map(|directory| {
        directory
          .path()
          .join(omapp_runtime::jsc::aot::image_name(target.platform))
      })
      .as_deref(),
  )?;
  drop(write);
  if analyze {
    // Source map tokens give the bytes of each module in a script. The rest of a script is its own code.
    let mut sizes = std::collections::HashMap::<String, u64>::new();
    for (name, source) in &files {
      if matches!(
        name.as_str(),
        "package.json" | "assets.json" | "native.json"
      ) {
        continue;
      }
      let mut own = source.len() as u64;
      if let Some((_, map)) = maps.iter().find(|(map, _)| *map == format!("{name}.map")) {
        let map = oxc_sourcemap::SourceMap::from_json_string(map)?;
        let lines: Vec<_> = source.split('\n').collect();
        let tokens: Vec<_> = map.get_tokens().collect();
        // The map of app.js counts the lines of the module loader that the runtime puts before it.
        let skip = if name == "app.js" {
          omapp_runtime::jsc::script_source(
            &bbtree::unsync::BBTreeMap::from([(name.clone(), String::new())]),
            false,
          )
          .matches('\n')
          .count()
            - 1
        } else {
          0
        };
        for (index, token) in tokens.iter().enumerate() {
          let (Some(line), Some(id)) = (
            (token.get_dst_line() as usize)
              .checked_sub(skip)
              .and_then(|line| lines.get(line)),
            token.get_source_id(),
          ) else {
            continue;
          };
          let end = tokens
            .get(index + 1)
            .filter(|next| next.get_dst_line() == token.get_dst_line())
            .map_or(line.len(), |next| next.get_dst_col() as usize);
          let length = end
            .min(line.len())
            .saturating_sub(token.get_dst_col() as usize) as u64;
          let module = map.get_source(id).unwrap_or(name);
          let module = Path::new(module)
            .strip_prefix(root)
            .map_or(module.to_owned(), |path| {
              path.to_string_lossy().into_owned()
            });
          *sizes.entry(module).or_default() += length;
          own = own.saturating_sub(length);
        }
      }
      *sizes.entry(name.clone()).or_default() += own;
    }
    for list in ["assets.json", "native.json"] {
      if let Some(source) = files.get(list) {
        for path in
          serde_json::from_str::<std::collections::BTreeMap<String, PathBuf>>(source)?.values()
        {
          let name = path
            .strip_prefix(root)
            .unwrap_or(path)
            .to_string_lossy()
            .into_owned();
          *sizes.entry(name).or_default() += std::fs::metadata(path)?.len();
        }
      }
    }
    let mut sizes: Vec<_> = sizes.into_iter().filter(|(_, size)| *size > 0).collect();
    sizes.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    for (name, size) in sizes {
      println!("{size:>12}  {name}");
    }
  }
  if sourcemap {
    for (name, map) in maps {
      std::fs::write(out.join(&name), map).with_context(|| format!("Cannot write {name}"))?;
    }
  }
  bundler::trace::print(started.elapsed());
  println!(
    "omapp: built {} bytes in {} ms → {}",
    bytes,
    started.elapsed().as_millis(),
    out.display()
  );
  Ok(())
}
