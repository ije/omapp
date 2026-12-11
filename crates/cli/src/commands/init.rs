use anyhow::{Context, Result, ensure};
use std::{fs, path::Path};

type Files = &'static [(&'static str, &'static [u8])];
const TEMPLATES: &[(&str, Files)] = include!(concat!(env!("OUT_DIR"), "/templates.rs"));

pub fn run(directory: &Path, template: &str) -> Result<()> {
  let templates = || {
    TEMPLATES
      .iter()
      .filter(|(name, _)| *name != "rust" || crate::rust::sdk().is_some())
  };
  let (_, files) = templates()
    .find(|(name, _)| *name == template)
    .with_context(|| {
      format!(
        "Unknown template {template:?}; expected {}",
        templates()
          .map(|(name, _)| *name)
          .collect::<Vec<_>>()
          .join(", ")
      )
    })?;
  ensure!(
    !directory.exists() || fs::read_dir(directory)?.next().is_none(),
    "{} is not empty",
    directory.display()
  );
  let name = std::path::absolute(directory)?
    .file_name()
    .context("Missing app folder name")?
    .to_string_lossy()
    .into_owned();
  let mut install = false;
  for (path, bytes) in *files {
    let path = directory.join(path);
    fs::create_dir_all(path.parent().unwrap())?;
    if path.ends_with("package.json") && path.parent() == Some(directory) {
      let mut package: serde_json::Value = serde_json::from_slice(bytes)?;
      package["name"] = name.as_str().into();
      package.as_object_mut().unwrap().shift_remove("productName");
      install = package.get("dependencies").is_some();
      fs::write(&path, serde_json::to_string_pretty(&package)? + "\n")?;
    } else {
      fs::write(&path, bytes)?;
    }
  }
  println!(
    "omapp: created {} from the {template} template\n\n  cd {}{}\n  omapp run --watch",
    directory.display(),
    directory.display(),
    if install { "\n  npm install" } else { "" }
  );
  Ok(())
}
